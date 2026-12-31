//! The MCP server as a program, on standard input and output.

use std::process::ExitCode;

use resourcemon_collectors::SystemCollector;
use resourcemon_monitor::settings;
use tracing_subscriber::EnvFilter;

// One thread is enough for one client, and the smallest.
#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    // Standard output belongs to the protocol.
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "error".into()))
        .with_writer(std::io::stderr)
        .init();
    let create = || SystemCollector::new().expect("this operating system is not supported");
    let (input, output) = (tokio::io::stdin(), tokio::io::stdout());
    let settings = settings::default_path();
    let beside = resourcemon_storage::background();
    match resourcemon_mcp::serve(input, output, create, (settings, beside), Vec::new()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}
