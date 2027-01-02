//! What the program does for `voice`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::App;
use crate::features::{Input, Moment, News as FeatNews, Panel as FeatPanel};
use crate::jobs::Msg;
use crate::state::*;
use bar_core::config::Config;
use bar_core::date::Date;
use bar_core::edit::TextBox;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::{self, exact, long_date, percent, tr};
use bar_core::store::Todo;
use bar_core::voice::{self, Engine, Intent, Panel as VoicePanel, Pick, Playback, Power, WhisperModel};
use bar_platform as os;
use bar_platform::audio;
use bar_platform::media;
use bar_platform::speech::{CommandEvent, Heard, Trouble};
use bar_platform::util;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Duration;

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Listen,
    Stop,
    Cancel,
    Confirm,
    Dismiss,
    OpenApp(String),
    Download,
    CancelDownload,
    Remove,
    UseWindows,
    SearchWeb(String),
    OpenMicPrivacy,
    OpenSpeechPrivacy,
    RunSearch(String),
    OpenFromSpotlight,
}

/// What other threads tell.
pub enum News {
    Heard(u64, CommandEvent),
    Progress { done: u64, total: u64 },
    Fetched(Result<(), os::voice::Fault>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Idle,
    Preparing,
    Listening,
    Sound,
    Transcribing,
    WindowsTyping,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Notice {
    MissingLocal,
    Denied,
    MissingMic,
    OnlineOff,
    NothingUnderstood(String),
    NoApp(String),
    Other(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    pub intent: Intent,
    pub label: String,
    pub detail: String,
    pub enable_alarms: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppChoice {
    pub id: String,
    pub name: String,
    pub close: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Download {
    pub done: u64,
    pub total: u64,
    pub model: WhisperModel,
}

/// What the views show.
#[derive(Default)]
pub struct Model {
    pub phase: Phase,
    pub heard: String,
    pub last_done: Option<String>,
    pub notice: Option<Notice>,
    pub pending: Option<Pending>,
    pub choices: Vec<AppChoice>,
    pub installed_base: bool,
    pub installed_small: bool,
    pub has_openbot: bool,
    pub download: Option<Download>,
    pub download_err: Option<String>,
}

impl Model {
    pub fn model_installed(&self, m: WhisperModel) -> bool {
        match m {
            WhisperModel::Base => self.installed_base,
            WhisperModel::Small => self.installed_small,
        }
    }
    pub fn listening(&self) -> bool {
        matches!(self.phase, Phase::Preparing | Phase::Listening | Phase::Sound)
    }
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    ear: Option<os::speech::Ear>,
    turn: u64,
    cancel_dl: Option<Arc<AtomicBool>>,
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn voice_start(&mut self) {
        if !self.st.cfg.voice.on {
            return;
        }
        self.voice_probe();
    }

    /// The settings are others than `was`.
    pub fn voice_changed(&mut self, was: &Config) {
        let now = self.st.cfg.voice.clone();
        if was.voice.on && !now.on {
            self.voice_stop_ear();
            self.voice_cancel_download();
            self.st.more.voice = Model::default();
            if self.panel() == Some(&What::Feature(FeatPanel::Voice)) {
                self.close(false);
            }
        } else if now.on && (!was.voice.on || was.voice.model != now.model || was.voice.engine != now.engine) {
            self.voice_probe();
        }
        if was.voice.on != now.on || was.voice.keys != now.keys {
            self.take_keys();
        }
    }

    pub fn voice_moment(&mut self, m: Moment) {
        match m {
            Moment::Visible(false) | Moment::Ending => {
                self.voice_stop_ear();
                self.st.more.voice.pending = None;
                self.st.more.voice.choices.clear();
                self.st.more.voice.phase = Phase::Idle;
                self.dirty |= crate::views::topic::SEARCH;
            }
            _ => {}
        }
    }

    pub fn voice_tick(&mut self, _n: u8) {}

    pub fn voice_news(&mut self, n: News) {
        match n {
            News::Heard(turn, ev) => {
                if turn != self.to.more.voice.turn {
                    return;
                }
                self.voice_event(ev);
            }
            News::Progress { done, total } => {
                if let Some(d) = self.st.more.voice.download.as_mut() {
                    d.done = done;
                    d.total = total;
                    self.dirty |= crate::views::topic::VIEW | crate::views::topic::SEARCH;
                }
            }
            News::Fetched(res) => {
                self.to.more.voice.cancel_dl = None;
                self.st.more.voice.download = None;
                match res {
                    Ok(()) => {
                        self.st.more.voice.download_err = None;
                        self.st.more.voice.notice = None;
                        self.voice_probe();
                    }
                    Err(os::voice::Fault::Cancelled) => {
                        self.st.more.voice.download_err = None;
                    }
                    Err(os::voice::Fault::Space) => {
                        self.st.more.voice.download_err = Some(tr("Not enough disk space").into());
                    }
                    Err(os::voice::Fault::BadHash) => {
                        self.st.more.voice.download_err = Some(tr("File verification failed").into());
                    }
                    Err(_) => {
                        self.st.more.voice.download_err = Some(tr("Download failed").into());
                    }
                }
                self.dirty |= crate::views::topic::VIEW | crate::views::topic::SEARCH;
            }
        }
    }

    pub fn voice_do(&mut self, d: Do, at: At) {
        match d {
            Do::Listen => {
                if self.to.more.voice.ear.is_some() {
                    self.voice_finish_ear();
                } else {
                    self.voice_listen();
                }
            }
            Do::Stop => self.voice_finish_ear(),
            Do::Cancel => {
                self.voice_stop_ear();
                self.st.more.voice.phase = Phase::Idle;
                self.st.more.voice.pending = None;
                self.st.more.voice.choices.clear();
                self.st.more.voice.notice = None;
                self.dirty |= crate::views::topic::SEARCH;
            }
            Do::Confirm => {
                if let Some(p) = self.st.more.voice.pending.take() {
                    if p.enable_alarms && !self.st.cfg.daily.alarms {
                        self.set(|c| c.daily.alarms = true);
                    }
                    self.voice_run(p.intent, at);
                }
                self.dirty |= crate::views::topic::SEARCH;
            }
            Do::Dismiss => {
                self.st.more.voice.pending = None;
                self.st.more.voice.choices.clear();
                self.dirty |= crate::views::topic::SEARCH;
            }
            Do::OpenApp(id) => {
                self.st.more.voice.choices.clear();
                self.st.more.voice.pending = None;
                self.st.more.voice.last_done = Some(tr("Open {}").replace("{}", &self.st.app_name(&id)));
                self.act(Act::Launch(id), at);
                self.dirty |= crate::views::topic::SEARCH;
            }
            Do::Download => self.voice_fetch(),
            Do::CancelDownload => self.voice_cancel_download(),
            Do::Remove => {
                let _ = os::voice::remove();
                self.voice_probe();
                self.st.more.voice.download_err = None;
                self.dirty |= crate::views::topic::VIEW | crate::views::topic::SEARCH;
            }
            Do::UseWindows => self.voice_windows_typing(),
            Do::SearchWeb(q) => {
                let (_, url) = self.st.cfg.search.web(&q);
                self.close(false);
                self.act(Act::Url(url), at);
            }
            Do::OpenMicPrivacy => self.act(Act::Url("ms-settings:privacy-microphone".into()), at),
            Do::OpenSpeechPrivacy => self.act(Act::Url("ms-settings:privacy-speech".into()), at),
            Do::RunSearch(text) => {
                if !self.st.cfg.voice.on {
                    return;
                }
                self.open(What::Feature(FeatPanel::Voice), Some(at.monitor), None);
                self.st.drafts.insert(Field::Feature(Input::Command), TextBox::new(&text));
                self.voice_text(&text, true, at);
            }
            Do::OpenFromSpotlight => {
                if !self.st.cfg.voice.on {
                    return;
                }
                self.open(What::Feature(FeatPanel::Voice), Some(at.monitor), None);
                if self.st.cfg.voice.engine != Engine::Written {
                    self.voice_listen();
                }
            }
        }
    }

    /// The panel is about to open.
    pub fn voice_open(&mut self) {
        if !self.st.cfg.voice.on {
            return;
        }
        self.voice_probe();
        self.refresh_apps();
        self.st.more.voice.pending = None;
        self.st.more.voice.choices.clear();
        self.st.more.voice.notice = None;
        self.st.more.voice.last_done = None;
        self.st.more.voice.heard.clear();
        self.st.drafts.entry(Field::Feature(Input::Command)).or_default();
        self.set_field(Some(Field::Feature(Input::Command)));
        self.dirty |= crate::views::topic::SEARCH | crate::views::topic::EDIT;
    }

    /// Enter in one of its fields, or the button next to it.
    pub fn voice_submit(&mut self, f: Input, text: &str) {
        if f != Input::Command {
            return;
        }
        if self.to.more.voice.ear.is_some() {
            self.voice_finish_ear();
            return;
        }
        let from_windows = self.st.more.voice.phase == Phase::WindowsTyping;
        if from_windows {
            self.st.more.voice.phase = Phase::Idle;
        }
        // Typed input or Win+H confirmation: execute directly when safe; Win+H never auto-runs before Enter.
        let at = self.keyboard();
        self.voice_text(text, !from_windows, at);
    }

    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn voice_key(&mut self, n: u8, h: Hotkey) -> bool {
        if n != 0 || !h.fits() {
            return false;
        }
        // Refuse the shortcut already assigned to Quick search.
        let spotlight = self.st.cfg.spotlight.hotkey(os::keyboard::ids().len());
        if spotlight == Some(h) {
            self.st.more.voice.note_conflict();
            return false;
        }
        self.st.more.voice.notice = None;
        self.set(|c| c.voice.keys = h.to_string());
        true
    }

    /// The program ends.
    pub fn voice_leave(&mut self) {
        self.voice_stop_ear();
        self.voice_cancel_download();
    }

    /// Called when the voice panel closes or another dictation takes the microphone.
    pub fn voice_closed(&mut self) {
        self.voice_stop_ear();
        self.st.more.voice.pending = None;
        self.st.more.voice.choices.clear();
        if self.st.more.voice.phase == Phase::WindowsTyping {
            self.st.more.voice.phase = Phase::Idle;
        }
    }

    /// Open the voice panel from its global hotkey, or stop listening if already listening.
    pub fn voice_toggle_hotkey(&mut self) {
        if !self.st.cfg.voice.on {
            return;
        }
        if self.panel() == Some(&What::Feature(FeatPanel::Voice)) {
            if self.to.more.voice.ear.is_some() {
                self.voice_finish_ear();
            } else {
                self.close(true);
            }
            return;
        }
        let here = self.here();
        self.open(What::Feature(FeatPanel::Voice), Some(here), None);
        if self.st.cfg.voice.engine != Engine::Written {
            self.voice_listen();
        }
    }

    fn voice_probe(&mut self) {
        let m = &mut self.st.more.voice;
        m.installed_base = os::voice::installed("base");
        m.installed_small = os::voice::installed("small");
        let tag = self.st.cfg.voice.resolved_language();
        m.has_openbot = os::openbot::root().and_then(|r| os::speech::place(&r, tag)).is_some();
    }

    pub(crate) fn voice_stop_ear(&mut self) {
        self.to.more.voice.turn = self.to.more.voice.turn.wrapping_add(1);
        self.to.more.voice.ear = None;
        if self.st.more.voice.listening() {
            self.st.more.voice.phase = Phase::Idle;
        }
    }

    fn voice_finish_ear(&mut self) {
        if let Some(ear) = self.to.more.voice.ear.as_ref() {
            ear.stop();
            self.st.more.voice.phase = Phase::Transcribing;
            self.dirty |= crate::views::topic::SEARCH;
        }
    }

    fn voice_listen(&mut self) {
        self.voice_probe();
        // Starting voice commands stops agent dictation, and vice versa.
        self.stop_listening();
        self.voice_stop_ear();
        self.st.more.voice.notice = None;
        self.st.more.voice.pending = None;
        self.st.more.voice.choices.clear();
        self.st.more.voice.last_done = None;

        let engine = self.st.cfg.voice.engine;
        let model = self.st.cfg.voice.model;
        let has_local = self.st.more.voice.model_installed(model);
        let has_openbot = self.st.more.voice.has_openbot;
        match engine {
            Engine::Written => {
                self.set_field(Some(Field::Feature(Input::Command)));
                self.st.more.voice.phase = Phase::Idle;
            }
            Engine::Windows => self.voice_windows_typing(),
            Engine::Local => {
                if !has_local {
                    self.st.more.voice.notice = Some(Notice::MissingLocal);
                    self.st.more.voice.phase = Phase::Idle;
                } else {
                    self.voice_start_process("local", model.as_str());
                }
            }
            Engine::Auto => {
                if has_openbot {
                    self.voice_start_process("auto", model.as_str());
                } else if has_local {
                    self.voice_start_process("local", model.as_str());
                } else {
                    self.st.more.voice.notice = Some(Notice::MissingLocal);
                    self.st.more.voice.phase = Phase::Idle;
                }
            }
        }
        self.dirty |= crate::views::topic::SEARCH;
    }

    fn voice_start_process(&mut self, source: &str, model: &str) {
        let tag = self.st.cfg.voice.resolved_language();
        let turn = self.to.more.voice.turn.wrapping_add(1);
        self.to.more.voice.turn = turn;
        let link = self.link.clone();
        self.st.more.voice.phase = Phase::Preparing;
        let ear = os::speech::listen_command(tag, source, model, move |ev| {
            link.send(Msg::Feature(FeatNews::Voice(News::Heard(turn, ev))));
        });
        match ear {
            Some(e) => self.to.more.voice.ear = Some(e),
            None => {
                self.st.more.voice.phase = Phase::Idle;
                self.st.more.voice.notice = Some(Notice::MissingLocal);
            }
        }
    }

    fn voice_windows_typing(&mut self) {
        if os::voice::online_speech() == Some(false) {
            self.st.more.voice.notice = Some(Notice::OnlineOff);
            self.st.more.voice.phase = Phase::Idle;
            self.dirty |= crate::views::topic::SEARCH;
            return;
        }
        self.set_field(Some(Field::Feature(Input::Command)));
        if os::keys::dictate() {
            self.st.more.voice.phase = Phase::WindowsTyping;
            self.st.more.voice.notice = None;
        } else {
            self.st.more.voice.phase = Phase::Idle;
            self.st.more.voice.notice = Some(Notice::Other(tr("Windows could not listen").into()));
        }
        self.dirty |= crate::views::topic::SEARCH;
    }

    fn voice_event(&mut self, ev: CommandEvent) {
        match ev {
            CommandEvent::Ready => {
                if self.st.more.voice.phase == Phase::Preparing {
                    self.st.more.voice.phase = Phase::Listening;
                }
            }
            CommandEvent::Heard(Heard::Sound) => {
                self.st.more.voice.phase = Phase::Sound;
            }
            CommandEvent::Heard(Heard::Full) => {
                self.st.more.voice.phase = Phase::Transcribing;
            }
            CommandEvent::Heard(Heard::Text(s)) => {
                self.to.more.voice.ear = None;
                self.st.more.voice.phase = Phase::Idle;
                let text = s.trim().to_string();
                self.st.more.voice.heard = text.clone();
                self.st.drafts.insert(Field::Feature(Input::Command), TextBox::new(&text));
                self.dirty |= crate::views::topic::EDIT;
                let at = self.keyboard();
                self.voice_text(&text, self.st.cfg.voice.run_at_once, at);
            }
            CommandEvent::Heard(Heard::Nothing(t)) => {
                self.to.more.voice.ear = None;
                self.st.more.voice.phase = Phase::Idle;
                self.st.more.voice.notice = Some(match t {
                    Trouble::Denied => Notice::Denied,
                    Trouble::Missing => Notice::MissingMic,
                    Trouble::Silence(name) => Notice::Other(tr("Windows listens to {}").replace("{}", &name)),
                    Trouble::Engine => Notice::MissingLocal,
                    Trouble::Other => Notice::Other(tr("What was said could not be written down").into()),
                });
            }
        }
        self.dirty |= crate::views::topic::SEARCH;
    }

    fn voice_fetch(&mut self) {
        if self.to.more.voice.cancel_dl.is_some() {
            return;
        }
        let model = self.st.cfg.voice.model;
        let total = voice::total_size(model.as_str());
        let stop = Arc::new(AtomicBool::new(false));
        self.to.more.voice.cancel_dl = Some(stop.clone());
        self.st.more.voice.download = Some(Download { done: 0, total, model });
        self.st.more.voice.download_err = None;
        let link = self.link.clone();
        util::thread("voice-download", move || {
            let progress = link.clone();
            let res = os::voice::fetch(model.as_str(), stop, move |done, total| {
                progress.send(Msg::Feature(FeatNews::Voice(News::Progress { done, total })));
            });
            link.send(Msg::Feature(FeatNews::Voice(News::Fetched(res))));
        });
        self.dirty |= crate::views::topic::VIEW | crate::views::topic::SEARCH;
    }

    fn voice_cancel_download(&mut self) {
        if let Some(flag) = self.to.more.voice.cancel_dl.take() {
            flag.store(true, Relaxed);
        }
        self.st.more.voice.download = None;
    }

    /// Parse written or spoken command text and either run it immediately or show a confirmation/choice card.
    pub fn voice_text(&mut self, text: &str, auto_run: bool, at: At) {
        let trimmed = text.trim();
        self.st.more.voice.heard = trimmed.to_string();
        self.st.more.voice.notice = None;
        self.st.more.voice.pending = None;
        self.st.more.voice.choices.clear();
        self.st.more.voice.last_done = None;
        if trimmed.is_empty() {
            return;
        }
        let say = i18n::words();
        let now = util::local_now();
        let ctx = voice::Context { now, comma: i18n::decimal_comma(), points: false };
        let readings = voice::read(&say, trimmed, &ctx);
        let Some(first) = readings.first() else {
            self.st.more.voice.notice = Some(Notice::NothingUnderstood(trimmed.to_string()));
            self.dirty |= crate::views::topic::SEARCH;
            return;
        };
        let intent = first.intent.clone();
        let timer_runs = self.st.timer.is_some();
        let alarms_off = matches!(intent, Intent::Alarm(_) | Intent::In { .. }) && !self.st.cfg.daily.alarms;
        let must_ask = voice::needs_yes(&intent, timer_runs) || alarms_off || readings.len() > 1 || !first.whole || !auto_run;

        // Resolve apps before deciding whether to run immediately or present choices.
        if let Intent::Open(ref q) = intent {
            let pairs: Vec<(&str, &str)> = self.st.apps.iter().map(|a| (a.name.as_str(), a.target.as_str())).collect();
            match voice::pick(q, &pairs) {
                Pick::None => {
                    self.st.more.voice.notice = Some(Notice::NoApp(q.clone()));
                    self.dirty |= crate::views::topic::SEARCH;
                    return;
                }
                Pick::Several(indices) => {
                    self.st.more.voice.choices = indices.into_iter().filter_map(|i| self.st.apps.get(i).map(|a| AppChoice { id: a.id.clone(), name: a.name.clone(), close: false })).collect();
                    self.dirty |= crate::views::topic::SEARCH;
                    return;
                }
                Pick::Close(indices) => {
                    self.st.more.voice.choices = indices.into_iter().filter_map(|i| self.st.apps.get(i).map(|a| AppChoice { id: a.id.clone(), name: a.name.clone(), close: true })).collect();
                    self.dirty |= crate::views::topic::SEARCH;
                    return;
                }
                Pick::One(i) if !must_ask => {
                    if let Some(app) = self.st.apps.get(i).cloned() {
                        self.st.more.voice.last_done = Some(tr("Open {}").replace("{}", &app.name));
                        self.act(Act::Launch(app.id), at);
                    }
                    self.dirty |= crate::views::topic::SEARCH;
                    return;
                }
                Pick::One(_) => {}
            }
        }

        if must_ask {
            let (label, detail) = self.describe_intent(&intent, now, alarms_off);
            self.st.more.voice.pending = Some(Pending { intent, label, detail, enable_alarms: alarms_off });
            self.dirty |= crate::views::topic::SEARCH;
            return;
        }
        self.voice_run(intent, at);
    }

    fn describe_intent(&self, intent: &Intent, now: i64, alarms_off: bool) -> (String, String) {
        let left = self.st.timer.as_ref().map(|t| exact(t.left().as_secs() as i64));
        let main = match intent {
            Intent::Timer(s) if left.is_some() => tr("Replace the running timer ({} left)?").replace("{}", left.as_deref().unwrap_or("")),
            Intent::Timer(s) => tr("Start a {} timer").replace("{}", &exact(*s)),
            Intent::Stopwatch => tr("Start stopwatch").into(),
            Intent::TimerStop => tr("Stop the running timer ({} left)?").replace("{}", left.as_deref().unwrap_or("0s")),
            Intent::Alarm(w) => {
                let when = voice::alarm_when(w, now).map(|t| format!("{} {}", long_date(Date::of(t)), voice::clock_hhmm(t))).unwrap_or_default();
                let title = if w.title.is_empty() { tr("Alarm") } else { w.title.as_str() };
                tr("Add alarm “{}” ({})").replace("{}", title).replacen("{}", &when, 1)
            }
            Intent::In { secs, title } => {
                let t = if title.is_empty() { tr("Alarm") } else { title.as_str() };
                tr("Remind “{}” in {}").replace("{}", t).replacen("{}", &exact(*secs), 1)
            }
            Intent::Todo(e) => tr("Add to-do “{}”").replace("{}", &e.title),
            Intent::Open(q) => tr("Open {}").replace("{}", q),
            Intent::Search(q) => tr("Search “{}”").replace("{}", q),
            Intent::Calc { shown, .. } => tr("Result: {}").replace("{}", shown),
            Intent::VolumeStep(s) if *s >= 0 => tr("Volume up").into(),
            Intent::VolumeStep(_) => tr("Volume down").into(),
            Intent::VolumeSet(p) => tr("Set volume to {}").replace("{}", &percent(*p)),
            Intent::Mute(true) => tr("Mute").into(),
            Intent::Mute(false) => tr("Unmute").into(),
            Intent::Media(Playback::Play) => tr("Play").into(),
            Intent::Media(Playback::Pause) => tr("Pause").into(),
            Intent::Media(Playback::Next) => tr("Next").into(),
            Intent::Media(Playback::Previous) => tr("Previous").into(),
            Intent::Session(Power::Lock) => tr("Lock").into(),
            Intent::Session(Power::Sleep) => tr("Sleep").into(),
            Intent::Session(Power::Restart) => tr("Restart").into(),
            Intent::Session(Power::ShutDown) => tr("Shut down").into(),
            Intent::Session(Power::SignOut) => tr("Sign out").into(),
            Intent::EmptyBin => tr("Empty Recycle Bin").into(),
            Intent::Show(VoicePanel::Screenshot) => tr("Open screenshot").into(),
            Intent::Show(VoicePanel::Weather) => tr("Open weather").into(),
            Intent::Show(VoicePanel::Calendar) => tr("Open calendar").into(),
            Intent::Show(VoicePanel::Settings) => tr("Open settings").into(),
        };
        let detail = if alarms_off {
            tr("Enable alarms and add this?").into()
        } else if voice::needs_yes(intent, self.st.timer.is_some()) {
            tr("Confirm this action?").into()
        } else {
            String::new()
        };
        (main, detail)
    }

    fn voice_run(&mut self, intent: Intent, at: At) {
        let now = util::local_now();
        let (done, _) = self.describe_intent(&intent, now, false);
        match intent {
            Intent::Timer(secs) => {
                self.act(Act::Timer(secs.max(1)), at);
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Stopwatch => {
                self.act(Act::Stopwatch, at);
                self.st.more.voice.last_done = Some(done);
            }
            Intent::TimerStop => {
                self.act(Act::TimerStop, at);
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Alarm(w) => {
                self.st.daily.add_alarm(w, now);
                self.daily_changed();
                self.st.more.voice.last_done = Some(done);
            }
            Intent::In { secs, title } => {
                self.st.daily.put_off(title, now + secs.max(1));
                self.daily_changed();
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Todo(e) => {
                self.st.todos.push(Todo { text: e.title, done: false, day: e.day });
                self.todos_changed();
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Open(q) => {
                let pairs: Vec<(&str, &str)> = self.st.apps.iter().map(|a| (a.name.as_str(), a.target.as_str())).collect();
                match voice::pick(&q, &pairs) {
                    Pick::One(i) => {
                        if let Some(app) = self.st.apps.get(i).cloned() {
                            self.st.more.voice.last_done = Some(tr("Open {}").replace("{}", &app.name));
                            self.act(Act::Launch(app.id), at);
                        }
                    }
                    Pick::Several(idx) | Pick::Close(idx) => {
                        self.st.more.voice.choices = idx.into_iter().filter_map(|i| self.st.apps.get(i).map(|a| AppChoice { id: a.id.clone(), name: a.name.clone(), close: true })).collect();
                    }
                    Pick::None => {
                        self.st.more.voice.notice = Some(Notice::NoApp(q));
                    }
                }
            }
            Intent::Search(q) => {
                let (_, url) = self.st.cfg.search.web(&q);
                self.close(false);
                self.act(Act::Url(url), at);
            }
            Intent::Calc { shown, .. } => {
                self.st.more.voice.last_done = Some(tr("Result: {}").replace("{}", &shown));
            }
            Intent::VolumeStep(s) => {
                self.volume(s);
                self.st.more.voice.last_done = Some(done);
            }
            Intent::VolumeSet(p) => {
                let clamped = p.min(100);
                let _ = self.to.audio.send(audio::Cmd::Volume(clamped as f32 / 100.0));
                self.st.sound.volume = clamped as f32 / 100.0;
                self.st.sound.muted = clamped == 0;
                self.volume_shown();
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Mute(m) => {
                if self.st.sound.muted != m {
                    self.st.sound.muted = m;
                    let _ = self.to.audio.send(audio::Cmd::ToggleMute);
                    self.dirty |= crate::views::topic::SOUND;
                }
                self.volume_shown();
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Media(p) => {
                match p {
                    // Explicit Play/Pause: never a blind toggle.
                    Playback::Play => {
                        if let Some(t) = self.st.track.as_mut() {
                            if !t.playing {
                                (t.position, t.at, t.playing) = (t.now(), std::time::Instant::now(), true);
                                let _ = self.to.media.send(media::Cmd::Toggle);
                                self.dirty |= crate::views::topic::MEDIA;
                            }
                        }
                    }
                    Playback::Pause => {
                        if let Some(t) = self.st.track.as_mut() {
                            if t.playing {
                                (t.position, t.at, t.playing) = (t.now(), std::time::Instant::now(), false);
                                let _ = self.to.media.send(media::Cmd::Toggle);
                                self.dirty |= crate::views::topic::MEDIA;
                            }
                        }
                    }
                    Playback::Next => {
                        let _ = self.to.media.send(media::Cmd::Next);
                    }
                    Playback::Previous => {
                        let _ = self.to.media.send(media::Cmd::Prev);
                    }
                }
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Session(p) => {
                let s = match p {
                    Power::Lock => Session::Lock,
                    Power::Sleep => Session::Sleep,
                    Power::Restart => Session::Restart,
                    Power::ShutDown => Session::ShutDown,
                    Power::SignOut => Session::SignOut,
                };
                self.act(Act::Session(s), at);
            }
            Intent::EmptyBin => {
                util::thread("empty-bin", util::empty_recycle_bin);
                self.st.more.voice.last_done = Some(done);
            }
            Intent::Show(p) => {
                self.close(false);
                match p {
                    VoicePanel::Screenshot => self.act(Act::Url("ms-screenclip:".into()), at),
                    VoicePanel::Weather => self.act(Act::Open(What::Weather), at),
                    VoicePanel::Calendar => self.act(Act::Open(What::Calendar), at),
                    VoicePanel::Settings => self.act(Act::Open(What::Settings(Page::General)), at),
                }
            }
        }
        self.dirty |= crate::views::topic::SEARCH;
        let _ = Duration::ZERO;
    }
}

impl Model {
    fn note_conflict(&mut self) {
        self.notice = Some(Notice::Other(tr("Shortcut already used by Quick search").into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_reports_installed_and_listening_states() {
        let mut m = Model::default();
        assert!(!m.listening());
        assert!(!m.model_installed(WhisperModel::Base));
        m.installed_base = true;
        assert!(m.model_installed(WhisperModel::Base));
        assert!(!m.model_installed(WhisperModel::Small));
        m.phase = Phase::Listening;
        assert!(m.listening());
        m.phase = Phase::Transcribing;
        assert!(!m.listening());
    }
}
