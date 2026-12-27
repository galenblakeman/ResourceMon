//! New versions, from the releases on GitHub. Only a package that the owner's key signed is installed.

use std::time::Duration;
#[cfg(not(target_os = "macos"))]
use std::{env, fs, io, path::PathBuf};

use minisign_verify::{PublicKey, Signature};

#[cfg(target_os = "macos")]
use crate::update_mac;
use crate::{http, lang::tr, tf};

pub const PAGE: &str = "https://github.com/galenblakeman/ResourceMon/releases/latest";
const LATEST: &str = "https://api.github.com/repos/galenblakeman/ResourceMon/releases/latest";
const FILES: &str = "https://github.com/galenblakeman/ResourceMon/releases/download";
/// The public key of the releases. The release workflow sets it, so a program built from source has none and never
/// installs anything.
fn key() -> Option<&'static str> {
    option_env!("RESOURCEMON_UPDATE_KEY").filter(|key| !key.is_empty())
}
const MAX_ANSWER: u64 = 1 << 20;
const MAX_PACKAGE: u64 = 200 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 3]);

impl Version {
    pub fn current() -> Self {
        Self::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Self([0; 3]))
    }

    /// Three plain numbers and nothing else, because they become part of an address and of a file name.
    pub fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.').map(|part| {
            let plain = part.bytes().all(|byte| byte.is_ascii_digit());
            plain.then(|| part.parse().ok()).flatten()
        });
        let version = [parts.next()??, parts.next()??, parts.next()??];
        parts.next().is_none().then_some(Self(version))
    }

    /// The name of the package for this kind of computer. Its signature has the same name.
    fn package(self) -> String {
        let processor = if cfg!(target_arch = "aarch64") {
            "arm64"
        } else {
            "x64"
        };
        if cfg!(target_os = "macos") {
            format!("ResourceMon-{self}-macos-{processor}.zip")
        } else {
            format!("ResourceMon-{self}-Setup-{processor}.exe")
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

/// Whether this program came from a release, and not from a build of the source.
pub fn is_release() -> bool {
    key().is_some()
}

/// Whether [`install`] can replace this copy: only an app in a folder that the user may change.
#[cfg(target_os = "macos")]
pub fn installs_itself() -> bool {
    is_release() && update_mac::app().is_some()
}

/// Whether [`install`] can replace this copy: only one that the installer for Windows put there.
#[cfg(not(target_os = "macos"))]
pub fn installs_itself() -> bool {
    let installed = |program: PathBuf| program.with_file_name("unins000.exe").is_file();
    cfg!(windows) && is_release() && env::current_exe().is_ok_and(installed)
}

/// The newest release, if it is newer than this program. Waits for the network.
pub fn check() -> Result<Option<Version>, String> {
    let failed = |error: ureq::Error| match error {
        ureq::Error::StatusCode(404) => tr("No release was found.").to_owned(),
        error => tf!("Updates could not be checked: {error}", error),
    };
    let mut answer = http::agent(Duration::from_secs(20))
        .get(LATEST)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(failed)?;
    let body = answer.body_mut().with_config().limit(MAX_ANSWER);
    let release = body.read_to_vec().map_err(failed)?;
    let newest = newest(&release).ok_or_else(|| tr("No release was found.").to_owned())?;
    Ok((newest > Version::current()).then_some(newest))
}

fn newest(release: &[u8]) -> Option<Version> {
    let release: serde_json::Value = serde_json::from_slice(release).ok()?;
    Version::parse(release["tag_name"].as_str()?.strip_prefix('v')?)
}

/// Downloads the package of a version, checks who signed it, and installs it. On Windows that only starts the installer, and
/// the caller then closes, so that its file can be replaced. On a Mac the new app is in place when this returns. With
/// `reopen` the app starts again: on Windows when the installer is done, on a Mac when the caller has closed.
pub fn install(version: Version, reopen: bool) -> Result<(), String> {
    let key = key().filter(|_| installs_itself());
    let key = key.ok_or_else(|| {
        tf!(
            "This copy cannot update itself. Download the new version from {page}",
            page = PAGE
        )
    })?;
    let name = version.package();
    let agent = http::downloads(Duration::from_secs(600));
    let get = |name: &str, limit: u64| {
        let mut answer = agent.get(format!("{FILES}/v{version}/{name}")).call()?;
        let body = answer.body_mut().with_config().limit(limit);
        body.read_to_vec()
    };
    let failed = |error: ureq::Error| tf!("The update could not be downloaded: {error}", error);
    let signature = get(&format!("{name}.minisig"), MAX_ANSWER).map_err(failed)?;
    let package = get(&name, MAX_PACKAGE).map_err(failed)?;
    if !signed(key, &name, &package, &signature) {
        return Err(tr("The update is not signed by ResourceMon, and was not installed.").into());
    }
    put(&package, reopen)
}

#[cfg(target_os = "macos")]
fn put(archive: &[u8], reopen: bool) -> Result<(), String> {
    let replaced = || {
        let app = update_mac::app().ok_or(std::io::ErrorKind::PermissionDenied)?;
        update_mac::replace(&app, archive)?;
        if reopen {
            update_mac::reopen(&app)?;
        }
        Ok(())
    };
    replaced()
        .map_err(|error: std::io::Error| tf!("The update could not be installed: {error}", error))
}

#[cfg(not(target_os = "macos"))]
fn put(installer: &[u8], reopen: bool) -> Result<(), String> {
    start(installer, reopen).map_err(|error| tf!("The update could not be started: {error}", error))
}

/// The signature covers the name too. Without that, an old installer could pass as a new one.
fn signed(key: &str, name: &str, file: &[u8], signature: &[u8]) -> bool {
    let signature = std::str::from_utf8(signature).ok();
    let signature = signature.and_then(|text| Signature::decode(text).ok());
    let key = PublicKey::from_base64(key).ok();
    key.zip(signature).is_some_and(|(key, signature)| {
        key.verify(file, &signature, false).is_ok() && signature.trusted_comment() == name
    })
}

#[cfg(not(target_os = "macos"))]
fn start(installer: &[u8], reopen: bool) -> io::Result<()> {
    let folder = dirs::cache_dir().ok_or(io::ErrorKind::NotFound)?;
    let folder = folder.join("ResourceMon").join("updates");
    fs::create_dir_all(&folder)?;
    // One name, so that old installers do not pile up.
    let path = folder.join("ResourceMon-Setup.exe");
    fs::write(&path, installer)?;
    let mut command = std::process::Command::new(path);
    command.args(["/SILENT", "/NORESTART"]);
    if reopen {
        command.arg("/REOPEN=1");
    }
    command.spawn().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Made for this test with a key that signs nothing else.
    const TEST_KEY: &str = "RWT864bB72rX31XFES9cuLD12qAJM7fgys6kV7E2HxGBQqxzHcgciCnw";
    const SIGNATURE: &str = "\
        untrusted comment: made for a test\n\
        RUT864bB72rX3y2HMgwpkF1UTdMURP1ls41xNAoigEYdcSFAkK6QchyU4hS53pW+FS3yzLJ4h0ZF8eZ31406K+aKVmctCbiZTgg=\n\
        trusted comment: ResourceMon-9.1.0-Setup-x64.exe\n\
        /AIlUSyuqH/WvmFTdtCUxuTkrDphIS7WOY3VlGdj/EDTVP9FWG8mvAbXpC0sVVDm+JY7PqQurxLxCWOj4tdZCA==";
    const NAME: &str = "ResourceMon-9.1.0-Setup-x64.exe";
    const FILE: &[u8] = b"not really an installer";

    #[test]
    fn only_a_signed_installer_with_the_right_name_is_accepted() {
        let signature = SIGNATURE.as_bytes();
        assert!(signed(TEST_KEY, NAME, FILE, signature));
        assert!(!signed(TEST_KEY, NAME, b"something else", signature));
        // The installer of another version, or a signature with another name.
        assert!(!signed(
            TEST_KEY,
            "ResourceMon-9.2.0-Setup-x64.exe",
            FILE,
            signature
        ));
        let renamed = SIGNATURE.replace("9.1.0", "9.2.0");
        let name = "ResourceMon-9.2.0-Setup-x64.exe";
        assert!(!signed(TEST_KEY, name, FILE, renamed.as_bytes()));
        let other = "RWQf6LRCGA9i53mlYecO4IzT51TGPpvWucNSCh1CBM0QTaLn73Y7GFO3";
        assert!(!signed(other, NAME, FILE, signature));
        for broken in ["", "\n\n\n\n", "a\nb\ntrusted comment: c\nd"] {
            assert!(!signed(TEST_KEY, NAME, FILE, broken.as_bytes()));
        }
    }

    #[test]
    fn versions_are_three_numbers() {
        let version = |text| Version::parse(text);
        assert_eq!(version("7.10.0"), Some(Version([7, 10, 0])));
        assert!(version("7.10.0") > version("7.9.12"));
        for bad in [
            "",
            "7",
            "7.1",
            "7.1.0.0",
            "7.1.0-beta",
            "7.+1.0",
            "7..0",
            "../7.1.0",
            "7.1.99999999999",
        ] {
            assert_eq!(version(bad), None, "{bad}");
        }
        assert_ne!(Version::current(), Version([0; 3]));
    }

    #[test]
    fn the_newest_release_is_read() {
        assert_eq!(
            newest(br#"{"tag_name":"v7.2.0"}"#),
            Some(Version([7, 2, 0]))
        );
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"tag_name":"7.2.0"}"#,
            r#"{"tag_name":"v7.2.0/../x"}"#,
        ] {
            assert_eq!(newest(bad.as_bytes()), None, "{bad}");
        }
    }
}
