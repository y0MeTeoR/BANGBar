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
use bar_core::office::{self, Ask, Reply, Request};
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
const GAP: f32 = 8.0;
/// More do not fit next to each other on the card. Who waits or works comes first.
const ABREAST: usize = 9;
/// So many stand next to each other on the bar. The rest is a number.
pub const MOST: usize = 5;

/// Those on the bar.
pub fn on_bar(st: &State) -> Vec<&Agent> {
    let mut all = st.crew();
    all.retain(|a| !st.cfg.ai.busy || a.phase.waits() || a.phase == Phase::Working);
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
fn plates(st: &State, sh: &Shared, w: f32, whole: bool) -> Vec<Plate> {
    let Some(one) = st.mate() else { return vec![] };
    let mut out = vec![];
    let asks: Vec<_> = st.office.asked(&one.id).collect();
    if let Some(r) = asks.first() {
        let mut pen = Pen::new(sh, w, whole, true);
        request(st, &mut pen, one, r, asks.len());
        out.push(pen.plate);
    }
    if let Some(said) = st.office.said.as_ref().filter(|s| s.agent == one.id) {
        let mut pen = Pen::new(sh, w, whole, false);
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
    all.truncate(ABREAST);
    let place = |a: &Agent| st.agents.iter().flatten().position(|x| x.id == a.id);
    all.sort_by_key(|a| place(a));
    let mut r = a.cut_top(ROW);
    if over > 0 {
        ui.center(&format!("+{over}"), r.cut_right(30.0), 12.5, 600, c.dim);
    }
    let step = (r.w / all.len() as f32).min(ROW + 4.0);
    for x in all {
        let cell = r.cut_left(step).center(step.min(ROW) - 2.0, ROW - 2.0);
        let on = whole && x.id == one.id;
        if on {
            ui.plate(cell, 14.0, c.track);
        }
        let size = (cell.w - 6.0).min(42.0);
        face(ui, x, cell.center(size, size), false);
        let says = status(x, now);
        let s = ui.spot(cell, &x.title, 14.0, Act::Crew(if whole { Deed::Choose(x.id.clone()) } else { Deed::Visit(x.id.clone()) }));
        (s.role, s.detail, s.tip) = (if whole { Role::Radio(on) } else { Role::Button }, says.clone(), Some(bar_core::i18n::pair(&x.title, says)));
        s.alt = Act::Agent(x.id.clone());
    }
    if !whole {
        return;
    }
    let mut l = a.cut_top(LINE);
    l.cut_top(4.0);
    ui.icon_button(l.cut_right(24.0), g::WINDOW, &tr("Open {}").replace("{}", program(st, one)), Act::Agent(one.id.clone()));
    l.cut_right(6.0);
    let says = match one.project.as_str() {
        "" => status(one, now),
        p => format!("{} · {p}", status(one, now)),
    };
    let w = (ui.p.measure(&one.title, 13.5, 600) + 2.0).min(l.w * 0.5);
    ui.text(&one.title, l.cut_left(w), 13.5, 600, c.text);
    l.cut_left(8.0);
    ui.text(&says, l, 12.5, 400, state_colour(&c, one.phase).filter(|_| one.phase != Phase::Working).unwrap_or(c.dim));
}
fn program<'a>(st: &'a State, a: &Agent) -> &'a str {
    st.app_by(a.by).map_or(a.by.name(), |p| p.name.as_str())
}
/// Where one writes to the one on the card, or why that does not work from here.
fn foot(ui: &mut Ui, r: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(one) = st.mate() else { return };
    let o = &st.office;
    if one.by == Maker::OpenBot && o.full(&one.id) {
        let hint = match o.asked(&one.id).next().map(|r| &r.ask) {
            Some(Ask::Questions(_)) => tr("Answer {}…"),
            _ => tr("Ask {}…"),
        };
        ui.field(r, Field::Ask, &hint.replace("{}", &one.title), None, 13.0);
        if !st.draft(Field::Ask).trim().is_empty() {
            let b = rect(r.right() - 34.0, r.y, 34.0, r.h).center(28.0, 28.0);
            ui.p.fill(b, 14.0, c.accent);
            ui.p.icon(g::UP, b, 12.0, c.on_accent);
            ui.spot(b, tr("Send"), 14.0, Act::Submit(Field::Ask));
        }
        return;
    }
    let why = match one.by {
        Maker::OpenBot if !o.open => tr("OpenBot is closed").to_string(),
        Maker::OpenBot => tr("To write to {} from here, set “Local scripts” to Full in its settings in OpenBot").replace("{}", &one.title),
        _ => tr("Works in {}").replace("{}", program(st, one)),
    };
    let mut r = r;
    let w = ui.p.measure(tr("Open"), 13.0, 600) + 28.0;
    ui.button(r.cut_right(w).center(w, 30.0), None, tr("Open"), Kind::Normal, Act::Agent(one.id.clone()));
    r.cut_right(10.0);
    let h = ui.p.height(&why, 12.0, 400, r.w).min(r.h);
    ui.p.text(&why, r.center(r.w, h.ceil()), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: c.dim, wrap: true });
}

/// The card in Home, for those who have agents that stay. What is not `whole` has the faces alone. `w`: how wide it is.
pub fn card_height(st: &State, sh: &Shared, w: f32, whole: bool) -> Option<f32> {
    if !st.cfg.home.agents || !st.crew().iter().any(|a| a.by == Maker::OpenBot) {
        return None;
    }
    let rest = if whole { LINE + GAP + total(&plates(st, sh, w - 2.0 * EDGE, false)) + FOOT } else { 0.0 };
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
        let all = plates(ui.st, ui.p.shared(), a.w, false);
        paint(ui, &mut a, all);
        foot(ui, rect(a.x, a.y, a.w, FOOT));
    }
}

pub fn size(st: &State, sh: &Shared, max: f32) -> (f32, f32) {
    let all = if st.crew().is_empty() { 150.0 } else { ROW + LINE + GAP + total(&plates(st, sh, W - PAD * 2.0, true)) + FOOT };
    (W, (PAD * 2.0 + HEAD + all).min(max))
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
    let f = a.cut_bottom(FOOT);
    foot(ui, f);
    let all = total(&plates(ui.st, ui.p.shared(), a.w, true));
    if all > 0.0 {
        a.cut_bottom(GAP);
        ui.out.body = Some((a, all - GAP));
    }
}
pub fn body(ui: &mut Ui) {
    let mut a = ui.p.area();
    let all = plates(ui.st, ui.p.shared(), a.w, true);
    paint(ui, &mut a, all);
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
    use bar_core::office::{Choice, Mate, Question, Wish};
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
    }
    /// The acts on the card in Home, or in the panel.
    fn acts(easel: &Easel, st: &State, whole: bool) -> Vec<Act> {
        let sh = shared();
        if whole {
            let ctx = screen(1080.0);
            let out = easel.draw(st, ctx, size(st, &sh, 900.0), draw);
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
