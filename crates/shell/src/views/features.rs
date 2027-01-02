//! What is seen of the larger features. See `features.rs` in the folder above.
use super::bar::Flow;
use super::settings::List;
use super::topic::*;
use super::{android, calls, mail, notebooks, session, spaces, tiling, transfers, voice};
use crate::features::Panel;
use crate::state::*;
use crate::ui::*;
use bar_core::i18n::tr;

pub fn title(p: Panel) -> &'static str {
    match p {
        Panel::Spaces => tr("Spaces"),
        Panel::Resume => tr("Open again"),
        Panel::Notebooks => tr("Notebooks"),
        Panel::Call => tr("Call"),
        Panel::Transfers => tr("Downloads"),
        Panel::Voice => tr("Commands"),
        Panel::Mail => tr("Mail"),
        Panel::Android => tr("Phone"),
    }
}
/// All topics have their bit, so these take some that change about as often.
pub fn topics(p: Panel) -> u32 {
    VIEW | EDIT
        | ICONS
        | match p {
            Panel::Spaces | Panel::Resume => APPS,
            Panel::Notebooks => LISTS,
            Panel::Call => PRIVACY | TIMER,
            Panel::Transfers => TIMER,
            Panel::Voice => SEARCH,
            Panel::Mail => NOTES | CLOCK,
            Panel::Android => NOTES | NET,
        }
}
/// In the middle of the screen like a window. The others grow out of the pill.
pub fn in_the_middle(p: Panel) -> bool {
    matches!(p, Panel::Spaces | Panel::Resume | Panel::Notebooks | Panel::Voice)
}
/// Those among them that stay open next to other windows.
pub fn stays(p: Panel) -> bool {
    in_the_middle(p) && p != Panel::Voice
}
pub fn size(st: &State, ctx: Ctx, p: Panel) -> (f32, f32) {
    match p {
        Panel::Spaces => spaces::size(st, ctx),
        Panel::Resume => session::size(st, ctx),
        Panel::Notebooks => notebooks::size(st, ctx),
        Panel::Call => calls::size(st, ctx),
        Panel::Transfers => transfers::size(st, ctx),
        Panel::Voice => voice::size(st, ctx),
        Panel::Mail => mail::size(st, ctx),
        Panel::Android => android::size(st, ctx),
    }
}
pub fn draw(ui: &mut Ui, p: Panel) {
    match p {
        Panel::Spaces => spaces::draw(ui),
        Panel::Resume => session::draw(ui),
        Panel::Notebooks => notebooks::draw(ui),
        Panel::Call => calls::draw(ui),
        Panel::Transfers => transfers::draw(ui),
        Panel::Voice => voice::draw(ui),
        Panel::Mail => mail::draw(ui),
        Panel::Android => android::draw(ui),
    }
}
pub fn body(ui: &mut Ui, p: Panel) {
    match p {
        Panel::Spaces => spaces::body(ui),
        Panel::Resume => session::body(ui),
        Panel::Notebooks => notebooks::body(ui),
        Panel::Call => calls::body(ui),
        Panel::Transfers => transfers::body(ui),
        Panel::Voice => voice::body(ui),
        Panel::Mail => mail::body(ui),
        Panel::Android => android::body(ui),
    }
}

/// The page with the settings of each.
type Section = (&'static [&'static str], fn(&mut List));
fn of(p: Page) -> Vec<Section> {
    match p {
        Page::Apps => vec![(tiling::KEYS, tiling::section), (spaces::KEYS, spaces::section), (session::KEYS, session::section)],
        Page::Home => vec![(notebooks::KEYS, notebooks::section)],
        Page::Islands => vec![(calls::KEYS, calls::section)],
        Page::Alerts => vec![(transfers::KEYS, transfers::section)],
        Page::Search => vec![(voice::KEYS, voice::section)],
        Page::Feeds => vec![(mail::KEYS, mail::section)],
        Page::Privacy => vec![(android::KEYS, android::section)],
        _ => vec![],
    }
}
pub fn sections(l: &mut List, p: Page) {
    of(p).into_iter().for_each(|f| f.1(l));
}
pub fn keys(p: Page) -> Vec<&'static str> {
    of(p).into_iter().flat_map(|f| f.0).copied().collect()
}
#[cfg(test)]
pub fn kept() -> Vec<&'static str> {
    [tiling::STAYS, spaces::STAYS, session::STAYS, notebooks::STAYS, calls::STAYS, transfers::STAYS, voice::STAYS, mail::STAYS, android::STAYS].concat()
}

pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    [tiling::hits, spaces::hits, session::hits, notebooks::hits, calls::hits, transfers::hits, voice::hits, mail::hits, android::hits].into_iter().flat_map(|f| f(st, query)).collect()
}

/// What has the pill at rest before anything else, after the next event, and last of all.
pub const FIRST: [Panel; 2] = [Panel::Call, Panel::Android];
pub const THEN: [Panel; 1] = [Panel::Transfers];
pub const LAST: [Panel; 1] = [Panel::Mail];
pub fn in_pill(st: &State, among: &[Panel]) -> Option<Pill> {
    let wants = |p: &Panel| match p {
        Panel::Spaces => spaces::in_pill(st),
        Panel::Resume => session::in_pill(st),
        Panel::Notebooks => notebooks::in_pill(st),
        Panel::Call => calls::in_pill(st),
        Panel::Transfers => transfers::in_pill(st),
        Panel::Voice => voice::in_pill(st),
        Panel::Mail => mail::in_pill(st),
        Panel::Android => android::in_pill(st),
    };
    among.iter().copied().find(wants).map(Pill::Feature)
}
pub fn pill_act(st: &State, p: Panel) -> (String, Act) {
    match p {
        Panel::Spaces => spaces::pill_act(st),
        Panel::Resume => session::pill_act(st),
        Panel::Notebooks => notebooks::pill_act(st),
        Panel::Call => calls::pill_act(st),
        Panel::Transfers => transfers::pill_act(st),
        Panel::Voice => voice::pill_act(st),
        Panel::Mail => mail::pill_act(st),
        Panel::Android => android::pill_act(st),
    }
}
pub fn pill(f: &mut Flow, st: &State, p: Panel) {
    match (p, f.down()) {
        (Panel::Spaces, false) => spaces::pill(f, st),
        (Panel::Spaces, true) => spaces::pill_upright(f, st),
        (Panel::Resume, false) => session::pill(f, st),
        (Panel::Resume, true) => session::pill_upright(f, st),
        (Panel::Notebooks, false) => notebooks::pill(f, st),
        (Panel::Notebooks, true) => notebooks::pill_upright(f, st),
        (Panel::Call, false) => calls::pill(f, st),
        (Panel::Call, true) => calls::pill_upright(f, st),
        (Panel::Transfers, false) => transfers::pill(f, st),
        (Panel::Transfers, true) => transfers::pill_upright(f, st),
        (Panel::Voice, false) => voice::pill(f, st),
        (Panel::Voice, true) => voice::pill_upright(f, st),
        (Panel::Mail, false) => mail::pill(f, st),
        (Panel::Mail, true) => mail::pill_upright(f, st),
        (Panel::Android, false) => android::pill(f, st),
        (Panel::Android, true) => android::pill_upright(f, st),
    }
}
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    [tiling::sample, spaces::sample, session::sample, notebooks::sample, calls::sample, transfers::sample, voice::sample, mail::sample, android::sample].into_iter().find_map(|f| f(st, name))
}
