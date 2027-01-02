//! What was copied is sealed on the disk, with the key Windows keeps for this user.
use crate::util::data_dir;
use std::io::{Error, ErrorKind, Result};
use std::path::Path;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

/// In front of everything sealed. Whatever comes without it is read as it is.
const MARK: &[u8] = b"Bar sealed 1\n";

fn seal_gate() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
fn finish(plain: Vec<u8>, protected: Option<Vec<u8>>) -> Vec<u8> {
    match protected {
        Some(s) => [MARK, &s].concat(),
        None => plain,
    }
}
/// Not in a folder somebody chose: that may be on a stick, and another computer does not have the key.
pub fn seal(plain: Vec<u8>) -> Vec<u8> {
    let _g = seal_gate();
    seal_locked(plain)
}
fn seal_locked(plain: Vec<u8>) -> Vec<u8> {
    let protected = std::env::var_os("BAR_HOME").is_none().then(|| crypt(&plain, true)).flatten();
    finish(plain, protected)
}
/// The same for what must never lie there in the clear. `None` when Windows cannot seal it, or in a folder somebody chose:
/// then it may only be kept in memory.
pub fn seal_strict(plain: &[u8]) -> Option<Vec<u8>> {
    let _g = seal_gate();
    seal_strict_locked(plain)
}
fn seal_strict_locked(plain: &[u8]) -> Option<Vec<u8>> {
    std::env::var_os("BAR_HOME").is_none().then(|| crypt(plain, true)).flatten().map(|s| [MARK, &s].concat())
}
/// An error if it was sealed by another user, or on another computer.
pub fn unseal(b: Vec<u8>) -> Result<Vec<u8>> {
    match b.strip_prefix(MARK) {
        Some(s) => crypt(s, false).ok_or(Error::from(ErrorKind::InvalidData)),
        None => Ok(b),
    }
}
fn crypt(b: &[u8], seal: bool) -> Option<Vec<u8>> {
    unsafe {
        let from = CRYPT_INTEGER_BLOB { cbData: b.len().try_into().ok()?, pbData: b.as_ptr() as _ };
        let mut to = CRYPT_INTEGER_BLOB::default();
        if seal { CryptProtectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, None, None, None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut to) }
            .ok()?;
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(Some(HLOCAL(to.pbData as _)));
        Some(out)
    }
}

pub fn read(path: impl AsRef<Path>) -> Result<Vec<u8>> {
    unseal(std::fs::read(path)?)
}
/// Is this one of the pictures that were copied?
pub fn ours(path: &str) -> bool {
    Path::new(path).starts_with(data_dir().join("stash"))
}
/// Before another program gets to see a file. One of ours becomes an ordinary picture then, and stays one:
/// nobody knows how long the other program comes back to it.
pub fn lend(path: &str) {
    if ours(path) {
        open_up(Path::new(path));
    }
}
fn open_up(path: &Path) {
    if let Some(plain) = std::fs::read(path).ok().filter(|b| b.starts_with(MARK)).and_then(|b| unseal(b).ok()) {
        let _ = bar_core::store::write_atomic(path, &plain);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_what_is_sealed_is_opened() {
        let sealed = seal(b"a secret".to_vec());
        assert_eq!(unseal(seal_strict(b"a secret").unwrap()).unwrap(), b"a secret");
        assert!(sealed.starts_with(MARK) && !sealed.windows(6).any(|w| w == b"secret"));
        assert_eq!(unseal(sealed.clone()).unwrap(), b"a secret");
        assert_eq!(unseal(b"[]".to_vec()).unwrap(), b"[]");
        assert!(unseal(sealed[..sealed.len() - 4].to_vec()).is_err());
        let file = std::env::temp_dir().join(format!("bar-vault-{}", std::process::id()));
        std::fs::write(&file, &sealed).unwrap();
        assert_eq!(read(&file).unwrap(), b"a secret");
        open_up(&file);
        assert_eq!(std::fs::read(&file).unwrap(), b"a secret");
        let _ = std::fs::remove_file(file);
    }

    /// BAR_HOME and a refused DPAPI both leave the stash file in the clear. The entered IMAP password must not be in it.
    #[test]
    fn imap_password_is_not_clear_when_seal_falls_back() {
        use bar_core::stash::{Stash, StashKind};
        let spaced = "abcd efgh ijkl mnop";
        let tight = "abcdefghijklmnop";
        let mut stash = Stash::default();
        let _ = stash.push(StashKind::Text(spaced.into()), 1, None);
        let _ = stash.push(StashKind::Text(tight.into()), 2, None);
        let _ = stash.push(StashKind::Text("a normal note".into()), 3, None);
        let raw = serde_json::to_vec(&stash).unwrap();
        assert!(stash.drop_password(spaced));
        let clean = serde_json::to_vec(&stash).unwrap();
        let has = |b: &[u8], s: &str| b.windows(s.len()).any(|w| w == s.as_bytes());
        assert!(has(&raw, tight) && has(&raw, spaced));
        assert!(!has(&clean, tight) && !has(&clean, spaced) && has(&clean, "a normal note"));

        let _gate = super::seal_gate();
        struct Reset;
        impl Drop for Reset {
            fn drop(&mut self) {
                std::env::remove_var("BAR_HOME");
            }
        }
        let _reset = Reset;
        let dir = std::env::temp_dir().join(format!("bar-stash-pw-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        std::env::set_var("BAR_HOME", &dir);

        let home_raw = super::seal_locked(raw.clone());
        assert!(!home_raw.starts_with(super::MARK) && has(&home_raw, tight), "BAR_HOME still stores an unredacted stash in the clear");
        let home = super::seal_locked(clean.clone());
        let path = dir.join("stash.json");
        std::fs::write(&path, &home).unwrap();
        let disk = std::fs::read(&path).unwrap();
        assert!(!disk.starts_with(super::MARK));
        assert!(!has(&disk, tight) && !has(&disk, spaced) && has(&disk, "a normal note"));
        assert!(super::seal_strict_locked(tight.as_bytes()).is_none(), "mail.key stays unwritten when BAR_HOME is set");

        std::env::remove_var("BAR_HOME");
        let dpapi_raw = super::finish(raw, None);
        let dpapi = super::finish(clean, None);
        assert!(!dpapi_raw.starts_with(super::MARK) && has(&dpapi_raw, tight));
        assert!(!dpapi.starts_with(super::MARK) && !has(&dpapi, tight) && !has(&dpapi, spaced));
        let sealed = super::seal_strict_locked(tight.as_bytes()).unwrap();
        assert!(sealed.starts_with(super::MARK) && !has(&sealed, tight));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
