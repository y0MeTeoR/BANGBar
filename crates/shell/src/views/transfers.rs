//! What is seen of `transfers`. Where it is called from: `views/features.rs`.
// Until it is written.
#![allow(dead_code)]
use super::bar::Flow;
use super::settings::List;
use crate::state::*;
use crate::ui::*;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["transfers.on"];
#[cfg(test)]
pub const STAYS: &[&str] = &[];

pub fn section(_l: &mut List) {}
/// What the search finds.
pub fn hits(_st: &State, _query: &str) -> Vec<Hit> {
    vec![]
}
pub fn size(_st: &State, _ctx: Ctx) -> (f32, f32) {
    (400.0, 300.0)
}
pub fn draw(_ui: &mut Ui) {}
/// The scrolled part, if `draw` declared one.
pub fn body(_ui: &mut Ui) {}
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
pub fn sample(_st: &mut State, _name: &str) -> Option<What> {
    None
}
