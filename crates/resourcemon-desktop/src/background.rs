//! Work that takes time, such as file dialogs and files, beside a window that must go on collecting.

use std::sync::mpsc::{self, Receiver, TryRecvError};

use eframe::egui::Context;

/// One piece of work at a time, and what comes of it.
pub struct Task<T>(Option<Receiver<Result<T, String>>>);

impl<T> Default for Task<T> {
    fn default() -> Self {
        Self(None)
    }
}

impl<T: Send + 'static> Task<T> {
    /// Starts work on another thread. The result of earlier work that is still waiting is lost.
    pub fn start(
        &mut self,
        ctx: &Context,
        work: impl FnOnce() -> Result<T, String> + Send + 'static,
    ) {
        std::thread::spawn(self.prepare(ctx, work));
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
        self.0 = Some(receiver);
        let ctx = ctx.clone();
        move || {
            // Fails only when nobody waits any more.
            let _ = sender.send(work());
            ctx.request_repaint();
        }
    }

    pub fn running(&self) -> bool {
        self.0.is_some()
    }

    /// The result, once.
    pub fn take(&mut self) -> Option<Result<T, String>> {
        let result = match self.0.as_ref()?.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Err("The work ended unexpectedly.".into()),
        };
        self.0 = None;
        Some(result)
    }

    /// Waits for the result, such as before the program ends.
    pub fn wait(&mut self) {
        if let Some(receiver) = self.0.take() {
            let _ = receiver.recv();
        }
    }
}
