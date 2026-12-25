//! Who signed a program, and whether the file is still what they signed. Asks nothing on the network.
#![allow(unsafe_code)]

use std::{ffi::c_void, fs::File, mem::size_of, os::windows::io::AsRawHandle};

use resourcemon_core::Signature;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, TRUST_E_NOSIGNATURE, TRUST_E_SUBJECT_FORM_UNKNOWN},
        Security::{
            Cryptography::{
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                Catalog::{
                    CATALOG_INFO, CryptCATAdminAcquireContext2,
                    CryptCATAdminCalcHashFromFileHandle2, CryptCATAdminEnumCatalogFromHash,
                    CryptCATAdminReleaseCatalogContext, CryptCATAdminReleaseContext,
                    CryptCATCatalogInfoFromContext,
                },
                CertGetNameStringW,
            },
            WinTrust::{
                WINTRUST_ACTION_GENERIC_VERIFY_V2, WINTRUST_CATALOG_INFO, WINTRUST_DATA,
                WINTRUST_DATA_0, WINTRUST_DATA_UNION_CHOICE, WINTRUST_FILE_INFO,
                WTD_CACHE_ONLY_URL_RETRIEVAL, WTD_CHOICE_CATALOG, WTD_CHOICE_FILE, WTD_REVOKE_NONE,
                WTD_STATEACTION_CLOSE, WTD_STATEACTION_VERIFY, WTD_UI_NONE,
                WTHelperGetProvCertFromChain, WTHelperGetProvSignerFromChain,
                WTHelperProvDataFromStateData, WinVerifyTrust,
            },
        },
    },
    core::{HRESULT, HSTRING, PCWSTR},
};

/// A hash that is longer does not exist.
const MAX_HASH: u32 = 64;
/// Few files are in more than one or two.
const MAX_CATALOGS: usize = 32;
const MAX_SIGNER: usize = 256;

/// Reads the whole file, so it takes a moment.
pub fn read(path: &str) -> Signature {
    // Open while it is checked, so that both checks see the same file.
    let Ok(file) = File::open(path) else {
        return Signature::Unknown;
    };
    let path = HSTRING::from(path);
    let mut info = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as u32,
        pcwszFilePath: PCWSTR(path.as_ptr()),
        hFile: HANDLE(file.as_raw_handle()),
        ..Default::default()
    };
    match verify(WTD_CHOICE_FILE, WINTRUST_DATA_0 { pFile: &mut info }) {
        // Most programs of Windows have their signature in a catalog instead.
        Signature::Missing => in_catalogs(&file, &path),
        signature => signature,
    }
}

/// What `subject` points to must be of the kind that `choice` says, and live until this returns.
fn verify(choice: WINTRUST_DATA_UNION_CHOICE, subject: WINTRUST_DATA_0) -> Signature {
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as u32,
        dwUIChoice: WTD_UI_NONE,
        fdwRevocationChecks: WTD_REVOKE_NONE,
        dwUnionChoice: choice,
        Anonymous: subject,
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut ask = |data: &mut WINTRUST_DATA| {
        let data: *mut c_void = std::ptr::from_mut(data).cast();
        // SAFETY: both structures are complete, and what they point to outlives the call.
        HRESULT(unsafe { WinVerifyTrust(HWND::default(), &mut action, data) })
    };
    let result = ask(&mut data);
    let signature = match result {
        result if result.is_ok() => Signature::Valid(signer(data.hWVTStateData)),
        // The second is said about files that cannot have a signature inside.
        TRUST_E_NOSIGNATURE | TRUST_E_SUBJECT_FORM_UNKNOWN => Signature::Missing,
        _ => Signature::Invalid,
    };
    data.dwStateAction = WTD_STATEACTION_CLOSE;
    let _ = ask(&mut data);
    signature
}

/// The name in the certificate of the first signer.
fn signer(state: HANDLE) -> Option<String> {
    // SAFETY: the state is from a check that has not been closed, and it owns everything that is reached from it. Each
    // pointer is tested before it is followed.
    unsafe {
        let data = WTHelperProvDataFromStateData(state);
        let signer =
            (!data.is_null()).then(|| WTHelperGetProvSignerFromChain(data, 0, false, 0))?;
        let certificate = (!signer.is_null()).then(|| WTHelperGetProvCertFromChain(signer, 0))?;
        let certificate = certificate.as_ref()?.pCert;
        if certificate.is_null() {
            return None;
        }
        let mut name = [0_u16; MAX_SIGNER];
        let kind = CERT_NAME_SIMPLE_DISPLAY_TYPE;
        // The length has the zero at the end in it.
        let length = CertGetNameStringW(certificate, kind, 0, None, Some(&mut name)) as usize;
        let name = String::from_utf16_lossy(name.get(..length.checked_sub(1)?)?);
        (!name.is_empty()).then_some(name)
    }
}

/// Gives back what looking through the catalogs needs.
struct Catalogs {
    admin: isize,
    current: isize,
}

impl Drop for Catalogs {
    fn drop(&mut self) {
        // SAFETY: both came from the functions that these belong to, and are given back only here.
        unsafe {
            if self.current != 0 {
                let _ = CryptCATAdminReleaseCatalogContext(self.admin, self.current, 0);
            }
            let _ = CryptCATAdminReleaseContext(self.admin, 0);
        }
    }
}

fn in_catalogs(file: &File, path: &HSTRING) -> Signature {
    // Catalogs of today use the second. Old ones know a file only by the first.
    let mut found = Signature::Missing;
    for algorithm in ["SHA256", "SHA1"] {
        match in_catalogs_by(algorithm, file, path) {
            Signature::Missing => {}
            Signature::Valid(signer) => return Signature::Valid(signer),
            other => found = other,
        }
    }
    found
}

fn in_catalogs_by(algorithm: &str, file: &File, path: &HSTRING) -> Signature {
    let algorithm = HSTRING::from(algorithm);
    let mut admin = 0;
    // SAFETY: the place for the handle and the name outlive the call.
    if unsafe { CryptCATAdminAcquireContext2(&mut admin, None, &algorithm, None, None) }.is_err() {
        return Signature::Unknown;
    }
    let mut catalogs = Catalogs { admin, current: 0 };
    let file = HANDLE(file.as_raw_handle());
    let (mut hash, mut length) = ([0_u8; MAX_HASH as usize], MAX_HASH);
    let to = Some(hash.as_mut_ptr());
    // SAFETY: the file is open, and the buffer has the length that is passed with it.
    let hashed =
        unsafe { CryptCATAdminCalcHashFromFileHandle2(admin, file, &mut length, to, None) };
    let Some(hash) = hash.get_mut(..length as usize).filter(|_| hashed.is_ok()) else {
        return Signature::Unknown;
    };
    let tag: String = hash.iter().map(|byte| format!("{byte:02X}")).collect();
    let tag = HSTRING::from(tag);
    let mut result = Signature::Missing;
    for _ in 0..MAX_CATALOGS {
        let mut previous = catalogs.current;
        // SAFETY: the handles are open. This call takes the previous one back, so it is not given back twice.
        let next =
            unsafe { CryptCATAdminEnumCatalogFromHash(admin, hash, None, Some(&mut previous)) };
        catalogs.current = next;
        if next == 0 {
            break;
        }
        let mut info = CATALOG_INFO {
            cbStruct: size_of::<CATALOG_INFO>() as u32,
            ..Default::default()
        };
        // SAFETY: the catalog is open, and the structure says its size.
        if unsafe { CryptCATCatalogInfoFromContext(next, &mut info, 0) }.is_err() {
            continue;
        }
        let mut catalog = WINTRUST_CATALOG_INFO {
            cbStruct: size_of::<WINTRUST_CATALOG_INFO>() as u32,
            pcwszCatalogFilePath: PCWSTR(info.wszCatalogFile.as_ptr()),
            pcwszMemberTag: PCWSTR(tag.as_ptr()),
            pcwszMemberFilePath: PCWSTR(path.as_ptr()),
            hMemberFile: file,
            pbCalculatedFileHash: hash.as_mut_ptr(),
            cbCalculatedFileHash: length,
            hCatAdmin: admin,
            ..Default::default()
        };
        match verify(
            WTD_CHOICE_CATALOG,
            WINTRUST_DATA_0 {
                pCatalog: &mut catalog,
            },
        ) {
            Signature::Valid(signer) => return Signature::Valid(signer),
            _ => result = Signature::Invalid,
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system(name: &str) -> String {
        format!("{}\\System32\\{name}", std::env::var("SystemRoot").unwrap())
    }

    #[test]
    fn tells_signed_unsigned_and_changed_files_apart() {
        // One has its signature in a catalog, the other inside.
        for name in ["cmd.exe", "kernel32.dll"] {
            let Signature::Valid(Some(signer)) = read(&system(name)) else {
                panic!("{name}: {:?}", read(&system(name)));
            };
            assert!(signer.contains("Microsoft"), "{signer}");
        }
        let own = std::env::current_exe().unwrap();
        assert_eq!(read(own.to_str().unwrap()), Signature::Missing);
        assert_eq!(read(&system("no such file.exe")), Signature::Unknown);

        let folder = tempfile::tempdir().unwrap();
        let copy = folder.path().join("changed.dll");
        let mut bytes = std::fs::read(system("kernel32.dll")).unwrap();
        // In the code, which is far behind the headers and far before the signature.
        let middle = bytes.len() / 2;
        bytes[middle] ^= 1;
        std::fs::write(&copy, bytes).unwrap();
        assert_eq!(read(copy.to_str().unwrap()), Signature::Invalid);
    }
}
