//! What is seen of `voice`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::{keys_name, List};
use crate::features::{Deed, Feature, Input, Panel};
use crate::state::*;
use crate::ui::*;
use crate::voice::{Do, Notice, Phase};
use bar_core::config::Config;
use bar_core::i18n::{self, percent, tr};
use bar_core::voice::{self, Engine, Intent, WhisperModel};
use std::rc::Rc;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["voice.on", "voice.keys", "voice.engine", "voice.model", "voice.language", "voice.run_at_once"];
#[cfg(test)]
pub const STAYS: &[&str] = &[];

fn act(d: Do) -> Act {
    Act::Feature(Deed::Voice(d))
}

fn mb(bytes: u64) -> String {
    format!("{:.0} MB", bytes as f64 / (1024.0 * 1024.0))
}

pub fn section(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg.voice;
    let vm = &st.more.voice;
    l.section(tr("Voice commands"));
    l.toggle(tr("Voice commands"), tr("Type or speak commands for timers, apps, volume, media and reminders"), cfg.on, |c| c.voice.on ^= true);
    if !cfg.on {
        return;
    }
    let catching_here = st.catch_for == Some((Feature::Voice, 0)) && st.catching.is_some();
    let now = cfg.hotkey();
    let label = if catching_here { tr("Press the keys…").to_string() } else { now.map_or_else(|| tr("Choose…").into(), keys_name) };
    let about = if catching_here {
        if st.catching == Some(true) {
            if matches!(&vm.notice, Some(Notice::Other(s)) if !s.is_empty()) {
                tr("Shortcut already used by Quick search")
            } else {
                tr("These keys cannot be used. Take Win, Ctrl or Alt and another key")
            }
        } else {
            tr("Win, Ctrl or Alt together with another key. Esc to leave it as it is")
        }
    } else if now.is_none() {
        tr("No default shortcut. Choose one, or use the mic button in Quick search.")
    } else {
        tr("Click to choose another one")
    };
    l.button(tr("Shortcut"), about, &label, Act::CatchFor(Feature::Voice, 0));

    let eng_desc = match cfg.engine {
        Engine::Auto => tr("OpenBot, local model if downloaded, else written"),
        Engine::Local => tr("Uses the downloaded Whisper model on this PC"),
        Engine::Windows => tr("Win+H sends audio to Microsoft; press Enter to run"),
        Engine::Written => tr("No microphone or download needed"),
    };
    let engines = [
        (tr("Auto"), cfg.engine == Engine::Auto, Rc::new(|c: &mut Config| c.voice.engine = Engine::Auto) as Rc<dyn Fn(&mut Config)>),
        (tr("Local model"), cfg.engine == Engine::Local, Rc::new(|c: &mut Config| c.voice.engine = Engine::Local) as Rc<dyn Fn(&mut Config)>),
        (tr("Windows"), cfg.engine == Engine::Windows, Rc::new(|c: &mut Config| c.voice.engine = Engine::Windows) as Rc<dyn Fn(&mut Config)>),
        (tr("Written only"), cfg.engine == Engine::Written, Rc::new(|c: &mut Config| c.voice.engine = Engine::Written) as Rc<dyn Fn(&mut Config)>),
    ];
    l.pick(tr("Engine"), eng_desc, &engines);

    let models = [
        (tr("Base (~171 MB)"), cfg.model == WhisperModel::Base, Rc::new(|c: &mut Config| c.voice.model = WhisperModel::Base) as Rc<dyn Fn(&mut Config)>),
        (tr("Small (~386 MB)"), cfg.model == WhisperModel::Small, Rc::new(|c: &mut Config| c.voice.model = WhisperModel::Small) as Rc<dyn Fn(&mut Config)>),
    ];
    l.pick(tr("Recognition model"), tr("Audio stays on this PC. Nothing is downloaded until you ask."), &models);

    let langs = [
        (tr("Same as Bar"), cfg.language.is_empty(), Rc::new(|c: &mut Config| c.voice.language.clear()) as Rc<dyn Fn(&mut Config)>),
        ("Français", cfg.language == "fr", Rc::new(|c: &mut Config| c.voice.language = "fr".into()) as Rc<dyn Fn(&mut Config)>),
        ("English", cfg.language == "en", Rc::new(|c: &mut Config| c.voice.language = "en".into()) as Rc<dyn Fn(&mut Config)>),
    ];
    l.pick(tr("Command language"), "", &langs);

    l.toggle(tr("Run unambiguous commands right away"), tr("Risky actions and unclear app names still ask first"), cfg.run_at_once, |c| c.voice.run_at_once ^= true);

    if let Some(dl) = &vm.download {
        let pct = if dl.total > 0 { ((dl.done as f64 / dl.total as f64) * 100.0).round().clamp(0.0, 100.0) as u32 } else { 0 };
        let sub = format!("{} / {}", mb(dl.done), mb(dl.total));
        l.button(&tr("Downloading… {}").replace("{}", &percent(pct)), &sub, tr("Cancel"), act(Do::CancelDownload));
    } else if vm.model_installed(cfg.model) {
        l.button(tr("Local recognition is installed"), &mb(voice::total_size(cfg.model.as_str())), tr("Delete local model"), act(Do::Remove));
    } else {
        let sub = vm.download_err.as_deref().unwrap_or_else(|| tr("Audio stays on this PC. Nothing is downloaded until you ask."));
        l.button(tr("Local model"), sub, tr("Download local recognition"), act(Do::Download));
    }
    l.note(tr("Win+H sends your voice to Microsoft and requires Internet."));
}

/// What the search finds.
pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    if !st.cfg.voice.on {
        return vec![];
    }
    let q = query.trim();
    if q.is_empty() {
        return vec![];
    }
    let say = i18n::words();
    let ctx = voice::Context { now: st.now, comma: i18n::decimal_comma(), points: false };
    let readings = voice::read(&say, q, &ctx);
    let Some(first) = readings.first() else { return vec![] };
    // Avoid hijacking simple arithmetic results already handled by the built-in calculator.
    if matches!(first.intent, Intent::Calc { .. }) && !q.contains(' ') {
        return vec![];
    }
    vec![Hit { title: q.to_string(), sub: tr("Voice command").into(), icon: IconRef::Glyph(g::MIC), kind: tr("Command"), act: act(Do::RunSearch(q.to_string())), score: 985, more: vec![] }]
}

const W: f32 = 500.0;
const PAD: f32 = 16.0;

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let vm = &st.more.voice;
    let mut h = PAD + 48.0 + 10.0 + 30.0 + PAD;
    if !vm.heard.is_empty() && vm.last_done.is_some() {
        h += 40.0;
    }
    if vm.pending.is_some() {
        h += 96.0;
    } else if !vm.choices.is_empty() {
        h += 32.0 + vm.choices.len().min(3) as f32 * 42.0;
    } else if let Some(n) = &vm.notice {
        h += match n {
            Notice::MissingLocal => 126.0,
            Notice::NothingUnderstood(_) | Notice::Denied | Notice::OnlineOff => 78.0,
            Notice::MissingMic | Notice::NoApp(_) | Notice::Other(_) => 48.0,
        };
    } else if vm.download.is_some() {
        h += 54.0;
    }
    (W.min(ctx.w - 24.0), h.min(ctx.h - 24.0))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let vm = &st.more.voice;
    let mut a = ui.p.area().inset(PAD, PAD);

    // Top row: text field + mic/stop/close buttons.
    let mut top = a.cut_top(48.0);
    let close_r = top.cut_right(38.0).center(34.0, 34.0);
    let mic_r = top.cut_right(42.0).center(36.0, 36.0);
    top.cut_right(6.0);
    ui.field(top, Field::Feature(Input::Command), tr("Type a command…"), Some(g::SEARCH), 15.0);
    let (mic_gl, mic_label, mic_act) = if vm.listening() { (g::STOP, tr("Finish"), act(Do::Stop)) } else { (g::MIC, tr("Listen"), act(Do::Listen)) };
    ui.icon_button(mic_r, mic_gl, mic_label, mic_act);
    ui.icon_button(close_r, g::CLOSE, tr("Cancel"), Act::Close);

    a.cut_top(8.0);

    // Status line.
    let status = match vm.phase {
        Phase::Preparing => tr("Preparing…"),
        Phase::Listening => tr("Listening…"),
        Phase::Sound => tr("Heard sound…"),
        Phase::Transcribing => tr("Transcribing…"),
        Phase::WindowsTyping => tr("Win+H sends audio to Microsoft; press Enter to run"),
        Phase::Idle => {
            if let Some(done) = &vm.last_done {
                done.as_str()
            } else {
                tr("Voice commands")
            }
        }
    };
    let status_color = if vm.listening() { c.accent } else { c.dim };
    let mut srow = a.cut_top(30.0);
    if vm.listening() {
        let dot = srow.cut_left(14.0);
        ui.p.circle(dot.cx() - 2.0, dot.cy(), 4.0, c.accent);
        let cancel_w = ui.p.measure(tr("Cancel"), 12.5, 600) + 32.0;
        ui.button(srow.cut_right(cancel_w), None, tr("Cancel"), Kind::Normal, act(Do::Cancel));
    }
    ui.text(status, srow, 13.0, if vm.listening() { 600 } else { 400 }, status_color);

    if let Some(dl) = &vm.download {
        a.cut_top(10.0);
        let r = a.cut_top(40.0);
        ui.plate(r, 10.0, c.card);
        let mut q = r.inset(12.0, 0.0);
        let cw = ui.p.measure(tr("Cancel"), 12.0, 600) + 20.0;
        ui.button(q.cut_right(cw).center(cw, 28.0), None, tr("Cancel"), Kind::Normal, act(Do::CancelDownload));
        let pct = if dl.total > 0 { ((dl.done as f64 / dl.total as f64) * 100.0).round().clamp(0.0, 100.0) as u32 } else { 0 };
        ui.text(&tr("Downloading… {}").replace("{}", &percent(pct)), q, 13.0, 600, c.text);
        return;
    }

    // Heard line when an action completed.
    if !vm.heard.is_empty() && vm.last_done.is_some() && vm.pending.is_none() {
        a.cut_top(8.0);
        let r = a.cut_top(30.0);
        ui.plate(r, 8.0, c.track);
        ui.text(&tr("Heard: {}").replace("{}", &vm.heard), r.inset(10.0, 0.0), 12.5, 400, c.dim);
    }

    // Pending confirmation card: Cancel stays the safe default button.
    if let Some(p) = &vm.pending {
        a.cut_top(10.0);
        let card = a.cut_top(86.0);
        ui.card(card);
        let mut q = card.inset(12.0, 10.0);
        let mut btns = q.cut_bottom(32.0);
        let cancel_w = ui.p.measure(tr("Cancel"), 12.5, 600) + 28.0;
        let confirm_lbl = if p.enable_alarms { tr("Enable and add") } else { tr("Confirm") };
        let confirm_w = ui.p.measure(confirm_lbl, 12.5, 600) + 28.0;
        let cancel_r = btns.cut_right(cancel_w);
        btns.cut_right(8.0);
        let confirm_r = btns.cut_right(confirm_w);
        // Cancel is visually primary (safe default); Confirm is plain/normal so accidental clicks/Enter stay safe.
        ui.button(cancel_r, None, tr("Cancel"), Kind::Primary, act(Do::Dismiss));
        ui.button(confirm_r, None, confirm_lbl, Kind::Normal, act(Do::Confirm));
        ui.text(&p.label, q.cut_top(20.0), 13.5, 600, c.text);
        if !p.detail.is_empty() {
            ui.text(&p.detail, q, 12.0, 400, c.dim);
        }
        return;
    }

    // Disambiguation list (at most 3 choices).
    if !vm.choices.is_empty() {
        a.cut_top(10.0);
        ui.text(tr("Choose an app"), a.cut_top(20.0), 12.5, 600, c.dim);
        for ch in vm.choices.iter().take(3) {
            let r = a.cut_top(38.0).inset(0.0, 2.0);
            ui.plate(r, 8.0, c.card);
            let mut q = r.inset(10.0, 0.0);
            let btn_w = ui.p.measure(tr("Open"), 12.0, 600) + 22.0;
            ui.button(q.cut_right(btn_w).center(btn_w, 26.0), None, tr("Open"), Kind::Normal, act(Do::OpenApp(ch.id.clone())));
            ui.text(&ch.name, q, 13.0, 600, c.text);
        }
        return;
    }

    // Notices and explicit fallback buttons.
    if let Some(n) = &vm.notice {
        a.cut_top(10.0);
        match n {
            Notice::MissingLocal => {
                let card = a.cut_top(116.0);
                ui.card(card);
                let mut q = card.inset(12.0, 10.0);
                ui.text(tr("Local recognition is not downloaded yet."), q.cut_top(22.0), 13.0, 600, c.text);
                q.cut_top(6.0);
                let dl_lbl = tr("Download local recognition");
                let win_lbl = tr("Use Windows voice typing");
                ui.button(q.cut_top(32.0), None, dl_lbl, Kind::Primary, act(Do::Download));
                q.cut_top(6.0);
                ui.button(q.cut_top(32.0), None, win_lbl, Kind::Normal, act(Do::UseWindows));
            }
            Notice::NothingUnderstood(text) => {
                let card = a.cut_top(66.0);
                ui.card(card);
                let mut q = card.inset(12.0, 10.0);
                let btn_w = (ui.p.measure(tr("Search"), 12.5, 600) + 24.0).min(120.0);
                ui.button(q.cut_right(btn_w).center(btn_w, 30.0), None, tr("Search"), Kind::Normal, act(Do::SearchWeb(text.clone())));
                q.cut_right(8.0);
                ui.text(tr("Nothing understood"), q.cut_top(20.0), 13.0, 600, c.text);
                ui.text(&tr("Search the web for “{}”").replace("{}", text), q, 12.0, 400, c.dim);
            }
            Notice::Denied => {
                let card = a.cut_top(66.0);
                ui.card(card);
                let mut q = card.inset(12.0, 10.0);
                ui.text(tr("Microphone access denied"), q.cut_top(20.0), 13.0, 600, c.text);
                let lbl = tr("Open microphone settings");
                let bw = ui.p.measure(lbl, 12.0, 600) + 20.0;
                ui.button(q.cut_bottom(28.0).cut_left(bw), None, lbl, Kind::Normal, act(Do::OpenMicPrivacy));
            }
            Notice::OnlineOff => {
                let card = a.cut_top(66.0);
                ui.card(card);
                let mut q = card.inset(12.0, 10.0);
                ui.text(tr("Online speech privacy is off in Windows. Open settings to allow it."), q.cut_top(20.0), 12.5, 400, c.text);
                let lbl = tr("Open Windows privacy settings");
                let bw = ui.p.measure(lbl, 12.0, 600) + 20.0;
                ui.button(q.cut_bottom(28.0).cut_left(bw), None, lbl, Kind::Normal, act(Do::OpenSpeechPrivacy));
            }
            Notice::MissingMic => {
                let r = a.cut_top(38.0);
                ui.plate(r, 8.0, c.card);
                ui.text(tr("No microphone found"), r.inset(12.0, 0.0), 13.0, 400, c.dim);
            }
            Notice::NoApp(name) => {
                let r = a.cut_top(38.0);
                ui.plate(r, 8.0, c.card);
                ui.text(&tr("No app matched “{}”").replace("{}", name), r.inset(12.0, 0.0), 13.0, 400, c.dim);
            }
            Notice::Other(msg) => {
                let r = a.cut_top(38.0);
                ui.plate(r, 8.0, c.card);
                ui.text(msg, r.inset(12.0, 0.0), 13.0, 400, c.dim);
            }
        }
    }
}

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

/// Examples for `--render`.
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    let p = What::Feature(Panel::Voice);
    match name {
        "voice" => {
            st.cfg.voice.on = true;
            st.more.voice.phase = Phase::Idle;
            st.more.voice.heard = "Minuteur 5 minutes".into();
            st.more.voice.last_done = Some(tr("Start a {} timer").replace("{}", "5m"));
            Some(p)
        }
        "voice-listen" => {
            st.cfg.voice.on = true;
            st.more.voice.phase = Phase::Listening;
            Some(p)
        }
        "voice-confirm" => {
            st.cfg.voice.on = true;
            st.more.voice.pending =
                Some(crate::voice::Pending { intent: Intent::Session(voice::Power::Restart), label: tr("Restart").into(), detail: tr("Confirm this action?").into(), enable_alarms: false });
            Some(p)
        }
        "voice-missing" => {
            st.cfg.voice.on = true;
            st.more.voice.notice = Some(Notice::MissingLocal);
            Some(p)
        }
        "voice-choices" => {
            st.cfg.voice.on = true;
            st.more.voice.choices =
                vec![crate::voice::AppChoice { id: "a".into(), name: "Notes".into(), close: false }, crate::voice::AppChoice { id: "b".into(), name: "Notepad".into(), close: true }];
            Some(p)
        }
        "voice-settings" => {
            st.cfg.voice.on = true;
            Some(What::Settings(Page::Search))
        }
        "voice-spotlight" => {
            st.cfg.voice.on = true;
            Some(What::Spotlight)
        }
        _ => None,
    }
}
