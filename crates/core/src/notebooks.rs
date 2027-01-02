//! Notebooks with longer notes than the quick ones of Home.
use crate::edit::{Move as LineMove, Preedit, TextBox};
use crate::search;
use crate::store;
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub type Id = u64;

/// Format version for `books.json` and `n-<id>.json`.
pub const FORMAT_VERSION: u32 = 1;
/// Hard limit on characters per note. Pasting past this is refused, never silently cut.
pub const MAX_CHARS: usize = 200_000;
/// Maximum undo/redo entries kept in memory per open document.
const MAX_UNDO: usize = 200;
/// Maximum combined byte size of undo and redo stacks per open document.
const MAX_UNDO_BYTES: usize = 1_048_576;
/// Prefix for an unchecked Markdown checkbox item.
pub const CHECK_OPEN: &str = "- [ ] ";
/// Prefix for a checked Markdown checkbox item.
pub const CHECK_DONE: &str = "- [x] ";
/// Character length of `CHECK_OPEN` / `CHECK_DONE`.
const CHECK_LEN: usize = 6;
/// Maximum length of an exported filename stem, in characters.
const MAX_FILE_NAME: usize = 80;
/// Folder name inside the data directory.
pub const DIR: &str = "notebooks";
/// Shelf metadata file name inside `DIR`.
pub const SHELF_FILE: &str = "books.json";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    #[default]
    Changed,
    Created,
    Title,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct NotebooksCfg {
    pub on: bool,
    pub in_search: bool,
}
impl Default for NotebooksCfg {
    fn default() -> Self {
        Self { on: false, in_search: true }
    }
}
impl NotebooksCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {}
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Book {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub trashed: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Shelf {
    pub v: u32,
    pub books: Vec<Book>,
    pub sort: Sort,
    pub last: Option<Id>,
    pub imported: Vec<u64>,
}
impl Default for Shelf {
    fn default() -> Self {
        Self { v: FORMAT_VERSION, books: vec![], sort: Sort::Changed, last: None, imported: vec![] }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Note {
    #[serde(default = "default_version")]
    pub v: u32,
    pub id: Id,
    pub book: Id,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub created: i64,
    #[serde(default)]
    pub changed: i64,
    #[serde(default)]
    pub trashed: Option<i64>,
}
fn default_version() -> u32 {
    FORMAT_VERSION
}
impl Note {
    /// Title shown in lists: explicit title if non-empty, else the first non-empty line of the body.
    pub fn display_title(&self) -> String {
        let t = self.title.trim();
        if !t.is_empty() {
            return t.to_string();
        }
        for line in self.body.lines() {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let text = check(trimmed).map_or(trimmed, |(_, rest)| rest.trim());
            if !text.is_empty() {
                return truncate_chars(text, 80);
            }
        }
        String::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Item {
    Book(Id),
    Note(Id),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// A corrupt file was renamed aside without overwriting any previous `.bad` file.
    SetAside(PathBuf),
    /// A file could not be read (e.g. antivirus/backup lock); it was left untouched.
    Busy(PathBuf),
    /// A file was written by a newer format version; it is kept read-only.
    Newer(PathBuf),
    /// A note recovered from a leftover `.tmp` file was saved under a new id.
    Recovered(Id),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Text,
    Markdown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub id: Id,
    pub book: Id,
    pub title: String,
    pub excerpt: String,
    pub score: i32,
}

pub fn shelf_path(dir: &Path) -> PathBuf {
    dir.join(SHELF_FILE)
}
pub fn note_path(dir: &Path, id: Id) -> PathBuf {
    dir.join(format!("n-{id}.json"))
}
pub fn is_note_file(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("n-") && n.ends_with(".json"))
}

fn fnv1a(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3))
}

fn now_secs() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn now_micros() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_micros() as u64)
}

fn truncate_chars(s: &str, max: usize) -> String {
    let mut chars = s.chars();
    let out: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        format!("{out}…")
    } else {
        out
    }
}

/// Renames a corrupt file to `<stem>.<unix_secs>.bad`, appending `-1`, `-2`, … if that name exists.
fn set_aside(path: &Path) -> std::io::Result<PathBuf> {
    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ts = now_secs();
    let mut n = 0usize;
    loop {
        let name = if n == 0 { format!("{stem}.{ts}.bad") } else { format!("{stem}.{ts}-{n}.bad") };
        let bad = path.with_file_name(name);
        if !bad.exists() {
            std::fs::rename(path, &bad)?;
            return Ok(bad);
        }
        n += 1;
    }
}

enum ReadOutcome {
    Ok(String),
    Missing,
    Busy,
    BadUtf8,
}

fn read_text_retrying(path: &Path) -> ReadOutcome {
    for wait in [0u64, 50, 150, 400] {
        if wait > 0 {
            std::thread::sleep(Duration::from_millis(wait));
        }
        match std::fs::read(path) {
            Ok(bytes) => {
                let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
                if bytes.is_empty() || bytes.iter().all(|b| *b == 0) {
                    return ReadOutcome::BadUtf8;
                }
                return match String::from_utf8(bytes.to_vec()) {
                    Ok(s) => ReadOutcome::Ok(s),
                    Err(_) => ReadOutcome::BadUtf8,
                };
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return ReadOutcome::Missing,
            Err(_) => {}
        }
    }
    ReadOutcome::Busy
}

#[derive(Clone, Default)]
struct CachedFold {
    title: String,
    body: String,
    title_norm: String,
    body_norm: String,
}

#[derive(Clone, Default)]
pub struct Library {
    pub shelf: Shelf,
    notes: HashMap<Id, Note>,
    folded: HashMap<Id, CachedFold>,
    readonly_notes: HashSet<Id>,
    readonly_shelf: bool,
    last_id: Id,
}

impl Library {
    pub fn empty() -> Self {
        Self::default()
    }

    /// Loads notebooks from `dir` without creating `dir` if it does not exist.
    /// Blocking: call off the UI thread.
    pub fn load(dir: &Path) -> (Library, Vec<Trouble>) {
        let mut lib = Library::default();
        let mut troubles = vec![];
        if !dir.is_dir() {
            return (lib, troubles);
        }

        // 1. Read books.json.
        let shelf_file = shelf_path(dir);
        let mut shelf_broken = false;
        match read_text_retrying(&shelf_file) {
            ReadOutcome::Missing => {}
            ReadOutcome::Busy => {
                troubles.push(Trouble::Busy(shelf_file));
                lib.readonly_shelf = true;
            }
            ReadOutcome::BadUtf8 => {
                shelf_broken = true;
                if let Ok(bad) = set_aside(&shelf_file) {
                    troubles.push(Trouble::SetAside(bad));
                }
            }
            ReadOutcome::Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(val) => {
                    let ver = val.get("v").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                    if ver > FORMAT_VERSION {
                        lib.readonly_shelf = true;
                        troubles.push(Trouble::Newer(shelf_file));
                        if let Ok(s) = serde_json::from_value::<Shelf>(val) {
                            lib.shelf = s;
                        }
                    } else if let Ok(s) = serde_json::from_value::<Shelf>(val) {
                        lib.shelf = s;
                    } else {
                        shelf_broken = true;
                        if let Ok(bad) = set_aside(&shelf_file) {
                            troubles.push(Trouble::SetAside(bad));
                        }
                    }
                }
                Err(_) => {
                    shelf_broken = true;
                    if let Ok(bad) = set_aside(&shelf_file) {
                        troubles.push(Trouble::SetAside(bad));
                    }
                }
            },
        }

        for b in &lib.shelf.books {
            lib.last_id = lib.last_id.max(b.id);
        }

        // 2. Scan note files and leftover `.tmp` files.
        let mut tmps = vec![];
        if let Ok(entries) = std::fs::read_dir(dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                let Some(name) = path.file_name().and_then(|n| n.to_str()).map(str::to_string) else { continue };
                if name.ends_with(".tmp") {
                    tmps.push(path);
                    continue;
                }
                if !name.starts_with("n-") || !name.ends_with(".json") {
                    continue;
                }
                match read_text_retrying(&path) {
                    ReadOutcome::Missing => {}
                    ReadOutcome::Busy => troubles.push(Trouble::Busy(path)),
                    ReadOutcome::BadUtf8 => {
                        if let Ok(bad) = set_aside(&path) {
                            troubles.push(Trouble::SetAside(bad));
                        }
                    }
                    ReadOutcome::Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                        Ok(val) => {
                            let ver = val.get("v").and_then(|v| v.as_u64()).unwrap_or(1) as u32;
                            if ver > FORMAT_VERSION {
                                troubles.push(Trouble::Newer(path));
                                if let Ok(note) = serde_json::from_value::<Note>(val) {
                                    lib.last_id = lib.last_id.max(note.id);
                                    lib.readonly_notes.insert(note.id);
                                    lib.insert_note(note);
                                }
                            } else if let Ok(note) = serde_json::from_value::<Note>(val) {
                                lib.last_id = lib.last_id.max(note.id);
                                lib.insert_note(note);
                            } else if let Ok(bad) = set_aside(&path) {
                                troubles.push(Trouble::SetAside(bad));
                            }
                        }
                        Err(_) => {
                            if let Ok(bad) = set_aside(&path) {
                                troubles.push(Trouble::SetAside(bad));
                            }
                        }
                    },
                }
            }
        }

        // 3. Handle leftover `.tmp` files: recover readable newer notes; delete unreadable ones older than 1 hour.
        let mut recovered_book = None;
        for tmp in tmps {
            let parsed = match std::fs::read(&tmp) {
                Ok(b) if !b.is_empty() && !b.iter().all(|x| *x == 0) => String::from_utf8(b).ok().and_then(|s| serde_json::from_str::<Note>(&s).ok()),
                _ => None,
            };
            match parsed {
                Some(candidate) if candidate.v <= FORMAT_VERSION => {
                    let newer = match lib.notes.get(&candidate.id) {
                        None => true,
                        Some(live) => candidate.changed > live.changed || (candidate.changed == live.changed && (candidate.body != live.body || candidate.title != live.title)),
                    };
                    if newer {
                        let book =
                            if lib.shelf.books.iter().any(|b| b.id == candidate.book) { candidate.book } else { *recovered_book.get_or_insert_with(|| lib.ensure_book("Recovered", now_secs())) };
                        let new_id = lib.next_id(now_micros());
                        let note = Note {
                            v: FORMAT_VERSION,
                            id: new_id,
                            book,
                            title: candidate.title,
                            body: candidate.body,
                            created: candidate.created,
                            changed: candidate.changed,
                            trashed: candidate.trashed,
                        };
                        if store::save(&note_path(dir, new_id), &note).is_ok() {
                            lib.insert_note(note);
                            troubles.push(Trouble::Recovered(new_id));
                            let _ = std::fs::remove_file(&tmp);
                        }
                    } else if is_older_than(&tmp, Duration::from_secs(3600)) {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
                _ => {
                    if is_older_than(&tmp, Duration::from_secs(3600)) {
                        let _ = std::fs::remove_file(&tmp);
                    }
                }
            }
        }

        // 4. Attach orphan notes (or all notes after a broken books.json) to a "Recovered" book so none vanish.
        let book_ids: HashSet<Id> = lib.shelf.books.iter().map(|b| b.id).collect();
        let orphans: Vec<Id> = lib.notes.values().filter(|n| !book_ids.contains(&n.book) && !lib.readonly_notes.contains(&n.id)).map(|n| n.id).collect();
        if shelf_broken && !lib.notes.is_empty() || !orphans.is_empty() {
            let rec = recovered_book.unwrap_or_else(|| lib.ensure_book("Recovered", now_secs()));
            for id in orphans {
                if let Some(n) = lib.notes.get_mut(&id) {
                    n.book = rec;
                }
            }
        }

        (lib, troubles)
    }

    fn ensure_book(&mut self, name: &str, now: i64) -> Id {
        if let Some(b) = self.shelf.books.iter().find(|b| b.name == name && b.trashed.is_none()) {
            return b.id;
        }
        self.new_book(name, now)
    }

    fn next_id(&mut self, now_us: u64) -> Id {
        let next = self.last_id.max(now_us).saturating_add(1);
        self.last_id = next;
        next
    }

    fn insert_note(&mut self, note: Note) {
        let id = note.id;
        self.update_fold(&note);
        self.notes.insert(id, note);
    }

    fn update_fold(&mut self, note: &Note) {
        let entry = self.folded.entry(note.id).or_default();
        if entry.title != note.title {
            entry.title_norm = search::plain(&note.title);
            entry.title = note.title.clone();
        }
        if entry.body != note.body {
            entry.body_norm = search::plain(&note.body);
            entry.body = note.body.clone();
        }
    }

    pub fn is_readonly(&self, id: Id) -> bool {
        self.readonly_notes.contains(&id)
    }
    pub fn shelf_readonly(&self) -> bool {
        self.readonly_shelf
    }
    pub fn note(&self, id: Id) -> Option<&Note> {
        self.notes.get(&id)
    }
    pub fn book(&self, id: Id) -> Option<&Book> {
        self.shelf.books.iter().find(|b| b.id == id)
    }
    pub fn books(&self, trash: bool) -> Vec<&Book> {
        self.shelf.books.iter().filter(|b| b.trashed.is_some() == trash).collect()
    }
    pub fn note_count(&self, book: Id) -> usize {
        self.notes.values().filter(|n| n.book == book && n.trashed.is_none()).count()
    }
    pub fn trash_count(&self) -> usize {
        self.notes.values().filter(|n| n.trashed.is_some()).count() + self.shelf.books.iter().filter(|b| b.trashed.is_some()).count()
    }
    pub fn all_notes_in(&self, book: Id) -> Vec<&Note> {
        let ids = self.list(Some(book), false);
        ids.into_iter().filter_map(|id| self.notes.get(&id)).collect()
    }

    pub fn new_book(&mut self, name: &str, now: i64) -> Id {
        let id = self.next_id((now.max(0) as u64).saturating_mul(1_000_000).max(now_micros()));
        self.shelf.books.push(Book { id, name: name.trim().to_string(), trashed: None });
        id
    }

    pub fn rename_book(&mut self, id: Id, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            return;
        }
        if let Some(b) = self.shelf.books.iter_mut().find(|b| b.id == id) {
            b.name = name.to_string();
        }
    }

    pub fn new_note(&mut self, book: Id, now: i64) -> Id {
        let id = self.next_id((now.max(0) as u64).saturating_mul(1_000_000).max(now_micros()));
        let note = Note { v: FORMAT_VERSION, id, book, title: String::new(), body: String::new(), created: now, changed: now, trashed: None };
        self.insert_note(note);
        self.shelf.last = Some(id);
        id
    }

    pub fn edit(&mut self, id: Id, title: &str, body: &str, now: i64) {
        if self.readonly_notes.contains(&id) {
            return;
        }
        let Some(note) = self.notes.get_mut(&id) else { return };
        if note.title == title && note.body == body {
            return;
        }
        note.title = title.to_string();
        note.body = body.to_string();
        note.changed = now;
        let clone = note.clone();
        self.update_fold(&clone);
    }

    pub fn move_to(&mut self, id: Id, book: Id) {
        if self.readonly_notes.contains(&id) || !self.shelf.books.iter().any(|b| b.id == book && b.trashed.is_none()) {
            return;
        }
        if let Some(note) = self.notes.get_mut(&id) {
            note.book = book;
        }
    }

    pub fn trash(&mut self, what: Item, now: i64) {
        match what {
            Item::Book(id) => {
                if let Some(b) = self.shelf.books.iter_mut().find(|b| b.id == id) {
                    if b.trashed.is_none() {
                        b.trashed = Some(now);
                        for note in self.notes.values_mut().filter(|n| n.book == id && n.trashed.is_none() && !self.readonly_notes.contains(&n.id)) {
                            note.trashed = Some(now);
                        }
                    }
                }
            }
            Item::Note(id) => {
                if !self.readonly_notes.contains(&id) {
                    if let Some(n) = self.notes.get_mut(&id) {
                        if n.trashed.is_none() {
                            n.trashed = Some(now);
                        }
                    }
                }
            }
        }
    }

    pub fn restore(&mut self, what: Item) {
        match what {
            Item::Book(id) => {
                let ts = self.shelf.books.iter().find(|b| b.id == id).and_then(|b| b.trashed);
                if let Some(b) = self.shelf.books.iter_mut().find(|b| b.id == id) {
                    b.trashed = None;
                }
                if let Some(ts) = ts {
                    for note in self.notes.values_mut().filter(|n| n.book == id && n.trashed == Some(ts)) {
                        note.trashed = None;
                    }
                }
            }
            Item::Note(id) => {
                let book_id = self.notes.get(&id).map(|n| n.book);
                if let Some(n) = self.notes.get_mut(&id) {
                    n.trashed = None;
                }
                // Make sure the note is visible again if its book was trashed too.
                if let Some(book_id) = book_id {
                    if let Some(b) = self.shelf.books.iter_mut().find(|b| b.id == book_id) {
                        b.trashed = None;
                    }
                }
            }
        }
    }

    /// Permanently removes a trashed or active item from memory and returns the note file paths to delete.
    pub fn remove(&mut self, what: Item, dir: &Path) -> Vec<PathBuf> {
        let mut gone = vec![];
        match what {
            Item::Note(id) => {
                if !self.readonly_notes.contains(&id) && self.notes.remove(&id).is_some() {
                    self.folded.remove(&id);
                    if self.shelf.last == Some(id) {
                        self.shelf.last = None;
                    }
                    gone.push(note_path(dir, id));
                }
            }
            Item::Book(id) => {
                let ids: Vec<Id> = self.notes.values().filter(|n| n.book == id && !self.readonly_notes.contains(&n.id)).map(|n| n.id).collect();
                for nid in ids {
                    self.notes.remove(&nid);
                    self.folded.remove(&nid);
                    if self.shelf.last == Some(nid) {
                        self.shelf.last = None;
                    }
                    gone.push(note_path(dir, nid));
                }
                // Keep the book record if a read-only note still belongs to it.
                let still_has_ro = self.notes.values().any(|n| n.book == id);
                if !still_has_ro {
                    self.shelf.books.retain(|b| b.id != id);
                }
            }
        }
        gone
    }

    /// Empties every trashed note and book permanently, returning note file paths to delete.
    pub fn empty_trash(&mut self, dir: &Path) -> Vec<PathBuf> {
        let mut gone = vec![];
        let notes: Vec<Id> = self.notes.values().filter(|n| n.trashed.is_some() && !self.readonly_notes.contains(&n.id)).map(|n| n.id).collect();
        for id in notes {
            gone.extend(self.remove(Item::Note(id), dir));
        }
        let books: Vec<Id> = self.shelf.books.iter().filter(|b| b.trashed.is_some()).map(|b| b.id).collect();
        for id in books {
            gone.extend(self.remove(Item::Book(id), dir));
        }
        gone
    }

    pub fn list(&self, book: Option<Id>, trash: bool) -> Vec<Id> {
        let trashed_books: HashSet<Id> = self.shelf.books.iter().filter(|b| b.trashed.is_some()).map(|b| b.id).collect();
        let mut ids: Vec<&Note> =
            self.notes.values().filter(|n| if trash { n.trashed.is_some() } else { n.trashed.is_none() && !trashed_books.contains(&n.book) && book.is_none_or(|b| n.book == b) }).collect();
        match self.shelf.sort {
            Sort::Changed => ids.sort_by(|a, b| b.changed.cmp(&a.changed).then(b.id.cmp(&a.id))),
            Sort::Created => ids.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id))),
            Sort::Title => ids.sort_by(|a, b| {
                let ta = search::plain(&a.display_title());
                let tb = search::plain(&b.display_title());
                ta.cmp(&tb).then(b.changed.cmp(&a.changed)).then(b.id.cmp(&a.id))
            }),
        }
        ids.into_iter().map(|n| n.id).collect()
    }

    pub fn search(&self, query: &str, most: usize) -> Vec<Found> {
        let q = search::plain(query.trim());
        if q.is_empty() || most == 0 {
            return vec![];
        }
        let words: Vec<&str> = q.split_whitespace().collect();
        if words.is_empty() {
            return vec![];
        }
        let trashed_books: HashSet<Id> = self.shelf.books.iter().filter(|b| b.trashed.is_some()).map(|b| b.id).collect();
        let mut out = vec![];
        for note in self.notes.values() {
            if note.trashed.is_some() || trashed_books.contains(&note.book) {
                continue;
            }
            let fold = self.folded.get(&note.id);
            let title_norm = fold.map(|f| f.title_norm.as_str()).unwrap_or("");
            let body_norm = fold.map(|f| f.body_norm.as_str()).unwrap_or("");
            let all_match = words.iter().all(|w| title_norm.contains(w) || body_norm.contains(w));
            if !all_match {
                continue;
            }
            let in_title = words.iter().all(|w| title_norm.contains(w));
            let score = if title_norm == q {
                160
            } else if in_title {
                150
            } else if words.iter().any(|w| title_norm.contains(w)) {
                100
            } else {
                50
            };
            let title = note.display_title();
            let excerpt = make_excerpt(&note.body, &words);
            out.push(Found { id: note.id, book: note.book, title, excerpt, score });
        }
        out.sort_by(|a, b| {
            let ca = self.notes.get(&a.id).map_or(0, |n| n.changed);
            let cb = self.notes.get(&b.id).map_or(0, |n| n.changed);
            b.score.cmp(&a.score).then(cb.cmp(&ca)).then(a.title.len().cmp(&b.title.len()))
        });
        out.truncate(most);
        out
    }

    /// Copies quick notes into a "Notes rapides" notebook, skipping entries already imported.
    /// Never touches `notes.json`.
    pub fn import_quick(&mut self, memos: &[String], now: i64) -> usize {
        self.import_quick_into("Notes rapides", memos, now)
    }

    pub fn import_quick_into(&mut self, book_name: &str, memos: &[String], now: i64) -> usize {
        let mut fresh = vec![];
        for memo in memos {
            let text = memo.trim();
            if text.is_empty() {
                continue;
            }
            let h = fnv1a(text);
            if !self.shelf.imported.contains(&h) {
                fresh.push((h, text.to_string()));
            }
        }
        if fresh.is_empty() {
            return 0;
        }
        let book = self.ensure_book(book_name, now);
        let mut added = 0;
        for (h, text) in fresh {
            let id = self.new_note(book, now);
            self.edit(id, "", &text, now);
            self.shelf.imported.push(h);
            added += 1;
        }
        added
    }

    pub fn new_quick_count(&self, memos: &[String]) -> usize {
        memos.iter().map(|m| m.trim()).filter(|m| !m.is_empty() && !self.shelf.imported.contains(&fnv1a(m))).count()
    }
}

fn is_older_than(path: &Path, age: Duration) -> bool {
    std::fs::metadata(path).ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok()).is_some_and(|d| d > age)
}

fn make_excerpt(body: &str, words: &[&str]) -> String {
    let best = body.lines().map(str::trim).filter(|l| !l.is_empty()).find(|l| {
        let norm = search::plain(l);
        words.iter().any(|w| norm.contains(w))
    });
    let line = best.or_else(|| body.lines().map(str::trim).find(|l| !l.is_empty())).unwrap_or("");
    truncate_chars(line, 120)
}

/// Converts a list of notes to UTF-8 text or Markdown with CRLF line endings.
pub fn export(notes: &[&Note], f: Format) -> String {
    let parts: Vec<String> = notes
        .iter()
        .map(|n| {
            let title = n.title.trim();
            let body = n.body.replace("\r\n", "\n").replace('\r', "\n");
            match (f, title.is_empty()) {
                (Format::Markdown, false) if body.is_empty() => format!("# {title}"),
                (Format::Markdown, false) => format!("# {title}\n\n{body}"),
                (Format::Text, false) if body.is_empty() => title.to_string(),
                (Format::Text, false) => format!("{title}\n\n{body}"),
                (_, true) => body,
            }
        })
        .collect();
    let sep = match f {
        Format::Markdown => "\n\n---\n\n",
        Format::Text => "\n\n\n",
    };
    parts.join(sep).replace('\n', "\r\n")
}

/// Turns a note or book title into a safe Windows file name stem (no extension).
pub fn file_name(title: &str) -> String {
    let cleaned: String = title.chars().map(|c| if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') { ' ' } else { c }).collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim().trim_end_matches(['.', ' ']);
    let limited: String = trimmed.chars().take(MAX_FILE_NAME).collect();
    let stem = limited.trim_end_matches(['.', ' ']);
    if stem.is_empty() {
        return "note".into();
    }
    let head = stem.split('.').next().unwrap_or(stem).trim_end();
    if is_windows_reserved(head) {
        format!("_{stem}")
    } else {
        stem.to_string()
    }
}

fn is_windows_reserved(name: &str) -> bool {
    let upper = name.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "COM1" | "COM2" | "COM3" | "COM4" | "COM5" | "COM6" | "COM7" | "COM8" | "COM9" | "LPT1" | "LPT2" | "LPT3" | "LPT4" | "LPT5" | "LPT6" | "LPT7" | "LPT8" | "LPT9"
    )
}

/// Recognises a Markdown checkbox prefix at the beginning of a line.
pub fn check(line: &str) -> Option<(bool, &str)> {
    if let Some(rest) = line.strip_prefix(CHECK_OPEN) {
        Some((false, rest))
    } else if let Some(rest) = line.strip_prefix(CHECK_DONE).or_else(|| line.strip_prefix("- [X] ")) {
        Some((true, rest))
    } else {
        None
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Full;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    WordLeft,
    WordRight,
    Start,
    End,
    DocStart,
    DocEnd,
}

#[derive(Clone, Debug)]
struct EditOp {
    start: Pos,
    removed: String,
    inserted: String,
    before_caret: Pos,
    before_anchor: Pos,
    after_caret: Pos,
    after_anchor: Pos,
}
impl EditOp {
    fn size(&self) -> usize {
        self.removed.len() + self.inserted.len() + size_of::<Self>()
    }
}

/// Multiline text document with undo/redo, checkboxes, IME preedit and grapheme-aware navigation.
#[derive(Clone, Debug)]
pub struct Doc {
    lines: Vec<String>,
    pub caret: Pos,
    pub anchor: Pos,
    preedit: Option<Preedit>,
    undo_stack: Vec<EditOp>,
    redo_stack: Vec<EditOp>,
    undo_bytes: usize,
    redo_bytes: usize,
}

impl Default for Doc {
    fn default() -> Self {
        Self::new("")
    }
}

impl Doc {
    pub fn new(text: &str) -> Self {
        let clean = normalize_newlines(text);
        let lines = split_lines(&clean);
        Self { lines, caret: Pos::default(), anchor: Pos::default(), preedit: None, undo_stack: vec![], redo_stack: vec![], undo_bytes: 0, redo_bytes: 0 }
    }

    pub fn text(&self) -> String {
        self.lines.join("\n")
    }

    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    pub fn char_count(&self) -> usize {
        self.lines.iter().map(|l| l.chars().count()).sum::<usize>() + self.lines.len().saturating_sub(1)
    }

    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    pub fn composing(&self) -> bool {
        self.preedit.as_ref().is_some_and(|p| !p.text.is_empty())
    }

    pub fn preedit(&self) -> Option<(&str, usize)> {
        self.preedit.as_ref().filter(|p| !p.text.is_empty()).map(|p| (p.text.as_str(), p.cursor))
    }

    pub fn selection(&self) -> (Pos, Pos) {
        if self.caret <= self.anchor {
            (self.caret, self.anchor)
        } else {
            (self.anchor, self.caret)
        }
    }

    pub fn has_selection(&self) -> bool {
        self.caret != self.anchor
    }

    pub fn selected(&self) -> String {
        let (a, b) = self.selection();
        self.slice(a, b)
    }

    pub fn shown_line(&self, i: usize) -> Cow<'_, str> {
        let Some(line) = self.lines.get(i) else { return Cow::Borrowed("") };
        let Some(p) = self.preedit.as_ref().filter(|p| !p.text.is_empty()) else {
            return Cow::Borrowed(line.as_str());
        };
        let (a, b) = self.selection();
        if i != a.line {
            return Cow::Borrowed(line.as_str());
        }
        let end_col = if a.line == b.line { b.col } else { line_len(line) };
        let before = take_chars(line, a.col);
        let after = skip_chars(line, end_col);
        Cow::Owned(format!("{before}{}{after}", p.text))
    }

    /// Range of active preedit inside `shown_line(i)`, in characters.
    pub fn preedit_range(&self, i: usize) -> Option<(usize, usize)> {
        let p = self.preedit.as_ref().filter(|p| !p.text.is_empty())?;
        let (a, _) = self.selection();
        (i == a.line).then(|| (a.col, a.col + p.text.chars().count()))
    }

    /// Caret position inside `shown_line(caret_line)` while composing.
    pub fn display_caret(&self) -> Pos {
        if let Some(p) = self.preedit.as_ref().filter(|p| !p.text.is_empty()) {
            let (a, _) = self.selection();
            Pos { line: a.line, col: a.col + p.cursor.min(p.text.chars().count()) }
        } else {
            self.caret
        }
    }

    /// Inserts text at the caret or replaces the selection. Refuses if the result would exceed `MAX_CHARS`.
    pub fn insert(&mut self, s: &str) -> Result<(), Full> {
        self.preedit = None;
        let clean = sanitize_insert(s);
        // Auto-convert `[]` + space at the start of a line into a Markdown checkbox.
        if clean == " " && !self.has_selection() && self.caret.col == 2 && self.lines[self.caret.line] == "[]" {
            let line = self.caret.line;
            let op = self.apply_replace(Pos { line, col: 0 }, Pos { line, col: 2 }, CHECK_OPEN, Pos { line, col: CHECK_LEN }, Pos { line, col: CHECK_LEN });
            self.push_undo(op);
            return Ok(());
        }
        let (a, b) = self.selection();
        let removed_len = self.slice_char_count(a, b);
        let inserted_len = clean.chars().count();
        let total = self.char_count();
        if total - removed_len + inserted_len > MAX_CHARS {
            return Err(Full);
        }
        if a == b && clean.is_empty() {
            return Ok(());
        }
        let end = advance_pos(a, &clean);
        let op = self.apply_replace(a, b, &clean, end, end);
        self.push_undo(op);
        Ok(())
    }

    pub fn newline(&mut self) {
        self.preedit = None;
        let (a, b) = self.selection();
        let line_text = &self.lines[a.line];
        if a == b {
            if let Some((_, rest)) = check(line_text) {
                if rest.trim().is_empty() && a.col >= CHECK_LEN {
                    // Enter on an empty checkbox removes the marker and ends the list.
                    let end = line_len(line_text);
                    let op = self.apply_replace(Pos { line: a.line, col: 0 }, Pos { line: a.line, col: end }, "", Pos { line: a.line, col: 0 }, Pos { line: a.line, col: 0 });
                    self.push_undo(op);
                    return;
                }
                let text = format!("\n{CHECK_OPEN}");
                if self.char_count() + text.chars().count() <= MAX_CHARS {
                    let end = Pos { line: a.line + 1, col: CHECK_LEN };
                    let op = self.apply_replace(a, b, &text, end, end);
                    self.push_undo(op);
                }
                return;
            }
        }
        let _ = self.insert("\n");
    }

    pub fn delete(&mut self, m: Move) {
        self.preedit = None;
        let (a, b) = self.selection();
        if a != b {
            let op = self.apply_replace(a, b, "", a, a);
            self.push_undo(op);
            return;
        }
        // Backspace right after a checkbox marker removes the marker cleanly.
        if m == Move::Left && self.caret.col == CHECK_LEN && check(&self.lines[self.caret.line]).is_some() {
            let line = self.caret.line;
            let op = self.apply_replace(Pos { line, col: 0 }, Pos { line, col: CHECK_LEN }, "", Pos { line, col: 0 }, Pos { line, col: 0 });
            self.push_undo(op);
            return;
        }
        let target = self.step_for_delete(m);
        if target == self.caret {
            return;
        }
        let (from, to) = if target < self.caret { (target, self.caret) } else { (self.caret, target) };
        let after = self.clamp_caret(from);
        let op = self.apply_replace(from, to, "", after, after);
        self.push_undo(op);
    }

    pub fn go(&mut self, m: Move, select: bool) {
        self.preedit = None;
        let (a, b) = self.selection();
        let next = match m {
            Move::Left if !select && a != b => a,
            Move::Right if !select && a != b => b,
            _ => self.step_pos(m),
        };
        self.caret = self.clamp_caret(next);
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn place(&mut self, at: Pos, select: bool) {
        self.preedit = None;
        self.caret = self.clamp_pos(at);
        if !select {
            self.anchor = self.caret;
        }
    }

    pub fn select_word(&mut self, at: Pos) {
        self.preedit = None;
        let p = self.clamp_pos(at);
        let line = &self.lines[p.line];
        let chars: Vec<char> = line.chars().collect();
        let min_col = check_offset(line);
        if chars.len() <= min_col {
            self.anchor = Pos { line: p.line, col: min_col };
            self.caret = self.anchor;
            return;
        }
        let idx = p.col.clamp(min_col, chars.len().saturating_sub(1));
        let kind = char_class(chars[idx]);
        let mut start = idx;
        while start > min_col && char_class(chars[start - 1]) == kind {
            start -= 1;
        }
        let mut end = idx + 1;
        while end < chars.len() && char_class(chars[end]) == kind {
            end += 1;
        }
        self.anchor = Pos { line: p.line, col: start };
        self.caret = Pos { line: p.line, col: end };
    }

    pub fn select_all(&mut self) {
        self.preedit = None;
        let last_line = self.lines.len() - 1;
        self.anchor = Pos { line: 0, col: 0 };
        self.caret = Pos { line: last_line, col: line_len(&self.lines[last_line]) };
    }

    pub fn toggle_check(&mut self, line: usize) {
        self.preedit = None;
        let Some(text) = self.lines.get(line) else { return };
        let Some((done, _)) = check(text) else { return };
        let repl = if done { CHECK_OPEN } else { CHECK_DONE };
        let op = self.apply_replace(Pos { line, col: 0 }, Pos { line, col: CHECK_LEN }, repl, self.caret, self.anchor);
        self.push_undo(op);
    }

    /// Turns the current line into a checkbox item, or removes the checkbox marker if it already is one.
    pub fn make_check(&mut self) {
        self.preedit = None;
        let line = self.caret.line;
        if check(&self.lines[line]).is_some() {
            let new_caret = Pos { line, col: self.caret.col.saturating_sub(CHECK_LEN) };
            let new_anchor = if self.anchor.line == line { Pos { line, col: self.anchor.col.saturating_sub(CHECK_LEN) } } else { self.anchor };
            let op = self.apply_replace(Pos { line, col: 0 }, Pos { line, col: CHECK_LEN }, "", new_caret, new_anchor);
            self.push_undo(op);
        } else if self.char_count() + CHECK_LEN <= MAX_CHARS {
            let new_caret = Pos { line, col: self.caret.col + CHECK_LEN };
            let new_anchor = if self.anchor.line == line { Pos { line, col: self.anchor.col + CHECK_LEN } } else { self.anchor };
            let op = self.apply_replace(Pos { line, col: 0 }, Pos { line, col: 0 }, CHECK_OPEN, new_caret, new_anchor);
            self.push_undo(op);
        }
    }

    pub fn undo(&mut self) -> bool {
        self.preedit = None;
        let Some(op) = self.undo_stack.pop() else { return false };
        self.undo_bytes = self.undo_bytes.saturating_sub(op.size());
        let ins_end = advance_pos(op.start, &op.inserted);
        self.apply_replace(op.start, ins_end, &op.removed, op.before_caret, op.before_anchor);
        self.redo_bytes += op.size();
        self.redo_stack.push(op);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.preedit = None;
        let Some(op) = self.redo_stack.pop() else { return false };
        self.redo_bytes = self.redo_bytes.saturating_sub(op.size());
        let rem_end = advance_pos(op.start, &op.removed);
        self.apply_replace(op.start, rem_end, &op.inserted, op.after_caret, op.after_anchor);
        self.undo_bytes += op.size();
        self.undo_stack.push(op);
        true
    }

    pub fn set_preedit(&mut self, s: &str, cursor: usize) {
        let clean = sanitize_single_line(s);
        if clean.is_empty() {
            self.preedit = None;
            return;
        }
        let n = clean.chars().count();
        self.preedit = Some(Preedit { text: clean, cursor: cursor.min(n) });
    }

    pub fn commit_preedit(&mut self, s: &str) -> Result<(), Full> {
        self.preedit = None;
        if s.is_empty() {
            return Ok(());
        }
        self.insert(s)
    }

    pub fn end_preedit(&mut self) {
        self.preedit = None;
    }

    fn push_undo(&mut self, op: EditOp) {
        self.redo_stack.clear();
        self.redo_bytes = 0;
        let sz = op.size();
        if sz > MAX_UNDO_BYTES {
            self.undo_stack.clear();
            self.undo_bytes = 0;
            return;
        }
        while self.undo_stack.len() >= MAX_UNDO || (self.undo_bytes + sz > MAX_UNDO_BYTES && !self.undo_stack.is_empty()) {
            let dropped = self.undo_stack.remove(0);
            self.undo_bytes = self.undo_bytes.saturating_sub(dropped.size());
        }
        self.undo_bytes += sz;
        self.undo_stack.push(op);
    }

    fn apply_replace(&mut self, a: Pos, b: Pos, with: &str, after_caret: Pos, after_anchor: Pos) -> EditOp {
        let before_caret = self.caret;
        let before_anchor = self.anchor;
        let removed = self.slice(a, b);
        let head = take_chars(&self.lines[a.line], a.col).to_string();
        let tail = skip_chars(&self.lines[b.line], b.col).to_string();
        let combined = format!("{head}{with}{tail}");
        let replacement_lines = split_lines(&combined);
        self.lines.splice(a.line..=b.line, replacement_lines);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.caret = after_caret;
        self.anchor = after_anchor;
        EditOp { start: a, removed, inserted: with.to_string(), before_caret, before_anchor, after_caret, after_anchor }
    }

    fn clamp_pos(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len().saturating_sub(1));
        let min_col = check_offset(&self.lines[line]);
        let col = p.col.clamp(min_col, line_len(&self.lines[line]));
        Pos { line, col }
    }

    fn clamp_caret(&self, p: Pos) -> Pos {
        let line = p.line.min(self.lines.len().saturating_sub(1));
        let col = p.col.min(line_len(&self.lines[line]));
        let min_col = check_offset(&self.lines[line]);
        Pos { line, col: col.max(min_col) }
    }

    fn slice(&self, a: Pos, b: Pos) -> String {
        if a >= b {
            return String::new();
        }
        if a.line == b.line {
            return slice_chars(&self.lines[a.line], a.col, b.col).to_string();
        }
        let mut out = skip_chars(&self.lines[a.line], a.col).to_string();
        for line in self.lines.iter().take(b.line).skip(a.line + 1) {
            out.push('\n');
            out.push_str(line);
        }
        out.push('\n');
        out.push_str(take_chars(&self.lines[b.line], b.col));
        out
    }

    fn slice_char_count(&self, a: Pos, b: Pos) -> usize {
        if a >= b {
            return 0;
        }
        if a.line == b.line {
            return b.col.saturating_sub(a.col);
        }
        let mut count = line_len(&self.lines[a.line]).saturating_sub(a.col);
        for line in self.lines.iter().take(b.line).skip(a.line + 1) {
            count += 1 + line_len(line);
        }
        count + 1 + b.col
    }

    fn line_box(&self, line: usize, col: usize) -> TextBox {
        let mut tb = TextBox::new(&self.lines[line]);
        tb.place(col, false);
        tb
    }

    fn step_for_delete(&self, m: Move) -> Pos {
        let line = &self.lines[self.caret.line];
        let min_col = check_offset(line);
        match m {
            Move::Left if self.caret.col <= min_col => {
                if self.caret.line == 0 {
                    self.caret
                } else {
                    Pos { line: self.caret.line - 1, col: line_len(&self.lines[self.caret.line - 1]) }
                }
            }
            Move::Left => {
                let mut tb = self.line_box(self.caret.line, self.caret.col);
                tb.delete(LineMove::Left);
                Pos { line: self.caret.line, col: tb.caret.max(min_col) }
            }
            Move::Right if self.caret.col >= line_len(line) => {
                if self.caret.line + 1 >= self.lines.len() {
                    self.caret
                } else {
                    Pos { line: self.caret.line + 1, col: 0 }
                }
            }
            Move::Right => {
                let mut tb = self.line_box(self.caret.line, self.caret.col);
                tb.delete(LineMove::Right);
                // Reconstruct deleted span using diff of line length.
                let removed = line_len(line) - tb.len();
                Pos { line: self.caret.line, col: self.caret.col + removed }
            }
            other => self.step_pos(other),
        }
    }

    fn step_pos(&self, m: Move) -> Pos {
        let line = &self.lines[self.caret.line];
        let min_col = check_offset(line);
        match m {
            Move::Left => {
                if self.caret.col <= min_col {
                    if self.caret.line > 0 {
                        let prev = self.caret.line - 1;
                        Pos { line: prev, col: line_len(&self.lines[prev]) }
                    } else {
                        Pos { line: 0, col: min_col }
                    }
                } else {
                    let mut tb = self.line_box(self.caret.line, self.caret.col);
                    tb.go(LineMove::Left, false);
                    Pos { line: self.caret.line, col: tb.caret.max(min_col) }
                }
            }
            Move::Right => {
                if self.caret.col >= line_len(line) {
                    if self.caret.line + 1 < self.lines.len() {
                        let next = self.caret.line + 1;
                        Pos { line: next, col: check_offset(&self.lines[next]) }
                    } else {
                        self.caret
                    }
                } else {
                    let mut tb = self.line_box(self.caret.line, self.caret.col);
                    tb.go(LineMove::Right, false);
                    Pos { line: self.caret.line, col: tb.caret }
                }
            }
            Move::WordLeft => {
                if self.caret.col <= min_col {
                    if self.caret.line > 0 {
                        let prev = self.caret.line - 1;
                        Pos { line: prev, col: line_len(&self.lines[prev]) }
                    } else {
                        Pos { line: 0, col: min_col }
                    }
                } else {
                    let mut tb = self.line_box(self.caret.line, self.caret.col);
                    tb.go(LineMove::WordLeft, false);
                    Pos { line: self.caret.line, col: tb.caret.max(min_col) }
                }
            }
            Move::WordRight => {
                if self.caret.col >= line_len(line) {
                    if self.caret.line + 1 < self.lines.len() {
                        let next = self.caret.line + 1;
                        Pos { line: next, col: check_offset(&self.lines[next]) }
                    } else {
                        self.caret
                    }
                } else {
                    let mut tb = self.line_box(self.caret.line, self.caret.col);
                    tb.go(LineMove::WordRight, false);
                    Pos { line: self.caret.line, col: tb.caret }
                }
            }
            Move::Start => Pos { line: self.caret.line, col: min_col },
            Move::End => Pos { line: self.caret.line, col: line_len(line) },
            Move::Up => {
                if self.caret.line == 0 {
                    Pos { line: 0, col: min_col }
                } else {
                    let up = self.caret.line - 1;
                    Pos { line: up, col: self.caret.col.clamp(check_offset(&self.lines[up]), line_len(&self.lines[up])) }
                }
            }
            Move::Down => {
                if self.caret.line + 1 >= self.lines.len() {
                    Pos { line: self.caret.line, col: line_len(line) }
                } else {
                    let dn = self.caret.line + 1;
                    Pos { line: dn, col: self.caret.col.clamp(check_offset(&self.lines[dn]), line_len(&self.lines[dn])) }
                }
            }
            Move::DocStart => Pos { line: 0, col: check_offset(&self.lines[0]) },
            Move::DocEnd => {
                let last = self.lines.len() - 1;
                Pos { line: last, col: line_len(&self.lines[last]) }
            }
        }
    }
}

fn check_offset(line: &str) -> usize {
    if check(line).is_some() {
        CHECK_LEN
    } else {
        0
    }
}

#[derive(PartialEq, Eq)]
enum CharKind {
    Word,
    Space,
    Other,
}

fn char_class(c: char) -> CharKind {
    if c.is_alphanumeric() || c == '_' {
        CharKind::Word
    } else if c.is_whitespace() {
        CharKind::Space
    } else {
        CharKind::Other
    }
}

fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

fn sanitize_insert(s: &str) -> String {
    let norm = normalize_newlines(s);
    norm.chars().map(|c| if c == '\n' || c == '\t' || !c.is_control() { c } else { ' ' }).collect()
}

fn sanitize_single_line(s: &str) -> String {
    s.replace("\r\n", " ").replace(['\r', '\n'], " ").chars().map(|c| if c == '\t' || !c.is_control() { c } else { ' ' }).collect()
}

fn split_lines(s: &str) -> Vec<String> {
    s.split('\n').map(str::to_string).collect()
}

fn line_len(line: &str) -> usize {
    line.chars().count()
}

fn byte_at_char(s: &str, col: usize) -> usize {
    s.char_indices().nth(col).map_or(s.len(), |(i, _)| i)
}

fn take_chars(s: &str, col: usize) -> &str {
    &s[..byte_at_char(s, col)]
}

fn skip_chars(s: &str, col: usize) -> &str {
    &s[byte_at_char(s, col)..]
}

fn slice_chars(s: &str, a: usize, b: usize) -> &str {
    let start = byte_at_char(s, a);
    let end = byte_at_char(s, b);
    &s[start..end]
}

fn advance_pos(start: Pos, inserted: &str) -> Pos {
    let mut line = start.line;
    let mut col = start.col;
    for ch in inserted.chars() {
        if ch == '\n' {
            line += 1;
            col = 0;
        } else {
            col += 1;
        }
    }
    Pos { line, col }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("bar-notebooks-{name}-{}", now_micros()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn nothing_is_on_by_itself() {
        let cfg = NotebooksCfg::default();
        assert!(!cfg.on);
        assert!(cfg.in_search);
        let missing = temp_dir("off");
        let (lib, troubles) = Library::load(&missing);
        assert!(!missing.exists(), "loading a missing folder must not create it");
        assert!(troubles.is_empty());
        assert!(lib.books(false).is_empty());
    }

    #[test]
    fn doc_multiline_typing_selection_and_deletion() {
        let mut d = Doc::new("hello\r\nworld");
        assert_eq!(d.lines(), &["hello", "world"]);
        d.go(Move::DocEnd, false);
        d.newline();
        d.insert("line 3\t!").unwrap();
        assert_eq!(d.text(), "hello\nworld\nline 3\t!");
        d.go(Move::DocStart, false);
        d.go(Move::WordRight, true);
        assert_eq!(d.selected(), "hello");
        d.delete(Move::Left);
        assert_eq!(d.text(), "\nworld\nline 3\t!");
        d.delete(Move::Right);
        assert_eq!(d.text(), "world\nline 3\t!");
        d.go(Move::Start, false);
        d.go(Move::Down, false);
        d.select_word(Pos { line: 1, col: 1 });
        assert_eq!(d.selected(), "line");
    }

    #[test]
    fn doc_emoji_accents_and_persian() {
        let mut d = Doc::new("a👍🏽b\ncafe\u{301}s\nمی\u{200c}روم");
        d.place(Pos { line: 0, col: 1 }, false);
        d.go(Move::Right, true);
        assert_eq!(d.selected(), "👍🏽");
        d.delete(Move::Left);
        assert_eq!(d.lines()[0], "ab");

        // Combining accent goes before its base letter on Backspace.
        d.place(Pos { line: 1, col: 5 }, false);
        d.delete(Move::Left);
        assert_eq!(d.lines()[1], "cafes");

        // Persian ZWNJ stays joined with the letter before it on Right.
        d.place(Pos { line: 2, col: 1 }, false);
        d.go(Move::Right, false);
        assert_eq!(d.caret, Pos { line: 2, col: 3 });
        d.delete(Move::Left);
        assert_eq!(d.lines()[2], "میروم");
    }

    #[test]
    fn doc_undo_redo_including_select_all_replace() {
        let mut d = Doc::new("Original important text");
        d.select_all();
        d.insert("ą").unwrap();
        assert_eq!(d.text(), "ą");
        assert!(d.undo());
        assert_eq!(d.text(), "Original important text");
        assert!(d.redo());
        assert_eq!(d.text(), "ą");
        assert!(d.undo());
        assert!(!d.undo());
    }

    #[test]
    fn doc_checkboxes() {
        let mut d = Doc::new("[]");
        d.place(Pos { line: 0, col: 2 }, false);
        d.insert(" ").unwrap();
        assert_eq!(d.text(), "- [ ] ");
        assert_eq!(d.caret, Pos { line: 0, col: 6 });

        d.insert("milk").unwrap();
        d.newline();
        assert_eq!(d.text(), "- [ ] milk\n- [ ] ");
        assert_eq!(d.caret, Pos { line: 1, col: 6 });

        // Caret cannot enter the marker.
        d.place(Pos { line: 0, col: 2 }, false);
        assert_eq!(d.caret, Pos { line: 0, col: 6 });

        d.toggle_check(0);
        assert_eq!(check(&d.lines()[0]), Some((true, "milk")));
        assert!(d.undo());
        assert_eq!(check(&d.lines()[0]), Some((false, "milk")));

        // Enter on an empty checkbox ends the list.
        d.place(Pos { line: 1, col: 6 }, false);
        d.newline();
        assert_eq!(d.text(), "- [ ] milk\n");
    }

    #[test]
    fn doc_limit_refuses_without_truncating() {
        let mut d = Doc::new(&"a".repeat(MAX_CHARS - 2));
        d.place(Pos { line: 0, col: MAX_CHARS - 2 }, false);
        assert_eq!(d.insert("123"), Err(Full));
        assert_eq!(d.char_count(), MAX_CHARS - 2);
        assert_eq!(d.insert("12"), Ok(()));
        assert_eq!(d.char_count(), MAX_CHARS);
    }

    #[test]
    fn doc_ime_preedit_and_cancel() {
        let mut d = Doc::new("hello world");
        d.place(Pos { line: 0, col: 6 }, false);
        d.go(Move::End, true);
        d.set_preedit("shi'jie", 3);
        assert!(d.composing());
        assert_eq!(d.shown_line(0), "hello shi'jie");
        assert_eq!(d.preedit_range(0), Some((6, 13)));
        assert_eq!(d.display_caret(), Pos { line: 0, col: 9 });
        assert_eq!(d.text(), "hello world");
        d.end_preedit();
        assert!(!d.composing());
        assert_eq!(d.shown_line(0), "hello world");
        d.set_preedit("shi'jie", 7);
        d.commit_preedit("世界").unwrap();
        assert_eq!(d.text(), "hello 世界");
    }

    #[test]
    fn storage_roundtrip_and_sorting_and_search() {
        let dir = temp_dir("roundtrip");
        let mut lib = Library::empty();
        let b1 = lib.new_book("Work", 10);
        let n1 = lib.new_note(b1, 10);
        lib.edit(n1, "Café résumé", "Meeting notes about naïve approach", 20);
        let n2 = lib.new_note(b1, 15);
        lib.edit(n2, "Alpha", "Body mentions تهران and القاهرة", 18);

        store::save(&shelf_path(&dir), &lib.shelf).unwrap();
        store::save(&note_path(&dir, n1), lib.note(n1).unwrap()).unwrap();
        store::save(&note_path(&dir, n2), lib.note(n2).unwrap()).unwrap();

        let (loaded, troubles) = Library::load(&dir);
        assert!(troubles.is_empty());
        assert_eq!(loaded.list(Some(b1), false), vec![n1, n2]);
        let hits = loaded.search("cafe resume", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].id, n1);
        assert!(hits[0].score >= 150);
        assert_eq!(loaded.search("القاهره", 5).len(), 1);

        let mut loaded = loaded;
        loaded.shelf.sort = Sort::Title;
        assert_eq!(loaded.list(Some(b1), false), vec![n2, n1]);
        loaded.shelf.sort = Sort::Created;
        assert_eq!(loaded.list(Some(b1), false), vec![n2, n1]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_newer_tmp_and_multiple_bad_files() {
        let dir = temp_dir("recovery");
        std::fs::create_dir_all(&dir).unwrap();

        // Corrupt shelf + corrupt note -> both set aside; valid note lands in Recovered.
        std::fs::write(shelf_path(&dir), "{broken").unwrap();
        std::fs::write(note_path(&dir, 1), "").unwrap();
        std::fs::write(note_path(&dir, 2), [0u8; 32]).unwrap();
        let good = Note { v: 1, id: 10, book: 99, title: "Safe".into(), body: "kept".into(), created: 1, changed: 1, trashed: None };
        store::save(&note_path(&dir, 10), &good).unwrap();
        let future = Note { v: 9, id: 20, book: 99, title: "Future".into(), body: "ro".into(), created: 1, changed: 1, trashed: None };
        store::save(&note_path(&dir, 20), &future).unwrap();

        // Newer leftover .tmp file gets recovered as a new copy.
        let tmp_note = Note { v: 1, id: 10, book: 99, title: "Safe".into(), body: "newer content".into(), created: 1, changed: 5, trashed: None };
        store::save(&dir.join("n-10.json.1.1.tmp"), &tmp_note).unwrap();

        let (mut lib, troubles) = Library::load(&dir);
        assert!(troubles.iter().any(|t| matches!(t, Trouble::Newer(p) if p.ends_with("n-20.json"))));
        assert!(troubles.iter().any(|t| matches!(t, Trouble::Recovered(_))));
        assert_eq!(troubles.iter().filter(|t| matches!(t, Trouble::SetAside(_))).count(), 3);
        assert!(lib.is_readonly(20));
        lib.edit(20, "hacked", "nope", 99);
        assert_eq!(lib.note(20).unwrap().title, "Future");
        assert!(lib.books(false).iter().any(|b| b.name == "Recovered"));

        // Two consecutive set_aside calls keep BOTH .bad files.
        let p = note_path(&dir, 77);
        std::fs::write(&p, "bad1").unwrap();
        let b1 = set_aside(&p).unwrap();
        std::fs::write(&p, "bad2").unwrap();
        let b2 = set_aside(&p).unwrap();
        assert_ne!(b1, b2);
        assert!(b1.exists() && b2.exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[cfg(windows)]
    fn busy_note_is_never_renamed_or_overwritten() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = temp_dir("busy");
        std::fs::create_dir_all(&dir).unwrap();
        let p = note_path(&dir, 5);
        std::fs::write(&p, r#"{"v":1,"id":5,"book":1,"title":"Locked","body":"x"}"#).unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&p).unwrap();
        let (_lib, troubles) = Library::load(&dir);
        assert!(troubles.iter().any(|t| matches!(t, Trouble::Busy(b) if b == &p)));
        assert!(p.exists());
        drop(held);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn trash_restore_book_and_import_idempotent() {
        let dir = temp_dir("trash");
        let mut lib = Library::empty();
        let b = lib.new_book("Ideas", 1);
        let n1 = lib.new_note(b, 2);
        let n2 = lib.new_note(b, 3);
        lib.trash(Item::Note(n2), 10);
        lib.trash(Item::Book(b), 20);
        assert!(lib.list(Some(b), false).is_empty());
        assert_eq!(lib.trash_count(), 3);
        lib.restore(Item::Book(b));
        // Only n1 was trashed with the book; n2 remains in trash.
        assert_eq!(lib.list(Some(b), false), vec![n1]);
        assert_eq!(lib.list(None, true), vec![n2]);
        let gone = lib.remove(Item::Note(n2), &dir);
        assert_eq!(gone, vec![note_path(&dir, n2)]);

        // Import quick notes twice: no duplicates, and quick notes file is untouched.
        let notes_file = dir.join("notes.json");
        std::fs::create_dir_all(&dir).unwrap();
        let raw = b"[\"Buy milk\",\"Call Sam\"]";
        std::fs::write(&notes_file, raw).unwrap();
        let memos = vec!["Buy milk".into(), "Call Sam".into()];
        assert_eq!(lib.import_quick(&memos, 30), 2);
        assert_eq!(lib.import_quick(&memos, 31), 0);
        let memos2 = vec!["Buy milk".into(), "Call Sam".into(), "New idea".into()];
        assert_eq!(lib.import_quick(&memos2, 32), 1);
        assert_eq!(std::fs::read(&notes_file).unwrap(), raw);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn export_and_safe_file_names() {
        let n = Note { v: 1, id: 1, book: 1, title: "My: Note?".into(), body: "a\nb\nc".into(), created: 1, changed: 2, trashed: None };
        assert_eq!(export(&[&n], Format::Markdown), "# My: Note?\r\n\r\na\r\nb\r\nc");
        assert_eq!(export(&[&n], Format::Text), "My: Note?\r\n\r\na\r\nb\r\nc");
        assert_eq!(file_name("My: Note? / * < > | \" \\"), "My Note");
        assert_eq!(file_name("CON"), "_CON");
        assert_eq!(file_name("nul.txt"), "_nul.txt");
        assert_eq!(file_name("trailing... "), "trailing");
        assert_eq!(file_name("???"), "note");
        assert_eq!(file_name(&"x".repeat(200)).chars().count(), MAX_FILE_NAME);
    }
}
