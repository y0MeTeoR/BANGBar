//! The agents of the programs on this PC: on their island, and in its panel.
use super::bar::{doing, utc};
use crate::state::*;
use crate::ui::*;
use bar_core::agents::{model_name, Agent, Maker, Phase, Today};
use bar_core::color::{Color, Palette};
use bar_core::config::Island;
use bar_core::date::Date;
use bar_core::i18n::{span, tr, weekday};
use bar_core::{rect, Rect};

const PAD: f32 = 18.0;
const HEAD: f32 = 34.0;
const ROW: f32 = 60.0;
const FOOT: f32 = 50.0;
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
/// Its first letter on its colour, or the sign of the program it works in. A ring tells that something goes on.
pub fn face(ui: &Ui, a: &Agent, r: Rect) {
    let size = r.w.min(r.h);
    let (ring, c) = (state_colour(&ui.c, a.phase), &ui.c);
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

/// What it does, and for how long or since when.
pub fn status(a: &Agent, now: i64) -> String {
    let ago = (a.since > 0).then(|| span((now - a.since).max(0)));
    match (a.phase, ago) {
        (Phase::Idle, _) => tr("Free").into(),
        (Phase::Done, Some(t)) => tr("Finished {} ago").replace("{}", &t),
        (Phase::Done | Phase::Failed, _) | (_, None) => doing(a.phase).into(),
        (p, Some(t)) => format!("{} · {t}", doing(p)),
    }
}

pub fn size(st: &State, max: f32) -> (f32, f32) {
    let n = st.crew().len();
    let list = if n == 0 { 150.0 } else { n as f32 * ROW - 6.0 };
    (380.0, (PAD * 2.0 + HEAD + list + foot(st)).min(max))
}
fn foot(st: &State) -> f32 {
    if day(st).is_some() {
        FOOT
    } else {
        0.0
    }
}
/// What OpenBot says about the day, unless it is left out.
fn day(st: &State) -> Option<&Today> {
    st.today.as_ref().filter(|_| st.cfg.ai.with(Maker::OpenBot))
}

/// `6.7M`, for numbers nobody wants to read to the end.
fn short(n: u64) -> String {
    let (v, unit) = match n {
        0..=999 => return n.to_string(),
        1_000..=999_499 => (n as f64 / 1e3, "k"),
        _ => (n as f64 / 1e6, "M"),
    };
    let s = if v < 10.0 { format!("{v:.1}") } else { format!("{v:.0}") };
    let s = s.trim_end_matches(".0").to_string();
    format!("{}{unit}", if bar_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}
/// A moment that is still to come: only the time if that is today.
fn when(st: &State, utc: i64) -> String {
    let local = bar_platform::util::to_local(utc);
    let (day, time) = (Date::of(local), st.clock(bar_core::date::minutes(local)));
    match day.days() - Date::of(st.now).days() {
        0 => time,
        1..=6 => format!("{} {time}", weekday(day.weekday())),
        n => format!("{} · {time}", tr("in {} days").replace("{}", &n.to_string())),
    }
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    ui.icon_button(rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    ui.text(tr("Agents"), a.cut_top(HEAD).inset(0.0, 0.0).offset(0.0, -5.0), 15.0, 600, c.text);
    if let Some(t) = day(st) {
        let mut f = a.cut_bottom(FOOT);
        f.cut_top(12.0);
        let mut done = tr("Runs finished today: {}").replace("{}", &t.done.to_string());
        if t.tokens > 0 {
            done += &format!(" · {}", tr("{} tokens").replace("{}", &short(t.tokens)));
        }
        ui.text(&done, f.cut_top(19.0), 12.5, 400, c.dim);
        if let Some((at, name)) = &t.next {
            ui.text(&format!("{} · {name}", tr("Next routine: {}").replace("{}", &when(st, *at))), f, 12.5, 400, c.dim);
        }
    }
    let n = st.crew().len();
    if n == 0 {
        return ui.empty(a, g::ROBOT, tr("No agents yet"), tr("They show here once one has worked on this PC"));
    }
    ui.out.body = Some((a, n as f32 * ROW - 6.0));
}
pub fn body(ui: &mut Ui) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    let mut a = ui.p.area();
    for one in st.crew() {
        let r = a.cut_top(ROW - 6.0);
        a.cut_top(6.0);
        ui.card(r);
        let (says, model) = (status(one, now), model_name(&one.model));
        ui.spot(r, &one.title, 16.0, Act::Agent(one.id.clone())).detail = says.clone();
        let mut q = r.inset(12.0, 8.0);
        face(ui, one, q.cut_left(34.0).center(34.0, 34.0));
        q.cut_left(11.0);
        let mut top = q.cut_top(20.0);
        let w = (ui.p.measure(&model, 11.5, 400) + 3.0).min(top.w * 0.5);
        ui.right(&model, top.cut_right(w), 11.5, 400, c.faint);
        ui.text(&one.title, rect(top.x, top.y, top.w - 8.0, top.h), 13.5, 600, c.text);
        // What waits for the user stands out, all else is quiet.
        let col = if one.phase.waits() || one.phase == Phase::Failed { state_colour(&c, one.phase).unwrap_or(c.dim) } else { c.dim };
        let says = if one.project.is_empty() { says } else { format!("{says} · {}", one.project) };
        ui.text(&says, q, 12.0, 400, col);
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
    fn agent(title: &str, phase: Phase, by: Maker) -> Agent {
        Agent { id: title.into(), title: title.into(), phase, by, since: 1000, ..Default::default() }
    }
    #[test]
    fn who_waits_comes_first_and_who_is_idle_can_be_left_out() {
        let look = bar_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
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
        assert_eq!([of(Phase::Working), of(Phase::Done), of(Phase::Idle)], ["At work · 3m", "Finished 3m ago", "Free"]);
        assert_eq!(status(&Agent { since: 0, ..agent("a", Phase::Done, Maker::T3) }, 1180), "Finished");
        assert_eq!([999, 1000, 9_949, 67_400, 6_688_283].map(short), ["999", "1k", "9.9k", "67k", "6.7M"]);
    }
}
