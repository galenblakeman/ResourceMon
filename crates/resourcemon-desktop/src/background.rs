//! Work that takes time, such as file dialogs and files, beside a window that must go on collecting.

use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};

use crate::lang::{self, tr};
use eframe::egui::Context;

type Job = Box<dyn FnOnce() + Send>;

/// One piece of work at a time, and what comes of it.
pub struct Task<T> {
    waiting: Option<Receiver<Result<T, String>>>,
    /// Kept for the next work: NVIDIA's OpenGL driver loses memory with threads that come and go.
    worker: Option<Sender<Job>>,
}

impl<T> Default for Task<T> {
    fn default() -> Self {
        Self {
            waiting: None,
            worker: None,
        }
    }
}

impl<T: Send + 'static> Task<T> {
    /// Starts work on another thread. The result of earlier work that is still waiting is lost.
    pub fn start(
        &mut self,
        ctx: &Context,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        if self.running() {
            // Its thread is busy, so this work gets another one.
            self.worker = None;
        }
        let work: Job = Box::new(self.prepare(ctx, work));
        let worker = self.worker.get_or_insert_with(|| {
            let (sender, jobs) = mpsc::channel::<Job>();
            // Ends when the task is dropped.
            std::thread::spawn(move || jobs.into_iter().for_each(|job| job()));
            sender
        });
        // Fails only after a panic. The result then says that the work ended.
        let _ = worker.send(work);
    }

    /// Starts work that opens a dialog of the system. On a Mac those only work on the main thread.
    pub fn with_dialog(
        &mut self,
        ctx: &Context,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        let work = self.prepare(ctx, work);
        if cfg!(target_os = "macos") {
            work();
        } else {
            std::thread::spawn(work);
        }
    }

    fn prepare(
        &mut self,
        ctx: &Context,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) -> impl FnOnce() + Send + 'static {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.waiting = Some(receiver);
        let (ctx, language) = (ctx.clone(), lang::chosen());
        move || {
            lang::choose(language);
            // Fails only when nobody waits any more.
            let _ = sender.send(work());
            ctx.request_repaint();
        }
    }

    /// Work that has ended already.
    #[cfg(test)]
    pub fn done(result: Result<T, String>) -> Self {
        let (sender, receiver) = mpsc::sync_channel(1);
        sender.send(result).unwrap();
        Self {
            waiting: Some(receiver),
            worker: None,
        }
    }

    pub fn running(&self) -> bool {
        self.waiting.is_some()
    }

    /// The result, once.
    pub fn take(&mut self) -> Option<Result<T, String>> {
        let result = match self.waiting.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                Err(tr("The work ended unexpectedly.").into())
            }
        };
        self.waiting = None;
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread::{self, ThreadId};

    fn wait(task: &mut Task<ThreadId>) -> Result<ThreadId, String> {
        loop {
            if let Some(result) = task.take() {
                return result;
            }
            thread::yield_now();
        }
    }

    #[test]
    fn work_shares_a_thread_unless_that_is_busy_or_gone() {
        let ctx = Context::default();
        let mut task = Task::default();
        let own = || Ok(thread::current().id());
        task.start(&ctx, own);
        let first = wait(&mut task).unwrap();
        task.start(&ctx, own);
        assert_eq!(wait(&mut task), Ok(first));

        let (go, held) = mpsc::channel::<()>();
        task.start(&ctx, move || {
            let _ = held.recv();
            own()
        });
        task.start(&ctx, own);
        let second = wait(&mut task).unwrap();
        assert_ne!(second, first, "it did not wait for the busy one");
        drop(go);

        task.start(&ctx, || panic!("only a test"));
        assert!(wait(&mut task).is_err());
        task.start(&ctx, own);
        assert_ne!(wait(&mut task).unwrap(), second);
    }
}
