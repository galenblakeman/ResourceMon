//! The optional background service for Windows. See `docs/adr/0008-background-service.md`.
//!
//! `resourcemon-service install <SID>` adds it, and Windows then starts `resourcemon-service run <SID>`.
//! `resourcemon-service ask-install` asks for administrator rights and does the first for the current user.

#[cfg(windows)]
mod service;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    service::main()
}

#[cfg(not(windows))]
fn main() {
    eprintln!("The background service exists only for Windows.");
    std::process::exit(1);
}
