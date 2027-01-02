//! What the program does for `mail`. Where it is called from: `features.rs`.
// Until it is written.
#![allow(dead_code)]
use crate::acts::At;
use crate::app::App;
use crate::features::Moment;
use crate::state::*;
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    /// Until there is something.
    None,
}
/// What other threads tell.
pub enum News {}
/// What the views show.
#[derive(Default)]
pub struct Model {}
/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn mail_start(&mut self) {}
    /// The settings are others than `was`.
    pub fn mail_changed(&mut self, _was: &Config) {}
    pub fn mail_moment(&mut self, _m: Moment) {}
    pub fn mail_tick(&mut self, _n: u8) {}
    pub fn mail_news(&mut self, n: News) {
        match n {}
    }
    pub fn mail_do(&mut self, d: Do, _at: At) {
        match d {
            Do::None => {}
        }
    }
    /// The panel is about to open.
    pub fn mail_open(&mut self) {}
    /// Enter in one of its fields, or the button next to it.
    pub fn mail_submit(&mut self, _f: Input, _text: &str) {}
    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn mail_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }
    /// The program ends.
    pub fn mail_leave(&mut self) {}
}
