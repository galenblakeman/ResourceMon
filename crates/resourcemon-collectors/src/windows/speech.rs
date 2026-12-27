//! Reads texts aloud with the voices of Windows.
#![allow(unsafe_code)]

use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel},
    },
    time::Duration,
};

use windows::{
    Win32::{
        Globalization::LocaleNameToLCID,
        Media::Speech::{
            ISpVoice, SPF_ASYNC, SPF_IS_XML, SPF_PURGEBEFORESPEAK, SPRS_DONE, SPVOICESTATUS,
            SpVoice,
        },
        System::Com::{
            CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
            CoUninitialize,
        },
    },
    core::HSTRING,
};

const LOUD: u16 = 100;
/// How often to look whether a text has ended.
const LOOK: Duration = Duration::from_millis(100);

#[derive(Default)]
struct State {
    /// The number of the last text that has ended.
    ended: AtomicU32,
    failed: AtomicBool,
}

/// Speaks on a thread of its own, and is silent once it is dropped.
pub struct Voice {
    texts: SyncSender<(u32, String)>,
    state: Arc<State>,
    asked: Cell<u32>,
}

impl Voice {
    #[expect(clippy::new_without_default, reason = "it starts a thread")]
    pub fn new() -> Self {
        Self::with(LOUD)
    }

    fn with(volume: u16) -> Self {
        let (texts, asked) = sync_channel(4);
        let state = Arc::new(State::default());
        let told = state.clone();
        let speak = move || {
            if let Err(error) = speak(&asked, volume, &told) {
                tracing::warn!("cannot read aloud: {error}");
                told.failed.store(true, Ordering::Release);
            }
        };
        let thread = std::thread::Builder::new().name("voice".into());
        if thread.spawn(speak).is_err() {
            state.failed.store(true, Ordering::Release);
        }
        Self {
            texts,
            state,
            asked: Cell::new(0),
        }
    }

    /// Reads a text instead of the one before, with a voice for the language if there is one.
    pub fn read(&self, text: &str, language: &str) {
        let number = self.asked.get() + 1;
        if self
            .texts
            .try_send((number, marked(text, language)))
            .is_ok()
        {
            self.asked.set(number);
        }
    }

    pub fn is_speaking(&self) -> bool {
        !self.has_failed() && self.state.ended.load(Ordering::Acquire) != self.asked.get()
    }

    /// Whether this computer cannot speak.
    pub fn has_failed(&self) -> bool {
        self.state.failed.load(Ordering::Acquire)
    }
}

/// The text in the markup that chooses a voice by its language.
fn marked(text: &str, language: &str) -> String {
    // SAFETY: the name ends with a zero and lives during the call.
    let language = unsafe { LocaleNameToLCID(&HSTRING::from(language), 0) };
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    format!("<voice optional=\"Language={language:X}\">{text}</voice>")
}

/// Leaves the system's component model on the thread that entered it.
struct Entered;

impl Drop for Entered {
    fn drop(&mut self) {
        // SAFETY: made only after this thread entered.
        unsafe { CoUninitialize() };
    }
}

/// Reads what arrives until nobody asks any more.
fn speak(texts: &Receiver<(u32, String)>, volume: u16, state: &State) -> windows::core::Result<()> {
    // SAFETY: this thread is new, and `Entered` leaves again.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
    // Dropped after the voice.
    let _entered = Entered;
    // SAFETY: the thread has entered, and the type is the one of this class.
    let voice: ISpVoice = unsafe { CoCreateInstance(&SpVoice, None, CLSCTX_INPROC_SERVER) }?;
    // SAFETY: the voice exists.
    unsafe { voice.SetVolume(volume) }?;
    let flags = (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0 | SPF_IS_XML.0) as u32;
    let say = |text: &str| {
        let mut stream = 0;
        // SAFETY: Windows copies the text before it returns, and `stream` is writable.
        unsafe { voice.Speak(&HSTRING::from(text), flags, Some(&raw mut stream)) }.map(|()| stream)
    };
    let mut now = None;
    loop {
        let next = match now {
            Some(_) => texts.recv_timeout(LOOK),
            None => texts.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        match next {
            Ok((number, text)) => now = Some((number, say(&text)?)),
            Err(RecvTimeoutError::Timeout) => {
                let mut status = SPVOICESTATUS::default();
                // SAFETY: `status` is writable, and the other place may be missing.
                unsafe { voice.GetStatus(&raw mut status, std::ptr::null_mut()) }?;
                let done = status.dwRunningState == SPRS_DONE.0 as u32;
                if let Some((number, stream)) = now
                    && done
                    && status.ulCurrentStream >= stream
                {
                    state.ended.store(number, Ordering::Release);
                    now = None;
                }
            }
            // An empty text ends the one that is read.
            Err(RecvTimeoutError::Disconnected) => return say("").map(|_| ()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn a_text_is_marked_with_its_language() {
        let marked = marked("Größe < 5 & \"mehr\"", "de");
        assert_eq!(
            marked,
            "<voice optional=\"Language=407\">Größe &lt; 5 &amp; \"mehr\"</voice>"
        );
        assert!(super::marked("a", "zh-Hans").contains("Language=804"));
    }

    /// Without sound. A build machine may have no voice or no speakers.
    #[test]
    fn a_text_ends_and_the_next_one_replaces_it() {
        let voice = Voice::with(0);
        assert!(!voice.is_speaking());
        voice.read(&"This would take minutes to read. ".repeat(200), "en");
        assert!(voice.is_speaking() || voice.has_failed());
        voice.read("Short.", "de");
        let begun = Instant::now();
        while voice.is_speaking() {
            assert!(begun.elapsed().as_secs() < 30, "it goes on");
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}
