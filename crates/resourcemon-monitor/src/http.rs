//! Requests to servers on the internet, and to programs on this computer. Only for what the user starts, and for a daily look for updates.

use std::time::Duration;

use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

/// Uses the certificates and the encryption of the system, only `https`, and follows no redirections.
pub fn agent(limit: Duration) -> Agent {
    secure(limit, 0)
}

/// The same for files of releases, which GitHub sends from another address.
pub fn downloads(limit: Duration) -> Agent {
    secure(limit, 3)
}

fn secure(limit: Duration, redirects: u32) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .max_redirects(redirects)
        .timeout_global(Some(limit))
        .user_agent(concat!("ResourceMon/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

/// For addresses of this computer, which no proxy may see.
pub fn local(limit: Duration) -> Agent {
    Agent::config_builder()
        .proxy(None)
        .max_redirects(0)
        .timeout_global(Some(limit))
        .build()
        .into()
}
