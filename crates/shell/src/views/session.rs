//! What is seen of `session`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::List;
use crate::features::{Deed, Panel};
use crate::session::{Do, ResumeProgress};
use crate::spaces::fail_label;
use crate::state::*;
use crate::ui::*;
use bar_core::i18n::tr;
use bar_core::opening::{Item, Target};
use bar_core::session::Session;
use bar_core::{rect, Rect};
use std::rc::Rc;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["session.on"];
#[cfg(test)]
pub const STAYS: &[&str] = &["session.never"];

const W: f32 = 460.0;
const H: f32 = 480.0;
const PAD: f32 = 18.0;

pub fn section(l: &mut List) {
    let on = l.ui.st.cfg.session.on;
    l.section(tr("Session"));
    l.toggle(tr("Offer to reopen my apps after a restart"), tr("Reopens apps, not documents or unsaved work."), on, |c| c.session.on ^= true);
    if on {
        if l.ui.st.more.session.can_resume() {
            let count = l.ui.st.more.session.last.as_ref().map_or(0, |s| s.items.len());
            let sub = tr("{} apps saved").replacen("{}", &count.to_string(), 1);
            l.button(tr("Open my apps again"), &sub, tr("Choose"), Act::Feature(Deed::Session(Do::OpenPanel)));
        }
        for app in l.ui.st.cfg.session.never.clone() {
            let k = app.clone();
            let title = l.ui.st.app_name(&app);
            l.button(&title, tr("Never proposed"), tr("Show again"), Act::Set(Rc::new(move |c| c.session.never.retain(|x| x != &k))));
        }
    }
}

/// What the search finds.
pub fn hits(_st: &State, _query: &str) -> Vec<Hit> {
    vec![]
}

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    (W.min(ctx.w - 32.0), H.min(ctx.h - 48.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD - 2.0);
    let mut head = a.cut_top(40.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    ui.text(tr("Open again"), head, 18.0, 600, c.text);
    ui.para(tr("Reopens apps, not documents or unsaved work."), a.cut_top(26.0), 12.0, c.faint);
    a.cut_top(6.0);
    let rows = st.more.session.rows.len();
    let prog_h = st.more.session.progress.as_ref().map_or(0.0, |p| 58.0 + p.failed.len() as f32 * 22.0);
    let h = prog_h + if rows == 0 { 160.0 } else { rows as f32 * 56.0 + 48.0 };
    ui.out.body = Some((a, h + 10.0));
}

/// The scrolled part, if `draw` declared one.
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if let Some(prog) = st.more.session.progress.clone() {
        draw_progress(ui, &mut a, &prog);
        a.cut_top(8.0);
    }
    if st.more.session.rows.is_empty() {
        ui.empty(rect(a.x, a.y + 10.0, a.w, 140.0), g::RESTART, tr("Nothing to reopen"), tr("Everything from the last session is already open."));
        return;
    }
    let mut selected = 0usize;
    for (i, (it, checked)) in st.more.session.rows.iter().enumerate() {
        if *checked {
            selected += 1;
        }
        let mut r = a.cut_top(50.0);
        a.cut_top(6.0);
        ui.plate(r, 11.0, c.card);
        r = r.inset(10.0, 0.0);
        let chk = r.cut_left(28.0).center(24.0, 24.0);
        ui.icon_button(chk, if *checked { g::CHECK } else { g::ADD }, &it.name, Act::Feature(Deed::Session(Do::Toggle(i)))).role = Role::Toggle(*checked);
        r.cut_left(6.0);
        if matches!(it.target, Target::App { .. } | Target::Profile { .. }) {
            let never_lbl = tr("Never");
            let nw = plain_button_width(ui, never_lbl);
            ui.button(r.cut_right(nw).center(nw, 26.0), None, never_lbl, Kind::Normal, Act::Feature(Deed::Session(Do::Never(i))));
            r.cut_right(6.0);
        }
        let sub = match (&it.target, it.elevated) {
            (Target::Folder { .. }, _) => tr("Folder"),
            (_, true) => tr("Administrator"),
            (Target::Profile { .. }, false) => tr("Profile"),
            _ => tr("App"),
        };
        ui.text(&it.name, rect(r.x, r.y + 7.0, r.w, 19.0), 13.0, 600, c.text);
        ui.text(sub, rect(r.x, r.y + 26.0, r.w, 16.0), 11.5, 400, if it.elevated { c.warn } else { c.faint });
    }
    let mut foot = a.cut_top(42.0);
    let label = tr("Reopen ({})").replacen("{}", &selected.to_string(), 1);
    let bw = plain_button_width(ui, &label);
    ui.button(foot.cut_right(bw).center(bw, 32.0), None, &label, if selected > 0 { Kind::Primary } else { Kind::Normal }, Act::Feature(Deed::Session(Do::ReopenSelected)));
    foot.cut_right(8.0);
    let close_lbl = tr("Not now");
    let cw = plain_button_width(ui, close_lbl);
    ui.button(foot.cut_right(cw).center(cw, 32.0), None, close_lbl, Kind::Normal, Act::Feature(Deed::Session(Do::Dismiss)));
}

fn plain_button_width(ui: &Ui, label: &str) -> f32 {
    ui.p.measure(label, 13.0, 600) + 22.0
}

fn draw_progress(ui: &mut Ui, a: &mut Rect, prog: &ResumeProgress) {
    let c = ui.c;
    let mut card = a.cut_top(50.0 + prog.failed.len() as f32 * 22.0);
    ui.plate(card, 12.0, c.card);
    card = card.inset(12.0, 8.0);
    let mut top = card.cut_top(28.0);
    if prog.active {
        let stop_lbl = tr("Stop");
        let bw = ui.p.measure(stop_lbl, 13.0, 600) + 38.0;
        ui.button(top.cut_right(bw).center(bw, 26.0), Some(g::STOP), stop_lbl, Kind::Normal, Act::Feature(Deed::Session(Do::Stop)));
    }
    let msg = tr("Reopened {} of {}").replacen("{}", &prog.done.to_string(), 1).replacen("{}", &prog.total.to_string(), 1);
    ui.text(&msg, top, 13.0, 600, c.text);
    for (_, name, fail) in &prog.failed {
        ui.text(&format!("{name}: {}", fail_label(*fail)), card.cut_top(22.0), 12.0, 400, c.warn);
    }
}

/// Whether it has something for the pill while nothing has just happened.
pub fn in_pill(_st: &State) -> bool {
    false
}
/// What the pill says aloud, and what a click on it does.
pub fn pill_act(_st: &State) -> (String, Act) {
    (String::new(), Act::None)
}
/// In the pill of a bar that lies, and on an upright one.
pub fn pill(_f: &mut Flow, _st: &State) {}
pub fn pill_upright(_f: &mut Flow, _st: &State) {}

/// An example for `--render`.
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    if name != "resume" {
        return None;
    }
    st.cfg.session.on = true;
    let rows = vec![
        (Item { id: 1, target: Target::App { id: "notepad.exe".into(), args: String::new() }, name: "Notepad".into(), spot: None, mark: String::new(), elevated: false }, true),
        (Item { id: 2, target: Target::Folder { path: r"C:\Work\Docs".into() }, name: "Docs".into(), spot: None, mark: String::new(), elevated: false }, true),
        (Item { id: 3, target: Target::Profile { app: "chrome.P2".into(), program: "chrome.exe".into(), args: vec![] }, name: "Work".into(), spot: None, mark: String::new(), elevated: false }, true),
        (Item { id: 4, target: Target::App { id: "admin.exe".into(), args: String::new() }, name: "Admin Tool".into(), spot: None, mark: String::new(), elevated: true }, false),
    ];
    st.more.session.last = Some(Session { key: "k1".into(), salt: String::new(), at: 1000, lived: 3600, items: rows.iter().map(|(i, _)| i.clone()).collect(), ..Default::default() });
    st.more.session.rows = rows;
    Some(What::Feature(Panel::Resume))
}
