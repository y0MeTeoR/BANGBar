//! The one place where the larger features meet the rest of the program. Each has files of its own, `<name>.rs` and
//! `views/<name>.rs` here and one in `core` and in `platform`. The rest of the program knows none of them by name.
// Until all of them are written.
#![allow(dead_code)]
use crate::acts::At;
use crate::app::{App, Tick};
use crate::{android, calls, mail, notebooks, session, spaces, tiling, transfers, voice};
use bar_core::config::Config;
use bar_core::hotkey::Hotkey;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Feature {
    Tiling,
    Spaces,
    Session,
    Notebooks,
    Calls,
    Transfers,
    Voice,
    Mail,
    Android,
}

/// Their panels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Spaces,
    Resume,
    Notebooks,
    Call,
    Transfers,
    Voice,
    Mail,
    Android,
}

/// Their text fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Input {
    SpaceName,
    SpaceSite,
    SpaceArgs,
    NoteBody,
    NoteTitle,
    BookName,
    NoteFind,
    TransferKey,
    Command,
    MailAddress,
    MailHost,
    MailUser,
    MailPassword,
    AndroidReply,
    AndroidSms,
    AndroidTo,
    AndroidAddress,
}
impl Input {
    pub fn feature(self) -> Feature {
        match self {
            Input::SpaceName | Input::SpaceSite | Input::SpaceArgs => Feature::Spaces,
            Input::NoteBody | Input::NoteTitle | Input::BookName | Input::NoteFind => Feature::Notebooks,
            Input::TransferKey => Feature::Transfers,
            Input::Command => Feature::Voice,
            Input::MailAddress | Input::MailHost | Input::MailUser | Input::MailPassword => Feature::Mail,
            Input::AndroidReply | Input::AndroidSms | Input::AndroidTo | Input::AndroidAddress => Feature::Android,
        }
    }
    /// Dots stand for what is typed, it is never copied out, and no screen reader is told.
    pub fn secret(self) -> bool {
        matches!(self, Input::TransferKey | Input::MailPassword)
    }
}

/// What a click on a notification of theirs does, and the words on a button next to it.
#[derive(Clone, Debug, PartialEq)]
pub struct Goto {
    pub act: Deed,
    pub button: Option<(&'static str, Deed)>,
}

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Deed {
    Tiling(tiling::Do),
    Spaces(spaces::Do),
    Session(session::Do),
    Notebooks(notebooks::Do),
    Calls(calls::Do),
    Transfers(transfers::Do),
    Voice(voice::Do),
    Mail(mail::Do),
    Android(android::Do),
}

/// What other threads tell.
pub enum News {
    Tiling(tiling::News),
    Spaces(spaces::News),
    Session(session::News),
    Notebooks(notebooks::News),
    Calls(calls::News),
    Transfers(transfers::News),
    Voice(voice::News),
    Mail(mail::News),
    Android(android::News),
}

/// What the views show of them, part of `State`.
#[derive(Default)]
pub struct Models {
    pub tiling: tiling::Model,
    pub spaces: spaces::Model,
    pub session: session::Model,
    pub notebooks: notebooks::Model,
    pub calls: calls::Model,
    pub transfers: transfers::Model,
    pub voice: voice::Model,
    pub mail: mail::Model,
    pub android: android::Model,
}

/// What runs for them.
#[derive(Default)]
pub struct Services {
    pub tiling: tiling::Service,
    pub spaces: spaces::Service,
    pub session: session::Service,
    pub notebooks: notebooks::Service,
    pub calls: calls::Service,
    pub transfers: transfers::Service,
    pub voice: voice::Service,
    pub mail: mail::Service,
    pub android: android::Service,
}

/// What happens around them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moment {
    /// The list of windows was read.
    Windows,
    /// Once in a while, and when a screen is covered or free again.
    Look,
    Minute,
    /// The screens are others, or about to be. `Settled` once the bar stands on them again.
    Display,
    Settled,
    Resumed,
    /// The screen went on or off, or the session was locked or unlocked.
    Visible(bool),
    /// The network is another one, or its state.
    Net,
    /// Some program began or stopped to use the microphone.
    InUse,
    /// Windows asks whether it may end the session, before anything is saved. `Stayed`: it does not end after all.
    Ending,
    Stayed,
}

/// Before the bar is there: puts right what a copy that did not end properly has left behind.
pub fn mend() {
    tiling::mend();
}

impl App {
    pub fn features_start(&mut self) {
        if self.run.trial || self.run.hands_off {
            return;
        }
        self.tiling_start();
        self.spaces_start();
        self.session_start();
        self.notebooks_start();
        self.calls_start();
        self.transfers_start();
        self.voice_start();
        self.mail_start();
        self.android_start();
    }
    pub fn features_changed(&mut self, was: &Config) {
        if self.run.trial || self.run.hands_off {
            return;
        }
        self.tiling_changed(was);
        self.spaces_changed(was);
        self.session_changed(was);
        self.notebooks_changed(was);
        self.calls_changed(was);
        self.transfers_changed(was);
        self.voice_changed(was);
        self.mail_changed(was);
        self.android_changed(was);
    }
    pub fn features_moment(&mut self, m: Moment) {
        self.tiling_moment(m);
        self.spaces_moment(m);
        self.session_moment(m);
        self.notebooks_moment(m);
        self.calls_moment(m);
        self.transfers_moment(m);
        self.voice_moment(m);
        self.mail_moment(m);
        self.android_moment(m);
    }
    pub fn features_leave(&mut self) {
        self.tiling_leave();
        self.spaces_leave();
        self.session_leave();
        self.notebooks_leave();
        self.calls_leave();
        self.transfers_leave();
        self.voice_leave();
        self.mail_leave();
        self.android_leave();
    }
    /// Their timers: each has 256 of its own. Started with `self.after(Tick::Feature(Feature::Mail, 1), 500)`.
    pub fn features_tick(&mut self, f: Feature, n: u8) {
        match f {
            Feature::Tiling => self.tiling_tick(n),
            Feature::Spaces => self.spaces_tick(n),
            Feature::Session => self.session_tick(n),
            Feature::Notebooks => self.notebooks_tick(n),
            Feature::Calls => self.calls_tick(n),
            Feature::Transfers => self.transfers_tick(n),
            Feature::Voice => self.voice_tick(n),
            Feature::Mail => self.mail_tick(n),
            Feature::Android => self.android_tick(n),
        }
    }
    pub fn features_news(&mut self, n: News) {
        match n {
            News::Tiling(n) => self.tiling_news(n),
            News::Spaces(n) => self.spaces_news(n),
            News::Session(n) => self.session_news(n),
            News::Notebooks(n) => self.notebooks_news(n),
            News::Calls(n) => self.calls_news(n),
            News::Transfers(n) => self.transfers_news(n),
            News::Voice(n) => self.voice_news(n),
            News::Mail(n) => self.mail_news(n),
            News::Android(n) => self.android_news(n),
        }
    }
    pub fn features_do(&mut self, d: Deed, at: At) {
        match d {
            Deed::Tiling(d) => self.tiling_do(d, at),
            Deed::Spaces(d) => self.spaces_do(d, at),
            Deed::Session(d) => self.session_do(d, at),
            Deed::Notebooks(d) => self.notebooks_do(d, at),
            Deed::Calls(d) => self.calls_do(d, at),
            Deed::Transfers(d) => self.transfers_do(d, at),
            Deed::Voice(d) => self.voice_do(d, at),
            Deed::Mail(d) => self.mail_do(d, at),
            Deed::Android(d) => self.android_do(d, at),
        }
    }
    pub fn features_open(&mut self, p: Panel) {
        match p {
            Panel::Spaces => self.spaces_open(),
            Panel::Resume => self.session_open(),
            Panel::Notebooks => self.notebooks_open(),
            Panel::Call => self.calls_open(),
            Panel::Transfers => self.transfers_open(),
            Panel::Voice => self.voice_open(),
            Panel::Mail => self.mail_open(),
            Panel::Android => self.android_open(),
        }
    }
    pub fn features_submit(&mut self, f: Input, text: &str) {
        match f.feature() {
            Feature::Tiling => self.tiling_submit(f, text),
            Feature::Spaces => self.spaces_submit(f, text),
            Feature::Session => self.session_submit(f, text),
            Feature::Notebooks => self.notebooks_submit(f, text),
            Feature::Calls => self.calls_submit(f, text),
            Feature::Transfers => self.transfers_submit(f, text),
            Feature::Voice => self.voice_submit(f, text),
            Feature::Mail => self.mail_submit(f, text),
            Feature::Android => self.android_submit(f, text),
        }
    }
    /// The next keys are the shortcut with that number of a feature, unless it is the one that is being chosen already.
    pub fn catch_for(&mut self, f: Feature, n: u8) {
        let again = self.st.catch_for == Some((f, n));
        self.catch_keys(false);
        if !again {
            self.st.catch_for = Some((f, n));
            self.catch_keys(true);
        }
    }
    pub fn features_key(&mut self, f: Feature, n: u8, h: Hotkey) -> bool {
        match f {
            Feature::Tiling => self.tiling_key(n, h),
            Feature::Spaces => self.spaces_key(n, h),
            Feature::Session => self.session_key(n, h),
            Feature::Notebooks => self.notebooks_key(n, h),
            Feature::Calls => self.calls_key(n, h),
            Feature::Transfers => self.transfers_key(n, h),
            Feature::Voice => self.voice_key(n, h),
            Feature::Mail => self.mail_key(n, h),
            Feature::Android => self.android_key(n, h),
        }
    }
    /// How long a timer of a feature still takes is nobody else's business.
    pub fn features_cancel(&mut self, f: Feature) {
        for n in 0..=u8::MAX {
            self.cancel(Tick::Feature(f, n));
        }
    }
}
