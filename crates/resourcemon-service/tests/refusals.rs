//! Only requests that are refused before anything is changed. No test may add, remove or start the service.
#![cfg(windows)]

use std::process::Command;

#[test]
fn incomplete_requests_change_nothing_and_tell_why() {
    // Never a word of a change together with a real user.
    for arguments in [
        &[][..],
        &["install"],
        &["install", "BU"],
        &["remove", "S-1-5-x"],
        &["run", "BU"],
        &["format", "S-1-5-18"],
    ] {
        let mut program = Command::new(env!("CARGO_BIN_EXE_resourcemon-service"));
        let output = program.args(arguments).output().unwrap();
        // ERROR_INVALID_PARAMETER, which the app reads from the exit code.
        assert_eq!(output.status.code(), Some(87), "{arguments:?}");
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim_end();
        assert!(error.len() > 1 && error.ends_with('.'), "{error}");
        assert!(!error.ends_with(".."), "{error}");
    }
}
