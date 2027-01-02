//! Reading the databases of other programs, with the SQLite that comes with Windows.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "system" {
    fn sqlite3_open_v2(path: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, len: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_bind_int64(st: *mut c_void, i: c_int, v: i64) -> c_int;
    fn sqlite3_step(st: *mut c_void) -> c_int;
    fn sqlite3_column_count(st: *mut c_void) -> c_int;
    fn sqlite3_column_blob(st: *mut c_void, i: c_int) -> *const c_void;
    fn sqlite3_column_bytes(st: *mut c_void, i: c_int) -> c_int;
    fn sqlite3_finalize(st: *mut c_void) -> c_int;
}
const READONLY: c_int = 1;
const URI: c_int = 0x40;
const ROW: c_int = 100;
const DONE: c_int = 101;

/// Encodes a local or UNC path as a `file:` URI with `?immutable=1`, so SQLite reads it in place without taking a lock.
fn file_uri_immutable(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let raw = raw.strip_prefix(r"\\?\").unwrap_or(&raw).replace('\\', "/");
    let mut uri = String::from("file:");
    if let Some(unc) = raw.strip_prefix("//") {
        // UNC path: `\\server\share\dir\file` -> `file://server/share/dir/file`.
        uri.push_str("//");
        push_encoded(&mut uri, unc);
    } else if raw.starts_with('/') {
        uri.push_str("//");
        push_encoded(&mut uri, &raw);
    } else {
        uri.push_str("///");
        push_encoded(&mut uri, &raw);
    }
    uri.push_str("?immutable=1");
    uri
}

fn push_encoded(out: &mut String, s: &str) {
    for &b in s.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/' | b':') {
            out.push(b as char);
        } else {
            out.push('%');
            out.push(char::from(b"0123456789ABCDEF"[(b >> 4) as usize]));
            out.push(char::from(b"0123456789ABCDEF"[(b & 0x0f) as usize]));
        }
    }
}

/// Open only as long as it is needed: a program may want to replace its file.
pub struct Db(*mut c_void);

impl Db {
    pub fn open(path: &Path) -> Option<Db> {
        let path = CString::new(path.to_string_lossy().as_bytes()).ok()?;
        // It has to be closed even when opening it failed.
        let mut db = Db(null_mut());
        let ok = unsafe { sqlite3_open_v2(path.as_ptr(), &mut db.0, READONLY, null()) } == 0;
        ok.then_some(db)
    }
    /// Opens a database in place without taking locks or writing journal files (`?immutable=1`).
    /// Reads may fail or miss recent writes while another process modifies it.
    pub fn open_frozen(path: &Path) -> Option<Db> {
        if !path.is_file() {
            return None;
        }
        let uri = CString::new(file_uri_immutable(path)).ok()?;
        let mut db = Db(null_mut());
        let ok = unsafe { sqlite3_open_v2(uri.as_ptr(), &mut db.0, READONLY | URI, null()) } == 0;
        ok.then_some(db)
    }
    /// Every value as text, nothing as an empty one. `arg` stands for `?1`. `None` when the
    /// question makes no sense there, for example after an update of that program.
    pub fn rows(&self, sql: &CStr, arg: i64) -> Option<Vec<Vec<String>>> {
        let mut st = null_mut();
        let mut out = vec![];
        unsafe {
            if sqlite3_prepare_v2(self.0, sql.as_ptr(), -1, &mut st, null_mut()) != 0 {
                return None;
            }
            // Refused when there is no `?1`, which is fine.
            sqlite3_bind_int64(st, 1, arg);
            let end = loop {
                match sqlite3_step(st) {
                    ROW => out.push((0..sqlite3_column_count(st)).map(|i| text(st, i)).collect()),
                    end => break end,
                }
            };
            sqlite3_finalize(st);
            (end == DONE).then_some(out)
        }
    }
}
impl Drop for Db {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.0) };
    }
}

unsafe fn text(st: *mut c_void, i: c_int) -> String {
    let (p, n) = (sqlite3_column_blob(st, i) as *const u8, sqlite3_column_bytes(st, i));
    if p.is_null() || n <= 0 {
        return String::new();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(p, n as usize)).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    extern "system" {
        fn sqlite3_exec(db: *mut c_void, sql: *const c_char, cb: *const c_void, arg: *mut c_void, err: *mut *mut c_char) -> c_int;
    }

    fn create_db(path: &Path, sql: &CStr) -> Db {
        let p = CString::new(path.to_string_lossy().as_bytes()).unwrap();
        let mut db = Db(null_mut());
        assert_eq!(unsafe { sqlite3_open_v2(p.as_ptr(), &mut db.0, 2 | 4, null()) }, 0);
        assert_eq!(unsafe { sqlite3_exec(db.0, sql.as_ptr(), null(), null_mut(), null_mut()) }, 0);
        db
    }

    #[test]
    fn values_come_as_text() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        assert_eq!(db.rows(c"SELECT 'zażółć', ?1 + 1, NULL UNION ALL SELECT x'41', 2.5, ''", 41).unwrap(), [["zażółć", "42", ""], ["A", "2.5", ""]]);
        assert!(db.rows(c"SELECT x FROM nothing", 0).is_none());
        assert!(Db::open(Path::new(r"C:\no\such.db")).is_none());
    }

    #[test]
    fn uri_encoding_handles_special_chars() {
        let p = Path::new(r"C:\Users\tést\dir #1\100%?a\History");
        let uri = file_uri_immutable(p);
        assert!(uri.starts_with("file:///C:/Users/"), "{uri}");
        assert!(uri.ends_with("?immutable=1"), "{uri}");
        assert!(uri.contains("%23") && uri.contains("%25") && uri.contains("%3F") && uri.contains("%20"), "{uri}");
        assert!(uri.contains("%C3%A9"), "{uri}");
        let unc = file_uri_immutable(Path::new(r"\\srv\share\a #b\History"));
        assert_eq!(unc, "file://srv/share/a%20%23b/History?immutable=1");
    }

    #[test]
    fn open_frozen_reads_locked_db_and_special_paths() {
        let dir = std::env::temp_dir().join(format!("bar-sqlite-{} #1 50% ż", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("Históry #1 100%.db");
        let writer = create_db(&file, c"CREATE TABLE t(a TEXT, b INT); INSERT INTO t VALUES ('ok', 7);");
        // Hold an exclusive write lock on the database.
        assert_eq!(unsafe { sqlite3_exec(writer.0, c"BEGIN EXCLUSIVE;".as_ptr(), null(), null_mut(), null_mut()) }, 0);
        // Frozen open succeeds without waiting for the writer's lock.
        let reader = Db::open_frozen(&file).expect("open_frozen should open locked db");
        assert_eq!(reader.rows(c"SELECT a, b FROM t", 0).unwrap(), [["ok", "7"]]);
        drop(reader);
        assert_eq!(unsafe { sqlite3_exec(writer.0, c"ROLLBACK;".as_ptr(), null(), null_mut(), null_mut()) }, 0);
        drop(writer);
        assert!(Db::open_frozen(&dir.join("missing.db")).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
