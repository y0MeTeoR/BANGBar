//! What the program does for `spaces`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::{file, App};
use crate::features::{Deed, Goto, Input, Moment, News as FNews};
use crate::jobs::Msg;
use crate::state::*;
use crate::views::topic;
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::tr;
use bar_core::opening::{can_restart, site, suggest_recent, Fail, Item, OnDesk, Seen, Target};
use bar_core::secrets::looks_secret;
use bar_core::spaces::Spaces;
use bar_core::store;
use bar_platform as os;
use bar_platform::{opening, util, vault};
use std::collections::HashMap;
use std::sync::Arc;

pub const SPACES_FILE: &str = "spaces.json";

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Open(u32),
    Stop,
    NewFromWindows,
    ToggleDraft(usize),
    UseSuggested(usize),
    SaveDraft,
    CancelDraft,
    Select(u32),
    Back,
    Delete(u32),
    SetDesk(u32, OnDesk),
    ToggleMoveOpen(u32),
    AddApp(u32),
    AddFolder(u32),
    AddFile(u32),
    AddSite(u32),
    EditArgs(u32, u32),
    Rename(u32),
    RecaptureSpot(u32, u32),
    RemoveItem(u32, u32),
    DismissNotice,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickKind {
    App,
    Folder,
    File,
}

/// What other threads tell.
pub enum News {
    Opening(opening::Said),
    FoldersForDraft(Vec<(isize, String, String)>),
    FoldersForOpen(u32, Vec<(isize, String, String)>),
    Picked(u32, PickKind, String),
}

#[derive(Clone, Debug)]
pub struct DraftRow {
    pub item: Item,
    pub checked: bool,
    pub suggested_doc: Option<(String, String)>,
    pub host_warning: bool,
}

#[derive(Clone, Debug)]
pub struct Progress {
    pub space_id: u32,
    pub name: String,
    pub total: usize,
    pub done: usize,
    pub failed: Vec<(u32, String, Fail)>,
    pub active: bool,
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub spaces: Spaces,
    pub selected: Option<u32>,
    pub draft: Option<Vec<DraftRow>>,
    pub opening: Option<Progress>,
    pub notice: Option<String>,
    pub editing_site: Option<u32>,
    pub editing_args: Option<(u32, u32)>,
    pub renaming: Option<u32>,
}

/// A thread that opens things and puts their windows in their places, for a space or for the last session.
/// It is there until it says that it is over, also after it was told to stop: only then does it move nothing any more.
#[derive(Default)]
pub struct Opens {
    handle: Option<opening::Handle>,
    runs: bool,
    moving: bool,
}
impl Opens {
    pub fn busy(&self) -> bool {
        self.runs
    }
    /// Whether the tiling has to leave the windows alone.
    pub fn moving(&self) -> bool {
        self.moving
    }
    /// Before the thread is there, so that the tiling knows first.
    pub fn begin(&mut self) {
        (self.runs, self.moving) = (true, true);
    }
    pub fn runs_as(&mut self, h: opening::Handle) {
        self.handle = Some(h);
    }
    pub fn send(&self, c: opening::Cmd) {
        if let Some(h) = &self.handle {
            h.send(c);
        }
    }
    pub fn stop(&self) {
        self.send(opening::Cmd::Stop);
    }
    pub fn heard(&mut self, said: &opening::Said) {
        match said {
            opening::Said::Moving(on) => self.moving = *on,
            opening::Said::Over { .. } => *self = Opens::default(),
            _ => {}
        }
    }
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    pub opens: Opens,
    pub loaded: bool,
    /// Windows seen before the last opening started, to classify `new` windows.
    baseline: Vec<isize>,
    folders_cache: HashMap<isize, String>,
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn spaces_start(&mut self) {
        if !self.st.cfg.spaces.on {
            return;
        }
        self.spaces_load();
    }
    /// The settings are others than `was`.
    pub fn spaces_changed(&mut self, was: &Config) {
        match (was.spaces.on, self.st.cfg.spaces.on) {
            (false, true) => self.spaces_load(),
            (true, false) => {
                self.to.more.spaces.opens.stop();
                self.st.more.spaces.opening = None;
                self.st.more.spaces.draft = None;
            }
            _ => {}
        }
    }
    pub fn spaces_moment(&mut self, m: Moment) {
        if m == Moment::Windows && self.to.more.spaces.opens.busy() {
            let seen = self.spaces_seen_now();
            self.to.more.spaces.opens.send(opening::Cmd::Seen(seen));
        }
    }
    pub fn spaces_tick(&mut self, _n: u8) {}
    pub fn spaces_news(&mut self, n: News) {
        match n {
            News::Opening(said) => self.spaces_said(said),
            News::FoldersForDraft(folders) => self.spaces_build_draft(folders),
            News::FoldersForOpen(id, folders) => self.spaces_begin_open(id, folders),
            News::Picked(id, kind, path) => self.spaces_add_picked(id, kind, path),
        }
    }
    pub fn spaces_do(&mut self, d: Do, _at: At) {
        if !self.st.cfg.spaces.on {
            return;
        }
        match d {
            Do::Open(id) => self.spaces_open_space(id),
            Do::Stop => self.to.more.spaces.opens.stop(),
            Do::NewFromWindows => {
                let link = self.link.clone();
                util::thread("spaces-folders", move || {
                    let folders = opening::folders();
                    link.send(Msg::Feature(FNews::Spaces(News::FoldersForDraft(folders))));
                });
            }
            Do::ToggleDraft(i) => {
                if let Some(rows) = &mut self.st.more.spaces.draft {
                    if let Some(r) = rows.get_mut(i) {
                        r.checked = !r.checked;
                    }
                    self.dirty |= topic::APPS;
                }
            }
            Do::UseSuggested(i) => {
                if let Some(rows) = &mut self.st.more.spaces.draft {
                    if let Some(r) = rows.get_mut(i) {
                        if let Some((name, path)) = r.suggested_doc.take() {
                            r.item.target = Target::File { path };
                            r.item.name = name;
                        }
                    }
                    self.dirty |= topic::APPS;
                }
            }
            Do::SaveDraft => self.spaces_save_draft(),
            Do::CancelDraft => {
                self.st.more.spaces.draft = None;
                self.set_field(None);
                self.dirty |= topic::APPS;
            }
            Do::Select(id) => {
                self.st.more.spaces.selected = Some(id);
                self.st.more.spaces.draft = None;
                self.st.more.spaces.editing_site = None;
                self.st.more.spaces.editing_args = None;
                self.st.more.spaces.renaming = None;
                self.dirty |= topic::APPS;
            }
            Do::Back => {
                self.st.more.spaces.selected = None;
                self.st.more.spaces.draft = None;
                self.st.more.spaces.editing_site = None;
                self.st.more.spaces.editing_args = None;
                self.st.more.spaces.renaming = None;
                self.set_field(None);
                self.dirty |= topic::APPS;
            }
            Do::Delete(id) => {
                self.st.more.spaces.spaces.remove(id);
                if self.st.more.spaces.selected == Some(id) {
                    self.st.more.spaces.selected = None;
                }
                self.spaces_save();
                self.dirty |= topic::APPS;
            }
            Do::SetDesk(id, desk) => {
                if let Some(s) = self.st.more.spaces.spaces.get_mut(id) {
                    s.desk = desk;
                    self.spaces_save();
                    self.dirty |= topic::APPS;
                }
            }
            Do::ToggleMoveOpen(id) => {
                if let Some(s) = self.st.more.spaces.spaces.get_mut(id) {
                    s.move_open = !s.move_open;
                    self.spaces_save();
                    self.dirty |= topic::APPS;
                }
            }
            Do::AddApp(id) => self.spaces_pick(id, PickKind::App),
            Do::AddFolder(id) => self.spaces_pick(id, PickKind::Folder),
            Do::AddFile(id) => self.spaces_pick(id, PickKind::File),
            Do::AddSite(id) => {
                self.st.more.spaces.editing_site = Some(id);
                self.st.more.spaces.editing_args = None;
                self.st.more.spaces.renaming = None;
                self.st.drafts.insert(Field::Feature(Input::SpaceSite), bar_core::edit::TextBox::new(""));
                self.set_field(Some(Field::Feature(Input::SpaceSite)));
                self.dirty |= topic::APPS;
            }
            Do::EditArgs(sid, iid) => {
                let current = self.st.more.spaces.spaces.get(sid).and_then(|s| s.items.iter().find(|i| i.id == iid)).map(|i| i.target.args().to_string()).unwrap_or_default();
                self.st.more.spaces.editing_args = Some((sid, iid));
                self.st.more.spaces.editing_site = None;
                self.st.more.spaces.renaming = None;
                let mut tb = bar_core::edit::TextBox::new(&current);
                tb.select_all();
                self.st.drafts.insert(Field::Feature(Input::SpaceArgs), tb);
                self.set_field(Some(Field::Feature(Input::SpaceArgs)));
                self.dirty |= topic::APPS;
            }
            Do::Rename(id) => {
                let current = self.st.more.spaces.spaces.get(id).map(|s| s.name.clone()).unwrap_or_default();
                self.st.more.spaces.renaming = Some(id);
                self.st.more.spaces.editing_site = None;
                self.st.more.spaces.editing_args = None;
                let mut tb = bar_core::edit::TextBox::new(&current);
                tb.select_all();
                self.st.drafts.insert(Field::Feature(Input::SpaceName), tb);
                self.set_field(Some(Field::Feature(Input::SpaceName)));
                self.dirty |= topic::APPS;
            }
            Do::RecaptureSpot(sid, iid) => {
                self.spaces_recapture(sid, iid);
            }
            Do::RemoveItem(sid, iid) => {
                if let Some(s) = self.st.more.spaces.spaces.get_mut(sid) {
                    s.items.retain(|i| i.id != iid);
                    self.spaces_save();
                    self.dirty |= topic::APPS;
                }
            }
            Do::DismissNotice => {
                self.st.more.spaces.notice = None;
                self.dirty |= topic::APPS;
            }
        }
    }
    /// The panel is about to open.
    pub fn spaces_open(&mut self) {
        if self.st.cfg.spaces.on && !self.to.more.spaces.loaded {
            self.spaces_load();
        }
    }
    /// Enter in one of its fields, or the button next to it.
    pub fn spaces_submit(&mut self, f: Input, text: &str) {
        let t = text.trim();
        match f {
            Input::SpaceName => {
                if let Some(id) = self.st.more.spaces.renaming.take() {
                    if self.st.more.spaces.spaces.rename(id, t) {
                        self.spaces_save();
                    }
                    self.st.drafts.remove(&Field::Feature(Input::SpaceName));
                    self.set_field(None);
                    self.dirty |= topic::APPS;
                } else if self.st.more.spaces.draft.is_some() {
                    self.spaces_save_draft();
                }
            }
            Input::SpaceSite => {
                let Some(sid) = self.st.more.spaces.editing_site else { return };
                let Some(url) = site(t) else {
                    self.st.more.spaces.notice = Some(tr("Only http and https addresses without passwords are allowed").into());
                    self.dirty |= topic::APPS;
                    return;
                };
                if looks_secret(&url) {
                    if std::env::var_os("BAR_HOME").is_some() {
                        self.st.more.spaces.notice = Some(tr("Cannot save a secret while BAR_HOME is set").into());
                        self.dirty |= topic::APPS;
                        return;
                    }
                    self.st.more.spaces.notice = Some(tr("This looks like a secret. It is kept sealed on this PC.").into());
                }
                if let Some(s) = self.st.more.spaces.spaces.get_mut(sid) {
                    let iid = s.next_item_id();
                    let label = url.split("://").nth(1).unwrap_or(&url).split('/').next().unwrap_or(&url).to_string();
                    s.items.push(Item { id: iid, target: Target::Sites { urls: vec![url] }, name: label, spot: None, mark: String::new(), elevated: false });
                    self.st.more.spaces.spaces.repair();
                    self.spaces_save();
                }
                self.st.more.spaces.editing_site = None;
                self.st.drafts.remove(&Field::Feature(Input::SpaceSite));
                self.set_field(None);
                self.dirty |= topic::APPS;
            }
            Input::SpaceArgs => {
                let Some((sid, iid)) = self.st.more.spaces.editing_args else { return };
                if looks_secret(t) {
                    if std::env::var_os("BAR_HOME").is_some() {
                        self.st.more.spaces.notice = Some(tr("Cannot save a secret while BAR_HOME is set").into());
                        self.dirty |= topic::APPS;
                        return;
                    }
                    self.st.more.spaces.notice = Some(tr("This looks like a secret. It is kept sealed on this PC.").into());
                }
                if let Some(it) = self.st.more.spaces.spaces.get_mut(sid).and_then(|s| s.items.iter_mut().find(|i| i.id == iid)) {
                    if let Target::App { args, .. } = &mut it.target {
                        *args = t.to_string();
                        self.spaces_save();
                    }
                }
                self.st.more.spaces.editing_args = None;
                self.st.drafts.remove(&Field::Feature(Input::SpaceArgs));
                self.set_field(None);
                self.dirty |= topic::APPS;
            }
            _ => {}
        }
    }
    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn spaces_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }
    /// The program ends.
    pub fn spaces_leave(&mut self) {
        self.to.more.spaces.opens.stop();
    }

    fn spaces_save_draft(&mut self) {
        let name = self.st.draft(Field::Feature(Input::SpaceName)).trim().to_string();
        let name = if name.is_empty() { tr("New space").to_string() } else { name };
        let Some(rows) = self.st.more.spaces.draft.take() else { return };
        let mut items = Vec::new();
        for (n, r) in rows.into_iter().filter(|r| r.checked).enumerate() {
            let mut it = r.item;
            it.id = n as u32 + 1;
            items.push(it);
        }
        if !items.is_empty() {
            let id = self.st.more.spaces.spaces.add(&name, items);
            if id > 0 {
                self.st.more.spaces.selected = Some(id);
                self.spaces_save();
            }
        }
        self.st.drafts.remove(&Field::Feature(Input::SpaceName));
        self.set_field(None);
        self.dirty |= topic::APPS;
    }

    fn spaces_load(&mut self) {
        let mut spaces: Spaces = store::load_with(&file(SPACES_FILE), vault::unseal);
        spaces.repair();
        if spaces.salt.is_empty() {
            spaces.salt = opening::random_salt();
        }
        self.st.more.spaces.spaces = spaces;
        self.to.more.spaces.loaded = true;
    }

    fn spaces_save(&self) {
        if let Ok(bytes) = serde_json::to_vec(&self.st.more.spaces.spaces) {
            let _ = self.writer.write(file(SPACES_FILE), bytes, vault::seal);
        }
    }

    fn spaces_open_space(&mut self, id: u32) {
        if self.to.more.spaces.opens.busy() {
            return;
        }
        if !self.st.more.spaces.spaces.list.iter().any(|s| s.id == id) {
            return;
        }
        let link = self.link.clone();
        util::thread("spaces-open-folders", move || {
            let folders = opening::folders();
            link.send(Msg::Feature(FNews::Spaces(News::FoldersForOpen(id, folders))));
        });
    }

    fn spaces_begin_open(&mut self, id: u32, folders: Vec<(isize, String, String)>) {
        // Clicked twice before the folders were read.
        if self.to.more.spaces.opens.busy() {
            return;
        }
        let Some(space) = self.st.more.spaces.spaces.get(id).cloned() else { return };
        self.to.more.spaces.folders_cache = folders.into_iter().map(|(h, p, _)| (h, p)).collect();
        let seen = self.spaces_seen_now();
        self.to.more.spaces.baseline = seen.iter().map(|s| s.hwnd).collect();
        let total = space.items.len();
        self.st.more.spaces.opening = Some(Progress { space_id: id, name: space.name.clone(), total, done: 0, failed: vec![], active: true });
        self.dirty |= topic::APPS;
        let how = opening::How { desk: space.desk, move_open: space.move_open };
        let link = self.link.clone();
        let post: os::Post<opening::Said> = Arc::new(move |s| {
            link.send(Msg::Feature(FNews::Spaces(News::Opening(s))));
        });
        self.to.more.spaces.opens.begin();
        self.tile_sync_hold();
        self.to.more.spaces.opens.runs_as(opening::start(space.items, seen, how, post));
    }

    fn spaces_said(&mut self, said: opening::Said) {
        self.to.more.spaces.opens.heard(&said);
        self.tile_sync_hold();
        let Some(prog) = &mut self.st.more.spaces.opening else { return };
        match said {
            opening::Said::Done(_, _) => {
                prog.done += 1;
            }
            opening::Said::Failed(item_id, fail) => {
                let name = self.st.more.spaces.spaces.get(prog.space_id).and_then(|s| s.items.iter().find(|i| i.id == item_id)).map(|i| i.name.clone()).unwrap_or_default();
                prog.failed.push((item_id, name, fail));
            }
            opening::Said::Moving(_) => return,
            opening::Said::Over { .. } => {
                prog.active = false;
                let title = tr("Spaces");
                let body = tr("{}: {} of {}").replacen("{}", &prog.name, 1).replacen("{}", &prog.done.to_string(), 1).replacen("{}", &prog.total.to_string(), 1);
                let sid = prog.space_id;
                self.say(title, &body);
                if let Some(t) = self.st.toast.as_mut() {
                    t.to = To::Feature(Goto { act: Deed::Spaces(Do::Select(sid)), button: None });
                }
            }
        }
        self.dirty |= topic::APPS;
    }

    fn spaces_seen_now(&mut self) -> Vec<Seen> {
        let salt = self.st.more.spaces.spaces.salt.clone();
        let base = self.to.more.spaces.baseline.clone();
        let cache = self.to.more.spaces.folders_cache.clone();
        self.all_windows()
            .into_iter()
            .map(|(w, app)| Seen {
                hwnd: w.hwnd,
                pid: w.pid,
                app,
                folder: cache.get(&w.hwnd).cloned().unwrap_or_default(),
                title: w.title.clone(),
                mark: opening::title_mark(&w.title, &salt),
                new: !base.contains(&w.hwnd),
            })
            .collect()
    }

    fn spaces_build_draft(&mut self, folders: Vec<(isize, String, String)>) {
        let fmap: HashMap<isize, String> = folders.into_iter().map(|(h, p, _)| (h, p)).collect();
        if self.st.more.spaces.spaces.salt.is_empty() {
            self.st.more.spaces.spaces.salt = opening::random_salt();
        }
        let salt = self.st.more.spaces.spaces.salt.clone();
        let desks = self.st.desks.clone();
        let recent = self.st.recent.clone();
        let all = self.all_windows();
        let mut rows = Vec::new();
        for (i, (w, app)) in all.into_iter().enumerate() {
            let folder = fmap.get(&w.hwnd).cloned();
            let (target, name, host_warning) = if let Some(path) = folder.filter(|p| !p.is_empty()) {
                let label = path.rsplit(['\\', '/']).find(|s| !s.is_empty()).unwrap_or(&path).to_string();
                (Target::Folder { path }, label, false)
            } else if let Some(prof) = self.st.profiles.get(&app) {
                let (program, raw_args) = prof.start();
                let args = bar_core::opening::profile_args(&raw_args).unwrap_or_default();
                let name = if prof.name.is_empty() { self.st.app_name(&app) } else { prof.name.clone() };
                (Target::Profile { app: app.clone(), program, args }, name, false)
            } else {
                let host = !can_restart(&w.exe);
                (Target::App { id: app.clone(), args: String::new() }, self.st.app_name(&app), host)
            };
            let suggested_doc = if matches!(target, Target::App { .. }) { suggest_recent(&w.title, &recent) } else { None };
            let mark = opening::title_mark(&w.title, &salt);
            let spot = opening::spot(w.hwnd, &desks);
            let elevated = os::wins::elevated(w.pid);
            let item = Item { id: i as u32 + 1, target, name, spot, mark, elevated };
            rows.push(DraftRow { item, checked: !host_warning, suggested_doc, host_warning });
        }
        self.st.more.spaces.draft = Some(rows);
        self.st.more.spaces.selected = None;
        self.st.more.spaces.renaming = None;
        self.st.drafts.insert(Field::Feature(Input::SpaceName), bar_core::edit::TextBox::new(""));
        self.set_field(Some(Field::Feature(Input::SpaceName)));
        self.dirty |= topic::APPS;
    }

    fn spaces_pick(&mut self, sid: u32, kind: PickKind) {
        let link = self.link.clone();
        let title = match kind {
            PickKind::App => tr("Add app"),
            PickKind::Folder => tr("Add folder"),
            PickKind::File => tr("Add file"),
        };
        let filter = tr("Programs");
        util::thread("spaces-pick", move || {
            let picked = match kind {
                PickKind::App => opening::pick_app(title, filter),
                PickKind::Folder => opening::pick_folder(title),
                PickKind::File => opening::pick_file(title),
            };
            if let Some(p) = picked {
                link.send(Msg::Feature(FNews::Spaces(News::Picked(sid, kind, p))));
            }
        });
    }

    fn spaces_add_picked(&mut self, sid: u32, kind: PickKind, path: String) {
        let Some(s) = self.st.more.spaces.spaces.get_mut(sid) else { return };
        let iid = s.next_item_id();
        let name = path.rsplit(['\\', '/']).find(|x| !x.is_empty()).unwrap_or(&path).to_string();
        let target = match kind {
            PickKind::App => Target::App { id: path, args: String::new() },
            PickKind::Folder => Target::Folder { path },
            PickKind::File => Target::File { path },
        };
        s.items.push(Item { id: iid, target, name, spot: None, mark: String::new(), elevated: false });
        self.st.more.spaces.spaces.repair();
        self.spaces_save();
        self.dirty |= topic::APPS;
    }

    fn spaces_recapture(&mut self, sid: u32, iid: u32) {
        let Some(target) = self.st.more.spaces.spaces.get(sid).and_then(|s| s.items.iter().find(|i| i.id == iid)).map(|i| i.target.clone()) else { return };
        let desks = self.st.desks.clone();
        let app_id = target.app_id().to_string();
        let all = self.all_windows();
        let found = all.into_iter().find(|(w, id)| match &target {
            Target::App { .. } | Target::Profile { .. } => bar_core::opening::same_app(id, &app_id),
            Target::File { path } => bar_core::opening::title_mentions_file(&w.title, path),
            _ => false,
        });
        if let Some((w, _)) = found {
            if let Some(spot) = opening::spot(w.hwnd, &desks) {
                let salt = self.st.more.spaces.spaces.salt.clone();
                if let Some(it) = self.st.more.spaces.spaces.get_mut(sid).and_then(|s| s.items.iter_mut().find(|i| i.id == iid)) {
                    it.spot = Some(spot);
                    it.mark = opening::title_mark(&w.title, &salt);
                    self.spaces_save();
                    self.dirty |= topic::APPS;
                }
            }
        }
    }
}

pub fn fail_label(f: Fail) -> &'static str {
    match f {
        Fail::Missing => tr("Not found"),
        Fail::Refused => tr("Refused"),
        Fail::NoWindow => tr("No window appeared"),
        Fail::Elevated => tr("Runs as administrator"),
        Fail::OtherDesk => tr("Open on another desktop"),
        Fail::Stopped => tr("Stopped"),
    }
}
