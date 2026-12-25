//! API keys, in the store that the system has for passwords. They are never in the settings file or in a log.

use keyring::{Entry, Error};

use super::Provider;
use crate::lang::tr;

const SERVICE: &str = "ResourceMon Ask AI";
const MAX_KEY: usize = 1_024;

/// A key for a program on this computer belongs to its address, so that another one never gets it.
fn entry(provider: Provider, address: &str) -> Result<Entry, String> {
    let name = if provider.is_cloud() {
        provider.name().to_owned()
    } else {
        format!("{} {}", provider.name(), provider.checked(address)?)
    };
    Entry::new(SERVICE, &name).map_err(|error| explain(&error))
}

/// Without details, which could contain a key.
fn explain(error: &Error) -> String {
    match error {
        Error::NoStorageAccess(_) => tr("The system's store for passwords is locked."),
        Error::NoDefaultStore => tr("This system has no store for passwords."),
        _ => tr("The system's store for passwords had a problem."),
    }
    .into()
}

pub fn read(provider: Provider, address: &str) -> Result<Option<String>, String> {
    match entry(provider, address)?.get_password() {
        Ok(key) => Ok(Some(key)),
        Err(Error::NoEntry) => Ok(None),
        Err(error) => Err(explain(&error)),
    }
}

pub fn save(provider: Provider, address: &str, key: &str) -> Result<(), String> {
    let key = key.trim();
    // It becomes part of a header.
    if key.is_empty() || key.len() > MAX_KEY || !key.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(tr("That is not an API key.").into());
    }
    let entry = entry(provider, address)?;
    entry.set_password(key).map_err(|error| explain(&error))
}

pub fn remove(provider: Provider, address: &str) -> Result<(), String> {
    match entry(provider, address)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(error) => Err(explain(&error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_key_is_refused_before_the_store_is_asked() {
        for key in ["", "  ", "two words", "a\nb", "ключ", &"x".repeat(2_000)] {
            assert!(save(Provider::Claude, "", key).is_err());
        }
    }

    /// Uses the real store of this computer, under the name of a port that no provider has.
    #[test]
    #[ignore = "writes to the password store of the system"]
    fn a_key_is_kept_for_its_address_only() {
        let (own, other) = ("http://127.0.0.1:1", "http://127.0.0.1:2");
        save(Provider::Jan, own, " made-up ").unwrap();
        let (found, elsewhere) = (read(Provider::Jan, own), read(Provider::Jan, other));
        remove(Provider::Jan, own).unwrap();
        assert_eq!(found, Ok(Some("made-up".into())));
        assert_eq!(elsewhere, Ok(None));
        assert_eq!(read(Provider::Jan, own), Ok(None));
    }
}
