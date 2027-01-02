//! What the program does for `transfers`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::features::{Deed, Feature, Goto, Moment, News as FeatNews, Panel};
use crate::jobs::Msg;
use crate::state::*;
use crate::views::topic;
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::tr;
use bar_core::transfers::{browser_label, norm_path, Transfer};
use bar_platform as os;
use bar_platform::transfers::{Cmd, Finished, QbitError};
use std::collections::HashMap;

const TICK_CARD: u8 = 1;

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Reveal(String),
    AddExtra,
    RemoveExtra(usize),
    SaveKey,
    ForgetKey,
}

/// What other threads tell.
pub enum News {
    Now(os::transfers::Now),
    PickedFolder(String),
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub list: Vec<Transfer>,
    pub qbit_error: Option<QbitError>,
    pub has_key: bool,
    pub key_memory_only: bool,
    pub key_error: bool,
    /// Mirrors `self.shared()` when updated, so views never call Windows while drawing.
    pub shared: bool,
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    handle: Option<os::transfers::Handle>,
    key: Option<String>,
    icons: HashMap<String, Option<u8>>,
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn transfers_start(&mut self) {
        if self.st.cfg.transfers.on {
            self.transfers_begin();
        }
    }

    fn transfers_begin(&mut self) {
        if self.to.more.transfers.handle.is_some() {
            return;
        }
        if self.to.more.transfers.key.is_none() {
            self.to.more.transfers.key = os::transfers::load_key();
        }
        let key = self.to.more.transfers.key.clone();
        self.st.more.transfers.has_key = key.is_some();
        let cfg = self.st.cfg.transfers.clone();
        let post = self.link.post(|n| Msg::Feature(FeatNews::Transfers(News::Now(n))));
        self.to.more.transfers.handle = Some(os::transfers::start(cfg, key, post));
        self.transfers_icons();
    }

    fn transfers_stop(&mut self) {
        if let Some(h) = self.to.more.transfers.handle.take() {
            h.stop();
        }
        self.to.more.transfers.icons.clear();
        self.cancel(Tick::Feature(Feature::Transfers, TICK_CARD));
        self.st.more.transfers.list.clear();
        self.st.more.transfers.qbit_error = None;
        self.dirty |= topic::PILL | topic::TIMER | topic::VIEW;
    }

    /// Sends browser taskbar progress updates to the worker thread (only when enabled).
    pub fn transfers_icons(&mut self) {
        if !self.st.cfg.transfers.on {
            return;
        }
        let Some(handle) = &self.to.more.transfers.handle else { return };
        let mut by_exe: HashMap<String, u8> = HashMap::new();
        for (&hwnd, prog) in &self.st.progress {
            let exe = self.st.wins.iter().find(|w| w.hwnd == hwnd).map(|w| w.exe.clone()).or_else(|| os::util::process_path(os::tray::window_pid(hwnd))).unwrap_or_default();
            if let Some(label) = browser_label(&exe) {
                let key = label.to_ascii_lowercase();
                by_exe.entry(key).and_modify(|p| *p = (*p).max(prog.percent)).or_insert(prog.percent);
            }
        }
        // Map label back to a representative exe name expected by `browser_label`.
        let exe_for = |label: &str| match label {
            "chrome" => "chrome.exe",
            "edge" => "msedge.exe",
            "firefox" => "firefox.exe",
            "brave" => "brave.exe",
            "vivaldi" => "vivaldi.exe",
            "opera" => "opera.exe",
            "opera gx" => "opera_gx.exe",
            "chromium" => "chromium.exe",
            "zen" => "zen.exe",
            "waterfox" => "waterfox.exe",
            "librewolf" => "librewolf.exe",
            "arc" => "arc.exe",
            _ => "",
        };
        let prev = &mut self.to.more.transfers.icons;
        let gone: Vec<String> = prev.keys().filter(|k| !by_exe.contains_key(*k)).cloned().collect();
        for k in gone {
            prev.remove(&k);
            let e = exe_for(&k);
            if !e.is_empty() {
                handle.send(Cmd::Icon(e.to_string(), None));
            }
        }
        for (k, pct) in by_exe {
            if prev.get(&k).copied().flatten() != Some(pct) {
                prev.insert(k.clone(), Some(pct));
                let e = exe_for(&k);
                if !e.is_empty() {
                    handle.send(Cmd::Icon(e.to_string(), Some(pct)));
                }
            }
        }
    }

    /// The settings are others than `was`.
    pub fn transfers_changed(&mut self, was: &Config) {
        if was.transfers == self.st.cfg.transfers {
            return;
        }
        if !self.st.cfg.transfers.on {
            self.transfers_stop();
            return;
        }
        match &self.to.more.transfers.handle {
            Some(h) => {
                let key = self.to.more.transfers.key.clone();
                h.send(Cmd::Config(self.st.cfg.transfers.clone(), key));
            }
            None => self.transfers_begin(),
        }
    }

    pub fn transfers_moment(&mut self, m: Moment) {
        if !self.st.cfg.transfers.on {
            return;
        }
        if m == Moment::Resumed {
            if let Some(h) = &self.to.more.transfers.handle {
                h.send(Cmd::Resume);
            }
        }
    }

    pub fn transfers_tick(&mut self, n: u8) {
        if n == TICK_CARD {
            let open = self.panel() == Some(&What::Feature(Panel::Transfers));
            if open {
                let shared = self.shared();
                if self.st.more.transfers.shared != shared {
                    self.st.more.transfers.shared = shared;
                    self.dirty |= topic::TIMER | topic::PILL | topic::VIEW;
                }
                self.after(Tick::Feature(Feature::Transfers, TICK_CARD), 1500);
            } else if let Some(h) = &self.to.more.transfers.handle {
                h.send(Cmd::Card(false));
            }
        }
    }

    pub fn transfers_news(&mut self, n: News) {
        match n {
            News::Now(now) => {
                self.st.more.transfers.shared = self.shared();
                self.st.more.transfers.list = now.list;
                self.st.more.transfers.qbit_error = now.qbit_error;
                for done in now.done {
                    self.transfers_announce(done);
                }
                self.dirty |= topic::PILL | topic::TIMER | topic::VIEW;
            }
            News::PickedFolder(path) => {
                let norm = norm_path(&path);
                if !norm.is_empty() && !self.st.cfg.transfers.extra.iter().any(|e| norm_path(e) == norm) {
                    self.set(|c| c.transfers.extra.push(path));
                }
            }
        }
    }

    fn transfers_announce(&mut self, f: Finished) {
        if self.quiet() || !self.st.cfg.alerts.in_pill {
            return;
        }
        // Avoid double announcement when Bar's built-in Downloads alert already handles default Downloads.
        if self.st.cfg.alerts.downloads && f.in_downloads {
            return;
        }
        let title = if self.shared() || f.name.is_empty() { tr("Download").to_string() } else { f.name };
        let body = match f.bytes {
            Some(b) if b > 0 => format!("{} · {}", tr("Finished"), crate::ui::bytes(b)),
            _ => tr("Finished").to_string(),
        };
        self.say(&title, &body);
        if let Some(target) = f.path.or(f.folder) {
            if let Some(t) = &mut self.st.toast {
                let act = Deed::Transfers(Do::Reveal(target));
                t.to = To::Feature(Goto { act: act.clone(), button: Some((tr("Show in folder"), act)) });
            }
        }
    }

    pub fn transfers_do(&mut self, d: Do, _at: At) {
        match d {
            Do::Reveal(path) => {
                if !path.is_empty() {
                    os::util::reveal(&path);
                }
            }
            Do::AddExtra => {
                let post = self.link.post(|p| Msg::Feature(FeatNews::Transfers(News::PickedFolder(p))));
                os::util::thread("transfers-pick", move || {
                    if let Some(p) = os::transfers::pick_folder() {
                        post(p);
                    }
                });
            }
            Do::RemoveExtra(i) => {
                self.set(|c| {
                    if i < c.transfers.extra.len() {
                        c.transfers.extra.remove(i);
                    }
                });
            }
            Do::SaveKey => {
                let text = self.st.draft(Field::Feature(Input::TransferKey)).to_string();
                self.transfers_submit(Input::TransferKey, &text);
            }
            Do::ForgetKey => {
                os::transfers::forget_key();
                self.to.more.transfers.key = None;
                self.st.more.transfers.has_key = false;
                self.st.more.transfers.key_memory_only = false;
                self.st.more.transfers.key_error = false;
                self.st.drafts.remove(&Field::Feature(Input::TransferKey));
                if let Some(h) = &self.to.more.transfers.handle {
                    h.send(Cmd::Config(self.st.cfg.transfers.clone(), None));
                }
                self.dirty |= topic::VIEW;
            }
        }
    }

    /// The panel is about to open.
    pub fn transfers_open(&mut self) {
        self.st.more.transfers.shared = self.shared();
        if let Some(h) = &self.to.more.transfers.handle {
            h.send(Cmd::Card(true));
        }
        self.after(Tick::Feature(Feature::Transfers, TICK_CARD), 1500);
    }

    /// Enter in one of its fields, or the button next to it.
    pub fn transfers_submit(&mut self, f: Input, text: &str) {
        if f != Input::TransferKey {
            return;
        }
        let key = text.trim();
        if key.is_empty() {
            return;
        }
        match os::transfers::save_key(key) {
            Ok(on_disk) => {
                self.to.more.transfers.key = Some(key.to_string());
                self.st.more.transfers.has_key = true;
                self.st.more.transfers.key_memory_only = !on_disk;
                self.st.more.transfers.key_error = false;
                self.st.drafts.remove(&Field::Feature(Input::TransferKey));
                if let Some(h) = &self.to.more.transfers.handle {
                    h.send(Cmd::Config(self.st.cfg.transfers.clone(), Some(key.to_string())));
                }
            }
            Err(_) => {
                self.st.more.transfers.key_error = true;
            }
        }
        self.dirty |= topic::VIEW;
    }

    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn transfers_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }

    /// The program ends.
    pub fn transfers_leave(&mut self) {
        self.transfers_stop();
    }
}
