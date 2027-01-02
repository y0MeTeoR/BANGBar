//! What is seen of `tiling`. Where it is called from: `views/features.rs`.
use super::settings::{keys_name, List};
use crate::features::{Deed, Feature};
use crate::state::*;
use crate::tiling::Do as TAct;
use crate::ui::*;
use bar_core::config::Hide;
use bar_core::i18n::tr;
use bar_core::tiling::{self, Layout, NewAt, TilingCfg, Why};
use std::rc::Rc;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["tiling.on", "tiling.layout", "tiling.gap", "tiling.edge_gap", "tiling.alone_full", "tiling.new_at", "tiling.drag"];
#[cfg(test)]
pub const STAYS: &[&str] = &["tiling.never", "tiling.always", "tiling.screens", "tiling.keys"];

fn act(d: TAct) -> Act {
    Act::Feature(Deed::Tiling(d))
}

fn layout_name(l: Layout) -> &'static str {
    match l {
        Layout::Spiral => tr("Spiral"),
        Layout::Columns => tr("Columns"),
        Layout::Grid => tr("Grid"),
        Layout::Main => tr("One big"),
    }
}

fn action_name(d: tiling::Do) -> &'static str {
    match d {
        tiling::Do::Swap(tiling::Side::Left) => tr("Swap left"),
        tiling::Do::Swap(tiling::Side::Up) => tr("Swap up"),
        tiling::Do::Swap(tiling::Side::Right) => tr("Swap right"),
        tiling::Do::Swap(tiling::Side::Down) => tr("Swap down"),
        tiling::Do::First => tr("Move to main place"),
        tiling::Do::Grow => tr("Make larger"),
        tiling::Do::Shrink => tr("Make smaller"),
        tiling::Do::Even => tr("Equal shares"),
        tiling::Do::Float => tr("Float or tile"),
        tiling::Do::Next => tr("Next layout"),
        tiling::Do::Pause => tr("Pause or resume"),
    }
}

fn why_name(w: Why) -> &'static str {
    match w {
        Why::Never => tr("Never tiled"),
        Why::Dialog => tr("Dialog or small window"),
        Why::Fixed => tr("Fixed size"),
        Why::Topmost => tr("Always on top"),
        Why::Elevated => tr("Administrator"),
        Why::NoRoom => tr("Not enough room"),
        Why::Refuses => tr("Refuses to move"),
        Why::Unsettled => tr("Did not settle in time"),
        Why::Chosen => tr("Floating"),
    }
}

pub fn section(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg.tiling;
    let now = &st.more.tiling.now;

    l.section(tr("Window tiling"));
    let sub = if st.cfg.bar.hide == Hide::Covered || !st.cfg.bar.reserve_space {
        tr("With an auto-hiding bar or without reserved space, windows reach the screen edge")
    } else {
        tr("Arranges open windows automatically and puts them back when switched off")
    };
    l.toggle(tr("Tile windows automatically"), sub, cfg.on, |c| c.tiling.on ^= true);
    if !cfg.on {
        return;
    }

    if now.no_backup {
        l.note(tr("Could not save the original window positions, so tiling did not start"));
    }
    if now.other {
        l.note(tr("Another copy of Bar is already tiling windows"));
    }
    if now.fancy {
        l.note(tr("PowerToys FancyZones is running. Both tools may try to move the same windows"));
    }
    if now.paused {
        l.button(tr("Tiling is paused"), tr("Shortcuts stay released until resumed"), tr("Resume"), act(TAct::Pause));
    } else if l.ui.st.more.spaces.opening.as_ref().is_some_and(|p| p.active) {
        // A painted line is invisible to UI Automation. A text spot is what a screen reader finds.
        l.alert(tr("Tiling is paused while this space opens"));
    } else if now.held {
        l.note(tr("Paused while a game, the lock screen or a display change is active"));
    }

    let layouts: Vec<(String, bool, Act)> = Layout::ALL.into_iter().map(|lay| (layout_name(lay).to_string(), cfg.layout == lay, Act::Set(Rc::new(move |c| c.tiling.layout = lay)))).collect();
    l.choose(tr("Layout"), "", &layouts);

    let gap_items = [("−".to_string(), false, act(TAct::StepGap(-2))), (format!("{} px", cfg.gap), true, Act::None), ("+".to_string(), false, act(TAct::StepGap(2)))];
    l.choose(tr("Gap between windows"), "", &gap_items);

    let edge_items = [("−".to_string(), false, act(TAct::StepEdge(-2))), (format!("{} px", cfg.edge_gap), true, Act::None), ("+".to_string(), false, act(TAct::StepEdge(2)))];
    l.choose(tr("Edge gap"), "", &edge_items);

    l.toggle(tr("No gap for a single window"), "", cfg.alone_full, |c| c.tiling.alone_full ^= true);
    let new_at = [
        (tr("After active").to_string(), cfg.new_at == NewAt::After, Act::Set(Rc::new(|c| c.tiling.new_at = NewAt::After))),
        (tr("At the end").to_string(), cfg.new_at == NewAt::End, Act::Set(Rc::new(|c| c.tiling.new_at = NewAt::End))),
    ];
    l.choose(tr("New windows"), "", &new_at);
    l.toggle(tr("Drag windows to swap"), tr("Hold Ctrl when dropping to leave a window floating"), cfg.drag, |c| c.tiling.drag ^= true);

    l.button(tr("Windows Snap"), tr("Snapped windows stay floating. Adjust Windows Snap in Windows settings"), tr("Open settings"), act(TAct::OpenMultitasking));

    if st.more.tiling.screens.len() > 1 || !cfg.screens.is_empty() {
        l.section(tr("Per screen"));
        for (key, label) in &st.more.tiling.screens {
            let entry = cfg.screens.get(key);
            let enabled = entry.and_then(|e| e.on).unwrap_or(true);
            l.switch(label, if enabled { tr("Tiled") } else { tr("Left free") }, enabled, act(TAct::ToggleScreen(key.clone())));
            if enabled {
                let chosen = entry.and_then(|e| e.layout);
                let mut opts = vec![(tr("Default").to_string(), chosen.is_none(), act(TAct::ScreenLayout(key.clone(), None)))];
                for lay in Layout::ALL {
                    opts.push((layout_name(lay).to_string(), chosen == Some(lay), act(TAct::ScreenLayout(key.clone(), Some(lay)))));
                }
                l.choose(&format!("{} — {}", label, tr("Layout")), "", &opts);
            }
        }
    }

    l.section(tr("Tiling shortcuts"));
    l.note(tr("Active only while tiling is on. Ctrl+Alt with a typing key is refused for AltGr keyboards"));
    for d in tiling::Do::ALL {
        let catching = st.catch_for == Some((Feature::Tiling, d.index()));
        let cur = cfg.hotkey(d);
        let label = if catching { tr("Press the keys…").to_string() } else { cur.map_or_else(|| tr("Off").to_string(), keys_name) };
        let sub = if catching && st.catching == Some(true) {
            tr("These keys cannot be used")
        } else if now.taken.contains(&d) {
            tr("Already used by another program")
        } else if cur.is_none() {
            tr("Click to choose a shortcut")
        } else {
            ""
        };
        let w_btn = l.ui.p.measure(&label, 13.0, 600) + 28.0;
        let icon_w = 34.0;
        if let Some(q) = l.row(action_name(d), sub, w_btn + icon_w + 6.0) {
            let icon_r = bar_core::rect(q.right() - icon_w, q.cy() - 16.0, icon_w, 32.0);
            let btn_r = bar_core::rect(icon_r.x - 6.0 - w_btn, q.cy() - 16.0, w_btn, 32.0);
            l.ui.button(btn_r, None, &label, Kind::Normal, Act::CatchFor(Feature::Tiling, d.index())).detail = action_name(d).into();
            if cfg.keys.contains_key(d.name()) {
                l.ui.icon_button(icon_r, g::RESTART, tr("Restore default shortcut"), act(TAct::ResetKey(d))).detail = action_name(d).into();
            } else {
                l.ui.icon_button(icon_r, g::CLOSE, tr("Disable this shortcut"), act(TAct::ClearKey(d))).detail = action_name(d).into();
            }
        }
    }

    if !cfg.never.is_empty() {
        l.section(tr("Never tiled apps"));
        for app in &cfg.never {
            l.button(&st.app_name(app), "", tr("Remove"), act(TAct::ToggleNever(app.clone())));
        }
    }
    if !cfg.always.is_empty() {
        l.section(tr("Always tiled apps"));
        for app in &cfg.always {
            l.button(&st.app_name(app), "", tr("Remove"), act(TAct::ToggleAlways(app.clone())));
        }
    }

    if !now.free.is_empty() {
        l.section(tr("Windows left free"));
        for &(hwnd, why) in &now.free {
            let title = st
                .wins
                .iter()
                .find(|w| w.hwnd == hwnd)
                .map(|w| if !w.title.is_empty() { w.title.clone() } else { st.app_name(st.owner.get(&hwnd).map_or("", String::as_str)) })
                .unwrap_or_else(|| format!("0x{hwnd:x}"));
            l.note(&format!("{title} — {}", why_name(why)));
        }
    }
}

/// What the search finds.
pub fn hits(_st: &State, query: &str) -> Vec<Hit> {
    let q = query.trim().to_ascii_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let words = ["tile", "tiling", "rangement", "fenêtre", "window", "spiral", "spirale", "grid", "grille", "fancyzones"];
    if words.iter().any(|w| w.contains(&q) || q.contains(w)) {
        vec![Hit {
            icon: IconRef::Glyph(g::WINDOW),
            title: tr("Window tiling").into(),
            sub: tr("Apps and windows").into(),
            act: Act::Open(What::Settings(Page::Apps)),
            kind: tr("Settings"),
            more: vec![],
            score: 80,
        }]
    } else {
        vec![]
    }
}

/// Examples for `--render`.
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    match name {
        "tiling" => {
            st.cfg.tiling = TilingCfg {
                on: true,
                layout: Layout::Spiral,
                gap: 8,
                edge_gap: 8,
                alone_full: true,
                new_at: NewAt::After,
                drag: true,
                never: vec!["calc.exe".into()],
                always: vec![],
                screens: Default::default(),
                keys: Default::default(),
            };
            st.more.tiling.screens = vec![("screen-1".into(), "Monitor 1".into()), ("screen-2".into(), "Monitor 2".into())];
            st.more.tiling.now.fancy = true;
            st.more.tiling.now.taken = vec![tiling::Do::Next];
            st.more.tiling.now.free = vec![(0x1234, Why::Elevated), (0x5678, Why::Fixed)];
            Some(What::Settings(Page::Apps))
        }
        "tiling-off" => {
            st.cfg.tiling.on = false;
            Some(What::Settings(Page::Apps))
        }
        _ => None,
    }
}
