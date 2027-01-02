//! A notification on a card of its own, in a corner of the screen.
use crate::state::*;
use crate::ui::*;
use bar_compose::painter::Shared;
use bar_compose::{Align, TextStyle};
use bar_core::agents::Agent;
use bar_core::color::Color;
use bar_core::i18n::{pair, tr};
use bar_core::office::{self, Ask, Request};
use bar_core::{rect, Rect};

const W: f32 = 360.0;
/// Where the words begin, and how wide they may be.
const X: f32 = 66.0;
const WORDS: f32 = W - X - 18.0;
const TOP: f32 = 54.0;
/// Four lines.
const MOST: f32 = 68.0;

/// What it says, and where a click on it leads.
pub fn whole(t: &Toast) -> (String, Act) {
    let act = match &t.to {
        To::Sender | To::Flash | To::Timer(_) | To::Event(_) | To::Alarm(_) => Act::NoteOpen(t.note.id),
        To::Daily(k) => Act::Daily(Do::Show(*k)),
        To::Feature(to) => Act::Feature(to.act.clone()),
        To::Thread(id) => Act::Agent(id.clone()),
        To::Crew(id) => Act::Crew(Deed::Visit(id.clone())),
        To::File(p) if bar_core::downloads::starts_something(p) => Act::Reveal(p.clone()),
        To::File(p) => Act::Url(p.clone()),
        To::Update | To::Upgrade => Act::Open(What::Update),
    };
    (pair(t.note.whole_sender(), format!("{}. {}", t.note.title, t.note.body)), act)
}
/// A right click on it leads to a menu about whoever sent it, if that is not us.
pub fn about(st: &State, n: &bar_platform::notify::Note, flash: bool) -> Option<Act> {
    (!n.aumid.is_empty()).then(|| Act::Open(What::Menu(Menu::Sender(st.sender(n), flash))))
}
/// What else can be done about it: the words on the button, what they mean, and how wide it is.
pub fn extra(sh: &Shared, t: &Toast) -> Option<(String, &'static str, Act, f32)> {
    let (label, name, act) = match &t.to {
        To::Timer(_) | To::Alarm(_) => (format!("+5 {}", tr("min")), tr("Five more minutes"), Act::Snooze),
        To::Upgrade => (tr("Update now").into(), tr("Update now"), Act::Update),
        To::Feature(crate::features::Goto { button: Some((label, deed)), .. }) => (label.to_string(), *label, Act::Feature(deed.clone())),
        To::Event(Some(link)) => (tr("Join").into(), tr("Join"), Act::Join(link.clone())),
        _ => return None,
    };
    let w = sh.measure(&label, 13.0, 600, None).0.ceil() + 24.0;
    Some((label, name, act, w))
}
/// Who it is from, or the file or the colour it is about.
pub fn face(ui: &mut Ui, t: &Toast, r: Rect) {
    let n = &t.note;
    if let To::File(p) = &t.to {
        return ui.picture(&IconRef::File(p.clone()), r.center(32.0, 32.0));
    }
    match Color::parse(&n.body) {
        _ if !n.aumid.is_empty() || n.face.is_some() => ui.sender(n, r.center(34.0, 34.0)),
        Some(picked) => ui.p.fill(r.center(30.0, 30.0), 9.0, picked),
        None if n.app == bar_core::APP => super::welcome::mark(ui, r.center(26.0, 26.0)),
        None => ui.p.icon(g::BELL, r, 20.0, ui.c.dim),
    }
}

/// The persistent request card to keep on screen until the user answers or ignores it.
pub fn pending_req(st: &State) -> Option<(&Request, Option<&Agent>, String, usize)> {
    let r = st.office.pending_card()?;
    let agent = st.crew().into_iter().find(|a| a.id == r.agent);
    let name = agent.map(|a| a.title.clone()).or_else(|| st.office.mate(&r.agent).map(|m| m.name.clone())).unwrap_or_else(|| tr("Agents").into());
    Some((r, agent, name, st.office.pending_count()))
}

fn req_lines(st: &State, r: &Request, name: &str, left: usize) -> (String, String, String, Vec<(String, Kind, Act)>) {
    let o = &st.office;
    let mine = o.about == r.id;
    let more = |s: String| if left > 1 { format!("{s} · +{}", left - 1) } else { s };
    let mut keys = vec![];
    let (head, body, detail) = match &r.ask {
        Ask::Approval(w) => {
            let what = match w.kind {
                office::Kind::Command => tr("To run a command"),
                office::Kind::Files => tr("To change files"),
                office::Kind::Other => tr("To do something it may not do by itself"),
            };
            let body = if !w.command.is_empty() {
                w.command.clone()
            } else if !w.reason.is_empty() {
                w.reason.clone()
            } else {
                what.into()
            };
            let detail = if !w.command.is_empty() && !w.reason.is_empty() {
                format!("{what} · {}", w.reason)
            } else if !w.folder.is_empty() {
                w.folder.clone()
            } else {
                String::new()
            };
            if !(mine && o.answering) {
                keys.push((tr("Yes").into(), Kind::Primary, Act::Crew(Deed::Allow { request: r.id.clone(), accept: true })));
                keys.push((tr("Refuse").into(), Kind::Normal, Act::Crew(Deed::Allow { request: r.id.clone(), accept: false })));
            }
            (more(tr("{} asks for your permission").replace("{}", name)), body, detail)
        }
        Ask::Questions(all) => {
            let given = if mine { o.given.len() } else { 0 };
            let q = all.get(given);
            let step = if all.len() > 1 { format!(" {}/{}", given + 1, all.len()) } else { String::new() };
            let (body, detail) = match q {
                Some(q) => {
                    if !(mine && o.answering) {
                        for opt in &q.options {
                            let ticked = mine && o.ticks.contains(&opt.label);
                            keys.push((opt.label.clone(), if ticked { Kind::Primary } else { Kind::Normal }, Act::Crew(Deed::Take { request: r.id.clone(), label: opt.label.clone() })));
                        }
                        if q.many && mine && !o.ticks.is_empty() {
                            keys.push((tr("Send").into(), Kind::Primary, Act::Crew(Deed::Enough(r.id.clone()))));
                        }
                    }
                    (office::plain(&q.text), office::plain(&q.detail))
                }
                None => (String::new(), String::new()),
            };
            (more(tr("{} asks you").replace("{}", name) + &step), body, detail)
        }
        Ask::Elsewhere => {
            keys.push((tr("Open OpenBot").into(), Kind::Primary, Act::Agent(r.agent.clone())));
            (more(tr("{} needs you").replace("{}", name)), tr("This can only be done in OpenBot itself").into(), String::new())
        }
    };
    if !(mine && o.answering) {
        keys.push((tr("Open").into(), Kind::Quiet, Act::Crew(Deed::Visit(r.agent.clone()))));
        keys.push((tr("Ignore").into(), Kind::Quiet, Act::Crew(Deed::Ignore(r.id.clone()))));
    }
    let detail = if mine && o.answering {
        tr("Sending…").into()
    } else if mine && !o.trouble.is_empty() {
        o.trouble.clone()
    } else {
        detail
    };
    (head, body, detail, keys)
}

fn layout_keys(sh: &Shared, keys: &[(String, Kind, Act)], w: f32) -> (Vec<(Rect, String, Kind, Act)>, f32) {
    const H: f32 = 28.0;
    let (mut x, mut y, mut out) = (0.0, 0.0, vec![]);
    for (label, kind, act) in keys {
        let bw = (sh.measure(label, 12.5, 600, None).0.ceil() + 22.0).clamp(52.0, w);
        if x > 0.0 && x + bw > w {
            x = 0.0;
            y += H + 6.0;
        }
        out.push((rect(x, y, bw, H), label.clone(), *kind, act.clone()));
        x += bw + 6.0;
    }
    let total_h = out.iter().map(|k| k.0.bottom()).fold(0.0, f32::max);
    (out, total_h)
}

pub fn size(st: &State, sh: &Shared) -> (f32, f32) {
    if let Some((r, _, name, left)) = pending_req(st) {
        let (_, body, detail, keys) = req_lines(st, r, &name, left);
        let bh = if body.is_empty() { 0.0 } else { sh.measure(&body, 13.0, 600, Some(WORDS)).1.min(84.0).ceil() + 4.0 };
        let dh = if detail.is_empty() { 0.0 } else { sh.measure(&detail, 12.0, 400, Some(WORDS)).1.min(48.0).ceil() + 4.0 };
        let (_, kh) = layout_keys(sh, &keys, W - 28.0);
        return (W, 38.0 + bh + dh + 10.0 + kh + 14.0);
    }
    let body = st.toast.as_ref().map_or("", |t| &t.note.body);
    let h = if body.is_empty() { 0.0 } else { sh.measure(body, 12.5, 400, Some(WORDS)).1.min(MOST).ceil() + 1.0 };
    // The words and the button do not fit next to each other in every language.
    let button = if st.toast.as_ref().is_some_and(|t| t.to == To::Upgrade) { 36.0 } else { 0.0 };
    (W, TOP + h + 14.0 + button)
}
pub fn draw(ui: &mut Ui) {
    let (st, c, a) = (ui.st, ui.c, ui.p.area());
    if let Some((r, agent, name, left)) = pending_req(st) {
        let (head, body, detail, keys) = req_lines(st, r, &name, left);
        ui.plate(a, super::radius(st, &What::Note, (a.w, a.h)), c.warn.alpha(0.14));
        if let Some(ag) = agent {
            super::crew::face(ui, ag, rect(16.0, 14.0, 34.0, 34.0), false);
        } else {
            ui.p.icon(g::ROBOT, rect(16.0, 14.0, 34.0, 34.0), 20.0, c.warn);
        }
        let head_r = rect(X, 12.0, WORDS - 34.0, 20.0);
        ui.text(&head, head_r, 12.0, 600, c.warn);
        ui.spot(head_r, &head, 6.0, Act::Crew(Deed::Visit(r.agent.clone())));
        ui.icon_button(rect(a.w - 36.0, 8.0, 26.0, 26.0), g::CLOSE, tr("Ignore"), Act::Crew(Deed::Ignore(r.id.clone())));
        let mut y = 34.0;
        if !body.is_empty() {
            let bh = ui.p.shared().measure(&body, 13.0, 600, Some(WORDS)).1.min(84.0).ceil();
            ui.p.text(&body, rect(X, y, WORDS, bh), TextStyle { size: 13.0, weight: 600, align: Align::Left, color: c.text, wrap: true });
            y += bh + 4.0;
        }
        if !detail.is_empty() {
            let dh = ui.p.shared().measure(&detail, 12.0, 400, Some(WORDS)).1.min(48.0).ceil();
            let dcol = if st.office.about == r.id && !st.office.trouble.is_empty() { c.bad } else { c.dim };
            ui.p.text(&detail, rect(X, y, WORDS, dh), TextStyle { size: 12.0, weight: 400, align: Align::Left, color: dcol, wrap: true });
            y += dh + 4.0;
        }
        let (laid, _) = layout_keys(ui.p.shared(), &keys, a.w - 28.0);
        let ky = y + 6.0;
        for (kr, label, kind, act) in laid {
            ui.button(kr.offset(14.0, ky), None, &label, kind, act);
        }
        return;
    }
    let Some(t) = &st.toast else { return };
    let n = &t.note;
    let (label, act) = whole(t);
    let s = ui.spot(a, &label, super::radius(st, &What::Note, (a.w, a.h)), act);
    s.take = super::bar::offered(st);
    s.alt = about(st, n, t.to == To::Flash).unwrap_or(Act::None);
    face(ui, t, rect(16.0, 16.0, 36.0, 36.0));
    ui.text(&n.app, rect(X, 13.0, WORDS - 58.0, 17.0), 11.5, 400, c.faint);
    ui.headline(if n.title.is_empty() { &n.app } else { &n.title }, n.source.as_deref(), rect(X, 31.0, WORDS, 20.0), 13.5);
    ui.p.text(&n.body, rect(X, TOP, WORDS, a.h - TOP - 14.0), TextStyle { size: 12.5, weight: 400, align: Align::Left, color: c.dim, wrap: true });
    if let Some((label, name, act, w)) = extra(ui.p.shared(), t) {
        ui.button(rect(a.w - w - 14.0, a.h - 42.0, w, 28.0), None, &label, if t.to == To::Upgrade { Kind::Primary } else { Kind::Normal }, act).label = name.into();
    }
    ui.icon_button(rect(a.w - 38.0, 8.0, 28.0, 28.0), g::CLOSE, tr("Dismiss"), Act::NoteDismiss(n.id));
    if let To::File(p) = &t.to {
        ui.icon_button(rect(a.w - 68.0, 8.0, 28.0, 28.0), g::FOLDER, tr("Show in folder"), Act::Reveal(p.clone()));
    }
}
