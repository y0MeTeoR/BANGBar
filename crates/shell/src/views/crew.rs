//! The agents of the programs on this PC: on their island, and on a card in Home that is a panel of its own as well. Those of
//! OpenBot can be written to and answered there, if OpenBot lets programs on this PC do that.
use super::bar::{doing, utc};
use crate::state::*;
use crate::ui::*;
use bar_compose::painter::Shared;
use bar_compose::{Align, TextStyle};
use bar_core::agents::{Agent, Maker, Phase};
use bar_core::color::{Color, Palette};
use bar_core::config::Island;
use bar_core::i18n::{span, tr};
use bar_core::office::{self, Ask, Reply, Request, Thread};
use bar_core::{rect, Rect};

const W: f32 = 420.0;
const PAD: f32 = 18.0;
const HEAD: f32 = 34.0;
/// Inside the card.
const EDGE: f32 = 12.0;
/// The row of the faces, and the line below it.
const ROW: f32 = 54.0;
const LINE: f32 = 26.0;
const FOOT: f32 = 38.0;
/// What names the conversation that is shown, and one of them in the list.
const SWITCH: f32 = 34.0;
const CHOICE: f32 = 46.0;
const GAP: f32 = 8.0;
/// More do not fit next to each other on the card. Who waits or works comes first.
const ABREAST: usize = 9;
/// So many stand next to each other on the bar. The rest is a number.
pub const MOST: usize = 5;

/// Those on the bar.
pub fn on_bar(st: &State) -> Vec<&Agent> {
    let mut all = st.crew();
    all.retain(|a| {
        (!st.cfg.ai.only_pinned || st.cfg.ai.is_pinned(&a.id))
            && (!st.cfg.ai.busy || a.phase.waits() || a.phase == Phase::Working)
    });
    all
}

/// The colour of an agent: that of its program, or else one that stays the same for its name.
fn colour(a: &Agent) -> Color {
    let of_name = || a.id.bytes().fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32)) % 12 * 30;
    Color::from_hsl(a.hue.map_or_else(|| of_name() as f32, f32::from), 0.5, 0.42)
}
fn state_colour(c: &Palette, p: Phase) -> Option<Color> {
    match p {
        Phase::Question | Phase::Approval => Some(c.warn),
        Phase::Working => Some(c.good),
        Phase::Failed => Some(c.bad),
        Phase::Done | Phase::Idle => None,
    }
}
/// Its own picture, which shows by itself what it does. Without one its first letter on its colour, or the sign of the program
/// it works in, and a ring tells that something goes on. `still`: it does not move while nothing happens.
pub fn face(ui: &Ui, a: &Agent, r: Rect, still: bool) {
    let size = r.w.min(r.h);
    let (ring, c) = (state_colour(&ui.c, a.phase), &ui.c);
    if let Some(b) = ui.st.office.face(&a.id, a.phase, still && Look::of(a.phase) == Look::Rests) {
        return ui.p.image_fit(b, r, 1.0);
    }
    let inner = r.center(size - 5.0, size - 5.0);
    match (a.by, ui.st.app_by(a.by)) {
        (Maker::OpenBot, _) => {
            ui.p.circle(r.cx(), r.cy(), inner.w / 2.0, colour(a));
            let letter: String = a.title.chars().next().unwrap_or('?').to_uppercase().collect();
            ui.center(&letter, inner, inner.w * 0.5, 600, Color::WHITE);
        }
        (_, Some(app)) => ui.picture(&IconRef::App(app.id.clone()), r.center(size * 0.66, size * 0.66)),
        (by, None) => super::marks::draw(ui.p, by.name(), r.center(size * 0.6, size * 0.6), c.text),
    }
    if let Some(col) = ring {
        ui.p.ring(r.cx(), r.cy(), size / 2.0 - 1.0, 1.8, 1.0, col, col);
    }
}

/// What it does, and for how long.
pub fn status(a: &Agent, now: i64) -> String {
    match a.phase {
        Phase::Idle | Phase::Done => tr("Free").into(),
        p if a.since > 0 && p != Phase::Failed => format!("{} · {}", doing(p), span((now - a.since).max(0))),
        p => doing(p).into(),
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tone {
    Text,
    Dim,
    Bad,
}
/// A part of a plate: some words, or a few buttons. Places count from its upper left corner.
enum Bit {
    Words { s: String, size: f32, weight: u16, tone: Tone, h: f32 },
    Keys(Vec<(Rect, String, String, Kind, Act)>, f32),
}
impl Bit {
    fn height(&self) -> f32 {
        match self {
            Bit::Words { h, .. } | Bit::Keys(_, h) => *h,
        }
    }
}
/// A request, or a message and its reply.
struct Plate {
    /// Something waits for the user here.
    warm: bool,
    bits: Vec<Bit>,
    /// Puts it away.
    close: bool,
    /// Not everything is on it.
    cut: bool,
}
impl Plate {
    fn height(&self) -> f32 {
        self.bits.iter().map(Bit::height).sum::<f32>() + (self.bits.len().max(1) - 1) as f32 * 6.0 + 20.0
    }
}
/// Fills a plate that is `w` wide inside. What is not `whole` has only the first lines of everything.
struct Pen<'a> {
    sh: &'a Shared,
    w: f32,
    whole: bool,
    plate: Plate,
}
impl<'a> Pen<'a> {
    fn new(sh: &'a Shared, w: f32, whole: bool, warm: bool) -> Self {
        Pen { sh, w: w - 2.0 * EDGE, whole, plate: Plate { warm, bits: vec![], close: false, cut: false } }
    }
    fn words(&mut self, s: &str, size: f32, weight: u16, tone: Tone, lines: usize) {
        if s.is_empty() {
            return;
        }
        let tall = |s: &str| self.sh.measure(s, size, weight, Some(self.w)).1;
        let (mut h, most) = (tall(s), tall("X") * lines as f32);
        if !self.whole && h > most + 1.0 {
            (h, self.plate.cut) = (most, true);
        }
        self.plate.bits.push(Bit::Words { s: s.into(), size, weight, tone, h: h.ceil() });
    }
    /// Buttons as wide as their words, as many in a row as there is room for.
    fn keys(&mut self, all: Vec<(String, String, Kind, Act)>, rows: usize) {
        const H: f32 = 30.0;
        let (mut x, mut y, mut out) = (0.0, 0.0, vec![]);
        for (label, tip, kind, act) in all {
            let w = (self.sh.measure(&label, 13.0, 600, None).0.ceil() + 28.0).clamp(60.0, self.w);
            if x > 0.0 && x + w > self.w {
                (x, y) = (0.0, y + H + 6.0);
            }
            if !self.whole && y >= rows as f32 * (H + 6.0) {
                self.plate.cut = true;
                break;
            }
            out.push((rect(x, y, w, H), label, tip, kind, act));
            x += w + 6.0;
        }
        let h = out.iter().map(|k| k.0.bottom()).fold(0.0, f32::max);
        self.plate.bits.push(Bit::Keys(out, h));
    }
    /// The way to the panel, where there is room for everything.
    fn more(&mut self) {
        self.keys(vec![(tr("Read all").into(), String::new(), Kind::Normal, Act::Open(What::Widget(Island::Agents)))], 9);
    }
}

/// What an agent wants to know, or to be allowed.
fn request(st: &State, pen: &mut Pen, one: &Agent, r: &Request, left: usize) {
    let o = &st.office;
    let mine = o.about == r.id;
    let name = |s: &str| s.replace("{}", &one.title);
    let more = |s: String| if left > 1 { format!("{s} · +{}", left - 1) } else { s };
    let open = || (tr("Open OpenBot").to_string(), String::new(), Kind::Primary, Act::Agent(one.id.clone()));
    match &r.ask {
        Ask::Questions(all) => {
            // One after the other.
            let given = if mine { o.given.len() } else { 0 };
            let Some(q) = all.get(given) else { return };
            let step = if all.len() > 1 { format!(" {}/{}", given + 1, all.len()) } else { String::new() };
            pen.words(&more(name(tr("{} asks you")) + &step), 12.0, 600, Tone::Dim, 1);
            pen.words(&office::plain(&q.text), 13.5, 600, Tone::Text, 4);
            pen.words(&office::plain(&q.detail), 12.5, 400, Tone::Dim, 3);
            if !(mine && o.answering) {
                let ticked = |l: &String| mine && o.ticks.contains(l);
                let mut keys: Vec<_> = q
                    .options
                    .iter()
                    .map(|c| (c.label.clone(), c.about.clone(), if ticked(&c.label) { Kind::Primary } else { Kind::Normal }, Act::Crew(Deed::Take { request: r.id.clone(), label: c.label.clone() })))
                    .collect();
                if q.many && mine && !o.ticks.is_empty() {
                    keys.push((tr("Send").into(), String::new(), Kind::Primary, Act::Crew(Deed::Enough(r.id.clone()))));
                }
                if !keys.is_empty() {
                    pen.keys(keys, 4);
                }
                if pen.plate.cut {
                    pen.more();
                }
            }
        }
        Ask::Approval(w) => {
            pen.words(&more(name(tr("{} asks for your permission"))), 12.0, 600, Tone::Dim, 1);
            let what = match w.kind {
                office::Kind::Command => tr("To run a command"),
                office::Kind::Files => tr("To change files"),
                office::Kind::Other => tr("To do something it may not do by itself"),
            };
            pen.words(what, 13.5, 600, Tone::Text, 2);
            pen.words(&w.reason, 12.5, 400, Tone::Dim, 3);
            pen.words(&w.command, 12.5, 400, Tone::Text, 5);
            pen.words(&w.folder, 11.5, 400, Tone::Dim, 1);
            if pen.plate.cut {
                // Nobody allows what they have not seen.
                pen.more();
            } else if w.reason.is_empty() && w.command.is_empty() {
                pen.keys(vec![open()], 1);
            } else if !(mine && o.answering) {
                let key = |label: &str, kind, accept| (label.to_string(), String::new(), kind, Act::Crew(Deed::Allow { request: r.id.clone(), accept }));
                pen.keys(vec![key(tr("Allow"), Kind::Primary, true), key(tr("Refuse"), Kind::Normal, false)], 1);
            }
        }
        Ask::Elsewhere => {
            pen.words(&more(name(tr("{} needs you"))), 12.0, 600, Tone::Dim, 1);
            pen.words(tr("This can only be done in OpenBot itself"), 13.5, 600, Tone::Text, 2);
            pen.keys(vec![open()], 1);
        }
    }
    if mine && o.answering {
        pen.words(tr("Sending…"), 12.5, 400, Tone::Dim, 1);
    } else if mine {
        pen.words(&o.trouble, 12.5, 400, Tone::Bad, 3);
    }
}
/// What there is to say about the one on the card. `w`: how wide that is.
fn plates(st: &State, sh: &Shared, w: f32) -> Vec<Plate> {
    let Some(one) = st.mate() else { return vec![] };
    let mut out = vec![];
    let asks: Vec<_> = st.office.asked(&one.id).collect();
    if let Some(r) = asks.first() {
        let mut pen = Pen::new(sh, w, false, true);
        request(st, &mut pen, one, r, asks.len());
        out.push(pen.plate);
    }
    if let Some(said) = st.office.said.as_ref().filter(|s| s.agent == one.id) {
        let mut pen = Pen::new(sh, w, false, false);
        pen.w -= 26.0;
        pen.words(&bar_core::i18n::pair(tr("You"), &said.text), 12.5, 400, Tone::Dim, 2);
        pen.w += 26.0;
        // What one has written oneself need not be read again.
        pen.plate.cut = false;
        match &said.reply {
            Reply::Waits => pen.words(tr("Waiting for the reply…"), 13.0, 400, Tone::Dim, 1),
            Reply::Came(t) if t.is_empty() => pen.words(tr("Done, without a word"), 13.0, 400, Tone::Dim, 1),
            Reply::Came(t) => pen.words(&office::plain(t), 13.0, 400, Tone::Text, 7),
            Reply::Failed(e) if e.is_empty() => pen.words(tr("That did not work"), 13.0, 400, Tone::Bad, 1),
            Reply::Failed(e) => pen.words(e, 13.0, 400, Tone::Bad, 4),
        }
        if pen.plate.cut {
            pen.more();
        }
        pen.plate.close = true;
        out.push(pen.plate);
    }
    out
}
fn total(plates: &[Plate]) -> f32 {
    plates.iter().map(|p| p.height() + GAP).sum()
}
fn paint(ui: &mut Ui, a: &mut Rect, plates: Vec<Plate>) {
    let c = ui.c;
    for plate in plates {
        let r = a.cut_top(plate.height());
        a.cut_top(GAP);
        ui.plate(r, 14.0, if plate.warm { c.warn.alpha(0.14) } else { c.well });
        let mut q = r.inset(EDGE, 10.0);
        for bit in plate.bits {
            let b = q.cut_top(bit.height());
            q.cut_top(6.0);
            match bit {
                Bit::Words { s, size, weight, tone, .. } => {
                    let color = match tone {
                        Tone::Text => c.text,
                        Tone::Dim => c.dim,
                        Tone::Bad => c.bad,
                    };
                    let b = if plate.close && tone == Tone::Dim { rect(b.x, b.y, b.w - 26.0, b.h) } else { b };
                    ui.p.text(&s, b, TextStyle { size, weight, align: Align::Left, color, wrap: true });
                }
                Bit::Keys(keys, _) => {
                    for (k, label, tip, kind, act) in keys {
                        let s = ui.button(k.offset(b.x, b.y), None, &label, kind, act);
                        if !tip.is_empty() {
                            (s.detail, s.tip) = (tip.clone(), Some(tip));
                        }
                    }
                }
            }
        }
        if plate.close {
            ui.icon_button(rect(r.right() - 32.0, r.y + 4.0, 26.0, 26.0), g::CLOSE, tr("Close"), Act::Crew(Deed::Read));
        }
    }
}

/// A part of the conversation in the panel.
enum Piece<'a> {
    /// How long ago the next ones were said.
    Stamp(String),
    Bubble {
        text: std::borrow::Cow<'a, str>,
        mine: bool,
        w: f32,
        h: f32,
    },
    /// What goes on right now.
    Now(String),
    Plate(Plate),
}
impl Piece<'_> {
    fn height(&self) -> f32 {
        match self {
            Piece::Stamp(_) => 18.0,
            Piece::Bubble { h, .. } => *h,
            // Always the same, as it changes all the time.
            Piece::Now(_) => 36.0,
            Piece::Plate(p) => p.height(),
        }
    }
}
/// As much of it as `Piece::Now` has room for.
fn two_lines(sh: &Shared, s: &str, w: f32) -> String {
    let fits = |s: &str| sh.measure(s, 12.5, 400, Some(w)).1 <= 36.0;
    let first = |n: usize| if s.chars().count() > n { format!("{}…", s.chars().take(n).collect::<String>().trim_end()) } else { s.into() };
    [150, 120, 100, 80, 60, 40].into_iter().map(first).find(|s| fits(s)).unwrap_or_else(|| first(20))
}
/// What was said between the user and the one in the panel, and what there is to do now.
fn pieces<'a>(st: &'a State, sh: &Shared, w: f32) -> Vec<Piece<'a>> {
    use std::borrow::Cow;
    let Some(one) = st.mate() else { return vec![] };
    let o = &st.office;
    let bubble = |id: &str, text: Cow<'a, str>, mine: bool| {
        let most = (w * if mine { 0.8 } else { 0.94 }).floor();
        let (tw, th) = *o.measured.borrow_mut().entry((format!("{id}:{}", text.len()), most as u32)).or_insert_with(|| sh.measure(&text, 13.0, 400, Some(most - 2.0 * EDGE)));
        Piece::Bubble { text, mine, w: (tw.ceil() + 2.0 * EDGE + 1.0).min(most), h: th.ceil() + 16.0 }
    };
    let mut out = vec![];
    let talk = st.talk(one);
    let lines = talk.iter().flat_map(|t| &t.lines);
    let mut last = 0;
    for l in lines.clone() {
        if l.at - last > 3600 {
            out.push(Piece::Stamp(super::home::ago(st, l.at)));
        }
        last = l.at;
        out.push(bubble(&l.id, Cow::Borrowed(&l.text), l.mine));
    }
    // What was sent from here, until it is in the list.
    let listed = |t: &str, mine| lines.clone().any(|l| l.mine == mine && l.text == t);
    let mut waits = false;
    if let Some(s) = o.said.as_ref().filter(|s| s.agent == one.id && st.thread(one).is_empty()) {
        let there = listed(&office::plain(&s.text), true);
        if !there {
            out.push(bubble(&s.id, Cow::Borrowed(&s.text), true));
        }
        match &s.reply {
            Reply::Waits => waits = true,
            Reply::Came(t) => {
                let t = office::plain(t);
                if !there && !t.is_empty() && !listed(&t, false) {
                    out.push(bubble(&format!("{}:reply", s.id), Cow::Owned(t), false));
                }
            }
            Reply::Failed(e) => {
                let mut pen = Pen::new(sh, w, true, false);
                pen.words(tr("That did not work"), 12.0, 600, Tone::Dim, 1);
                pen.words(e, 13.0, 400, Tone::Bad, 4);
                pen.plate.close = true;
                out.push(Piece::Plate(pen.plate));
            }
        }
    }
    let asks: Vec<_> = o.asked(&one.id).collect();
    if let Some(r) = asks.first() {
        let mut pen = Pen::new(sh, w, true, true);
        request(st, &mut pen, one, r, asks.len());
        out.push(Piece::Plate(pen.plate));
    } else {
        // It can be at work on something else, in another thread. Then there is nothing to wait for here.
        let here = one.phase == Phase::Working && one.thread == st.thread(one);
        let now = talk.filter(|t| !t.now.is_empty() && (waits || here));
        let now = now.map(|t| two_lines(sh, &t.now.replace('\n', " "), w - 8.0));
        out.extend(now.or_else(|| waits.then(|| tr("Waiting for the reply…").into())).map(Piece::Now));
    }
    out
}

/// Everybody next to each other, always in the same order, and below that what the chosen one does, if there is room for it.
fn row(ui: &mut Ui, a: &mut Rect, whole: bool) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let Some(one) = st.mate() else { return };
    let mut all = st.crew();
    if let Some(i) = all.iter().position(|x| x.id == one.id) {
        // Somebody further back can have been chosen in a longer list.
        if i >= ABREAST {
            all.swap(i, ABREAST - 1);
        }
    }
    let over = all.len().saturating_sub(ABREAST);
    let show_roster_btn = over > 0 || st.office.meta.as_ref().is_some_and(|m| !m.sections.is_empty() || !m.channels.is_empty());
    all.truncate(ABREAST);
    let mut r = a.cut_top(ROW);
    if show_roster_btn {
        let label = if st.office.roster {
            tr("Back").to_string()
        } else if over > 0 {
            format!("+{over}")
        } else {
            tr("All").to_string()
        };
        let bw = (ui.p.measure(&label, 12.0, 600) + 14.0).max(34.0);
        let br = r.cut_right(bw).center(bw, 28.0);
        r.cut_right(4.0);
        ui.plate(br, 10.0, if st.office.roster { c.accent.alpha(0.28) } else { c.well });
        ui.center(&label, br, 12.0, 600, if st.office.roster { c.accent } else { c.text });
        let s = ui.spot(br, tr("All agents, folders and channels"), 10.0, Act::Crew(Deed::Roster));
        s.tip = Some(if st.office.roster { tr("Back to conversation").into() } else { tr("All agents, folders and channels").into() });
    }
    let step = (r.w / all.len().max(1) as f32).min(ROW + 4.0);
    for x in all {
        let cell = r.cut_left(step).center(step.min(ROW) - 2.0, ROW - 2.0);
        let on = whole && !st.office.roster && x.id == one.id;
        if on {
            ui.plate(cell, 14.0, c.track);
        }
        let size = (cell.w - 6.0).min(42.0);
        face(ui, x, cell.center(size, size), false);
        if st.cfg.ai.is_pinned(&x.id) {
            ui.p.circle(cell.right() - 7.0, cell.y + 7.0, 3.5, c.accent);
        }
        let says = status(x, now);
        let s = ui.spot(cell, &x.title, 14.0, Act::Crew(Deed::Visit(x.id.clone())));
        (s.role, s.detail, s.tip) = (if whole { Role::Radio(on) } else { Role::Button }, says.clone(), Some(bar_core::i18n::pair(&x.title, says)));
        s.alt = Act::Agent(x.id.clone());
    }
    if !whole {
        return;
    }
    let mut l = a.cut_top(LINE);
    l.cut_top(4.0);
    ui.icon_button(l.cut_right(24.0), g::WINDOW, &tr("Open {}").replace("{}", program(st, one)), Act::Agent(one.id.clone()));
    l.cut_right(4.0);
    let pinned = st.cfg.ai.is_pinned(&one.id);
    let pin_label = if pinned { tr("Unpin from island") } else { tr("Pin to island") };
    ui.icon_button(l.cut_right(24.0), if pinned { g::UNPIN } else { g::PIN }, pin_label, Act::Crew(Deed::Pin(one.id.clone())));
    l.cut_right(6.0);
    let folder = st.office.section_name(&one.id);
    let base = match one.project.as_str() {
        // Its name is right below.
        _ if one.by == Maker::OpenBot && one.thread == st.thread(one) && threads(st, one).len() > 1 => status(one, now),
        "" => status(one, now),
        p => format!("{} · {p}", status(one, now)),
    };
    let says = match folder {
        Some(f) if !f.is_empty() => format!("{base} · {f}"),
        _ => base,
    };
    let w = (ui.p.measure(&one.title, 13.5, 600) + 2.0).min(l.w * 0.5);
    ui.text(&one.title, l.cut_left(w), 13.5, 600, c.text);
    l.cut_left(8.0);
    ui.text(&says, l, 12.5, 400, state_colour(&c, one.phase).filter(|_| one.phase != Phase::Working).unwrap_or(c.dim));
}
/// The conversations with it, if they are known already.
fn threads<'a>(st: &'a State, one: &Agent) -> &'a [Thread] {
    st.office.talk.as_ref().filter(|t| t.agent == one.id).map_or(&[], |t| &t.threads)
}
fn thread_title(t: &Thread) -> &str {
    match (t.id.as_str(), t.title.as_str()) {
        ("", _) => tr("Main chat"),
        (_, "") => tr("Thread without a title"),
        (_, s) => s,
    }
}
/// Which of the conversations is shown. A click lists them all.
fn switch(ui: &mut Ui, r: Rect, all: &[Thread], on: &str) {
    let (st, c) = (ui.st, ui.c);
    let title = all.iter().find(|t| t.id == on).map_or("", thread_title);
    ui.plate(r, 12.0, c.well);
    let mut a = r.inset(EDGE, 0.0);
    ui.p.icon(g::CHAT, a.cut_left(16.0), 13.0, c.dim);
    a.cut_left(8.0);
    ui.p.icon(if st.office.threads { g::UP } else { g::DOWN }, a.cut_right(14.0), 10.0, c.dim);
    a.cut_right(6.0);
    ui.right(&all.len().to_string(), a.cut_right(24.0), 12.0, 400, c.faint);
    a.cut_right(6.0);
    ui.text(title, a, 13.0, 600, c.text);
    let s = ui.spot(r, title, 12.0, Act::Crew(Deed::Threads));
    (s.detail, s.tip) = (tr("Threads").into(), Some(tr("Show the other threads").into()));
}
fn choices(ui: &mut Ui, a: &mut Rect, all: &[Thread], on: &str) {
    let (st, c) = (ui.st, ui.c);
    for t in all {
        let r = a.cut_top(CHOICE);
        let here = t.id == on;
        if here {
            ui.plate(r, 12.0, c.track);
            ui.out.centre = Some(r);
        }
        let works = t.works && st.office.open;
        let says = match t.at {
            _ if works => doing(Phase::Working).to_string(),
            0 => String::new(),
            at => super::home::ago(st, at),
        };
        let mut i = r.inset(EDGE, 6.0);
        if here {
            ui.p.icon(g::CHECK, i.cut_right(16.0), 12.0, c.text);
            i.cut_right(6.0);
        }
        let title = thread_title(t);
        let first = if says.is_empty() { i } else { i.cut_top(19.0) };
        ui.text(title, first, 13.0, if here { 600 } else { 400 }, c.text);
        if !says.is_empty() {
            ui.text(&says, i, 11.5, 400, if works { c.good } else { c.dim });
        }
        let s = ui.spot(r, title, 12.0, Act::Crew(Deed::Thread(t.id.clone())));
        (s.role, s.detail) = (Role::Radio(here), says);
    }
}
fn program<'a>(st: &'a State, a: &Agent) -> &'a str {
    st.app_by(a.by).map_or(a.by.name(), |p| p.name.as_str())
}
/// Where one writes to the one on the card, or why that does not work from here. `reads`: this conversation can only be read.
fn foot(ui: &mut Ui, r: Rect, reads: bool) {
    let (st, c) = (ui.st, ui.c);
    let Some(one) = st.mate() else { return };
    let o = &st.office;
    if one.by == Maker::OpenBot && o.full(&one.id) && !reads {
        let hint = match o.asked(&one.id).next().map(|r| &r.ask) {
            Some(Ask::Questions(_)) => tr("Answer {}…"),
            _ => tr("Ask {}…"),
        };
        let mut r = r;
        let round = |ui: &mut Ui, b: Rect, glyph, says: &str, back: Color, front: Color, act| {
            let b = b.center(34.0, 34.0);
            ui.plate(b, 17.0, back);
            ui.p.icon(glyph, b, 14.0, front);
            ui.spot(b, says, 17.0, act).tip = Some(says.into());
        };
        let send = |ui: &mut Ui, r: &mut Rect| {
            round(ui, r.cut_right(34.0), g::UP, tr("Send"), c.accent, c.on_accent, Act::Submit(Field::Ask));
            r.cut_right(6.0);
        };
        if let Some(h) = o.hears {
            if h != Hears::Enough {
                send(ui, &mut r);
                round(ui, r.cut_right(34.0), g::CHECK, tr("Write it down without sending"), c.well, c.text, Act::Crew(Deed::Speak));
                r.cut_right(6.0);
            }
            round(ui, r.cut_right(34.0), g::CLOSE, tr("Cancel"), c.well, c.text, Act::Crew(Deed::Hush));
            r.cut_right(6.0);
            let says = match h {
                Hears::Nothing => tr("Listening…"),
                Hears::Something => tr("I can hear you…"),
                Hears::Enough => tr("Writing it down…"),
            };
            ui.field(r, Field::Ask, says, None, 13.0);
            if h != Hears::Enough {
                ui.p.stroke(r, 14.0, 1.5, c.bad);
            }
            return;
        }
        if !st.draft(Field::Ask).trim().is_empty() {
            send(ui, &mut r);
        }
        round(ui, r.cut_right(34.0), g::MIC, tr("Say it"), c.well, c.text, Act::Crew(Deed::Speak));
        r.cut_right(6.0);
        ui.field(r, Field::Ask, &hint.replace("{}", &one.title), None, 13.0);
        return;
    }
    let why = match one.by {
        Maker::OpenBot if !o.open => tr("OpenBot is closed").to_string(),
        Maker::OpenBot if reads => tr("You can read this thread here and write in it in OpenBot").to_string(),
        Maker::OpenBot => tr("OpenBot does not let Bar write to {} yet").replace("{}", &one.title),
        _ => tr("Works in {}").replace("{}", program(st, one)),
    };
    let mut r = r;
    let (label, act) = match one.by {
        // What to do is the same for all of them, so it is said in one place.
        Maker::OpenBot if o.open && !reads => (tr("Show me how"), Act::Open(What::Settings(Page::Ai))),
        _ => (tr("Open"), Act::Agent(one.id.clone())),
    };
    let w = ui.p.measure(label, 13.0, 600) + 28.0;
    ui.button(r.cut_right(w).center(w, 30.0), None, label, Kind::Normal, act);
    r.cut_right(10.0);
    let h = ui.p.height(&why, 12.0, 400, r.w).min(r.h);
    ui.p.text(&why, r.center(r.w, h.ceil()), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
}

/// The card in Home, for those who have agents that stay. What is not `whole` has the faces alone. `w`: how wide it is.
pub fn card_height(st: &State, sh: &Shared, w: f32, whole: bool) -> Option<f32> {
    if !st.cfg.home.agents || !st.crew().iter().any(|a| a.by == Maker::OpenBot) {
        return None;
    }
    let rest = if whole { LINE + GAP + total(&plates(st, sh, w - 2.0 * EDGE)) + FOOT } else { 0.0 };
    Some(EDGE * 2.0 + ROW + rest)
}
pub fn card(ui: &mut Ui, r: Rect, whole: bool) {
    ui.card(r);
    if !whole {
        // There is room for the rest in the panel.
        ui.spot(r, tr("Agents"), 16.0, Act::Open(What::Widget(Island::Agents)));
    }
    let mut a = r.inset(EDGE, EDGE);
    row(ui, &mut a, whole);
    if whole {
        a.cut_top(GAP);
        let all = plates(ui.st, ui.p.shared(), a.w);
        paint(ui, &mut a, all);
        foot(ui, rect(a.x, a.y, a.w, FOOT), false);
    }
}

pub fn size(st: &State, max: f32) -> (f32, f32) {
    // Always the same with a conversation in it, or the faces would move away from under the pointer.
    let h = match st.crew()[..] {
        [] => PAD * 2.0 + HEAD + 150.0,
        ref all if all.iter().any(|a| a.by == Maker::OpenBot) => 620.0,
        _ => PAD * 2.0 + HEAD + ROW + LINE + GAP + FOOT,
    };
    (W, h.min(max))
}
pub fn draw(ui: &mut Ui) {
    let c = ui.c;
    let mut a = ui.p.area().inset(PAD, PAD);
    ui.icon_button(rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    ui.text(tr("Agents"), a.cut_top(HEAD).offset(0.0, -5.0), 15.0, 600, c.text);
    if ui.st.crew().is_empty() {
        return ui.empty(a, g::ROBOT, tr("No agents yet"), tr("They show here once one has worked on this PC"));
    }
    row(ui, &mut a, true);
    a.cut_top(GAP);
    let st = ui.st;
    if st.office.roster {
        let h = roster_chips(ui, &mut a);
        if a.h > 40.0 {
            ui.out.body = Some((a, roster_height(st).max(h)));
        }
        return;
    }
    let Some(one) = st.mate() else { return };
    let f = a.cut_bottom(FOOT);
    foot(ui, f, one.by == Maker::OpenBot && st.only_read(one));
    a.cut_bottom(GAP);
    let several = threads(st, one);
    if several.len() > 1 {
        switch(ui, a.cut_top(SWITCH), several, st.thread(one));
        a.cut_top(GAP);
        if st.office.threads {
            ui.out.body = Some((a, several.len() as f32 * CHOICE));
            return;
        }
    }
    if a.h <= 40.0 {
        return;
    }
    let all = pieces(ui.st, ui.p.shared(), a.w);
    if !all.is_empty() {
        ui.out.body = Some((a, all.iter().map(|p| p.height() + GAP).sum::<f32>() - GAP));
    } else if one.by != Maker::OpenBot {
        ui.empty(a, g::ROBOT, &one.title, &tr("Works in {}").replace("{}", program(ui.st, one)));
    } else if st.talk(one).is_some() {
        ui.empty(a, g::ROBOT, tr("Nothing said yet"), tr("What you write to each other shows here"));
    }
}
const ROSTER_HEAD: f32 = 24.0;
const ROSTER_ROW: f32 = 44.0;

fn roster_filters(st: &State) -> Vec<(String, String)> {
    let mut out = vec![(String::new(), tr("All").into()), ("pinned".into(), tr("Pinned").into())];
    if let Some(m) = &st.office.meta {
        for s in m.ordered_sections() {
            out.push((s.id.clone(), s.name.clone()));
        }
        let all = st.crew();
        if all.iter().any(|a| m.section_of(&a.id).is_none()) {
            out.push(("unassigned".into(), tr("Other").into()));
        }
        if !m.channels.is_empty() {
            out.push(("channels".into(), tr("Channels").into()));
        }
    }
    out
}

fn roster_chips(ui: &mut Ui, a: &mut Rect) -> f32 {
    let (st, c) = (ui.st, ui.c);
    let chips = roster_filters(st);
    const H: f32 = 26.0;
    let mut x = a.x;
    let mut y = a.y;
    let mut max_y = a.y + H;
    let active = st.office.group.as_str();
    for (id, label) in chips {
        let w = (ui.p.measure(&label, 12.0, 600) + 18.0).min(a.w);
        if x > a.x && x + w > a.right() {
            x = a.x;
            y += H + 6.0;
        }
        let r = rect(x, y, w, H);
        let on = active == id;
        ui.plate(r, 9.0, if on { c.accent } else { c.well });
        ui.center(&label, r, 12.0, 600, if on { c.on_accent } else { c.text });
        let s = ui.spot(r, &label, 9.0, Act::Crew(Deed::Group(id)));
        s.role = Role::Radio(on);
        x += w + 6.0;
        max_y = max_y.max(r.bottom());
    }
    let used = (max_y - a.y) + GAP;
    a.cut_top(used);
    used
}

enum RosterItem<'a> {
    Header(String, usize),
    Agent(&'a Agent),
    Channel(&'a bar_core::office::Channel),
    Empty(String),
}

fn roster_items<'a>(st: &'a State) -> Vec<RosterItem<'a>> {
    let all = st.crew();
    let group = st.office.group.as_str();
    let meta = st.office.meta.as_ref();
    let mut out = vec![];
    match group {
        "pinned" => {
            let pins: Vec<_> = all.iter().copied().filter(|a| st.cfg.ai.is_pinned(&a.id)).collect();
            if pins.is_empty() {
                out.push(RosterItem::Empty(tr("No pinned agents yet").into()));
            } else {
                out.push(RosterItem::Header(tr("Pinned").into(), pins.len()));
                out.extend(pins.into_iter().map(RosterItem::Agent));
            }
        }
        "channels" => {
            let chans = meta.map_or(&[][..], |m| &m.channels);
            if chans.is_empty() {
                out.push(RosterItem::Empty(tr("No channels").into()));
            } else {
                out.push(RosterItem::Header(tr("Channels").into(), chans.len()));
                out.extend(chans.iter().map(RosterItem::Channel));
            }
        }
        "unassigned" => {
            let rest: Vec<_> = all.iter().copied().filter(|a| meta.and_then(|m| m.section_of(&a.id)).is_none()).collect();
            if rest.is_empty() {
                out.push(RosterItem::Empty(tr("No agents here").into()));
            } else {
                out.push(RosterItem::Header(tr("Other").into(), rest.len()));
                out.extend(rest.into_iter().map(RosterItem::Agent));
            }
        }
        sec if !sec.is_empty() => {
            let list: Vec<_> = all.iter().copied().filter(|a| meta.and_then(|m| m.section_of(&a.id)) == Some(sec)).collect();
            let title = meta.and_then(|m| m.section_name(sec)).unwrap_or(sec);
            if list.is_empty() {
                out.push(RosterItem::Empty(tr("No agents here").into()));
            } else {
                out.push(RosterItem::Header(title.into(), list.len()));
                out.extend(list.into_iter().map(RosterItem::Agent));
            }
        }
        _ => {
            let pins: Vec<_> = all.iter().copied().filter(|a| st.cfg.ai.is_pinned(&a.id)).collect();
            if !pins.is_empty() {
                out.push(RosterItem::Header(tr("Pinned").into(), pins.len()));
                out.extend(pins.into_iter().map(RosterItem::Agent));
            }
            if let Some(m) = meta {
                for s in m.ordered_sections() {
                    let list: Vec<_> = all.iter().copied().filter(|a| !st.cfg.ai.is_pinned(&a.id) && m.section_of(&a.id) == Some(&s.id)).collect();
                    if !list.is_empty() {
                        out.push(RosterItem::Header(s.name.clone(), list.len()));
                        out.extend(list.into_iter().map(RosterItem::Agent));
                    }
                }
                let rest: Vec<_> = all.iter().copied().filter(|a| !st.cfg.ai.is_pinned(&a.id) && m.section_of(&a.id).is_none()).collect();
                if !rest.is_empty() {
                    out.push(RosterItem::Header(tr("Other").into(), rest.len()));
                    out.extend(rest.into_iter().map(RosterItem::Agent));
                }
                if !m.channels.is_empty() {
                    out.push(RosterItem::Header(tr("Channels").into(), m.channels.len()));
                    out.extend(m.channels.iter().map(RosterItem::Channel));
                }
            } else {
                let rest: Vec<_> = all.iter().copied().filter(|a| !st.cfg.ai.is_pinned(&a.id)).collect();
                if !rest.is_empty() {
                    out.push(RosterItem::Header(tr("Agents").into(), rest.len()));
                    out.extend(rest.into_iter().map(RosterItem::Agent));
                }
            }
        }
    }
    out
}

fn roster_height(st: &State) -> f32 {
    roster_items(st)
        .iter()
        .map(|it| match it {
            RosterItem::Header(..) => ROSTER_HEAD + 4.0,
            RosterItem::Agent(_) | RosterItem::Channel(_) => ROSTER_ROW + 4.0,
            RosterItem::Empty(_) => 48.0,
        })
        .sum::<f32>()
}

fn roster_body(ui: &mut Ui, a: &mut Rect) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let active_id = st.mate().map(|m| m.id.as_str());
    for item in roster_items(st) {
        match item {
            RosterItem::Header(title, count) => {
                let mut hr = a.cut_top(ROSTER_HEAD);
                a.cut_top(4.0);
                ui.right(&count.to_string(), hr.cut_right(30.0), 11.5, 600, c.faint);
                ui.text(&title, hr, 12.0, 600, c.dim);
            }
            RosterItem::Empty(msg) => {
                let r = a.cut_top(48.0);
                ui.center(&msg, r, 12.5, 400, c.dim);
            }
            RosterItem::Agent(x) => {
                let r = a.cut_top(ROSTER_ROW);
                a.cut_top(4.0);
                let selected = active_id == Some(x.id.as_str());
                ui.plate(r, 12.0, if selected { c.track } else { c.well });
                let mut q = r.inset(10.0, 4.0);
                let pinned = st.cfg.ai.is_pinned(&x.id);
                let pin_r = q.cut_right(26.0).center(26.0, 26.0);
                q.cut_right(6.0);
                let click_r = q;
                let s = ui.spot(click_r, &x.title, 12.0, Act::Crew(Deed::Choose(x.id.clone())));
                s.alt = Act::Agent(x.id.clone());
                let icon_r = q.cut_left(32.0).center(30.0, 30.0);
                face(ui, x, icon_r, true);
                q.cut_left(10.0);
                let top = q.cut_top(19.0);
                ui.text(&x.title, top, 13.0, 600, c.text);
                let mut sub = status(x, now);
                if st.office.group == "pinned" {
                    if let Some(sec) = st.office.section_name(&x.id) {
                        sub = format!("{sub} · {sec}");
                    }
                }
                ui.text(&sub, q, 11.5, 400, state_colour(&c, x.phase).filter(|_| x.phase != Phase::Working).unwrap_or(c.dim));
                let pin_label = if pinned { tr("Unpin from island") } else { tr("Pin to island") };
                ui.icon_button(pin_r, if pinned { g::UNPIN } else { g::PIN }, pin_label, Act::Crew(Deed::Pin(x.id.clone())));
            }
            RosterItem::Channel(ch) => {
                let r = a.cut_top(ROSTER_ROW);
                a.cut_top(4.0);
                ui.plate(r, 12.0, c.well);
                let mut q = r.inset(10.0, 4.0);
                let badge = tr("Channel");
                let bw = ui.p.measure(badge, 11.0, 600) + 12.0;
                let br = q.cut_right(bw).center(bw, 20.0);
                ui.plate(br, 6.0, c.accent.alpha(0.18));
                ui.center(badge, br, 11.0, 600, c.accent);
                q.cut_right(8.0);
                ui.p.icon(g::CHAT, q.cut_left(22.0), 14.0, c.dim);
                q.cut_left(8.0);
                let top = if ch.title.is_empty() { q } else { q.cut_top(19.0) };
                ui.text(&ch.name, top, 13.0, 600, c.text);
                if !ch.title.is_empty() {
                    ui.text(&ch.title, q, 11.5, 400, c.dim);
                }
            }
        }
    }
}
pub fn body(ui: &mut Ui) {
    let (mut a, c, st) = (ui.p.area(), ui.c, ui.st);
    if st.office.roster {
        return roster_body(ui, &mut a);
    }
    let several = st.mate().filter(|_| st.office.threads).map(|one| (threads(st, one), st.thread(one))).filter(|s| s.0.len() > 1);
    if let Some((all, on)) = several {
        return choices(ui, &mut a, all, on);
    }
    let all = pieces(ui.st, ui.p.shared(), a.w);
    // The end comes into sight when something is added, and not when the last part only changes.
    ui.out.centre = Some(rect(0.0, a.h + 1e5, all.len() as f32, 0.0));
    for p in all {
        let r = a.cut_top(p.height());
        a.cut_top(GAP);
        match p {
            Piece::Stamp(s) => ui.center(&s, r, 11.0, 400, c.faint),
            Piece::Bubble { text, mine, w, .. } => {
                let b = rect(if mine { r.right() - w } else { r.x }, r.y, w, r.h);
                ui.plate(b, 14.0, if mine { c.accent } else { c.well });
                let color = if mine { c.on_accent } else { c.text };
                ui.p.text(&text, b.inset(EDGE, 8.0), TextStyle { size: 13.0, weight: 400, align: Align::Left, color, wrap: true });
                let s = ui.spot(b, &text, 14.0, Act::None);
                (s.glow, s.alt) = (None, Act::Copy(text.into()));
            }
            Piece::Now(s) => ui.p.text(&s, r.inset(4.0, 0.0), TextStyle { size: 12.5, weight: 400, align: Align::Left, color: c.dim, wrap: true }),
            Piece::Plate(p) => paint(ui, &mut { r }, vec![p]),
        }
    }
}

/// What the island says to those who cannot see it, and when it is pointed at.
pub fn detail(st: &State) -> String {
    let now = utc(st);
    on_bar(st).iter().map(|a| bar_core::i18n::pair(&a.title, status(a, now))).collect::<Vec<_>>().join("\n")
}
/// Where a click on the island leads.
pub fn open() -> Act {
    Act::Toggle(What::Widget(Island::Agents))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use bar_core::office::{Choice, Line, Mate, Question, Talk, Wish};
    fn agent(title: &str, phase: Phase, by: Maker) -> Agent {
        Agent { id: title.into(), title: title.into(), phase, by, since: 1000, ..Default::default() }
    }
    fn mate(id: &str, full: bool) -> Mate {
        Mate { id: id.into(), name: id.into(), full, ..Default::default() }
    }
    fn shared() -> Shared {
        bar_compose::Gfx::fonts().unwrap()
    }
    fn question(options: &[&str], many: bool) -> Question {
        Question { id: "q".into(), text: "Which one?".into(), options: options.iter().map(|o| Choice { label: o.to_string(), ..Default::default() }).collect(), many, ..Default::default() }
    }
    fn asks(st: &mut State, ask: Ask) {
        st.office.asks = vec![Request { agent: "asks".into(), id: "r".into(), ask }];
    }
    #[test]
    fn who_waits_comes_first_and_who_is_idle_can_be_left_out() {
        let mut st = state();
        st.agents = Some(vec![
            agent("done", Phase::Done, Maker::OpenBot),
            agent("idle", Phase::Idle, Maker::OpenBot),
            agent("works", Phase::Working, Maker::OpenBot),
            agent("asks", Phase::Question, Maker::OpenBot),
            agent("over", Phase::Done, Maker::Copilot),
            agent("goes on", Phase::Working, Maker::Copilot),
            Agent { project: "openbot-profile-a1".into(), ..agent("helper", Phase::Working, Maker::Copilot) },
            agent("left behind", Phase::Done, Maker::T3),
        ]);
        let names = |v: Vec<&Agent>| v.iter().map(|a| a.title.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(st.crew()), "asks works goes on done idle");
        st.cfg.ai.busy = true;
        assert_eq!(names(on_bar(&st)), "asks works goes on");
        st.cfg.ai.toggle(Maker::Copilot);
        // The pill and the icons of apps stay quiet unless they are to tell.
        assert!(st.busy_agents().is_empty());
        st.cfg.ai.toggle(Maker::OpenBot);
        assert!(st.crew().is_empty());
        st.cfg.ai.toggle(Maker::OpenBot);
        assert_eq!(st.crew().len(), 4);
    }
    #[test]
    fn pinned_agents_come_right_after_waiting_and_can_filter_the_bar() {
        let mut st = state();
        st.agents = Some(vec![
            agent("idle1", Phase::Idle, Maker::OpenBot),
            agent("works", Phase::Working, Maker::OpenBot),
            agent("asks", Phase::Question, Maker::OpenBot),
            agent("idle2", Phase::Idle, Maker::OpenBot),
        ]);
        st.cfg.ai.toggle_pin("idle2");
        assert!(st.cfg.ai.is_pinned("idle2"));
        let names = |v: Vec<&Agent>| v.iter().map(|a| a.title.clone()).collect::<Vec<_>>().join(" ");
        assert_eq!(names(st.crew()), "asks idle2 works idle1");
        st.cfg.ai.only_pinned = true;
        assert_eq!(names(on_bar(&st)), "idle2");
        st.cfg.ai.toggle_pin("idle2");
        assert!(!st.cfg.ai.is_pinned("idle2"));
        assert!(on_bar(&st).is_empty());
    }
    #[test]
    fn it_says_how_long() {
        let of = |p| status(&agent("a", p, Maker::OpenBot), 1180);
        assert_eq!([of(Phase::Working), of(Phase::Done), of(Phase::Idle), of(Phase::Failed)], ["At work · 3m", "Free", "Free", "Stopped by an error"]);
    }
    #[test]
    fn the_card_turns_to_whoever_needs_one() {
        let mut st = state();
        st.agents = Some(vec![agent("a", Phase::Idle, Maker::OpenBot), agent("open", Phase::Idle, Maker::OpenBot), agent("asks", Phase::Idle, Maker::OpenBot)]);
        let on = |st: &State| st.mate().unwrap().id.clone();
        assert_eq!(on(&st), "a");
        st.office.mates = vec![mate("a", false), mate("open", true)];
        assert_eq!(on(&st), "open", "the first one that can be written to");
        st.agents.as_mut().unwrap()[2].phase = Phase::Question;
        assert_eq!(on(&st), "asks");
        st.office.chosen = Some("a".into());
        assert_eq!(on(&st), "a");
        st.office.chosen = Some("gone".into());
        assert_eq!(on(&st), "asks");
        // Once the user starts writing or speaking to the shown agent, another one asking later must not take its place.
        let mut st = state();
        st.agents = Some(vec![agent("a", Phase::Idle, Maker::OpenBot), agent("b", Phase::Idle, Maker::OpenBot)]);
        st.office.mates = vec![mate("a", true), mate("b", true)];
        assert_eq!(on(&st), "a");
        st.pin_mate();
        st.agents.as_mut().unwrap()[1].phase = Phase::Question;
        assert_eq!(on(&st), "a");
        // What is half written keeps it there, nothing at all does not.
        st.drafts.insert(Field::Ask, bar_core::edit::TextBox::new("Hi"));
        st.free_mate();
        assert_eq!(on(&st), "a");
        st.drafts.clear();
        st.free_mate();
        assert_eq!(on(&st), "b");
        st.office.chosen = Some("a".into());
        st.pin_mate();
        st.free_mate();
        assert_eq!(on(&st), "a", "the user chose it");
    }
    /// The acts on the card in Home, or in the panel.
    fn acts(easel: &Easel, st: &State, whole: bool) -> Vec<Act> {
        let sh = shared();
        if whole {
            let ctx = screen(1080.0);
            let out = easel.draw(st, ctx, size(st, 900.0), draw);
            let scrolled = out.body.map(|(r, h)| easel.draw(st, ctx, (r.w, h), body).spots).unwrap_or_default();
            return out.spots.into_iter().chain(scrolled).map(|s| s.act).collect();
        }
        let h = card_height(st, &sh, 420.0, true).unwrap();
        let out = easel.draw(st, screen(1080.0), (420.0, h), |ui| card(ui, rect(0.0, 0.0, 420.0, h), true));
        assert!(out.spots.iter().all(|s| s.r.bottom() <= h - 10.0), "all is on the card");
        out.spots.into_iter().map(|s| s.act).collect()
    }
    #[test]
    fn only_who_is_open_all_the_way_can_be_written_to() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![agent("asks", Phase::Idle, Maker::OpenBot)]);
        let field = |st: &State| [false, true].map(|w| acts(&easel, st, w).iter().any(|a| matches!(a, Act::Field(Field::Ask))));
        assert_eq!(field(&st), [false; 2]);
        st.office.mates = vec![mate("asks", false)];
        assert_eq!(field(&st), [false; 2]);
        st.office.mates = vec![mate("asks", true)];
        assert_eq!(field(&st), [true; 2]);
        st.cfg.home.agents = false;
        assert!(card_height(&st, &shared(), 420.0, true).is_none());
    }
    #[test]
    fn a_question_has_its_answers_as_buttons() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![agent("asks", Phase::Question, Maker::OpenBot)]);
        st.office.mates = vec![mate("asks", true)];
        let plain = card_height(&st, &shared(), 420.0, true).unwrap();
        asks(&mut st, Ask::Questions(vec![question(&["One", "Two"], true), Question { text: "And why?".into(), ..Default::default() }]));
        assert!(card_height(&st, &shared(), 420.0, true).unwrap() > plain);
        let taken = |st: &State, whole| {
            let of = |a: Act| match a {
                Act::Crew(Deed::Take { request, label }) => Some(format!("{request}:{label}")),
                Act::Crew(Deed::Enough(r)) => Some(format!("{r}!")),
                _ => None,
            };
            acts(&easel, st, whole).into_iter().filter_map(of).collect::<Vec<_>>().join(" ")
        };
        assert_eq!([taken(&st, false), taken(&st, true)], ["r:One r:Two", "r:One r:Two"]);
        (st.office.about, st.office.ticks) = ("r".into(), vec!["Two".into()]);
        assert_eq!(taken(&st, false), "r:One r:Two r!", "several can be chosen, so somebody has to say when it is enough");
        st.office.given = vec![("q".into(), vec!["Two".into()])];
        assert_eq!(taken(&st, false), "", "the next one is answered in words");
    }
    #[test]
    fn the_panel_has_the_conversation_with_the_chosen_one() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![agent("a", Phase::Idle, Maker::OpenBot), agent("b", Phase::Idle, Maker::OpenBot)]);
        st.office.mates = vec![mate("a", true), mate("b", true)];
        st.office.chosen = Some("a".into());
        let line = |id: &str, mine, text: &str| Line { id: id.into(), mine, text: text.into(), at: 5000 };
        st.office.talk = Some(Talk { agent: "a".into(), lines: vec![line("1", true, "Hello"), line("2", false, "Hello to you")], ..Default::default() });
        let said = |st: &State| acts_alt(&easel, st).join(" / ");
        assert_eq!(said(&st), "Hello / Hello to you");
        // What was just sent is there at once, and not twice when the list has it.
        st.office.said = Some(Said { id: "s".into(), agent: "a".into(), name: "a".into(), text: "Go on".into(), reply: Reply::Waits });
        assert_eq!(said(&st), "Hello / Hello to you / Go on");
        st.office.talk.as_mut().unwrap().lines.push(line("3", true, "Go on"));
        assert_eq!(said(&st), "Hello / Hello to you / Go on");
        st.office.chosen = Some("b".into());
        assert_eq!(said(&st), "", "nobody else's words");
        let visits = acts(&easel, &st, true).iter().filter(|a| matches!(a, Act::Crew(Deed::Visit(_)))).count();
        assert_eq!(visits, 2);
    }
    #[test]
    fn a_thread_can_be_read_and_nothing_gets_into_the_main_chat_from_there() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![Agent { thread: "t1".into(), project: "Side job".into(), ..agent("asks", Phase::Done, Maker::OpenBot) }]);
        (st.office.mates, st.office.open) = (vec![mate("asks", true)], true);
        let line = |text: &str| Line { id: text.into(), mine: false, text: text.into(), at: 5000 };
        let one = |id: &str, title: &str| Thread { id: id.into(), title: title.into(), ..Default::default() };
        let all = vec![one("", ""), one("t1", "Side job"), one("t2", "")];
        let talk = |thread: &str, text: &str| Talk { agent: "asks".into(), thread: thread.into(), threads: all.clone(), lines: vec![line(text)], ..Default::default() };
        let can = |st: &State| {
            let all = acts(&easel, st, true);
            [all.iter().any(|a| matches!(a, Act::Field(Field::Ask))), all.iter().any(|a| matches!(a, Act::Crew(Deed::Speak)))]
        };
        // It opens where the agent has worked last, and that is no place to write before it is read, either.
        assert_eq!(can(&st), [false; 2]);
        assert!(st.office.hear(talk("t1", "In the thread"), Some("asks")));
        assert_eq!((acts_alt(&easel, &st).join(" / ").as_str(), can(&st)), ("In the thread", [false; 2]));
        assert!(!st.office.hear(talk("t1", "In the thread"), Some("asks")), "nothing new");
        // A question is answered from anywhere.
        asks(&mut st, Ask::Questions(vec![question(&["One"], false)]));
        assert_eq!(can(&st), [true; 2]);
        st.office.asks.clear();
        // All of them to choose from.
        let listed = |st: &State| acts(&easel, st, true).into_iter().filter_map(|a| if let Act::Crew(Deed::Thread(t)) = a { Some(t) } else { None }).collect::<Vec<_>>();
        assert_eq!(listed(&st), [""; 0]);
        st.office.threads = true;
        assert_eq!(listed(&st), ["", "t1", "t2"]);
        // The main one is chosen: what was asked for before that comes too late.
        (st.office.threads, st.office.thread) = (false, Some(("asks".into(), String::new())));
        assert!(!st.office.hear(talk("t1", "In the thread"), Some("asks")));
        assert!(!st.office.hear(talk("", "Of somebody else"), Some("other")));
        assert_eq!(acts_alt(&easel, &st), [""; 0]);
        assert!(st.office.hear(talk("", "In the main one"), Some("asks")));
        assert_eq!((acts_alt(&easel, &st).join(" / ").as_str(), can(&st)), ("In the main one", [true; 2]));
        // It stays there when the agent goes on elsewhere. One that was put away gives way to the main one.
        st.agents.as_mut().unwrap()[0].thread = "t2".into();
        assert_eq!(st.thread(st.mate().unwrap()), "");
        st.office.thread = Some(("asks".into(), "gone".into()));
        assert!(st.office.hear(talk("", "In the main one"), Some("asks")));
        assert_eq!(st.thread(st.mate().unwrap()), "");
        // Speech started to answer a question in a side thread never falls back to the main chat once the panel is closed.
        let one = st.mate().unwrap();
        assert!(st.may_say(false, one, false));
        assert!(!st.may_say(false, one, true));
    }
    /// What can be copied out of the conversation.
    fn acts_alt(easel: &Easel, st: &State) -> Vec<String> {
        let ctx = screen(1080.0);
        let Some((r, h)) = easel.draw(st, ctx, size(st, 900.0), draw).body else { return vec![] };
        let copied = |a: Act| if let Act::Copy(t) = a { Some(t) } else { None };
        easel.draw(st, ctx, (r.w, h), body).spots.into_iter().filter_map(|s| copied(s.alt)).collect()
    }
    #[test]
    fn one_can_speak_instead_of_typing() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![agent("a", Phase::Idle, Maker::OpenBot)]);
        let has = |st: &State| {
            let all = acts(&easel, st, true);
            [all.iter().any(|a| matches!(a, Act::Crew(Deed::Speak))), all.iter().any(|a| matches!(a, Act::Submit(_)))]
        };
        st.office.mates = vec![mate("a", false)];
        assert_eq!(has(&st), [false; 2], "nobody would get it");
        st.office.mates = vec![mate("a", true)];
        assert_eq!(has(&st), [true, false]);
        st.drafts.insert(Field::Ask, bar_core::edit::TextBox::new("Hi"));
        assert_eq!(has(&st), [true, true]);
        st.office.hears = Some(Hears::Something);
        assert_eq!(has(&st), [true, true], "to keep it, or to send it at once");
        st.office.hears = Some(Hears::Enough);
        assert_eq!(has(&st), [false, false], "it is already being written down");
    }
    #[test]
    fn nobody_allows_what_they_have_not_seen() {
        let easel = Easel::new();
        let mut st = state();
        st.agents = Some(vec![agent("asks", Phase::Question, Maker::OpenBot)]);
        st.office.mates = vec![mate("asks", true)];
        let may = |st: &State, whole| acts(&easel, st, whole).iter().filter(|a| matches!(a, Act::Crew(Deed::Allow { .. }))).count();
        asks(&mut st, Ask::Approval(Wish { command: "git push".into(), ..Default::default() }));
        assert_eq!([may(&st, false), may(&st, true)], [2, 2]);
        asks(&mut st, Ask::Approval(Wish { command: "echo a very long line; ".repeat(40), ..Default::default() }));
        assert_eq!([may(&st, false), may(&st, true)], [0, 2]);
        st.office.about = "r".into();
        st.office.answering = true;
        assert_eq!(may(&st, true), 0, "once is enough");
    }
}
