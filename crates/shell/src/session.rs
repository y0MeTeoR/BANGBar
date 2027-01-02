//! What the program does for `session`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::{file, App, Tick};
use crate::features::{Deed, Feature, Goto, Input, Moment, News as FNews, Panel};
use crate::jobs::Msg;
use crate::spaces::Opens;
use crate::state::*;
use crate::views::topic;
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::tr;
use bar_core::opening::{can_restart, Fail, Item, OnDesk, Seen, Target};
use bar_core::session::{at_start, missing, never_key, too_old, Keeper, OfferState, Session};
use bar_core::store;
use bar_platform as os;
use bar_platform::{opening, session as ps, util, vault, wins};
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub const SESSION_FILE: &str = "session.json";
pub const SESSION_LAST_FILE: &str = "session-last.json";

const TICK_SAVE: u8 = 0;
const TICK_CALM: u8 = 1;

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    OpenPanel,
    Toggle(usize),
    Never(usize),
    ReopenSelected,
    Stop,
    Dismiss,
}

/// What other threads tell.
pub enum News {
    FoldersForSave(Vec<(isize, String, String)>),
    FoldersForResume(Vec<(isize, String, String)>),
    Opening(opening::Said),
}

#[derive(Clone, Debug)]
pub struct ResumeProgress {
    pub total: usize,
    pub done: usize,
    pub failed: Vec<(u32, String, Fail)>,
    pub active: bool,
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub last: Option<Session>,
    pub rows: Vec<(Item, bool)>,
    pub progress: Option<ResumeProgress>,
}
impl Model {
    pub fn can_resume(&self) -> bool {
        self.last.as_ref().is_some_and(|s| !s.items.is_empty())
    }
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    keeper: Option<Keeper>,
    /// The logon this is.
    key: String,
    salt: String,
    dirty_since: Option<Instant>,
    started_at: Option<Instant>,
    last_win_change: Option<Instant>,
    /// It was offered in this logon already, or there is nothing to offer.
    proposed: bool,
    visible: bool,
    pub opens: Opens,
    baseline: Vec<isize>,
    folders_cache: HashMap<isize, String>,
    saving_now: bool,
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn session_start(&mut self) {
        if !self.st.cfg.session.on {
            return;
        }
        self.session_begin();
    }
    /// The settings are others than `was`.
    pub fn session_changed(&mut self, was: &Config) {
        match (was.session.on, self.st.cfg.session.on) {
            (false, true) => self.session_begin(),
            (true, false) => {
                self.features_cancel(Feature::Session);
                let opens = std::mem::take(&mut self.to.more.session.opens);
                opens.stop();
                self.to.more.session = Service { opens, ..Default::default() };
                self.st.more.session = Model::default();
                let _ = std::fs::remove_file(file(SESSION_FILE));
                let _ = std::fs::remove_file(file(SESSION_LAST_FILE));
            }
            _ => {}
        }
    }
    pub fn session_moment(&mut self, m: Moment) {
        if !self.st.cfg.session.on {
            return;
        }
        match m {
            Moment::Windows => {
                self.to.more.session.last_win_change = Some(Instant::now());
                if self.to.more.session.opens.busy() {
                    let seen = self.session_seen_now();
                    self.to.more.session.opens.send(opening::Cmd::Seen(seen));
                }
                let svc = &mut self.to.more.session;
                let now = Instant::now();
                let first = *svc.dirty_since.get_or_insert(now);
                let elapsed = now.duration_since(first);
                if elapsed >= Duration::from_secs(60) {
                    self.session_capture_save();
                } else {
                    self.later(Tick::Feature(Feature::Session, TICK_SAVE), 10_000);
                }
            }
            Moment::Minute => {
                self.session_capture_save();
            }
            Moment::Visible(v) => {
                self.to.more.session.visible = v;
                if v && !self.to.more.session.proposed && self.st.more.session.can_resume() {
                    self.after(Tick::Feature(Feature::Session, TICK_CALM), 5_000);
                }
            }
            Moment::Ending => {
                if let Some(k) = &mut self.to.more.session.keeper {
                    if let Some(snap) = k.ending(util::now()) {
                        if let Ok(bytes) = serde_json::to_vec(&snap) {
                            let _ = store::write_atomic(&file(SESSION_FILE), &vault::seal(bytes));
                        }
                    }
                }
            }
            Moment::Stayed => {
                if let Some(k) = &mut self.to.more.session.keeper {
                    k.stayed();
                }
            }
            _ => {}
        }
    }
    pub fn session_tick(&mut self, n: u8) {
        if !self.st.cfg.session.on {
            return;
        }
        match n {
            TICK_SAVE => self.session_capture_save(),
            TICK_CALM => self.session_check_propose(),
            _ => {}
        }
    }
    pub fn session_news(&mut self, n: News) {
        match n {
            News::FoldersForSave(folders) => self.session_finish_save(folders),
            News::FoldersForResume(folders) => self.session_refresh_rows(folders),
            News::Opening(said) => self.session_said(said),
        }
    }
    pub fn session_do(&mut self, d: Do, _at: At) {
        match d {
            Do::OpenPanel => {
                self.open(What::Feature(Panel::Resume), None, None);
            }
            Do::Toggle(i) => {
                if let Some(row) = self.st.more.session.rows.get_mut(i) {
                    row.1 = !row.1;
                    self.dirty |= topic::APPS;
                }
            }
            Do::Never(i) => {
                if let Some((item, _)) = self.st.more.session.rows.get(i).cloned() {
                    if let Some(key) = never_key(&item) {
                        if !self.st.cfg.session.never.iter().any(|x| x.eq_ignore_ascii_case(&key)) {
                            self.st.cfg.session.never.push(key);
                            self.unsaved.config = true;
                            self.save();
                        }
                    }
                    self.st.more.session.rows.remove(i);
                    self.dirty |= topic::APPS;
                }
            }
            Do::ReopenSelected => self.session_reopen_selected(),
            Do::Stop => self.to.more.session.opens.stop(),
            Do::Dismiss => {
                self.session_offered(OfferState::Ignored);
                self.close(true);
            }
        }
    }
    /// The panel is about to open.
    pub fn session_open(&mut self) {
        if !self.st.cfg.session.on {
            return;
        }
        let link = self.link.clone();
        util::thread("session-folders-open", move || {
            let folders = opening::folders();
            link.send(Msg::Feature(FNews::Session(News::FoldersForResume(folders))));
        });
    }
    /// Enter in one of its fields, or the button next to it.
    pub fn session_submit(&mut self, _f: Input, _text: &str) {}
    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn session_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }
    /// The program ends.
    pub fn session_leave(&mut self) {
        self.to.more.session.opens.stop();
    }

    fn session_begin(&mut self) {
        let now = util::now();
        let key = ps::logon_key().unwrap_or_default();
        let current: Session = store::load_with(&file(SESSION_FILE), vault::unseal);
        let last: Session = store::load_with(&file(SESSION_LAST_FILE), vault::unseal);
        let new_logon = !key.is_empty() && !current.key.is_empty() && current.key != key;
        let cur_salt = current.salt.clone();
        let (last, due) = at_start(last, current.clone(), &key);
        if new_logon {
            self.session_write(SESSION_LAST_FILE, &last);
        }
        let salt = if !new_logon && !cur_salt.is_empty() { cur_salt } else { opening::random_salt() };
        let svc = &mut self.to.more.session;
        svc.keeper = Some(if !key.is_empty() && current.key == key { Keeper::resume(current) } else { Keeper::new(key.clone(), salt.clone(), now) });
        svc.key = key;
        svc.salt = salt;
        svc.started_at = Some(Instant::now());
        svc.last_win_change = Some(Instant::now());
        svc.visible = true;
        svc.proposed = !due;
        self.st.more.session.last = (!last.items.is_empty()).then_some(last);
        if due {
            let min_ms = if ps::windows_restarts() { 60_000 } else { 20_000 };
            self.after(Tick::Feature(Feature::Session, TICK_CALM), min_ms);
        }
    }

    /// Written down at once: it must not be offered again in this logon, however Bar ends.
    fn session_offered(&mut self, state: OfferState) {
        self.to.more.session.proposed = true;
        let Some(last) = &mut self.st.more.session.last else { return };
        if last.offered(&self.to.more.session.key, state) {
            let last = last.clone();
            self.session_write(SESSION_LAST_FILE, &last);
        }
    }

    fn session_capture_save(&mut self) {
        if self.to.more.session.saving_now {
            return;
        }
        self.to.more.session.dirty_since = None;
        self.to.more.session.saving_now = true;
        let link = self.link.clone();
        util::thread("session-folders-save", move || {
            let folders = opening::folders();
            link.send(Msg::Feature(FNews::Session(News::FoldersForSave(folders))));
        });
    }

    fn session_finish_save(&mut self, folders: Vec<(isize, String, String)>) {
        self.to.more.session.saving_now = false;
        let fmap: HashMap<isize, String> = folders.into_iter().map(|(h, p, _)| (h, p)).collect();
        self.to.more.session.folders_cache = fmap.clone();
        let salt = self.to.more.session.salt.clone();
        let desks = self.st.desks.clone();
        let all = self.all_windows();
        let mut items = Vec::new();
        for (i, (w, app)) in all.into_iter().enumerate() {
            let folder = fmap.get(&w.hwnd).cloned();
            let (target, name) = if let Some(path) = folder.filter(|p| !p.is_empty()) {
                let label = path.rsplit(['\\', '/']).find(|s| !s.is_empty()).unwrap_or(&path).to_string();
                (Target::Folder { path }, label)
            } else if let Some(prof) = self.st.profiles.get(&app) {
                let (program, raw_args) = prof.start();
                let args = bar_core::opening::profile_args(&raw_args).unwrap_or_default();
                let name = if prof.name.is_empty() { self.st.app_name(&app) } else { prof.name.clone() };
                (Target::Profile { app: app.clone(), program, args }, name)
            } else if can_restart(&w.exe) {
                (Target::App { id: app.clone(), args: String::new() }, self.st.app_name(&app))
            } else {
                continue;
            };
            let elevated = os::wins::elevated(w.pid);
            let mark = opening::title_mark(&w.title, &salt);
            let spot = opening::spot(w.hwnd, &desks);
            items.push(Item { id: i as u32 + 1, target, name, spot, mark, elevated });
        }
        if let Some(k) = &mut self.to.more.session.keeper {
            if let Some(snap) = k.saw(util::now(), items) {
                self.session_write(SESSION_FILE, &snap);
            }
        }
    }

    fn session_check_propose(&mut self) {
        if self.to.more.session.proposed || !self.st.cfg.session.on {
            return;
        }
        let Some(last) = self.st.more.session.last.clone() else { return };
        if too_old(&last, util::now()) {
            self.to.more.session.proposed = true;
            return;
        }
        // Defer while locked, gaming, or fullscreen.
        if !self.to.more.session.visible || self.game || wins::fullscreen(wins::foreground()).is_some() {
            self.after(Tick::Feature(Feature::Session, TICK_CALM), 10_000);
            return;
        }
        let min_secs = if ps::windows_restarts() { 60 } else { 20 };
        let up = self.to.more.session.started_at.map_or(0, |t| t.elapsed().as_secs());
        let quiet = self.to.more.session.last_win_change.map_or(10, |t| t.elapsed().as_secs());
        if up < 90 && (up < min_secs || quiet < 10) {
            self.after(Tick::Feature(Feature::Session, TICK_CALM), 5_000);
            return;
        }
        let seen = self.session_seen_now();
        let miss = missing(&last, &seen, &self.st.cfg.session.never);
        self.session_offered(if miss.is_empty() { OfferState::Needless } else { OfferState::Shown });
        if miss.is_empty() {
            return;
        }
        let count = miss.len();
        let title = tr("Open again");
        let body = tr("Open {} apps again?").replacen("{}", &count.to_string(), 1);
        self.say(title, &body);
        if let Some(t) = self.st.toast.as_mut() {
            t.to = To::Feature(Goto { act: Deed::Session(Do::OpenPanel), button: Some((tr("Choose"), Deed::Session(Do::OpenPanel))) });
        }
    }

    fn session_refresh_rows(&mut self, folders: Vec<(isize, String, String)>) {
        self.to.more.session.folders_cache = folders.into_iter().map(|(h, p, _)| (h, p)).collect();
        let Some(last) = self.st.more.session.last.clone() else {
            self.st.more.session.rows.clear();
            return;
        };
        let seen = self.session_seen_now();
        let miss = missing(&last, &seen, &self.st.cfg.session.never);
        // Per DECISIONS.md: elevated apps are unchecked by default.
        self.st.more.session.rows = miss.into_iter().map(|it| (!it.elevated, it)).map(|(checked, it)| (it, checked)).collect();
        self.dirty |= topic::APPS;
    }

    fn session_reopen_selected(&mut self) {
        if self.to.more.session.opens.busy() {
            return;
        }
        let items: Vec<Item> = self.st.more.session.rows.iter().filter(|(_, on)| *on).map(|(it, _)| it.clone()).collect();
        if items.is_empty() {
            return;
        }
        self.session_offered(OfferState::Accepted);
        let seen = self.session_seen_now();
        self.to.more.session.baseline = seen.iter().map(|s| s.hwnd).collect();
        self.st.more.session.progress = Some(ResumeProgress { total: items.len(), done: 0, failed: vec![], active: true });
        self.dirty |= topic::APPS;
        let how = opening::How { desk: OnDesk::Here, move_open: true };
        let link = self.link.clone();
        let post: os::Post<opening::Said> = Arc::new(move |s| {
            link.send(Msg::Feature(FNews::Session(News::Opening(s))));
        });
        self.to.more.session.opens.begin();
        self.tile_sync_hold();
        self.to.more.session.opens.runs_as(opening::start(items, seen, how, post));
    }

    fn session_said(&mut self, said: opening::Said) {
        self.to.more.session.opens.heard(&said);
        self.tile_sync_hold();
        let Some(prog) = &mut self.st.more.session.progress else { return };
        match said {
            opening::Said::Done(_, _) => {
                prog.done += 1;
            }
            opening::Said::Failed(id, fail) => {
                let name = self.st.more.session.rows.iter().find(|(it, _)| it.id == id).map(|(it, _)| it.name.clone()).unwrap_or_default();
                prog.failed.push((id, name, fail));
            }
            opening::Said::Moving(_) => return,
            opening::Said::Over { .. } => {
                prog.active = false;
                let title = tr("Open again");
                let body = tr("Reopened {} of {}").replacen("{}", &prog.done.to_string(), 1).replacen("{}", &prog.total.to_string(), 1);
                self.say(title, &body);
            }
        }
        self.dirty |= topic::APPS;
    }

    fn session_seen_now(&mut self) -> Vec<Seen> {
        let salt = self.to.more.session.salt.clone();
        let base = self.to.more.session.baseline.clone();
        let cache = self.to.more.session.folders_cache.clone();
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

    fn session_write(&self, name: &str, s: &Session) {
        if let Ok(bytes) = serde_json::to_vec(s) {
            let _ = self.writer.write(file(name), bytes, vault::seal);
        }
    }
}
