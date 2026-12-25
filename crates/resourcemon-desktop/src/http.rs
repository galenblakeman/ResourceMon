//! Requests to servers on the internet. Only for what the user starts.

use std::time::Duration;

use ureq::{
    Agent,
    tls::{RootCerts, TlsConfig, TlsProvider},
};

/// Uses the certificates and the encryption of the system, only `https`, and follows no redirections.
pub fn agent(limit: Duration) -> Agent {
    let tls = TlsConfig::builder()
        .provider(TlsProvider::NativeTls)
        .root_certs(RootCerts::PlatformVerifier)
        .build();
    Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(limit))
        .user_agent(concat!("ResourceMon/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}
