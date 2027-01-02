//! What the program does for `tiling`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::App;
use crate::features::{Moment, Services};
use crate::jobs::Msg;
use crate::state::*;
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;
use bar_core::tiling::{self, Layout, ScreenTiling, TilingCfg};
use bar_platform as os;
use std::time::Duration;

/// What can be clicked in the tiling settings or menus.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    ToggleNever(String),
    ToggleAlways(String),
    FloatApp(String),
    ToggleScreen(String),
    ScreenLayout(String, Option<Layout>),
    StepGap(i8),
    StepEdge(i8),
    ResetKey(tiling::Do),
    ClearKey(tiling::Do),
    Pause,
    OpenMultitasking,
}

/// What the tiling thread reports back.
pub enum News {
    Update(os::tiling::Now),
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub now: os::tiling::Now,
    /// `(screen_key, display_label)` for per-screen controls.
    pub screens: Vec<(String, String)>,
}

/// What runs, and is only there while tiling is switched on.
#[derive(Default)]
pub struct Service {
    handle: Option<os::tiling::Handle>,
    hold_vis: bool,
    hold_disp: bool,
    hold_end: bool,
}

/// Restores any windows left behind by a crashed copy of Bar.
pub fn mend() {
    os::tiling::restore_left();
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn tiling_start(&mut self) {
        self.tiling_refresh_screens();
        if self.st.cfg.tiling.on {
            self.tile_start();
        }
    }

    /// The settings are others than `was`.
    pub fn tiling_changed(&mut self, was: &Config) {
        if was.tiling == self.st.cfg.tiling {
            return;
        }
        self.tiling_refresh_screens();
        if !self.st.cfg.tiling.on {
            self.tile_stop();
            return;
        }
        if let Some(h) = &self.to.more.tiling.handle {
            h.send(os::tiling::Cmd::Config(self.st.cfg.tiling.clone()));
            h.send(os::tiling::Cmd::Look(self.tile_pairs()));
        } else {
            self.tile_start();
        }
    }

    pub fn tiling_moment(&mut self, m: Moment) {
        if self.to.more.tiling.handle.is_none() {
            if m == Moment::Settled && self.st.cfg.tiling.on {
                self.tiling_refresh_screens();
            }
            return;
        }
        match m {
            Moment::Windows => {
                if let Some(h) = &self.to.more.tiling.handle {
                    h.send(os::tiling::Cmd::Look(self.tile_pairs()));
                }
            }
            Moment::Look => self.tile_sync_hold(),
            Moment::Display => {
                self.to.more.tiling.hold_disp = true;
                self.tile_sync_hold();
            }
            Moment::Settled | Moment::Resumed => {
                self.to.more.tiling.hold_disp = false;
                self.tiling_refresh_screens();
                if let Some(h) = &self.to.more.tiling.handle {
                    h.send(os::tiling::Cmd::Screens);
                }
                self.tile_sync_hold();
            }
            Moment::Visible(on) => {
                self.to.more.tiling.hold_vis = !on;
                self.tile_sync_hold();
            }
            Moment::Ending => {
                self.to.more.tiling.hold_end = true;
                self.tile_sync_hold();
            }
            Moment::Stayed => {
                self.to.more.tiling.hold_end = false;
                self.tile_sync_hold();
            }
            Moment::Minute | Moment::Net | Moment::InUse => {}
        }
    }

    pub fn tiling_tick(&mut self, _n: u8) {}

    pub fn tiling_news(&mut self, n: News) {
        match n {
            News::Update(now) => {
                self.st.more.tiling.now = now;
                self.dirty |= crate::views::topic::VIEW;
            }
        }
    }

    pub fn tiling_do(&mut self, d: Do, at: At) {
        match d {
            Do::ToggleNever(id) => {
                self.set(|c| {
                    if TilingCfg::app_in(&c.tiling.never, &id) {
                        c.tiling.never.retain(|x| !x.eq_ignore_ascii_case(&id) && !TilingCfg::app_in(std::slice::from_ref(x), &id));
                    } else {
                        c.tiling.always.retain(|x| !x.eq_ignore_ascii_case(&id));
                        c.tiling.never.push(id);
                    }
                });
            }
            Do::ToggleAlways(id) => {
                self.set(|c| {
                    if TilingCfg::app_in(&c.tiling.always, &id) {
                        c.tiling.always.retain(|x| !x.eq_ignore_ascii_case(&id));
                    } else {
                        c.tiling.never.retain(|x| !x.eq_ignore_ascii_case(&id));
                        c.tiling.always.push(id);
                    }
                });
            }
            Do::FloatApp(id) => {
                let wins: Vec<isize> = self.st.windows_on(&id, at.monitor).into_iter().map(|w| w.hwnd).collect();
                if let Some(h) = &self.to.more.tiling.handle {
                    for w in wins {
                        h.send(os::tiling::Cmd::Float(w));
                    }
                }
            }
            Do::ToggleScreen(key) => {
                self.set(|c| {
                    let entry = c.tiling.screens.entry(key).or_insert_with(ScreenTiling::default);
                    entry.on = match entry.on {
                        Some(false) => None,
                        _ => Some(false),
                    };
                });
            }
            Do::ScreenLayout(key, layout) => {
                self.set(|c| {
                    let entry = c.tiling.screens.entry(key).or_insert_with(ScreenTiling::default);
                    entry.layout = layout;
                });
            }
            Do::StepGap(delta) => {
                self.set(|c| c.tiling.gap = (c.tiling.gap + delta as i32).clamp(TilingCfg::GAP_MIN, TilingCfg::GAP_MAX));
            }
            Do::StepEdge(delta) => {
                self.set(|c| c.tiling.edge_gap = (c.tiling.edge_gap + delta as i32).clamp(TilingCfg::GAP_MIN, TilingCfg::GAP_MAX));
            }
            Do::ResetKey(action) => {
                self.set(|c| {
                    c.tiling.keys.remove(action.name());
                });
            }
            Do::ClearKey(action) => {
                self.set(|c| {
                    c.tiling.keys.insert(action.name().into(), String::new());
                });
            }
            Do::Pause => {
                if let Some(h) = &self.to.more.tiling.handle {
                    h.send(os::tiling::Cmd::Do(tiling::Do::Pause));
                }
            }
            Do::OpenMultitasking => {
                os::util::open("ms-settings:multitasking");
            }
        }
    }

    /// Floats a window before Bar snaps it manually via the app menu.
    pub fn tiling_float(&mut self, hwnd: isize) {
        if let Some(h) = &self.to.more.tiling.handle {
            h.send(os::tiling::Cmd::Float(hwnd));
        }
    }

    pub fn tiling_submit(&mut self, _f: Input, _text: &str) {}

    /// The user pressed a shortcut while choosing one for action index `n`.
    pub fn tiling_key(&mut self, n: u8, h: Hotkey) -> bool {
        let Some(action) = tiling::Do::from_index(n) else { return false };
        if !tiling::usable(h) {
            return false;
        }
        // Refuse collision with Bar's quick search shortcut (the hook consumes it first).
        if self.st.cfg.spotlight.on && self.st.cfg.spotlight.hotkey(os::keyboard::ids().len()) == Some(h) {
            return false;
        }
        // Refuse collision with another tiling shortcut.
        if tiling::Do::ALL.into_iter().any(|other| other != action && self.st.cfg.tiling.hotkey(other) == Some(h)) {
            return false;
        }
        self.set(|c| {
            c.tiling.keys.insert(action.name().into(), h.to_string());
        });
        true
    }

    /// The program ends: stop tiling and restore untouched windows before the bar releases its screen room.
    pub fn tiling_leave(&mut self) {
        self.tile_stop();
    }

    fn tile_start(&mut self) {
        if self.run.trial || self.run.hands_off || self.to.more.tiling.handle.is_some() {
            return;
        }
        let post = self.link.post(|n| Msg::Feature(crate::features::News::Tiling(News::Update(n))));
        let handle = os::tiling::start(self.st.cfg.tiling.clone(), move |n| post(n));
        if let Some(ref h) = handle {
            // First, so that it does not touch what must be left alone now.
            h.send(os::tiling::Cmd::Hold(should_hold(self.game, &self.to.more)));
            h.send(os::tiling::Cmd::Look(self.tile_pairs()));
        }
        self.to.more.tiling.handle = handle;
    }

    fn tile_stop(&mut self) {
        if let Some(h) = self.to.more.tiling.handle.take() {
            h.stop(Duration::from_secs(1));
        }
        self.st.more.tiling.now = os::tiling::Now::default();
        self.dirty |= crate::views::topic::VIEW;
    }

    /// Also when a space or the last session begins or ends to move windows.
    pub fn tile_sync_hold(&self) {
        if let Some(h) = &self.to.more.tiling.handle {
            h.send(os::tiling::Cmd::Hold(should_hold(self.game, &self.to.more)));
        }
    }

    fn tile_pairs(&self) -> Vec<(isize, String)> {
        self.st
            .wins
            .iter()
            .filter_map(|w| {
                let app = self.st.owner.get(&w.hwnd).cloned().unwrap_or_else(|| w.exe.clone());
                (!app.is_empty()).then_some((w.hwnd, app))
            })
            .collect()
    }

    fn tiling_refresh_screens(&mut self) {
        let list: Vec<(String, String)> = os::opening::screens()
            .into_iter()
            .enumerate()
            .map(|(i, s)| {
                let label = if s.label.is_empty() { format!("Display {}", i + 1) } else { s.label };
                (s.key, label)
            })
            .collect();
        if self.st.more.tiling.screens != list {
            self.st.more.tiling.screens = list;
            self.dirty |= crate::views::topic::VIEW;
        }
    }
}

/// Each reason to leave the windows alone counts by itself: the end of one does not end another.
fn should_hold(game: bool, all: &Services) -> bool {
    let s = &all.tiling;
    game || s.hold_vis || s.hold_disp || s.hold_end || all.spaces.opens.moving() || all.session.opens.moving()
}

#[cfg(test)]
mod tests {
    use super::*;
    use bar_platform::opening::Said;
    #[test]
    fn it_leaves_windows_alone_while_a_space_or_the_last_session_opens() {
        let mut all = Services::default();
        assert!(!should_hold(false, &all));
        all.spaces.opens.begin();
        assert!(should_hold(false, &all));
        // A program is late: it is tiled meanwhile.
        all.spaces.opens.heard(&Said::Moving(false));
        assert!(!should_hold(false, &all));
        all.spaces.opens.heard(&Said::Moving(true));
        assert!(should_hold(false, &all));
        // The other one still moves windows, or the screen is off.
        all.session.opens.begin();
        all.spaces.opens.heard(&Said::Over { start_desk: true });
        assert!(should_hold(false, &all));
        all.tiling.hold_vis = true;
        all.session.opens.heard(&Said::Over { start_desk: true });
        assert!(should_hold(false, &all));
        all.tiling.hold_vis = false;
        assert!(!should_hold(false, &all) && should_hold(true, &all));
    }
    #[test]
    fn stopping_ends_only_when_the_last_window_stands() {
        let mut all = Services::default();
        all.spaces.opens.begin();
        all.spaces.opens.stop();
        assert!(should_hold(false, &all) && all.spaces.opens.busy());
        all.spaces.opens.heard(&Said::Failed(1, bar_core::opening::Fail::Stopped));
        assert!(should_hold(false, &all));
        all.spaces.opens.heard(&Said::Over { start_desk: true });
        assert!(!should_hold(false, &all) && !all.spaces.opens.busy());
    }
}
