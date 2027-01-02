//! What is seen of `notebooks`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::List;
use crate::features::Panel;
use crate::notebooks::{Data, Do, PasteError};
use crate::state::*;
use crate::ui::*;
use bar_compose::painter::Shared;
use bar_compose::reading::starts_rtl;
use bar_core::edit::TextBox;
use bar_core::i18n::{pair, tr};
use bar_core::notebooks::{self, Format, Item, Library, Sort, Trouble};
use bar_core::{rect, Rect};

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["notebooks.on", "notebooks.in_search"];
#[cfg(test)]
pub const STAYS: &[&str] = &[];

const MAX_W: f32 = 900.0;
const MAX_H: f32 = 640.0;
const BOOKS_W: f32 = 214.0;
const NOTES_W: f32 = 252.0;
const NARROW_LIMIT: f32 = 600.0;
const EDITOR_PAD_X: f32 = 14.0;
const EDITOR_PAD_Y: f32 = 10.0;
const EDITOR_FONT: f32 = 14.0;
const CHECK_GUTTER: f32 = 28.0;
const HEIGHT_BUCKET: f32 = 200.0;

pub fn section(l: &mut List) {
    let cfg = l.ui.st.cfg.clone();
    l.section(tr("Notebooks"));
    l.toggle(tr("Notebooks"), tr("Stored as plain files in your Bar folder; not encrypted"), cfg.notebooks.on, |c| c.notebooks.on ^= true);
    if cfg.notebooks.on {
        l.toggle(tr("Find notes in Bar search"), tr("Search note titles and text from Start and quick search"), cfg.notebooks.in_search, |c| c.notebooks.in_search ^= true);
    }
}

/// What the search finds: command "Notebooks" plus up to 5 note hits when `in_search` and apps source are enabled.
pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    if !st.cfg.notebooks.on {
        return vec![];
    }
    let mut out = vec![];
    let wanted = st.sources();
    if wanted.settings {
        if let Some(s) = bar_core::search::score(query, tr("Notebooks")).max(bar_core::search::score(query, "Notebooks")) {
            out.push(Hit {
                title: tr("Notebooks").into(),
                sub: bar_core::APP.into(),
                icon: IconRef::Glyph(g::TEXT),
                act: Act::Open(What::Feature(Panel::Notebooks)),
                kind: tr("Command"),
                more: vec![],
                score: s - 30,
            });
        }
    }
    if wanted.apps && st.cfg.notebooks.in_search && query.trim().chars().count() >= 2 {
        if let Some(data) = &st.more.notebooks.data {
            for f in data.lib.search(query, 5) {
                let book = data.lib.book(f.book).map(|b| b.name.as_str()).unwrap_or("");
                let sub = if f.excerpt.is_empty() {
                    book.to_string()
                } else if book.is_empty() {
                    f.excerpt
                } else {
                    format!("{book} · {}", f.excerpt)
                };
                let title = if f.title.is_empty() { tr("Untitled note").into() } else { f.title };
                out.push(Hit { title, sub, icon: IconRef::Glyph(g::TEXT), act: Act::Feature(crate::features::Deed::Notebooks(Do::SelectNote(f.id))), kind: tr("Note"), more: vec![], score: f.score });
            }
        }
    }
    out
}

pub fn size(_st: &State, ctx: Ctx) -> (f32, f32) {
    let w = MAX_W.min(ctx.w - 32.0).max(320.0);
    let h = MAX_H.min(ctx.h - 90.0).max(280.0);
    (w, h)
}

fn act(d: Do) -> Act {
    Act::Feature(crate::features::Deed::Notebooks(d))
}

fn sort_label(s: Sort) -> &'static str {
    match s {
        Sort::Changed => tr("Changed"),
        Sort::Created => tr("Created"),
        Sort::Title => tr("Title"),
    }
}

fn trouble_text(t: &Trouble) -> &'static str {
    match t {
        Trouble::SetAside(_) => tr("A damaged note file was moved aside"),
        Trouble::Busy(_) => tr("A note file could not be read"),
        Trouble::Newer(_) => tr("A note comes from a newer version (read-only)"),
        Trouble::Recovered(_) => tr("A note was recovered after an interruption"),
    }
}

/// Computes the vertical layout geometry of every line inside `data.doc` and rounds total height up to `HEIGHT_BUCKET`.
fn measure_total_height(data: &Data, sh: &Shared, body_w: f32) -> f32 {
    let inner_w = (body_w - EDITOR_PAD_X * 2.0).max(40.0);
    let mut y = EDITOR_PAD_Y;
    for i in 0..data.doc.lines().len() {
        let shown = data.doc.shown_line(i);
        let (has_check, text) = match notebooks::check(&shown) {
            Some((_, rest)) => (true, rest),
            None => (false, shown.as_ref()),
        };
        let tw = if has_check { (inner_w - CHECK_GUTTER).max(24.0) } else { inner_w };
        let rtl = if text.is_empty() { starts_rtl(&shown) } else { starts_rtl(text) };
        y += data.line_height(sh, text, tw, EDITOR_FONT, rtl) + 2.0;
    }
    let raw = y + EDITOR_PAD_Y + 40.0;
    (raw / HEIGHT_BUCKET).ceil() * HEIGHT_BUCKET
}

/// Maps a local `(lx, ly)` point inside the editor body to a document `Pos`.
pub fn hit_pos(data: &Data, sh: &Shared, lx: f32, ly: f32, body_w: f32, size: f32) -> notebooks::Pos {
    let inner_w = (body_w - EDITOR_PAD_X * 2.0).max(40.0);
    let mut y = EDITOR_PAD_Y;
    let lines = data.doc.lines();
    let last = lines.len().saturating_sub(1);
    for i in 0..lines.len() {
        let shown = data.doc.shown_line(i);
        let (has_check, text, offset) = match notebooks::check(&shown) {
            Some((_, rest)) => (true, rest, 6usize),
            None => (false, shown.as_ref(), 0usize),
        };
        let tw = if has_check { (inner_w - CHECK_GUTTER).max(24.0) } else { inner_w };
        let rtl = if text.is_empty() { starts_rtl(&shown) } else { starts_rtl(text) };
        let h = data.line_height(sh, text, tw, size, rtl);
        let is_last = i == last;
        if ly < y + h + 2.0 || is_last {
            let text_x = if has_check && !rtl { EDITOR_PAD_X + CHECK_GUTTER } else { EDITOR_PAD_X };
            let local_x = (lx - text_x).clamp(0.0, tw);
            let local_y = (ly - y).max(0.0);
            let col = sh.paragraph(text, size, tw, rtl).map_or(0, |p| p.at(local_x, local_y));
            return notebooks::Pos { line: i, col: offset + col };
        }
        y += h + 2.0;
    }
    notebooks::Pos::default()
}

pub fn draw(ui: &mut Ui) {
    let c = ui.c;
    let a = ui.p.area();
    let Some(data) = ui.st.more.notebooks.data.as_deref() else {
        let mut head = a.inset(18.0, 14.0).cut_top(34.0);
        ui.icon_button(head.cut_right(32.0), g::CLOSE, tr("Close"), Act::Close);
        ui.text(tr("Notebooks"), head, 18.0, 600, c.text);
        ui.empty(a, g::TEXT, tr("Notebooks are turned off"), tr("Turn them on in Settings"));
        return;
    };

    if !data.loaded {
        let mut head = a.inset(18.0, 14.0).cut_top(34.0);
        ui.icon_button(head.cut_right(32.0), g::CLOSE, tr("Close"), Act::Close);
        ui.text(tr("Notebooks"), head, 18.0, 600, c.text);
        ui.empty(a, g::TEXT, tr("Loading notes…"), "");
        return;
    }

    let narrow = a.w < NARROW_LIMIT;
    if narrow {
        if data.narrow_editor && data.note.is_some() {
            draw_editor(ui, data, a, true);
        } else {
            draw_narrow_list(ui, data, a);
        }
        return;
    }

    let mut rem = a;
    let books_r = rem.cut_left(BOOKS_W);
    ui.p.fill(rect(rem.x, rem.y + 14.0, 1.0, rem.h - 28.0), 0.0, c.line);
    rem.cut_left(1.0);
    let notes_r = rem.cut_left(NOTES_W);
    ui.p.fill(rect(rem.x, rem.y + 14.0, 1.0, rem.h - 28.0), 0.0, c.line);
    rem.cut_left(1.0);

    draw_books(ui, data, books_r, false);
    draw_notes(ui, data, notes_r, false);
    draw_editor(ui, data, rem, false);
}

fn draw_narrow_list(ui: &mut Ui, data: &Data, mut a: Rect) {
    let c = ui.c;
    let mut head = a.inset(12.0, 10.0).cut_top(36.0);
    ui.icon_button(head.cut_right(32.0), g::CLOSE, tr("Close"), Act::Close);
    ui.icon_button(head.cut_right(32.0), g::ADD, tr("New note"), act(Do::NewNote));
    ui.text(tr("Notebooks"), head, 16.0, 600, c.text);
    a.cut_top(48.0);
    let books_h = (a.h * 0.36).clamp(110.0, 200.0);
    let books_r = a.cut_top(books_h);
    ui.p.fill(rect(a.x + 12.0, a.y, a.w - 24.0, 1.0), 0.0, c.line);
    draw_books(ui, data, books_r, true);
    draw_notes(ui, data, a, true);
}

fn draw_books(ui: &mut Ui, data: &Data, r: Rect, compact: bool) {
    let c = ui.c;
    let mut a = r.inset(12.0, if compact { 8.0 } else { 14.0 });
    if !compact {
        let mut head = a.cut_top(34.0);
        ui.icon_button(head.cut_right(28.0), g::ADD, tr("New notebook"), act(Do::NewBook));
        ui.text(tr("Notebooks"), head, 15.0, 600, c.text);
        a.cut_top(6.0);
    }

    if data.renaming.is_some() {
        ui.field(a.cut_top(32.0), Field::Feature(Input::BookName), tr("Notebook name"), None, 13.0);
        a.cut_top(6.0);
    }

    let all_on = !data.trash && data.book.is_none();
    let total_notes = data.lib.list(None, false).len();
    book_row(ui, a.cut_top(32.0), g::FOLDER, tr("All notes"), total_notes, all_on, act(Do::AllNotes));

    let trash_count = data.lib.trash_count();
    let copy_btn_h = if !ui.st.memos.is_empty() && !compact { 34.0 } else { 0.0 };
    let books_area_h = (a.h - 38.0 - copy_btn_h).max(0.0);
    let mut list = a.cut_top(books_area_h);

    for b in data.lib.books(false) {
        if list.h < 30.0 {
            break;
        }
        let on = !data.trash && data.book == Some(b.id);
        let row = list.cut_top(32.0).inset(0.0, 1.0);
        let mut inner = row;
        let actions = on && !compact;
        if actions {
            ui.icon_button(inner.cut_right(26.0), g::DELETE, tr("Move to trash"), act(Do::TrashBook(b.id)));
            ui.icon_button(inner.cut_right(26.0), g::DOWNLOAD, tr("Export"), act(Do::ExportBook(Format::Markdown)));
            ui.icon_button(inner.cut_right(26.0), g::EDIT, tr("Rename"), act(Do::StartRename(b.id)));
            inner.cut_right(4.0);
        }
        let count = if actions { 0 } else { data.lib.note_count(b.id) };
        book_row(ui, inner, g::FOLDER, &b.name, count, on, act(Do::SelectBook(b.id)));
    }

    let trash_r = a.cut_top(32.0);
    book_row(ui, trash_r, g::DELETE, tr("Trash"), trash_count, data.trash, act(Do::Trash));

    if copy_btn_h > 0.0 {
        let fresh = data.lib.new_quick_count(&ui.st.memos);
        let label = if fresh > 0 { format!("{} ({fresh})", tr("Copy quick notes")) } else { tr("Copy quick notes").into() };
        let mut slot = a.cut_bottom(30.0);
        let need = ui.p.measure(&label, 13.0, 600) + 36.0;
        if need <= slot.w + 2.0 {
            ui.button(slot, Some(g::COPY), &label, Kind::Quiet, act(Do::ImportQuick));
        } else {
            ui.icon_button(slot.cut_left(28.0), g::COPY, &label, act(Do::ImportQuick));
        }
    }
}

fn book_row(ui: &mut Ui, r: Rect, glyph: char, label: &str, count: usize, on: bool, to: Act) {
    let c = ui.c;
    if on {
        ui.chosen(r, 9.0, 0.22);
    }
    let s = ui.spot(r, label, 9.0, to);
    s.role = Role::Radio(on);
    let mut inner = r.inset(8.0, 0.0);
    ui.p.icon(glyph, inner.cut_left(16.0), 13.0, if on { c.accent } else { c.dim });
    inner.cut_left(8.0);
    if count > 0 {
        let n_str = count.to_string();
        let nw = ui.p.measure(&n_str, 11.5, 400) + 6.0;
        ui.right(&n_str, inner.cut_right(nw), 11.5, 400, c.faint);
    }
    ui.text(label, inner, 13.0, if on { 600 } else { 400 }, if on { c.text } else { c.dim });
}

fn draw_notes(ui: &mut Ui, data: &Data, r: Rect, compact: bool) {
    let c = ui.c;
    let mut a = r.inset(10.0, if compact { 8.0 } else { 14.0 });
    ui.field(a.cut_top(32.0), Field::Feature(Input::NoteFind), tr("Search notes"), Some(g::SEARCH), 12.5);
    a.cut_top(6.0);

    let searching = !data.query.trim().is_empty();
    let mut bar = a.cut_top(30.0);
    if searching {
        ui.text(tr("Search results"), bar.inset(4.0, 0.0), 12.0, 600, c.dim);
    } else if data.trash {
        let label = if data.confirm_empty_trash { tr("Confirm empty trash") } else { tr("Empty trash") };
        if data.lib.trash_count() > 0 {
            let want = ui.p.measure(label, 13.0, 600) + 24.0;
            let cap = (bar.w - 56.0).max(48.0);
            ui.button(bar.cut_right(want.min(cap)), None, label, Kind::Normal, act(Do::EmptyTrash));
        }
        ui.text(tr("Trash"), bar.inset(4.0, 0.0), 12.0, 600, c.dim);
    } else {
        let s_lbl = sort_label(data.lib.shelf.sort);
        let sw = ui.p.measure(s_lbl, 13.0, 600) + 16.0;
        if !compact {
            let gap = 6.0;
            let sort_w = sw.min((bar.w - 96.0).max(52.0));
            ui.button(bar.cut_right(sort_w), None, s_lbl, Kind::Quiet, act(Do::CycleSort));
            bar.cut_right(gap);
            ui.button(bar, Some(g::ADD), tr("New note"), Kind::Normal, act(Do::NewNote));
        } else {
            ui.button(bar.cut_right(sw.min(bar.w)), None, s_lbl, Kind::Quiet, act(Do::CycleSort));
        }
    }
    a.cut_top(6.0);

    if searching {
        let found = data.lib.search(&data.query, 40);
        if found.is_empty() {
            ui.empty(a, g::SEARCH, tr("No notes found"), "");
            return;
        }
        for f in found {
            if a.h < 48.0 {
                break;
            }
            let row = a.cut_top(54.0).inset(0.0, 2.0);
            let on = data.note == Some(f.id);
            let title = if f.title.is_empty() { tr("Untitled note") } else { &f.title };
            let book = data.lib.book(f.book).map(|b| b.name.as_str()).unwrap_or("");
            let sub = if f.excerpt.is_empty() {
                book.to_string()
            } else if book.is_empty() {
                f.excerpt
            } else {
                format!("{book} · {}", f.excerpt)
            };
            note_row(ui, row, title, &sub, on, act(Do::SelectNote(f.id)));
        }
        return;
    }

    let ids = data.lib.list(data.book, data.trash);
    if ids.is_empty() {
        let (title, sub) = if data.trash { (tr("Trash is empty"), "") } else { (tr("No notes yet"), tr("Create a note to get started")) };
        ui.empty(a, g::TEXT, title, sub);
        return;
    }
    for id in ids {
        if a.h < 44.0 {
            break;
        }
        let Some(n) = data.lib.note(id) else { continue };
        let row = a.cut_top(50.0).inset(0.0, 2.0);
        let on = data.note == Some(id);
        let title = n.display_title();
        let shown_title = if title.is_empty() { tr("Untitled note") } else { &title };
        let sub = if data.book.is_none() && !data.trash {
            data.lib.book(n.book).map(|b| b.name.as_str()).unwrap_or("")
        } else {
            n.body.lines().map(str::trim).find(|l| !l.is_empty() && *l != title.as_str()).unwrap_or("")
        };
        let sub = if data.lib.is_readonly(id) { pair(tr("Read-only"), sub) } else { sub.to_string() };
        note_row(ui, row, shown_title, &sub, on, act(Do::SelectNote(id)));
    }
}

fn note_row(ui: &mut Ui, r: Rect, title: &str, sub: &str, on: bool, to: Act) {
    let c = ui.c;
    if on {
        ui.chosen(r, 10.0, 0.22);
    } else {
        ui.plate(r, 10.0, c.card);
    }
    let s = ui.spot(r, title, 10.0, to);
    s.role = Role::Radio(on);
    let inner = r.inset(10.0, 6.0);
    ui.text(title, rect(inner.x, inner.y, inner.w, 19.0), 13.0, 600, c.text);
    if !sub.is_empty() {
        ui.text(sub, rect(inner.x, inner.y + 20.0, inner.w, 16.0), 11.5, 400, c.dim);
    }
}

fn draw_editor(ui: &mut Ui, data: &Data, r: Rect, narrow: bool) {
    let c = ui.c;
    let mut a = r.inset(14.0, 12.0);
    let mut head = a.cut_top(34.0);
    if narrow {
        ui.icon_button(head.cut_left(30.0), g::BACK, tr("Back"), act(Do::Back));
        head.cut_left(4.0);
    }
    ui.icon_button(head.cut_right(30.0), g::CLOSE, tr("Close"), Act::Close);

    if let Some(note) = data.current_note() {
        let ro = data.current_readonly();
        if note.trashed.is_some() {
            let del = Item::Note(note.id);
            let del_lbl = if data.confirm_delete == Some(del) { tr("Confirm delete") } else { tr("Delete forever") };
            let restore = tr("Restore");
            let del_w = (ui.p.measure(del_lbl, 13.0, 600) + 24.0).min((head.w * 0.46).max(48.0));
            ui.button(head.cut_right(del_w), None, del_lbl, Kind::Normal, act(Do::DeleteForever(del)));
            head.cut_right(6.0);
            let restore_w = (ui.p.measure(restore, 13.0, 600) + 28.0).min(head.w);
            ui.button(head.cut_right(restore_w), None, restore, Kind::Primary, act(Do::Restore(del)));
        } else {
            ui.icon_button(head.cut_right(30.0), g::DELETE, tr("Move to trash"), act(Do::TrashNote(note.id)));
            ui.icon_button(head.cut_right(30.0), g::DOWNLOAD, tr("Export"), act(Do::ExportNote(Format::Markdown)));
            if !ro {
                ui.icon_button(head.cut_right(30.0), g::FOLDER, tr("Move to notebook"), act(Do::ToggleMove));
                ui.icon_button(head.cut_right(30.0), g::TODO, tr("Checkbox"), act(Do::MakeCheck));
            }
            if data.lib.is_readonly(note.id) {
                ui.text(tr("Read-only"), head.cut_left(100.0), 12.0, 600, c.warn);
            }
        }
    }

    a.cut_top(6.0);

    // Optional banners.
    if let Some(t) = data.troubles.first() {
        let mut b = a.cut_top(30.0);
        ui.plate(b, 8.0, c.well);
        ui.icon_button(b.cut_right(26.0), g::CLOSE, tr("Close"), act(Do::DismissTrouble));
        ui.button(b.cut_right(ui.p.measure(tr("Open folder"), 11.5, 600) + 18.0), None, tr("Open folder"), Kind::Quiet, act(Do::OpenFolder));
        ui.text(trouble_text(t), b.inset(10.0, 0.0), 12.0, 400, c.warn);
        a.cut_top(4.0);
    }
    if data.undo_trash.is_some() {
        let mut b = a.cut_top(30.0);
        ui.plate(b, 8.0, c.well);
        ui.button(b.cut_right(ui.p.measure(tr("Undo"), 12.0, 600) + 20.0), None, tr("Undo"), Kind::Normal, act(Do::UndoTrash));
        ui.text(tr("Moved to trash"), b.inset(10.0, 0.0), 12.0, 400, c.text);
        a.cut_top(4.0);
    }
    if let Some(err) = data.paste_error {
        let mut b = a.cut_top(30.0);
        ui.plate(b, 8.0, c.well);
        ui.icon_button(b.cut_right(26.0), g::CLOSE, tr("Close"), act(Do::DismissNotice));
        let msg = match err {
            PasteError::Full => tr("Note limit reached (200,000 characters)"),
            PasteError::Busy => tr("Clipboard is busy"),
        };
        ui.text(msg, b.inset(10.0, 0.0), 12.0, 400, c.warn);
        a.cut_top(4.0);
    }
    if let Some(msg) = &data.notice {
        let mut b = a.cut_top(30.0);
        ui.plate(b, 8.0, c.well);
        ui.icon_button(b.cut_right(26.0), g::CLOSE, tr("Close"), act(Do::DismissNotice));
        ui.text(msg, b.inset(10.0, 0.0), 12.0, 400, c.dim);
        a.cut_top(4.0);
    }
    if data.unsaved {
        let b = a.cut_top(26.0);
        ui.plate(b, 8.0, c.well);
        ui.text(tr("Not saved yet"), b.inset(10.0, 0.0), 11.5, 600, c.warn);
        a.cut_top(4.0);
    }
    if data.move_open {
        let mut b = a.cut_top(34.0);
        ui.plate(b, 8.0, c.well);
        b = b.inset(6.0, 3.0);
        for bk in data.lib.books(false) {
            let bw = (ui.p.measure(&bk.name, 11.5, 400) + 18.0).min(b.w);
            if bw < 24.0 || b.w < bw {
                break;
            }
            ui.button(b.cut_left(bw), None, &bk.name, Kind::Normal, act(Do::MoveTo(bk.id)));
            b.cut_left(4.0);
        }
        a.cut_top(4.0);
    }

    if data.note.is_none() {
        let mut empty_area = a;
        if !ui.st.memos.is_empty() {
            let fresh = data.lib.new_quick_count(&ui.st.memos);
            let label = if fresh > 0 { format!("{} ({fresh})", tr("Copy quick notes")) } else { tr("Copy quick notes").into() };
            ui.button(empty_area.cut_bottom(32.0).center(230.0, 32.0), Some(g::COPY), &label, Kind::Normal, act(Do::ImportQuick));
        }
        ui.empty(empty_area, g::TEXT, tr("No note selected"), tr("Pick a note or create a new one"));
        return;
    }

    // Title field.
    ui.field(a.cut_top(36.0), Field::Feature(Input::NoteTitle), tr("Title (optional)"), None, 16.0);
    a.cut_top(8.0);

    // Editor body box (scrolled via ui.out.body, height rounded in 200 px buckets).
    let body_r = a;
    ui.plate(body_r, 12.0, if ui.st.field == Some(Field::Feature(Input::NoteBody)) { c.raised } else { c.well });
    data.body_width.set(body_r.w);
    data.body_font.set(EDITOR_FONT);
    let total_h = measure_total_height(data, ui.p.shared(), body_r.w).max(body_r.h);
    ui.out.body = Some((body_r, total_h));
}

/// The scrolled part: the multiline note editor.
/// Renders in physical body coordinates so DirectWrite hit-testing and RTL/LTR mixed lines never drift.
pub fn body(ui: &mut Ui) {
    let Some(data) = ui.st.more.notebooks.data.as_deref() else { return };
    if data.note.is_none() {
        return;
    }
    let c = ui.c;
    let body_r = ui.p.area();
    let inner_w = (body_r.w - EDITOR_PAD_X * 2.0).max(40.0);
    let focused = ui.st.field == Some(Field::Feature(Input::NoteBody));
    let (sel_a, sel_b) = data.doc.selection();
    let has_sel = focused && data.doc.has_selection() && !data.doc.composing();
    let disp_caret = data.doc.display_caret();
    let body_field = Field::Feature(Input::NoteBody);

    // Record the editable area in body-local coordinates.
    let s = ui.spot(body_r, tr("Note"), 10.0, Act::Field(body_field));
    s.role = Role::Field;
    s.glow = None;
    ui.out.edits.push((body_field, body_r, EDITOR_FONT));

    let sh = ui.p.shared();
    let mut y = EDITOR_PAD_Y;

    // Disable ui.p mirror temporarily ONLY when painting paragraphs directly in body coordinates.
    let was_mirror = ui.p.mirrored();
    ui.p.mirror(false);

    if data.doc.is_empty() && !data.doc.composing() {
        let ph_r = rect(EDITOR_PAD_X, EDITOR_PAD_Y, inner_w, 24.0);
        ui.text(tr("Start writing…"), ph_r, EDITOR_FONT, 400, c.faint);
    }

    for i in 0..data.doc.lines().len() {
        let shown = data.doc.shown_line(i);
        let (check_state, text, offset) = match notebooks::check(&shown) {
            Some((done, rest)) => (Some(done), rest, 6usize),
            None => (None, shown.as_ref(), 0usize),
        };
        let has_check = check_state.is_some();
        let tw = if has_check { (inner_w - CHECK_GUTTER).max(24.0) } else { inner_w };
        let rtl = if text.is_empty() { starts_rtl(&shown) } else { starts_rtl(text) };
        let h = data.line_height(sh, text, tw, EDITOR_FONT, rtl);
        let line_rect = rect(0.0, y, body_r.w, h);
        let text_x = if has_check && !rtl { EDITOR_PAD_X + CHECK_GUTTER } else { EDITOR_PAD_X };
        let text_r = rect(text_x, y, tw, h);

        let needs_layout = ui.p.sees(line_rect) || (focused && disp_caret.line == i);
        if needs_layout {
            if let Some(done) = check_state {
                let cx = if rtl { body_r.w - EDITOR_PAD_X - 18.0 } else { EDITOR_PAD_X };
                let box_r = rect(cx, y + 2.0, 18.0, 18.0);
                if done {
                    ui.p.fill(box_r, 5.0, c.accent);
                    ui.p.icon(g::CHECK, box_r, 11.0, c.on_accent);
                } else {
                    ui.p.stroke(box_r, 5.0, 1.5, c.faint);
                }
                let hit = ui.spot(box_r.inset(-3.0, -3.0), tr("Checkbox"), 6.0, act(Do::ToggleCheck(i)));
                hit.role = Role::Toggle(done);
            }

            if let Some(p) = sh.paragraph(text, EDITOR_FONT, tw, rtl) {
                if has_sel && i >= sel_a.line && i <= sel_b.line {
                    let from = if i == sel_a.line { sel_a.col.saturating_sub(offset) } else { 0 };
                    let to = if i == sel_b.line { sel_b.col.saturating_sub(offset) } else { text.chars().count() };
                    for pr in p.pieces(from, to) {
                        ui.p.fill(pr.offset(text_x, y), 3.0, c.accent.alpha(0.32));
                    }
                }
                let text_col = if check_state == Some(true) { c.faint } else { c.text };
                ui.p.paragraph(&p, text_r, text_col);

                if focused {
                    if let Some((ps, pe)) = data.doc.preedit_range(i) {
                        let a = ps.saturating_sub(offset);
                        let b = pe.saturating_sub(offset);
                        for pr in p.pieces(a, b) {
                            ui.p.fill(rect(text_x + pr.x, y + pr.bottom() - 1.5, pr.w.max(2.0), 1.5), 0.75, c.accent.alpha(0.85));
                        }
                    }
                    if disp_caret.line == i {
                        let col = disp_caret.col.saturating_sub(offset);
                        let cr = p.caret(col).offset(text_x, y);
                        ui.out.caret = Some(cr);
                    }
                }
            }
        }

        y += h + 2.0;
    }

    // If mirrored UI, manually keep ui.out.mirror from flipping our already-physical coordinates.
    if was_mirror {
        // Leave `ui.p.mirrored()` false so `Ui::done()` does not flip `body` coordinates.
        let _ = was_mirror;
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
    if !matches!(name, "notebooks" | "notebooks-trash" | "notebooks-search" | "notebooks-empty") {
        return None;
    }
    st.cfg.notebooks.on = true;
    st.memos = vec!["Buy coffee beans".into(), "Call Marie at 18:00".into()];
    let mut lib = Library::empty();
    let b_work = lib.new_book("Work", 100);
    let b_home = lib.new_book("Personal", 101);
    let n1 = lib.new_note(b_work, 200);
    lib.edit(
        n1,
        "Release checklist",
        "- [x] Storage tests passing\n- [x] Multiline editor with undo/redo\n- [ ] Verify RTL Arabic & Persian: مرحبا بالعالم في Bar 0.20\n- [ ] Check polish letters: żółć gęślą jaźń\n\nNotes stay in plain JSON files, one per note, so a single damaged file never costs the rest.",
        500,
    );
    let n2 = lib.new_note(b_work, 180);
    lib.edit(n2, "Meeting summary", "Café résumé with the design team.\nFollow up on keyboard shortcuts.", 400);
    let n3 = lib.new_note(b_home, 190);
    lib.edit(n3, "Groceries", "- [ ] Bread\n- [ ] Apples\n- [x] Tea", 450);
    let n4 = lib.new_note(b_home, 120);
    lib.edit(n4, "Old draft", "Moved to trash — never purged automatically.", 150);
    lib.trash(Item::Note(n4), 300);

    let mut data = match name {
        "notebooks-empty" => Data::new(Library::empty(), vec![]),
        _ => Data::new(lib, vec![]),
    };
    if name == "notebooks-trash" {
        data.trash = true;
        data.open_note_id(n4);
    } else if name == "notebooks-search" {
        data.query = "cafe".into();
        data.open_note_id(n2);
        st.drafts.insert(Field::Feature(Input::NoteFind), TextBox::new("cafe"));
    } else if name == "notebooks" {
        data.book = Some(b_work);
        data.open_note_id(n1);
        data.doc.place(notebooks::Pos { line: 2, col: 15 }, false);
        data.doc.place(notebooks::Pos { line: 2, col: 28 }, true);
        st.field = Some(Field::Feature(Input::NoteBody));
    }
    let title = data.current_note().map(|n| n.title.clone()).unwrap_or_default();
    st.drafts.insert(Field::Feature(Input::NoteTitle), TextBox::new(&title));
    st.more.notebooks.data = Some(Box::new(data));
    Some(What::Feature(Panel::Notebooks))
}
