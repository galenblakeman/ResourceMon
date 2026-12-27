//! Programs of the system whose answer is read.

use std::{
    io::Read,
    process::{Command, Stdio},
    sync::mpsc,
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

pub struct Printed {
    pub text: String,
    #[cfg_attr(
        target_os = "macos",
        allow(dead_code, reason = "only systemctl needs it")
    )]
    pub errors: String,
    pub succeeded: bool,
}

/// Runs a program and reads what it prints. Stops it if that takes longer than `limit`, or is more than `most` bytes.
pub fn run(command: &mut Command, limit: Duration, most: u64) -> Result<Printed, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    let mut child = command
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("{program} did not start: {error}"))?;
    let (send, receive) = mpsc::channel();
    // Both at once, because it waits when nobody reads one of them.
    let output = (child.stdout.take()).map(|pipe| collect(pipe, most, send.clone()));
    let errors = (child.stderr.take()).map(|pipe| collect(pipe, most, send));
    let until = Instant::now() + limit;
    for _ in 0..2 {
        let left = until.saturating_duration_since(Instant::now());
        if receive.recv_timeout(left).is_err() {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("{program} did not answer in time"));
        }
    }
    let bytes = |thread: Option<JoinHandle<Vec<u8>>>| {
        let bytes = thread.and_then(|thread| thread.join().ok());
        bytes.unwrap_or_default()
    };
    let (output, errors) = (bytes(output), bytes(errors));
    if output.len() as u64 > most {
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("{program} printed too much"));
    }
    let status = child.wait().map_err(|error| error.to_string())?;
    let text = |bytes: Vec<u8>| String::from_utf8_lossy(&bytes).into_owned();
    Ok(Printed {
        text: text(output),
        errors: text(errors),
        succeeded: status.success(),
    })
}

/// Reads up to one byte more than `most` on a thread of its own, and tells when that is done.
fn collect(
    pipe: impl Read + Send + 'static,
    most: u64,
    done: mpsc::Sender<()>,
) -> JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.take(most + 1).read_to_end(&mut bytes);
        let _ = done.send(());
        bytes
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shell(script: &str, limit: Duration) -> Result<Printed, String> {
        run(Command::new("/bin/sh").args(["-c", script]), limit, 100)
    }

    #[test]
    fn reads_both_outputs_and_stops_what_takes_too_long_or_prints_too_much() {
        let long = Duration::from_secs(20);
        let printed = shell("echo yes; echo no >&2; exit 3", long).unwrap();
        assert_eq!((&*printed.text, &*printed.errors), ("yes\n", "no\n"));
        assert!(!printed.succeeded);
        let started = Instant::now();
        let late = shell("exec sleep 60", Duration::from_millis(200));
        assert!(late.is_err_and(|problem| problem.contains("in time")));
        let much = shell("while :; do echo too much; done", long);
        assert!(much.is_err_and(|problem| problem.contains("too much")));
        assert!(started.elapsed() < long);
        assert!(run(&mut Command::new("/no/such/program"), long, 1).is_err());
    }
}
