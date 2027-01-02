//! What is seen of `spaces`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::List;
use crate::features::{Deed, Input, Panel};
use crate::spaces::{fail_label, Do, DraftRow, Progress};
use crate::state::*;
use crate::ui::*;
use bar_core::i18n::tr;
use bar_core::opening::{DeskRef, Fail, Item, OnDesk, Show, Spot, Target};
use bar_core::spaces::Space;
use bar_core::{rect, Rect};
use std::rc::Rc;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["spaces.on"];
#[cfg(test)]
pub const STAYS: &[&str] = &[];

const W: f32 = 520.0;
const H: f32 = 640.0;
const PAD: f32 = 18.0;

pub fn section(l: &mut List) {
    let on = l.ui.st.cfg.spaces.on;
    l.section(tr("Spaces"));
    l.toggle(tr("Spaces"), tr("Open a group of apps, folders and sites in their places"), on, |c| c.spaces.on ^= true);
    if on {
        let count = l.ui.st.more.spaces.spaces.list.len();
        let sub = if count == 0 { tr("No spaces yet").into() } else { tr("{} spaces").replacen("{}", &count.to_string(), 1) };
        l.button(tr("Manage spaces"), &sub, tr("Open"), Act::Open(What::Feature(Panel::Spaces)));
    }
}

/// What the search finds.
pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    if !st.cfg.spaces.on {
        return vec![];
    }
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    st.more
        .spaces
        .spaces
        .list
        .iter()
        .filter(|s| s.name.to_lowercase().contains(&q))
        .map(|s| Hit {
            title: s.name.clone(),
            sub: tr("{} items").replacen("{}", &s.items.len().to_string(), 1),
            icon: IconRef::Glyph(g::TASK_VIEW),
            act: Act::Feature(Deed::Spaces(Do::Open(s.id))),
            kind: tr("Spaces"),
            more: vec![(g::EDIT, tr("Edit"), Act::Feature(Deed::Spaces(Do::Select(s.id))))],
            score: 70,
        })
        .collect()
}

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    (W.min(ctx.w - 32.0), H.min(ctx.h - 48.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD - 2.0);
    let mut head = a.cut_top(40.0);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::CLOSE, tr("Close"), Act::Close);
    let m = &st.more.spaces;
    if m.draft.is_some() {
        ui.text(tr("New space from windows"), head, 18.0, 600, c.text);
    } else if let Some(sid) = m.selected {
        let back = head.cut_left(34.0).center(30.0, 30.0);
        ui.icon_button(back, g::BACK, tr("Back"), Act::Feature(Deed::Spaces(Do::Back)));
        let title = m.spaces.get(sid).map_or(tr("Spaces"), |s| s.name.as_str());
        ui.text(title, head, 18.0, 600, c.text);
    } else {
        let label = tr("From windows");
        let title = tr("Spaces");
        let bw = glyph_button_width(ui, label).min(head.w);
        let btn = head.cut_right(bw).center(bw, 30.0);
        ui.button(btn, Some(g::ADD), label, Kind::Normal, Act::Feature(Deed::Spaces(Do::NewFromWindows)));
        head.cut_right(6.0);
        ui.text(title, head, 18.0, 600, c.text);
    }
    a.cut_top(6.0);
    if let Some(note) = &m.notice {
        let mut nr = a.cut_top(38.0);
        ui.plate(nr, 10.0, c.card);
        nr = nr.inset(10.0, 0.0);
        ui.icon_button(nr.cut_right(26.0).center(24.0, 24.0), g::CLOSE, tr("Dismiss"), Act::Feature(Deed::Spaces(Do::DismissNotice)));
        ui.text(note, nr, 12.0, 400, c.warn);
        a.cut_top(6.0);
    }
    let h = content_height(ui, a.w);
    ui.out.body = Some((a, h + 10.0));
}

fn content_height(ui: &mut Ui, w: f32) -> f32 {
    let m = &ui.st.more.spaces;
    let mut h = 0.0;
    if let Some(prog) = &m.opening {
        h += 58.0 + prog.failed.len() as f32 * 22.0 + 10.0;
    }
    if let Some(rows) = &m.draft {
        h += 48.0 + 42.0 + rows.len() as f32 * 58.0 + 48.0;
        return h.max(200.0);
    }
    if let Some(sid) = m.selected {
        if let Some(s) = m.spaces.get(sid) {
            let input_extra = if m.editing_site == Some(sid) || m.renaming == Some(sid) || m.editing_args.is_some_and(|(x, _)| x == sid) { 46.0 } else { 0.0 };
            let add_h = wrapped_rows(ui, w, &add_labels(), true) as f32 * 36.0;
            h += 156.0 + add_h + input_extra + s.items.len() as f32 * 60.0 + 20.0;
            let _ = w;
            return h.max(220.0);
        }
    }
    if m.spaces.list.is_empty() {
        220.0
    } else {
        h + m.spaces.list.len() as f32 * 64.0
    }
}

/// The scrolled part, if `draw` declared one.
pub fn body(ui: &mut Ui) {
    let mut a = ui.p.area();
    if let Some(prog) = ui.st.more.spaces.opening.clone() {
        draw_progress(ui, &mut a, &prog);
        a.cut_top(8.0);
    }
    if let Some(rows) = ui.st.more.spaces.draft.clone() {
        draw_draft(ui, &mut a, &rows);
        return;
    }
    if let Some(sid) = ui.st.more.spaces.selected {
        if let Some(s) = ui.st.more.spaces.spaces.get(sid).cloned() {
            draw_detail(ui, &mut a, &s);
            return;
        }
    }
    draw_list(ui, &mut a);
}

fn draw_progress(ui: &mut Ui, a: &mut Rect, prog: &Progress) {
    let c = ui.c;
    let h = 52.0 + prog.failed.len() as f32 * 22.0;
    let mut card = a.cut_top(h);
    ui.plate(card, 12.0, c.card);
    card = card.inset(12.0, 8.0);
    let mut top = card.cut_top(30.0);
    if prog.active {
        let stop_lbl = tr("Stop");
        let bw = glyph_button_width(ui, stop_lbl);
        ui.button(top.cut_right(bw).center(bw, 28.0), Some(g::STOP), stop_lbl, Kind::Normal, Act::Feature(Deed::Spaces(Do::Stop)));
    }
    let msg = tr("{}: {} of {}").replacen("{}", &prog.name, 1).replacen("{}", &prog.done.to_string(), 1).replacen("{}", &prog.total.to_string(), 1);
    ui.text(&msg, top, 13.0, 600, c.text);
    for (_, name, fail) in &prog.failed {
        let line = format!("{name}: {}", fail_label(*fail));
        ui.text(&line, card.cut_top(22.0), 12.0, 400, c.warn);
    }
}

fn draw_list(ui: &mut Ui, a: &mut Rect) {
    let (st, c) = (ui.st, ui.c);
    if st.more.spaces.spaces.list.is_empty() {
        ui.empty(rect(a.x, a.y + 18.0, a.w, 180.0), g::TASK_VIEW, tr("No spaces yet"), tr("Save your open windows to reopen them together."));
        return;
    }
    let active = st.more.spaces.opening.as_ref().is_some_and(|p| p.active);
    for s in &st.more.spaces.spaces.list {
        let mut r = a.cut_top(58.0);
        a.cut_top(6.0);
        ui.plate(r, 12.0, c.card);
        r = r.inset(12.0, 0.0);
        let del = r.cut_right(30.0).center(28.0, 28.0);
        ui.icon_button(del, g::DELETE, tr("Delete"), Act::Feature(Deed::Spaces(Do::Delete(s.id))));
        let edit = r.cut_right(30.0).center(28.0, 28.0);
        ui.icon_button(edit, g::EDIT, tr("Edit"), Act::Feature(Deed::Spaces(Do::Select(s.id))));
        r.cut_right(4.0);
        let open_lbl = tr("Open");
        let bw = plain_button_width(ui, open_lbl);
        let ob = r.cut_right(bw).center(bw, 30.0);
        ui.button(ob, None, open_lbl, if active { Kind::Normal } else { Kind::Primary }, Act::Feature(Deed::Spaces(Do::Open(s.id))));
        r.cut_right(8.0);
        let sub = format!("{} · {}", tr("{} items").replacen("{}", &s.items.len().to_string(), 1), if s.desk == OnDesk::New { tr("New desktop") } else { tr("This desktop") });
        ui.text(&s.name, rect(r.x, r.y + 10.0, r.w, 20.0), 14.0, 600, c.text);
        ui.text(&sub, rect(r.x, r.y + 30.0, r.w, 18.0), 12.0, 400, c.faint);
    }
}

fn draw_draft(ui: &mut Ui, a: &mut Rect, rows: &[DraftRow]) {
    let c = ui.c;
    let field_r = a.cut_top(36.0);
    ui.field(field_r, Field::Feature(Input::SpaceName), tr("Space name"), Some(g::EDIT), 13.0);
    a.cut_top(8.0);
    ui.para(tr("Browser addresses are not exposed: add sites manually. Documents can be linked from recent files."), a.cut_top(34.0), 11.5, c.faint);
    a.cut_top(6.0);
    for (i, row) in rows.iter().enumerate() {
        let mut r = a.cut_top(52.0);
        a.cut_top(6.0);
        ui.plate(r, 11.0, c.card);
        r = r.inset(10.0, 0.0);
        let chk = r.cut_left(28.0).center(24.0, 24.0);
        ui.icon_button(chk, if row.checked { g::CHECK } else { g::ADD }, &row.item.name, Act::Feature(Deed::Spaces(Do::ToggleDraft(i)))).role = Role::Toggle(row.checked);
        r.cut_left(6.0);
        if let Some((ref doc_name, _)) = row.suggested_doc {
            let lbl = tr("Use file");
            let bw = plain_button_width(ui, lbl);
            ui.button(r.cut_right(bw).center(bw, 26.0), None, lbl, Kind::Normal, Act::Feature(Deed::Spaces(Do::UseSuggested(i)))).detail = doc_name.clone();
            r.cut_right(6.0);
        }
        let kind = target_label(&row.item.target);
        let sub = if row.host_warning {
            format!("{kind} · {}", tr("Needs command line"))
        } else if row.item.elevated {
            format!("{kind} · {}", tr("Administrator"))
        } else if let Some((ref doc_name, _)) = row.suggested_doc {
            format!("{kind} · {doc_name}")
        } else {
            kind.into()
        };
        ui.text(&row.item.name, rect(r.x, r.y + 8.0, r.w, 19.0), 13.0, 600, c.text);
        ui.text(&sub, rect(r.x, r.y + 27.0, r.w, 17.0), 11.5, 400, if row.host_warning { c.warn } else { c.faint });
    }
    let mut foot = a.cut_top(40.0);
    let save_lbl = tr("Save space");
    let sw = plain_button_width(ui, save_lbl);
    ui.button(foot.cut_right(sw).center(sw, 32.0), None, save_lbl, Kind::Primary, Act::Feature(Deed::Spaces(Do::SaveDraft)));
    foot.cut_right(8.0);
    let cancel_lbl = tr("Cancel");
    let cw = plain_button_width(ui, cancel_lbl);
    ui.button(foot.cut_right(cw).center(cw, 32.0), None, cancel_lbl, Kind::Normal, Act::Feature(Deed::Spaces(Do::CancelDraft)));
}

fn draw_detail(ui: &mut Ui, a: &mut Rect, s: &Space) {
    let (st, c) = (ui.st, ui.c);
    let m = &st.more.spaces;
    let mut top = a.cut_top(38.0);
    let open_lbl = tr("Open");
    let ow = plain_button_width(ui, open_lbl);
    ui.button(top.cut_right(ow).center(ow, 30.0), None, open_lbl, Kind::Primary, Act::Feature(Deed::Spaces(Do::Open(s.id))));
    top.cut_right(6.0);
    let ren_lbl = tr("Rename");
    let rw = glyph_button_width(ui, ren_lbl);
    ui.button(top.cut_right(rw).center(rw, 30.0), Some(g::EDIT), ren_lbl, Kind::Normal, Act::Feature(Deed::Spaces(Do::Rename(s.id))));
    a.cut_top(6.0);
    let desk_items = [
        (tr("This desktop").to_string(), s.desk == OnDesk::Here, Act::Feature(Deed::Spaces(Do::SetDesk(s.id, OnDesk::Here)))),
        (tr("New desktop").to_string(), s.desk == OnDesk::New, Act::Feature(Deed::Spaces(Do::SetDesk(s.id, OnDesk::New)))),
    ];
    ui.segments(a.cut_top(34.0), &desk_items);
    a.cut_top(6.0);

    let mv = a.cut_top(38.0);
    ui.plate(mv, 10.0, c.card);
    let mv_label = tr("Arrange already open windows");
    let label_w = (mv.w - 78.0).max(1.0);
    ui.text(mv_label, rect(mv.x + 12.0, mv.y, label_w, mv.h), 12.5, 400, c.text);
    ui.toggle(mv, 12.0, 10.0, s.move_open, mv_label, Act::Feature(Deed::Spaces(Do::ToggleMoveOpen(s.id))));
    a.cut_top(8.0);

    draw_add_buttons(ui, a, s.id);
    a.cut_top(8.0);

    if m.renaming == Some(s.id) {
        ui.field(a.cut_top(36.0), Field::Feature(Input::SpaceName), tr("Space name"), Some(g::EDIT), 13.0);
        a.cut_top(8.0);
    } else if m.editing_site == Some(s.id) {
        ui.field(a.cut_top(36.0), Field::Feature(Input::SpaceSite), "https://example.com", Some(g::GLOBE), 13.0);
        a.cut_top(8.0);
    } else if let Some((sid, _)) = m.editing_args.filter(|(sid, _)| *sid == s.id) {
        let _ = sid;
        ui.field(a.cut_top(36.0), Field::Feature(Input::SpaceArgs), tr("Optional arguments"), Some(g::CODE), 13.0);
        a.cut_top(8.0);
    }

    for it in &s.items {
        let mut r = a.cut_top(54.0);
        a.cut_top(6.0);
        ui.plate(r, 11.0, c.card);
        r = r.inset(10.0, 0.0);
        ui.icon_button(r.cut_right(28.0).center(26.0, 26.0), g::DELETE, tr("Remove"), Act::Feature(Deed::Spaces(Do::RemoveItem(s.id, it.id))));
        ui.icon_button(r.cut_right(28.0).center(26.0, 26.0), g::PLACE, tr("Capture current place"), Act::Feature(Deed::Spaces(Do::RecaptureSpot(s.id, it.id))));
        if matches!(it.target, Target::App { .. }) {
            ui.icon_button(r.cut_right(28.0).center(26.0, 26.0), g::CODE, tr("Arguments"), Act::Feature(Deed::Spaces(Do::EditArgs(s.id, it.id))));
        }
        r.cut_right(6.0);
        let glyph = target_glyph(&it.target);
        ui.p.icon(glyph, r.cut_left(22.0).center(16.0, 16.0), 16.0, c.dim);
        r.cut_left(8.0);
        let mut sub = target_label(&it.target).to_string();
        if let Some(sp) = &it.spot {
            sub = format!("{sub} · {}×{}", sp.at.w, sp.at.h);
        }
        if !it.target.args().is_empty() {
            sub = format!("{sub} · {}", tr("Arguments set"));
        }
        ui.text(&it.name, rect(r.x, r.y + 9.0, r.w, 19.0), 13.0, 600, c.text);
        ui.text(&sub, rect(r.x, r.y + 28.0, r.w, 17.0), 11.5, 400, c.faint);
    }
}

/// What `ui.button` needs so the label is not cut. A glyph takes 22, and the row is inset by 12. A plain label is inset by 16.
fn glyph_button_width(ui: &Ui, label: &str) -> f32 {
    ui.p.measure(label, 13.0, 600) + 38.0
}
fn plain_button_width(ui: &Ui, label: &str) -> f32 {
    ui.p.measure(label, 13.0, 600) + 22.0
}
fn add_labels() -> [&'static str; 4] {
    [tr("Add app"), tr("Add folder"), tr("Add file"), tr("Add site")]
}
/// How many lines the buttons take when each keeps its words.
fn wrapped_rows(ui: &Ui, width: f32, labels: &[&str], glyph: bool) -> u32 {
    let gap = 6.0;
    let mut left = width;
    let mut rows = 1u32;
    for label in labels {
        let bw = if glyph { glyph_button_width(ui, label) } else { plain_button_width(ui, label) }.min(width.max(1.0));
        if left < bw && width - left > 0.5 {
            rows += 1;
            left = width;
        }
        left = (left - bw - gap).max(0.0);
    }
    rows
}
fn draw_add_buttons(ui: &mut Ui, a: &mut Rect, id: u32) {
    let items = [
        (g::WINDOW, tr("Add app"), Act::Feature(Deed::Spaces(Do::AddApp(id)))),
        (g::FOLDER, tr("Add folder"), Act::Feature(Deed::Spaces(Do::AddFolder(id)))),
        (g::FILE, tr("Add file"), Act::Feature(Deed::Spaces(Do::AddFile(id)))),
        (g::GLOBE, tr("Add site"), Act::Feature(Deed::Spaces(Do::AddSite(id)))),
    ];
    let labels: Vec<&str> = items.iter().map(|i| i.1).collect();
    let rows = wrapped_rows(ui, a.w, &labels, true);
    let mut block = a.cut_top(rows as f32 * 36.0);
    let mut line = block.cut_top(36.0);
    let width = line.w;
    for (glyph, label, act) in items {
        let bw = glyph_button_width(ui, label).min(width.max(1.0));
        if line.w < bw && width - line.w > 0.5 {
            line = block.cut_top(36.0);
        }
        let r = line.cut_left(bw).center(bw, 30.0);
        ui.button(r, Some(glyph), label, Kind::Normal, act);
        if line.w > 0.0 {
            line.cut_left(6.0_f32.min(line.w));
        }
    }
}

fn target_glyph(t: &Target) -> char {
    match t {
        Target::App { .. } => g::WINDOW,
        Target::Profile { .. } => g::PERSON,
        Target::Folder { .. } => g::FOLDER,
        Target::File { .. } => g::FILE,
        Target::Sites { .. } => g::GLOBE,
    }
}

fn target_label(t: &Target) -> &'static str {
    match t {
        Target::App { .. } => tr("App"),
        Target::Profile { .. } => tr("Profile"),
        Target::Folder { .. } => tr("Folder"),
        Target::File { .. } => tr("File"),
        Target::Sites { .. } => tr("Site"),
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
    if !matches!(name, "spaces" | "spaces-edit" | "spaces-draft") {
        return None;
    }
    st.cfg.spaces.on = true;
    let spot = Spot { screen: "mon-1".into(), label: "Main".into(), room: [1920, 1080], scale: 1.0, at: bar_core::opening::Area::new(80, 60, 1100, 760), show: Show::Normal, desk: DeskRef::default() };
    let mut work = Space { id: 1, name: "Work".into(), desk: OnDesk::Here, move_open: true, items: vec![] };
    work.items = vec![
        Item { id: 1, target: Target::App { id: "notepad.exe".into(), args: String::new() }, name: "Notepad".into(), spot: Some(spot.clone()), mark: String::new(), elevated: false },
        Item { id: 2, target: Target::Folder { path: r"C:\Work\Notes".into() }, name: "Notes".into(), spot: Some(spot.clone()), mark: String::new(), elevated: false },
        Item { id: 3, target: Target::Sites { urls: vec!["https://example.com".into()] }, name: "example.com".into(), spot: None, mark: String::new(), elevated: false },
        Item { id: 4, target: Target::App { id: "app.exe".into(), args: "--flag".into() }, name: "Editor".into(), spot: Some(spot), mark: String::new(), elevated: false },
    ];
    let calm = Space { id: 2, name: "Reading".into(), desk: OnDesk::New, move_open: false, items: vec![work.items[2].clone()] };
    st.more.spaces.spaces.list = vec![work.clone(), calm];
    st.more.spaces.spaces.next = 2;
    match name {
        "spaces" => {
            st.more.spaces.selected = None;
            st.more.spaces.draft = None;
            st.more.spaces.opening = Some(Progress { space_id: 1, name: "Work".into(), total: 4, done: 3, failed: vec![(4, "Editor".into(), Fail::Missing)], active: false });
        }
        "spaces-edit" => {
            st.more.spaces.selected = Some(1);
            st.more.spaces.draft = None;
            st.more.spaces.editing_site = Some(1);
            st.drafts.insert(Field::Feature(Input::SpaceSite), bar_core::edit::TextBox::new("https://docs.example.com"));
        }
        "spaces-draft" => {
            st.more.spaces.selected = None;
            st.more.spaces.draft = Some(vec![
                DraftRow { item: work.items[0].clone(), checked: true, suggested_doc: Some(("report.txt".into(), r"C:\Work\report.txt".into())), host_warning: false },
                DraftRow { item: work.items[1].clone(), checked: true, suggested_doc: None, host_warning: false },
                DraftRow {
                    item: Item { id: 3, target: Target::App { id: "cmd.exe".into(), args: String::new() }, name: "Command Prompt".into(), spot: None, mark: String::new(), elevated: true },
                    checked: false,
                    suggested_doc: None,
                    host_warning: true,
                },
            ]);
            st.drafts.insert(Field::Feature(Input::SpaceName), bar_core::edit::TextBox::new("Morning"));
        }
        _ => {}
    }
    let _ = Rc::new(());
    Some(What::Feature(Panel::Spaces))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    #[test]
    fn a_screen_reader_hears_which_windows_are_chosen() {
        let easel = Easel::new();
        let (ctx, mut st) = (screen(1080.0), state());
        sample(&mut st, "spaces-draft");
        let roles = |st: &State, body: fn(&mut Ui), mine: fn(&Act) -> bool| easel.draw(st, ctx, (500.0, 900.0), body).spots.into_iter().filter(|s| mine(&s.act)).map(|s| s.role).collect::<Vec<_>>();
        assert_eq!(roles(&st, body, |a| matches!(a, Act::Feature(Deed::Spaces(Do::ToggleDraft(_))))), [Role::Toggle(true), Role::Toggle(true), Role::Toggle(false)]);
        // The list of the last session has the same boxes.
        crate::views::session::sample(&mut st, "resume");
        let resume = roles(&st, crate::views::session::body, |a| matches!(a, Act::Feature(Deed::Session(crate::session::Do::Toggle(_)))));
        assert_eq!(resume, [Role::Toggle(true), Role::Toggle(true), Role::Toggle(true), Role::Toggle(false)]);
    }
}
