//! What the program does for `notebooks`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::features::{Feature, Moment, News as FeatureNews, Panel};
use crate::overlay::Slot;
use crate::state::*;
use crate::views::topic;
use bar_compose::reading::starts_rtl;
use bar_core::config::Config;
use bar_core::edit::TextBox;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::{plural, tr};
use bar_core::notebooks::{self, Doc, Format, Id, Item, Library, Move, Note, Sort, Trouble, MAX_CHARS};
use bar_platform::clipboard::{self, Clip};
use bar_platform::notebooks::{self as os_nb, Paste};
use bar_platform::util;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Instant;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

const TICK_SAVE: u8 = 1;
const TICK_SAVE_MAX: u8 = 2;
const TICK_RETRY: u8 = 3;
const SAVE_DEBOUNCE_MS: u64 = 800;
const SAVE_MAX_MS: u64 = 5_000;
const RETRY_MS: u64 = 30_000;

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Back,
    AllNotes,
    SelectBook(Id),
    Trash,
    NewBook,
    StartRename(Id),
    TrashBook(Id),
    NewNote,
    SelectNote(Id),
    CycleSort,
    ToggleCheck(usize),
    MakeCheck,
    ToggleMove,
    MoveTo(Id),
    TrashNote(Id),
    UndoTrash,
    Restore(Item),
    DeleteForever(Item),
    EmptyTrash,
    ExportNote(Format),
    ExportBook(Format),
    ImportQuick,
    DismissTrouble,
    OpenFolder,
    DismissNotice,
}

/// What other threads tell.
pub enum News {
    Loaded(Box<Library>, Vec<Trouble>),
    Exported(Result<PathBuf, String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PasteError {
    Full,
    Busy,
}

pub type LineKey = (String, u32, u32);

/// Display state of notebooks. Only allocated while `cfg.notebooks.on` is true.
pub struct Data {
    pub lib: Library,
    pub book: Option<Id>,
    pub trash: bool,
    pub note: Option<Id>,
    pub doc: Doc,
    pub query: String,
    pub narrow_editor: bool,
    /// `None`: not editing a book name. `Some(0)`: new book. `Some(id)`: renaming book `id`.
    pub renaming: Option<Id>,
    pub confirm_empty_trash: bool,
    pub confirm_delete: Option<Item>,
    pub undo_trash: Option<Item>,
    pub troubles: Vec<Trouble>,
    pub unsaved: bool,
    pub paste_error: Option<PasteError>,
    pub notice: Option<String>,
    pub move_open: bool,
    pub loaded: bool,
    pub heights: RefCell<HashMap<LineKey, f32>>,
    pub body_width: Cell<f32>,
    pub body_font: Cell<f32>,
}

impl Data {
    pub fn new(lib: Library, troubles: Vec<Trouble>) -> Self {
        let mut data = Self {
            lib,
            book: None,
            trash: false,
            note: None,
            doc: Doc::default(),
            query: String::new(),
            narrow_editor: false,
            renaming: None,
            confirm_empty_trash: false,
            confirm_delete: None,
            undo_trash: None,
            troubles,
            unsaved: false,
            paste_error: None,
            notice: None,
            move_open: false,
            loaded: true,
            heights: RefCell::new(HashMap::new()),
            body_width: Cell::new(400.0),
            body_font: Cell::new(14.0),
        };
        data.select_initial();
        data
    }

    pub fn loading() -> Self {
        Self {
            lib: Library::empty(),
            book: None,
            trash: false,
            note: None,
            doc: Doc::default(),
            query: String::new(),
            narrow_editor: false,
            renaming: None,
            confirm_empty_trash: false,
            confirm_delete: None,
            undo_trash: None,
            troubles: vec![],
            unsaved: false,
            paste_error: None,
            notice: None,
            move_open: false,
            loaded: false,
            heights: RefCell::new(HashMap::new()),
            body_width: Cell::new(400.0),
            body_font: Cell::new(14.0),
        }
    }

    fn select_initial(&mut self) {
        if let Some(id) = self.lib.shelf.last.filter(|id| self.lib.note(*id).is_some_and(|n| n.trashed.is_none())) {
            self.book = self.lib.note(id).map(|n| n.book).filter(|b| self.lib.book(*b).is_some_and(|bk| bk.trashed.is_none()));
            self.open_note_id(id);
            return;
        }
        if let Some(id) = self.lib.list(None, false).first().copied() {
            self.open_note_id(id);
        }
    }

    pub fn open_note_id(&mut self, id: Id) {
        let Some(n) = self.lib.note(id) else { return };
        self.note = Some(id);
        self.doc = Doc::new(&n.body);
        self.move_open = false;
        self.paste_error = None;
        self.lib.shelf.last = Some(id);
    }

    pub fn current_note(&self) -> Option<&Note> {
        self.note.and_then(|id| self.lib.note(id))
    }

    pub fn current_readonly(&self) -> bool {
        self.note.is_some_and(|id| self.lib.is_readonly(id) || self.lib.note(id).is_some_and(|n| n.trashed.is_some()))
    }

    pub fn clear_transient(&mut self) {
        self.confirm_empty_trash = false;
        self.confirm_delete = None;
        self.undo_trash = None;
        self.paste_error = None;
        self.notice = None;
        self.move_open = false;
    }

    /// Computes a line's display height, caching measured heights across paints.
    pub fn line_height(&self, sh: &bar_compose::painter::Shared, line: &str, width: f32, size: f32, rtl: bool) -> f32 {
        let min_h = (size * 1.45).max(16.0);
        if line.is_empty() {
            return min_h;
        }
        let key = (line.to_string(), width.round() as u32, (size * 10.0).round() as u32);
        if let Some(&h) = self.heights.borrow().get(&key) {
            return h;
        }
        let h = sh.paragraph(line, size, width, rtl).map_or(min_h, |p| p.height());
        let mut cache = self.heights.borrow_mut();
        if cache.len() > 4000 {
            cache.clear();
        }
        cache.insert(key, h);
        h
    }
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub data: Option<Box<Data>>,
}

impl Model {
    #[allow(dead_code)] // Read by the accessibility tree in `uia.rs`.
    pub fn doc_text(&self) -> String {
        self.data.as_ref().map_or_else(String::new, |d| d.doc.text())
    }
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    loading: bool,
    dirty_notes: HashSet<Id>,
    dirty_shelf: bool,
    save_max_armed: bool,
    last_click: Option<(Instant, f32, f32)>,
}

pub fn dir() -> PathBuf {
    util::data_dir().join(notebooks::DIR)
}

fn now() -> i64 {
    util::now()
}

fn ensure_default_book(lib: &mut Library, now: i64) -> Id {
    if let Some(b) = lib.books(false).first() {
        return b.id;
    }
    lib.new_book(tr("General"), now)
}

fn delete_files(paths: Vec<PathBuf>) {
    if paths.is_empty() {
        return;
    }
    util::thread("notebooks-rm", move || {
        for p in paths {
            let _ = std::fs::remove_file(p);
        }
    });
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn notebooks_start(&mut self) {
        if self.st.cfg.notebooks.on {
            self.notebooks_load();
        }
    }

    /// The settings are others than `was`.
    pub fn notebooks_changed(&mut self, was: &Config) {
        let on = self.st.cfg.notebooks.on;
        if on == was.notebooks.on {
            if on && self.st.cfg.notebooks.in_search != was.notebooks.in_search {
                self.dirty |= topic::SEARCH;
            }
            return;
        }
        if on {
            self.notebooks_load();
        } else {
            // Flush anything unsaved before releasing memory and timers.
            self.notebooks_save_now();
            self.features_cancel(Feature::Notebooks);
            self.to.more.notebooks = Service::default();
            self.st.more.notebooks.data = None;
            if matches!(self.panel(), Some(What::Feature(Panel::Notebooks))) {
                self.close(false);
            }
            self.dirty |= topic::LISTS | topic::VIEW | topic::SEARCH;
        }
    }

    fn notebooks_load(&mut self) {
        if self.to.more.notebooks.loading || self.st.more.notebooks.data.as_ref().is_some_and(|d| d.loaded) {
            return;
        }
        self.to.more.notebooks.loading = true;
        self.st.more.notebooks.data = Some(Box::new(Data::loading()));
        let link = self.link.clone();
        let path = dir();
        util::thread("notebooks-load", move || {
            let (lib, troubles) = Library::load(&path);
            link.send(crate::jobs::Msg::Feature(FeatureNews::Notebooks(self::News::Loaded(Box::new(lib), troubles))));
        });
    }

    pub fn notebooks_moment(&mut self, m: Moment) {
        if !self.st.cfg.notebooks.on {
            return;
        }
        match m {
            Moment::Visible(false) | Moment::Ending => self.notebooks_save_now(),
            Moment::Display | Moment::Settled => {
                if let Some(d) = self.st.more.notebooks.data.as_mut() {
                    d.heights.borrow_mut().clear();
                }
                self.dirty |= topic::LISTS;
            }
            _ => {}
        }
    }

    pub fn notebooks_tick(&mut self, n: u8) {
        match n {
            TICK_SAVE | TICK_SAVE_MAX | TICK_RETRY => self.notebooks_save_now(),
            _ => {}
        }
    }

    pub fn notebooks_news(&mut self, n: News) {
        match n {
            News::Loaded(lib, troubles) => {
                self.to.more.notebooks.loading = false;
                if !self.st.cfg.notebooks.on {
                    return;
                }
                let mut data = Data::new(*lib, troubles);
                let title = data.current_note().map(|n| n.title.clone()).unwrap_or_default();
                let query = data.query.clone();
                if data.troubles.iter().any(|t| matches!(t, Trouble::Recovered(_))) {
                    self.to.more.notebooks.dirty_shelf = true;
                }
                data.loaded = true;
                self.st.more.notebooks.data = Some(Box::new(data));
                self.st.drafts.insert(Field::Feature(Input::NoteTitle), TextBox::new(&title));
                self.st.drafts.insert(Field::Feature(Input::NoteFind), TextBox::new(&query));
                self.dirty |= topic::LISTS | topic::EDIT | topic::VIEW | topic::SEARCH;
            }
            News::Exported(Ok(path)) => {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
                if let Some(d) = self.st.more.notebooks.data.as_mut() {
                    d.notice = Some(format!("{}: {name}", tr("Saved")));
                }
                self.dirty |= topic::LISTS;
            }
            News::Exported(Err(e)) => {
                if let Some(d) = self.st.more.notebooks.data.as_mut() {
                    d.notice = Some(format!("{}: {e}", tr("Could not save")));
                }
                self.dirty |= topic::LISTS;
            }
        }
    }

    pub fn notebooks_do(&mut self, d: Do, _at: At) {
        if !self.st.cfg.notebooks.on {
            return;
        }
        match d {
            Do::OpenFolder => {
                let path = dir();
                let _ = std::fs::create_dir_all(&path);
                util::open(&path.to_string_lossy());
                return;
            }
            Do::SelectNote(id) => {
                self.notebooks_sync_open();
                if !matches!(self.panel(), Some(What::Feature(Panel::Notebooks))) {
                    self.open(What::Feature(Panel::Notebooks), None, None);
                }
                let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
                data.clear_transient();
                data.open_note_id(id);
                data.narrow_editor = true;
                self.to.more.notebooks.dirty_shelf = true;
                return self.notebooks_finish_do(true, None, true);
            }
            _ => {}
        }

        // Flush active note before switching views or mutating books/notes.
        if !matches!(d, Do::ToggleCheck(_) | Do::MakeCheck | Do::DismissTrouble | Do::DismissNotice | Do::ToggleMove | Do::OpenFolder) {
            self.notebooks_sync_open();
        }

        let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
        let t = now();
        let mut sync_title = false;
        let mut focus_field: Option<Field> = None;
        let mut schedule_save = false;

        match d {
            Do::OpenFolder | Do::SelectNote(_) => {}
            Do::Back => {
                data.narrow_editor = false;
                data.move_open = false;
            }
            Do::AllNotes => {
                data.clear_transient();
                data.trash = false;
                data.book = None;
                data.narrow_editor = false;
            }
            Do::SelectBook(id) => {
                data.clear_transient();
                data.trash = false;
                data.book = Some(id);
                data.narrow_editor = false;
                if let Some(first) = data.lib.list(Some(id), false).first().copied() {
                    data.open_note_id(first);
                    sync_title = true;
                    self.to.more.notebooks.dirty_shelf = true;
                    schedule_save = true;
                }
            }
            Do::Trash => {
                data.clear_transient();
                data.trash = true;
                data.book = None;
                data.narrow_editor = false;
                if let Some(first) = data.lib.list(None, true).first().copied() {
                    data.open_note_id(first);
                    sync_title = true;
                } else {
                    data.note = None;
                    data.doc = Doc::default();
                    sync_title = true;
                }
            }
            Do::NewBook => {
                data.clear_transient();
                data.renaming = Some(0);
                self.st.drafts.insert(Field::Feature(Input::BookName), TextBox::default());
                focus_field = Some(Field::Feature(Input::BookName));
            }
            Do::StartRename(id) => {
                data.clear_transient();
                let name = data.lib.book(id).map(|b| b.name.clone()).unwrap_or_default();
                data.renaming = Some(id);
                self.st.drafts.insert(Field::Feature(Input::BookName), TextBox::new(&name));
                focus_field = Some(Field::Feature(Input::BookName));
            }
            Do::TrashBook(id) => {
                data.clear_transient();
                data.lib.trash(Item::Book(id), t);
                data.undo_trash = Some(Item::Book(id));
                if data.book == Some(id) {
                    data.book = None;
                }
                if data.current_note().is_some_and(|n| n.trashed.is_some()) {
                    data.note = None;
                    data.doc = Doc::default();
                    sync_title = true;
                }
                self.to.more.notebooks.dirty_shelf = true;
                for nid in data.lib.list(None, true) {
                    self.to.more.notebooks.dirty_notes.insert(nid);
                }
                schedule_save = true;
            }
            Do::NewNote => {
                data.clear_transient();
                data.trash = false;
                let book = data.book.filter(|b| data.lib.book(*b).is_some_and(|bk| bk.trashed.is_none())).unwrap_or_else(|| ensure_default_book(&mut data.lib, t));
                let id = data.lib.new_note(book, t);
                data.book = Some(book);
                data.open_note_id(id);
                data.narrow_editor = true;
                self.to.more.notebooks.dirty_shelf = true;
                self.to.more.notebooks.dirty_notes.insert(id);
                sync_title = true;
                focus_field = Some(Field::Feature(Input::NoteBody));
                schedule_save = true;
            }
            Do::CycleSort => {
                data.clear_transient();
                data.lib.shelf.sort = match data.lib.shelf.sort {
                    Sort::Changed => Sort::Created,
                    Sort::Created => Sort::Title,
                    Sort::Title => Sort::Changed,
                };
                self.to.more.notebooks.dirty_shelf = true;
                schedule_save = true;
            }
            Do::ToggleCheck(line) => {
                if !data.current_readonly() {
                    data.doc.toggle_check(line);
                    if let Some(id) = data.note {
                        self.to.more.notebooks.dirty_notes.insert(id);
                        schedule_save = true;
                    }
                }
            }
            Do::MakeCheck => {
                if !data.current_readonly() {
                    data.doc.make_check();
                    if let Some(id) = data.note {
                        self.to.more.notebooks.dirty_notes.insert(id);
                        schedule_save = true;
                    }
                    self.reveal_caret = true;
                }
            }
            Do::ToggleMove => {
                data.move_open = !data.move_open;
            }
            Do::MoveTo(book_id) => {
                data.move_open = false;
                if let Some(id) = data.note {
                    data.lib.move_to(id, book_id);
                    data.book = Some(book_id);
                    self.to.more.notebooks.dirty_notes.insert(id);
                    schedule_save = true;
                }
            }
            Do::TrashNote(id) => {
                data.clear_transient();
                data.lib.trash(Item::Note(id), t);
                data.undo_trash = Some(Item::Note(id));
                self.to.more.notebooks.dirty_notes.insert(id);
                if data.note == Some(id) {
                    let next = data.lib.list(data.book, false).first().copied();
                    match next {
                        Some(nid) => data.open_note_id(nid),
                        None => {
                            data.note = None;
                            data.doc = Doc::default();
                        }
                    }
                    sync_title = true;
                }
                schedule_save = true;
            }
            Do::UndoTrash => {
                if let Some(item) = data.undo_trash.take() {
                    data.lib.restore(item);
                    match item {
                        Item::Note(id) => {
                            self.to.more.notebooks.dirty_notes.insert(id);
                            data.open_note_id(id);
                            sync_title = true;
                        }
                        Item::Book(_) => {
                            self.to.more.notebooks.dirty_shelf = true;
                            for nid in data.lib.list(None, false) {
                                self.to.more.notebooks.dirty_notes.insert(nid);
                            }
                        }
                    }
                    schedule_save = true;
                }
            }
            Do::Restore(item) => {
                data.clear_transient();
                data.lib.restore(item);
                match item {
                    Item::Note(id) => self.to.more.notebooks.dirty_notes.insert(id),
                    Item::Book(_) => {
                        self.to.more.notebooks.dirty_shelf = true;
                        for nid in data.lib.list(None, false) {
                            self.to.more.notebooks.dirty_notes.insert(nid);
                        }
                        if data.current_note().is_some_and(|n| n.trashed.is_none()) {
                            data.note = data.lib.list(None, true).first().copied();
                            if let Some(nid) = data.note {
                                data.open_note_id(nid);
                            } else {
                                data.doc = Doc::default();
                            }
                            sync_title = true;
                        }
                        return self.notebooks_finish_do(sync_title, focus_field, schedule_save);
                    }
                };
                if matches!(item, Item::Note(id) if data.note == Some(id)) {
                    if let Some(next) = data.lib.list(None, true).first().copied() {
                        data.open_note_id(next);
                    } else {
                        data.note = None;
                        data.doc = Doc::default();
                    }
                    sync_title = true;
                }
                schedule_save = true;
            }
            Do::DeleteForever(item) => {
                if data.confirm_delete == Some(item) {
                    data.confirm_delete = None;
                    let gone = data.lib.remove(item, &dir());
                    self.to.more.notebooks.dirty_shelf = true;
                    if let Item::Note(id) = item {
                        self.to.more.notebooks.dirty_notes.remove(&id);
                    }
                    delete_files(gone);
                    if data.note.is_some_and(|id| data.lib.note(id).is_none()) {
                        data.note = None;
                        data.doc = Doc::default();
                        sync_title = true;
                    }
                    schedule_save = true;
                } else {
                    data.confirm_delete = Some(item);
                }
            }
            Do::EmptyTrash => {
                if data.confirm_empty_trash {
                    data.confirm_empty_trash = false;
                    let gone = data.lib.empty_trash(&dir());
                    self.to.more.notebooks.dirty_shelf = true;
                    delete_files(gone);
                    if data.note.is_some_and(|id| data.lib.note(id).is_none()) {
                        data.note = None;
                        data.doc = Doc::default();
                        sync_title = true;
                    }
                    schedule_save = true;
                } else {
                    data.confirm_empty_trash = true;
                }
            }
            Do::ExportNote(fmt) => {
                if let Some(note) = data.current_note().cloned() {
                    let suggested = format!("{}.{}", notebooks::file_name(&note.display_title()), if fmt == Format::Markdown { "md" } else { "txt" });
                    let md = fmt == Format::Markdown;
                    let link = self.link.clone();
                    util::thread("notebooks-export", move || {
                        let Some((path, is_md)) = os_nb::save_as(&suggested, md) else { return };
                        let text = notebooks::export(&[&note], if is_md { Format::Markdown } else { Format::Text });
                        let res = std::fs::write(&path, text.as_bytes()).map(|_| path).map_err(|e| e.to_string());
                        link.send(crate::jobs::Msg::Feature(FeatureNews::Notebooks(self::News::Exported(res))));
                    });
                }
            }
            Do::ExportBook(fmt) => {
                let book_id = data.book;
                let (name, notes): (String, Vec<Note>) = match book_id {
                    Some(id) => (data.lib.book(id).map(|b| b.name.clone()).unwrap_or_else(|| tr("Notebooks").into()), data.lib.all_notes_in(id).into_iter().cloned().collect()),
                    None => (tr("Notebooks").into(), data.lib.list(None, false).into_iter().filter_map(|id| data.lib.note(id).cloned()).collect()),
                };
                if !notes.is_empty() {
                    let suggested = format!("{}.{}", notebooks::file_name(&name), if fmt == Format::Markdown { "md" } else { "txt" });
                    let md = fmt == Format::Markdown;
                    let link = self.link.clone();
                    util::thread("notebooks-export", move || {
                        let Some((path, is_md)) = os_nb::save_as(&suggested, md) else { return };
                        let refs: Vec<&Note> = notes.iter().collect();
                        let text = notebooks::export(&refs, if is_md { Format::Markdown } else { Format::Text });
                        let res = std::fs::write(&path, text.as_bytes()).map(|_| path).map_err(|e| e.to_string());
                        link.send(crate::jobs::Msg::Feature(FeatureNews::Notebooks(self::News::Exported(res))));
                    });
                }
            }
            Do::ImportQuick => {
                data.clear_transient();
                let added = data.lib.import_quick_into(tr("Quick notes"), &self.st.memos, t);
                if added > 0 {
                    self.to.more.notebooks.dirty_shelf = true;
                    for nid in data.lib.list(None, false) {
                        self.to.more.notebooks.dirty_notes.insert(nid);
                    }
                    data.notice = Some(plural(added as u64, "note copied", "notes copied"));
                    schedule_save = true;
                } else {
                    data.notice = Some(tr("All quick notes were already copied").into());
                }
            }
            Do::DismissTrouble => {
                data.troubles.clear();
            }
            Do::DismissNotice => {
                data.notice = None;
                data.paste_error = None;
            }
        }

        self.notebooks_finish_do(sync_title, focus_field, schedule_save);
    }

    fn notebooks_finish_do(&mut self, sync_title: bool, focus_field: Option<Field>, schedule_save: bool) {
        if sync_title {
            let title = self.st.more.notebooks.data.as_ref().and_then(|d| d.current_note()).map(|n| n.title.clone()).unwrap_or_default();
            self.st.drafts.insert(Field::Feature(Input::NoteTitle), TextBox::new(&title));
        }
        if let Some(f) = focus_field {
            self.set_field(Some(f));
        }
        if schedule_save {
            self.notebooks_schedule_save();
        }
        self.dirty |= topic::LISTS | topic::EDIT | topic::VIEW;
    }

    /// The panel is about to open.
    pub fn notebooks_open(&mut self) {
        if !self.st.cfg.notebooks.on {
            return;
        }
        if self.st.more.notebooks.data.is_none() {
            self.notebooks_load();
        }
    }

    /// Enter in one of its fields, or the button next to it.
    pub fn notebooks_submit(&mut self, f: Input, text: &str) {
        if !self.st.cfg.notebooks.on {
            return;
        }
        let mut schedule = false;
        let mut clear_book = false;
        let mut focus_body = false;
        let mut sync_title = false;
        {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
            match f {
                Input::BookName => {
                    let name = text.trim();
                    if let Some(target) = data.renaming.take() {
                        if !name.is_empty() {
                            if target == 0 {
                                let id = data.lib.new_book(name, now());
                                data.book = Some(id);
                                data.trash = false;
                            } else {
                                data.lib.rename_book(target, name);
                            }
                            self.to.more.notebooks.dirty_shelf = true;
                            schedule = true;
                        }
                    }
                    clear_book = true;
                }
                Input::NoteTitle => {
                    focus_body = true;
                }
                Input::NoteFind => {
                    if let Some(first) = data.lib.search(&data.query, 1).first().map(|h| h.id) {
                        data.open_note_id(first);
                        data.narrow_editor = true;
                        sync_title = true;
                        focus_body = true;
                    }
                }
                _ => {}
            }
        }
        if sync_title {
            let title = self.st.more.notebooks.data.as_ref().and_then(|d| d.current_note()).map(|n| n.title.clone()).unwrap_or_default();
            self.st.drafts.insert(Field::Feature(Input::NoteTitle), TextBox::new(&title));
        }
        if clear_book {
            self.st.drafts.remove(&Field::Feature(Input::BookName));
            self.set_field(None);
        }
        if focus_body {
            self.set_field(Some(Field::Feature(Input::NoteBody)));
        }
        if schedule {
            self.notebooks_schedule_save();
        }
        self.dirty |= topic::LISTS | topic::EDIT;
    }

    /// Called whenever a notebook field changes text.
    #[allow(dead_code)] // `input.rs` reports edits of the notebook fields.
    pub fn notebooks_edited(&mut self, f: Input) {
        let text = self.st.draft(Field::Feature(f)).to_string();
        let mut schedule = false;
        {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
            match f {
                Input::NoteTitle => {
                    if let Some(id) = data.note {
                        if !data.current_readonly() {
                            let body = data.doc.text();
                            data.lib.edit(id, &text, &body, now());
                            self.to.more.notebooks.dirty_notes.insert(id);
                            schedule = true;
                            self.dirty |= topic::LISTS;
                        }
                    }
                }
                Input::NoteFind => {
                    data.query = text;
                    data.clear_transient();
                    self.dirty |= topic::LISTS;
                }
                _ => {}
            }
        }
        if schedule {
            self.notebooks_schedule_save();
        }
    }

    /// Called when leaving a notebook field.
    #[allow(dead_code)] // `acts.rs` commits a notebook field when it closes.
    pub fn notebooks_commit(&mut self, f: Input) {
        match f {
            Input::NoteBody | Input::NoteTitle => self.notebooks_sync_open(),
            Input::BookName => {
                let text = self.st.draft(Field::Feature(Input::BookName)).trim().to_string();
                let mut schedule = false;
                if let Some(data) = self.st.more.notebooks.data.as_mut() {
                    if let Some(target) = data.renaming.take() {
                        if !text.is_empty() {
                            if target == 0 {
                                let id = data.lib.new_book(&text, now());
                                data.book = Some(id);
                                data.trash = false;
                            } else {
                                data.lib.rename_book(target, &text);
                            }
                            self.to.more.notebooks.dirty_shelf = true;
                            schedule = true;
                        }
                    }
                }
                if schedule {
                    self.notebooks_schedule_save();
                }
            }
            _ => {}
        }
    }

    /// Copies the live `Doc` and title draft into `Library`.
    fn notebooks_sync_open(&mut self) {
        let title_draft = self.st.drafts.get(&Field::Feature(Input::NoteTitle)).map(|t| t.text.clone());
        let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
        let Some(id) = data.note else { return };
        if data.current_readonly() {
            return;
        }
        let body = data.doc.text();
        let title = title_draft.unwrap_or_else(|| data.lib.note(id).map(|n| n.title.clone()).unwrap_or_default());
        let changed = data.lib.note(id).is_some_and(|n| n.title != title || n.body != body);
        if changed {
            data.lib.edit(id, &title, &body, now());
            self.to.more.notebooks.dirty_notes.insert(id);
        }
    }

    fn notebooks_schedule_save(&mut self) {
        self.after(Tick::Feature(Feature::Notebooks, TICK_SAVE), SAVE_DEBOUNCE_MS);
        if !self.to.more.notebooks.save_max_armed {
            self.to.more.notebooks.save_max_armed = true;
            self.after(Tick::Feature(Feature::Notebooks, TICK_SAVE_MAX), SAVE_MAX_MS);
        }
    }

    /// Writes any dirty note files and `books.json` atomically via the background writer.
    pub fn notebooks_save_now(&mut self) {
        if !self.st.cfg.notebooks.on {
            return;
        }
        self.notebooks_sync_open();
        self.cancel(Tick::Feature(Feature::Notebooks, TICK_SAVE));
        self.cancel(Tick::Feature(Feature::Notebooks, TICK_SAVE_MAX));
        self.to.more.notebooks.save_max_armed = false;

        let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
        if !data.loaded {
            return;
        }
        let base = dir();
        let mut ok = true;

        if self.to.more.notebooks.dirty_shelf && !data.lib.shelf_readonly() {
            let path = notebooks::shelf_path(&base);
            if self.writer.save(path, &data.lib.shelf).is_ok() {
                self.to.more.notebooks.dirty_shelf = false;
            } else {
                ok = false;
            }
        }

        let ids: Vec<Id> = self.to.more.notebooks.dirty_notes.iter().copied().collect();
        for id in ids {
            if data.lib.is_readonly(id) {
                self.to.more.notebooks.dirty_notes.remove(&id);
                continue;
            }
            if let Some(note) = data.lib.note(id) {
                let path = notebooks::note_path(&base, id);
                if self.writer.save(path, note).is_ok() {
                    self.to.more.notebooks.dirty_notes.remove(&id);
                } else {
                    ok = false;
                }
            } else {
                self.to.more.notebooks.dirty_notes.remove(&id);
            }
        }

        if ok {
            if data.unsaved && self.to.more.notebooks.dirty_notes.is_empty() && !self.to.more.notebooks.dirty_shelf {
                data.unsaved = false;
                self.dirty |= topic::LISTS;
            }
        } else {
            data.unsaved = true;
            self.after(Tick::Feature(Feature::Notebooks, TICK_RETRY), RETRY_MS);
            self.dirty |= topic::LISTS;
        }
    }

    /// Background writer reported a failure inside the `notebooks` folder.
    #[allow(dead_code)] // `app.rs` forwards a failed write in the notebooks folder.
    pub fn notebooks_not_saved(&mut self, path: &Path) {
        let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
        if path.file_name().and_then(|n| n.to_str()) == Some(notebooks::SHELF_FILE) {
            self.to.more.notebooks.dirty_shelf = true;
        } else if let Some(name) = path.file_name().and_then(|n| n.to_str()) {
            if let Some(id) = name.strip_prefix("n-").and_then(|s| s.strip_suffix(".json")).and_then(|s| s.parse::<Id>().ok()) {
                self.to.more.notebooks.dirty_notes.insert(id);
            }
        }
        data.unsaved = true;
        self.after(Tick::Feature(Feature::Notebooks, TICK_RETRY), RETRY_MS);
        self.dirty |= topic::LISTS;
    }

    pub fn notebooks_composing(&self) -> bool {
        self.st.more.notebooks.data.as_ref().is_some_and(|d| d.doc.composing())
    }

    pub fn notebooks_cancel_ime(&mut self) {
        if let Some(d) = self.st.more.notebooks.data.as_mut() {
            if d.doc.composing() {
                d.doc.end_preedit();
                self.dirty |= topic::EDIT | topic::LISTS;
            }
        }
        if let Some((n, _)) = self.front() {
            crate::win::cancel_ime(self.screens[n].input);
        }
    }

    #[allow(dead_code)] // `input.rs` forwards IME events while the note body is focused.
    pub fn notebooks_ime(&mut self, ime: crate::win::Ime) {
        let mut schedule = false;
        {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
            if data.current_readonly() {
                return;
            }
            match ime {
                crate::win::Ime::Preedit(s, cur) => {
                    data.doc.set_preedit(&s, cur);
                    self.reveal_caret = true;
                    self.dirty |= topic::EDIT | topic::LISTS;
                }
                crate::win::Ime::Commit(s) => {
                    if !s.is_empty() {
                        if data.doc.commit_preedit(&s).is_err() {
                            data.paste_error = Some(PasteError::Full);
                        } else if let Some(id) = data.note {
                            data.paste_error = None;
                            self.to.more.notebooks.dirty_notes.insert(id);
                            schedule = true;
                        }
                        self.reveal_caret = true;
                        self.dirty |= topic::EDIT | topic::LISTS;
                    } else {
                        data.doc.end_preedit();
                        self.dirty |= topic::EDIT | topic::LISTS;
                    }
                }
                crate::win::Ime::End => {
                    data.doc.end_preedit();
                    self.dirty |= topic::EDIT | topic::LISTS;
                }
            }
        }
        if schedule {
            self.notebooks_schedule_save();
        }
    }

    #[allow(dead_code)] // `input.rs` inserts typed characters into the note body.
    pub fn notebooks_insert(&mut self, s: &str) {
        let mut schedule = false;
        {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
            if data.current_readonly() || data.note.is_none() {
                return;
            }
            data.undo_trash = None;
            match data.doc.insert(s) {
                Ok(()) => {
                    data.paste_error = None;
                    if let Some(id) = data.note {
                        self.to.more.notebooks.dirty_notes.insert(id);
                    }
                    schedule = true;
                }
                Err(_) => {
                    data.paste_error = Some(PasteError::Full);
                }
            }
        }
        if schedule {
            self.notebooks_schedule_save();
        }
        self.reveal_caret = true;
        self.dirty |= topic::EDIT | topic::LISTS;
    }

    #[allow(dead_code)] // `input.rs` applies an accessibility text replacement.
    pub fn notebooks_set_text(&mut self, text: &str) {
        let mut schedule = false;
        {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
            if data.current_readonly() || data.note.is_none() {
                return;
            }
            data.doc.select_all();
            match data.doc.insert(text) {
                Ok(()) => {
                    data.paste_error = None;
                    if let Some(id) = data.note {
                        self.to.more.notebooks.dirty_notes.insert(id);
                    }
                    schedule = true;
                }
                Err(_) => {
                    data.paste_error = Some(PasteError::Full);
                }
            }
        }
        if schedule {
            self.notebooks_schedule_save();
        }
        self.dirty |= topic::EDIT | topic::LISTS;
    }

    /// Global shortcuts inside the Notebooks panel (`Ctrl+N`, `Ctrl+F`). Returns `true` when consumed.
    #[allow(dead_code)] // `input.rs` handles keys while the notebooks panel is open.
    pub fn notebooks_panel_key(&mut self, k: VIRTUAL_KEY, ctrl: bool) -> bool {
        if !matches!(self.panel(), Some(What::Feature(Panel::Notebooks))) {
            return false;
        }
        if !ctrl {
            return false;
        }
        match k {
            VK_N => {
                self.notebooks_do(Do::NewNote, self.keyboard());
                true
            }
            VK_F => {
                self.set_field(Some(Field::Feature(Input::NoteFind)));
                self.dirty |= topic::EDIT | topic::LISTS;
                true
            }
            _ => false,
        }
    }

    /// Handles keys inside `Input::NoteBody`. Returns `true` if handled (so `input.rs` stops processing).
    #[allow(dead_code)] // `input.rs` handles keys while the note body is focused.
    pub fn notebooks_body_key(&mut self, k: VIRTUAL_KEY, ctrl: bool, shift: bool) -> bool {
        let host = self.link_host();
        let changed = {
            let Some(data) = self.st.more.notebooks.data.as_mut() else { return true };
            let readonly = data.current_readonly() || data.note.is_none();
            let line_rtl = data.doc.lines().get(data.doc.caret.line).is_some_and(|l| starts_rtl(l));
            let k = if line_rtl && matches!(k, VK_LEFT | VK_RIGHT) {
                if k == VK_LEFT {
                    VK_RIGHT
                } else {
                    VK_LEFT
                }
            } else {
                k
            };

            let mut changed = false;
            let mut moved = false;

            match k {
                VK_RETURN if ctrl && !readonly => {
                    data.doc.toggle_check(data.doc.caret.line);
                    changed = true;
                }
                VK_RETURN if !readonly => {
                    data.doc.newline();
                    changed = true;
                    moved = true;
                }
                VK_LEFT => {
                    data.doc.go(if ctrl { Move::WordLeft } else { Move::Left }, shift);
                    moved = true;
                }
                VK_RIGHT => {
                    data.doc.go(if ctrl { Move::WordRight } else { Move::Right }, shift);
                    moved = true;
                }
                VK_UP => {
                    data.doc.go(Move::Up, shift);
                    moved = true;
                }
                VK_DOWN => {
                    data.doc.go(Move::Down, shift);
                    moved = true;
                }
                VK_PRIOR => {
                    for _ in 0..12 {
                        data.doc.go(Move::Up, shift);
                    }
                    moved = true;
                }
                VK_NEXT => {
                    for _ in 0..12 {
                        data.doc.go(Move::Down, shift);
                    }
                    moved = true;
                }
                VK_HOME => {
                    data.doc.go(if ctrl { Move::DocStart } else { Move::Start }, shift);
                    moved = true;
                }
                VK_END => {
                    data.doc.go(if ctrl { Move::DocEnd } else { Move::End }, shift);
                    moved = true;
                }
                VK_BACK if !readonly => {
                    data.doc.delete(if ctrl { Move::WordLeft } else { Move::Left });
                    changed = true;
                    moved = true;
                }
                VK_DELETE if !readonly => {
                    data.doc.delete(if ctrl { Move::WordRight } else { Move::Right });
                    changed = true;
                    moved = true;
                }
                VK_A if ctrl => {
                    data.doc.select_all();
                    moved = true;
                }
                VK_C | VK_X | VK_INSERT if ctrl => {
                    let s = data.doc.selected();
                    if !s.is_empty() {
                        clipboard::write(host, &Clip::Text(s));
                        if k == VK_X && !readonly {
                            let _ = data.doc.insert("");
                            changed = true;
                            moved = true;
                        }
                    }
                }
                VK_V if ctrl && !readonly => match os_nb::paste(host, MAX_CHARS) {
                    Paste::Text(s) => match data.doc.insert(&s) {
                        Ok(()) => {
                            data.paste_error = None;
                            changed = true;
                            moved = true;
                        }
                        Err(_) => data.paste_error = Some(PasteError::Full),
                    },
                    Paste::TooLong => data.paste_error = Some(PasteError::Full),
                    Paste::Busy => data.paste_error = Some(PasteError::Busy),
                    Paste::Nothing => {}
                },
                VK_Z if ctrl && shift && !readonly => {
                    changed = data.doc.redo();
                    moved = changed;
                }
                VK_Z if ctrl && !readonly => {
                    changed = data.doc.undo();
                    moved = changed;
                }
                VK_Y if ctrl && !readonly => {
                    changed = data.doc.redo();
                    moved = changed;
                }
                _ => return false,
            }

            if changed {
                data.undo_trash = None;
                if let Some(id) = data.note {
                    self.to.more.notebooks.dirty_notes.insert(id);
                }
            }
            if moved {
                self.reveal_caret = true;
            }
            changed
        };
        if changed {
            self.notebooks_schedule_save();
        }
        self.dirty |= topic::EDIT | topic::LISTS;
        true
    }

    /// Places the caret in `Input::NoteBody` from a page-local click `(x, y)`.
    /// Detects double-clicks to select a word when `check_double` is true.
    #[allow(dead_code)] // `input.rs` places the caret from a click in the note body.
    pub fn notebooks_press(&mut self, n: usize, slot: Slot, x: f32, y: f32, select: bool, check_double: bool) {
        if self.notebooks_composing() {
            self.notebooks_cancel_ime();
        }
        let is_double = if check_double {
            let now_i = Instant::now();
            let hit = self.to.more.notebooks.last_click.is_some_and(|(at, lx, ly)| at.elapsed() < bar_platform::tray::double_click_time() && (x - lx).hypot(y - ly) < 6.0);
            self.to.more.notebooks.last_click = if hit { None } else { Some((now_i, x, y)) };
            hit
        } else {
            false
        };

        let Some((edit_r, font_size)) = self.screens[n].surface(slot).and_then(|s| s.page.edit(Field::Feature(Input::NoteBody)).map(|(r, sz)| (r.offset(s.rect.x, s.rect.y), sz))) else {
            return;
        };
        let lx = (x - edit_r.x).max(0.0);
        let ly = (y - edit_r.y).max(0.0);
        let sh = self.gfx.shared.clone();
        let Some(data) = self.st.more.notebooks.data.as_mut() else { return };
        let w = data.body_width.get().max(40.0);
        let pos = crate::views::notebooks::hit_pos(data, &sh, lx, ly, w, font_size);
        if is_double {
            data.doc.select_word(pos);
        } else {
            data.doc.place(pos, select);
        }
        self.dirty |= topic::EDIT | topic::LISTS;
    }

    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn notebooks_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }

    /// The program ends.
    pub fn notebooks_leave(&mut self) {
        self.notebooks_save_now();
    }
}
