//! What somebody says or writes, read as something to do.
use crate::calc;
use crate::daily;
use crate::date::{minutes, Date};
use crate::dictation::RATE;
use crate::hotkey::Hotkey;
use crate::i18n::{self, Words};
use crate::quickadd;
use crate::search;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Engine {
    #[default]
    Auto,
    Local,
    Windows,
    Written,
}
impl Engine {
    pub const ALL: [Engine; 4] = [Engine::Auto, Engine::Local, Engine::Windows, Engine::Written];
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WhisperModel {
    #[default]
    Base,
    Small,
}
impl WhisperModel {
    pub const ALL: [WhisperModel; 2] = [WhisperModel::Base, WhisperModel::Small];
    pub fn as_str(self) -> &'static str {
        match self {
            WhisperModel::Base => "base",
            WhisperModel::Small => "small",
        }
    }
    pub fn folder(self) -> &'static str {
        match self {
            WhisperModel::Base => "whisper-base-int8",
            WhisperModel::Small => "whisper-small-int8",
        }
    }
    pub fn whisper_files(self) -> [&'static str; 3] {
        match self {
            WhisperModel::Base => ["base-encoder.int8.onnx", "base-decoder.int8.onnx", "base-tokens.txt"],
            WhisperModel::Small => ["small-encoder.int8.onnx", "small-decoder.int8.onnx", "small-tokens.txt"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct VoiceCfg {
    pub on: bool,
    /// Shortcut chosen by the user; empty means none (never forced by default).
    pub keys: String,
    pub engine: Engine,
    pub model: WhisperModel,
    /// Empty means the UI language when supported, else English.
    pub language: String,
    /// Execute unambiguous, lossless commands immediately after hearing them.
    pub run_at_once: bool,
}
impl Default for VoiceCfg {
    fn default() -> Self {
        Self { on: false, keys: String::new(), engine: Engine::Auto, model: WhisperModel::Base, language: String::new(), run_at_once: true }
    }
}
impl VoiceCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {
        let trimmed = self.keys.trim();
        if !trimmed.is_empty() && Hotkey::parse(trimmed).is_none_or(|h| !h.fits()) {
            self.keys.clear();
        } else {
            self.keys = trimmed.to_string();
        }
        let lang = self.language.trim().to_ascii_lowercase();
        if !lang.is_empty() && i18n::find(&lang).is_none() {
            self.language.clear();
        } else {
            self.language = lang;
        }
    }
    pub fn hotkey(&self) -> Option<Hotkey> {
        if !self.on || self.keys.trim().is_empty() {
            return None;
        }
        Hotkey::parse(self.keys.trim()).filter(|h| h.fits())
    }
    /// Whisper language code: explicit setting if valid, else UI language if supported by our command words, else English.
    pub fn resolved_language(&self) -> &'static str {
        if !self.language.is_empty() {
            if let Some(loc) = i18n::find(&self.language) {
                return whisper_code(loc.code);
            }
        }
        let ui = i18n::language_code();
        if i18n::find(ui).is_some_and(|l| !l.words().voice.is_empty()) {
            whisper_code(ui)
        } else {
            "en"
        }
    }
}
fn whisper_code(code: &str) -> &'static str {
    match code {
        "zh-cn" | "zh-tw" => "zh",
        "nb" => "no",
        c => i18n::find(c).map_or("en", |l| l.code),
    }
}

/// Downloadable speech engine, VAD, or Whisper model file with pinned SHA-256.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct File {
    pub url: &'static str,
    pub name: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

pub const ENGINE_DLLS: &[&str] = &["sherpa-onnx-c-api.dll", "onnxruntime.dll", "onnxruntime_providers_shared.dll"];
pub const VAD_NAME: &str = "silero_vad_v5.onnx";

pub const ENGINE_FILE: File = File {
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.3/sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-no-tts-lib.tar.bz2",
    name: "sherpa-onnx-v2.0.3-win-x64-shared-MT-Release-no-tts-lib.tar.bz2",
    size: 8_307_815,
    sha256: "06bfa330d96cba1963fc7f43df1049db785e0662724a15ff8eb8467d3086db16",
};

pub const VAD_FILE: File = File {
    url: "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad_v5.onnx",
    name: "silero_vad_v5.onnx",
    size: 2_313_101,
    sha256: "6b99cbfd39246b6706f98ec13c7c50c6b299181f2474fa05cbc8046acc274396",
};

const BASE_FILES: [File; 5] = [
    ENGINE_FILE,
    VAD_FILE,
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/bb53ee204431c90d314c1cc08d28d23e5b7927cc/base-encoder.int8.onnx",
        name: "models/whisper-base-int8/base-encoder.int8.onnx",
        size: 29_120_534,
        sha256: "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11",
    },
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/bb53ee204431c90d314c1cc08d28d23e5b7927cc/base-decoder.int8.onnx",
        name: "models/whisper-base-int8/base-decoder.int8.onnx",
        size: 130_672_026,
        sha256: "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d",
    },
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/bb53ee204431c90d314c1cc08d28d23e5b7927cc/base-tokens.txt",
        name: "models/whisper-base-int8/base-tokens.txt",
        size: 816_730,
        sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    },
];

const SMALL_FILES: [File; 5] = [
    ENGINE_FILE,
    VAD_FILE,
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/8f3c18b358db4d1f2fc1eae49d75cd20989e4309/small-encoder.int8.onnx",
        name: "models/whisper-small-int8/small-encoder.int8.onnx",
        size: 112_442_483,
        sha256: "4cbe7b22fa9026b843b60a68640c747de05bafb1a11b57edc0e66c232d9f33a9",
    },
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/8f3c18b358db4d1f2fc1eae49d75cd20989e4309/small-decoder.int8.onnx",
        name: "models/whisper-small-int8/small-decoder.int8.onnx",
        size: 262_226_114,
        sha256: "acad50b5c782696e91b55914cc5ab4f756f1532f76e22aa6fc615f39fb69a8ee",
    },
    File {
        url: "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/8f3c18b358db4d1f2fc1eae49d75cd20989e4309/small-tokens.txt",
        name: "models/whisper-small-int8/small-tokens.txt",
        size: 816_730,
        sha256: "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126",
    },
];

pub fn files(model: &str) -> &'static [File] {
    match model {
        "small" => &SMALL_FILES,
        _ => &BASE_FILES,
    }
}

pub fn total_size(model: &str) -> u64 {
    files(model).iter().map(|f| f.size).sum()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Playback {
    Play,
    Pause,
    Next,
    Previous,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    Sleep,
    Restart,
    ShutDown,
    SignOut,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Screenshot,
    Weather,
    Calendar,
    Settings,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Timer(i64),
    Stopwatch,
    TimerStop,
    Alarm(daily::Wish),
    In { secs: i64, title: String },
    Todo(quickadd::Entry),
    Open(String),
    Search(String),
    Calc { shown: String, value: f64 },
    VolumeStep(i32),
    VolumeSet(u8),
    Mute(bool),
    Media(Playback),
    Session(Power),
    EmptyBin,
    Show(Panel),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Reading {
    pub intent: Intent,
    pub whole: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Context {
    pub now: i64,
    pub comma: bool,
    pub points: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Pick {
    None,
    One(usize),
    Several(Vec<usize>),
    Close(Vec<usize>),
}

/// Whether this action requires explicit user confirmation before running.
pub fn needs_yes(intent: &Intent, timer_runs: bool) -> bool {
    match intent {
        Intent::Session(Power::ShutDown | Power::Restart | Power::SignOut) | Intent::EmptyBin | Intent::TimerStop => true,
        Intent::Timer(_) => timer_runs,
        _ => false,
    }
}

/// Pick matching app(s) by name or executable file name.
pub fn pick(query: &str, apps: &[(&str, &str)]) -> Pick {
    let q = query.trim();
    if q.is_empty() {
        return Pick::None;
    }
    let mut exact: Vec<(i32, usize)> = apps
        .iter()
        .enumerate()
        .filter_map(|(i, (name, target))| {
            // Require whole/prefix/substring/initials match (score_exact >= 280) so missing letters like "firfox"
            // stay in `Close` for user confirmation instead of auto-launching as an exact hit.
            let s = search::score_exact(q, name).filter(|s| *s >= 280).max(search::program_score(q, target))?;
            Some((s, i))
        })
        .collect();
    if !exact.is_empty() {
        exact.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        let top = exact[0].0;
        let winners: Vec<usize> = exact.iter().filter(|(s, _)| *s == top).map(|(_, i)| *i).take(3).collect();
        if winners.len() == 1 {
            return Pick::One(winners[0]);
        }
        return Pick::Several(winners);
    }
    let mut fuzzy: Vec<(i32, usize)> = apps.iter().enumerate().filter_map(|(i, (name, _))| Some((search::score(q, name)?, i))).collect();
    if fuzzy.is_empty() {
        return Pick::None;
    }
    fuzzy.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    Pick::Close(fuzzy.into_iter().map(|(_, i)| i).take(3).collect())
}

/// Remove bracketed annotations (music/noise tags), punctuation, and polite fillers.
pub fn clean(say: &[&Words], text: &str) -> Vec<String> {
    let narrowed = quickadd::narrow(text).replace(['’', '‘'], "'");
    let stripped = strip_annotations(&narrowed);
    let low = stripped.to_lowercase();
    let trimmed = low.trim();
    if trimmed.is_empty() {
        return vec![];
    }
    // Check known Whisper hallucination sentences before stripping fillers.
    if is_hallucination(trimmed) {
        return vec![];
    }
    let words: Vec<String> = trimmed.split_whitespace().map(trim_word_punct).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return vec![];
    }
    strip_fillers(say, words)
}

fn strip_annotations(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth_sq = 0u32;
    let mut depth_pa = 0u32;
    let mut in_note = false;
    for c in s.chars() {
        match c {
            '[' => depth_sq += 1,
            ']' => depth_sq = depth_sq.saturating_sub(1),
            '(' => depth_pa += 1,
            ')' => depth_pa = depth_pa.saturating_sub(1),
            '♪' | '♫' => in_note = !in_note,
            '*' if out.ends_with(' ') || out.is_empty() => {}
            _ if depth_sq == 0 && depth_pa == 0 && !in_note => out.push(c),
            _ => {}
        }
    }
    out
}

fn is_hallucination(low: &str) -> bool {
    let plain: String = low.chars().filter(|c| c.is_alphanumeric() || c.is_whitespace() || *c == '\'').collect();
    let p = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if p.is_empty() {
        return true;
    }
    const NOISE: &[&str] = &[
        "merci",
        "merci beaucoup",
        "merci d'avoir regarde",
        "merci d'avoir regardé",
        "thank you",
        "thanks",
        "thank you for watching",
        "thanks for watching",
        "sous-titres",
        "sous titres",
        "sous-titres réalisés par",
        "sous-titres realises par",
        "abonne-toi",
        "abonnez-vous",
        "subscribe",
    ];
    NOISE.iter().any(|n| p == *n || (n.contains(' ') && p.starts_with(n)))
}

fn trim_word_punct(w: &str) -> String {
    let is_trim = |c: char| matches!(c, '.' | ',' | '!' | '?' | ';' | '"' | '“' | '”' | '«' | '»' | '…' | ':' | '–' | '—');
    let mut s = w.trim_matches(|c: char| is_trim(c));
    // Keep trailing apostrophe only for French contractions like `d'`, `l'`, `n'`.
    if s.ends_with('\'') && !matches!(s, "d'" | "l'" | "n'") {
        s = s.trim_end_matches('\'');
    }
    s.trim_start_matches('\'').to_string()
}

fn strip_fillers(say: &[&Words], mut words: Vec<String>) -> Vec<String> {
    let fillers: Vec<Vec<String>> =
        say.iter().flat_map(|w| w.voice_list("filler")).map(|f| f.to_lowercase().split_whitespace().map(String::from).collect::<Vec<_>>()).filter(|v| !v.is_empty()).collect();
    // Strip leading fillers repeatedly.
    loop {
        let mut matched = false;
        for f in &fillers {
            if f.len() <= words.len() && words[..f.len()] == f[..] {
                words.drain(..f.len());
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }
    // Strip trailing fillers repeatedly.
    loop {
        let mut matched = false;
        for f in &fillers {
            let n = f.len();
            if n <= words.len() && words[words.len() - n..] == f[..] {
                words.truncate(words.len() - n);
                matched = true;
                break;
            }
        }
        if !matched {
            break;
        }
    }
    words
}

fn has_leading_negation(say: &[&Words], words: &[String]) -> bool {
    let Some(first) = words.first() else { return false };
    let negs: Vec<&str> = say.iter().flat_map(|w| w.voice_list("negate").iter().copied()).collect();
    negs.iter().any(|n| first == n || first.starts_with("n'"))
}

/// Convert number words (0..=9999) in `words` into digit strings, preserving non-number words.
/// Handles French compounds (`soixante-quinze`, `quatre-vingt-dix-sept`, `cent vingt`) and English ones (`twenty one`).
pub fn numbers(say: &[&Words], words: &[String]) -> Vec<String> {
    let mut table: Vec<(&str, u32)> = say
        .iter()
        .flat_map(|w| w.voice_list("numbers"))
        .filter_map(|entry| {
            let (val, word) = entry.split_once('=')?;
            let n = val.trim().parse::<u32>().ok()?;
            Some((word.trim(), n))
        })
        .collect();
    // Keep articles like "a"/"an" out of general conversion unless paired carefully.
    table.retain(|(w, _)| !matches!(*w, "a" | "an"));
    table.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    let joins: Vec<&str> = say.iter().flat_map(|w| w.voice_list("number_join").iter().copied()).collect();

    // Split hyphenated tokens only when they contain number words (keep e.g. `rappelle-moi`).
    let lookup = |tok: &str| -> Option<u32> {
        let low = tok.to_lowercase();
        table.iter().find(|(w, _)| *w == low).map(|(_, n)| *n)
    };

    let mut expanded: Vec<String> = vec![];
    for w in words {
        if w.contains('-') {
            let parts: Vec<&str> = w.split('-').filter(|p| !p.is_empty()).collect();
            let all_num = !parts.is_empty() && parts.iter().all(|p| lookup(p).is_some() || joins.contains(p));
            if all_num {
                expanded.extend(parts.into_iter().map(String::from));
                continue;
            }
        }
        expanded.push(w.clone());
    }

    let mut out = vec![];
    let mut i = 0;
    while i < expanded.len() {
        // Check multi-word number entries first (e.g. `quatre-vingt-dix` split as tokens).
        if let Some((val, used)) = parse_number_run(&expanded[i..], &table, &joins) {
            out.push(val.to_string());
            i += used;
        } else {
            out.push(expanded[i].clone());
            i += 1;
        }
    }
    out
}

fn parse_number_run(slice: &[String], table: &[(&str, u32)], joins: &[&str]) -> Option<(u32, usize)> {
    let lookup = |tok: &str| -> Option<u32> {
        let low = tok.to_lowercase();
        table.iter().find(|(w, _)| *w == low).map(|(_, n)| *n)
    };
    let mut idx = 0;
    let mut total = 0u32;
    let mut current = 0u32;
    let mut matched = false;
    while idx < slice.len() {
        let tok = slice[idx].as_str();
        // Skip connectors like `et` / `and` only when followed by another number word.
        if matched && joins.contains(&tok) && idx + 1 < slice.len() && lookup(&slice[idx + 1]).is_some() {
            idx += 1;
            continue;
        }
        // Check multi-word phrase like `quatre vingt dix` (represented as `quatre-vingt-dix` in table).
        let mut special = None;
        for (len, sep) in [(3usize, "-"), (2usize, "-")] {
            if idx + len <= slice.len() {
                let joined = slice[idx..idx + len].join(sep);
                if let Some(v) = lookup(&joined) {
                    special = Some((v, len));
                    break;
                }
            }
        }
        let Some((val, step)) = special.or_else(|| lookup(tok).map(|v| (v, 1))) else {
            break;
        };
        if !matched {
            matched = true;
        }
        match val {
            1000 => {
                let mult = if current == 0 { 1 } else { current };
                total = total.checked_add(mult.checked_mul(1000)?)?;
                current = 0;
            }
            100 => {
                let mult = if current == 0 { 1 } else { current };
                current = mult.checked_mul(100)?;
            }
            // Support French 80 = 4 * 20 and 70/90 composition (`soixante quinze` = 75, `quatre vingt dix sept` = 97).
            20 if current == 4 => current = 80,
            v if v < 100 => {
                let rem = current % 100;
                let can_add = (current >= 100 && rem == 0) || ((rem == 60 || rem == 80) && v < 20) || (matches!(rem, 20 | 30 | 40 | 50 | 70 | 90) && v > 0 && v < 10);
                if can_add {
                    current += v;
                } else if current == 0 {
                    current = v;
                } else {
                    break;
                }
            }
            _ => break,
        }
        idx += step;
    }
    if !matched {
        return None;
    }
    let val = total.checked_add(current)?;
    (val <= 9999).then_some((val, idx))
}

/// Convert spoken clock expressions like "huit heures et demie", "midi", "minuit", "noon", "midnight" inside `words`.
fn normalize_clock(say: &[&Words], words: &[String]) -> Vec<String> {
    let halfs: Vec<&str> = say.iter().flat_map(|w| w.voice_list("half").iter().copied()).collect();
    let noons: Vec<&str> = say.iter().flat_map(|w| w.voice_list("noon").iter().copied()).collect();
    let midnights: Vec<&str> = say.iter().flat_map(|w| w.voice_list("midnight").iter().copied()).collect();
    let mut out = vec![];
    let mut i = 0;
    while i < words.len() {
        let w = words[i].as_str();
        if noons.contains(&w) {
            out.push("12:00".into());
            i += 1;
            continue;
        }
        if midnights.contains(&w) {
            out.push("0:00".into());
            i += 1;
            continue;
        }
        // "8 heures et demie" / "8 heure et demi" / "8 h et demie"
        if let Ok(h) = w.parse::<u32>() {
            if h <= 23 && i + 3 < words.len() && is_hour_word(&words[i + 1]) && matches!(words[i + 2].as_str(), "et" | "and") && halfs.contains(&words[i + 3].as_str()) {
                out.push(format!("{h}:30"));
                i += 4;
                continue;
            }
            // "8 h 30" / "8 heures 30" / "8 hours 30"
            if h <= 23 && i + 2 < words.len() && is_hour_word(&words[i + 1]) {
                if let Ok(m) = words[i + 2].parse::<u32>() {
                    if m < 60 {
                        out.push(format!("{h}:{m:02}"));
                        i += 3;
                        continue;
                    }
                }
            }
            // "8 h" / "8 heures" / "8 hours" -> keep `8h` when not followed by "minutes"/"moins".
            if h <= 23 && i + 1 < words.len() && is_hour_word(&words[i + 1]) {
                // "8 heures et 15" -> 8:15
                if i + 3 < words.len() && matches!(words[i + 2].as_str(), "et" | "and") {
                    if let Ok(m) = words[i + 3].parse::<u32>() {
                        if m < 60 {
                            out.push(format!("{h}:{m:02}"));
                            i += 4;
                            continue;
                        }
                    }
                }
                out.push(format!("{h}:00"));
                i += 2;
                continue;
            }
        }
        // "half past 8"
        if w == "half" && i + 2 < words.len() && words[i + 1] == "past" {
            if let Ok(h) = words[i + 2].parse::<u32>() {
                if h <= 23 {
                    out.push(format!("{h}:30"));
                    i += 3;
                    continue;
                }
            }
        }
        out.push(words[i].clone());
        i += 1;
    }
    out
}

fn is_hour_word(w: &str) -> bool {
    matches!(w, "h" | "heure" | "heures" | "hour" | "hours" | "hr" | "hrs")
}

/// Match any phrase from `voice_list(key)` at the start of `words`, longest first.
fn match_prefix<'a>(say: &[&Words], key: &str, words: &'a [String]) -> Option<&'a [String]> {
    let mut phrases: Vec<Vec<&str>> = say.iter().flat_map(|w| w.voice_list(key)).map(|p| p.split_whitespace().collect::<Vec<&str>>()).filter(|p| !p.is_empty()).collect();
    phrases.sort_by_key(|a| std::cmp::Reverse(a.len()));
    for p in phrases {
        if p.len() <= words.len() && p.iter().zip(words.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b) || a.to_lowercase() == *b) {
            return Some(&words[p.len()..]);
        }
    }
    None
}

fn is_exact_phrase(say: &[&Words], key: &str, words: &[String]) -> bool {
    match_prefix(say, key, words).is_some_and(|rest| rest.is_empty())
}

fn strip_connector(say: &[&Words], words: &[String]) -> Vec<String> {
    if words.is_empty() {
        return vec![];
    }
    // Handle French elision `d'appeler` / `d'acheter` on the first word.
    let first = &words[0];
    if let Some(after) = first.strip_prefix("d'") {
        let mut out = Vec::with_capacity(words.len());
        if !after.is_empty() {
            out.push(after.to_string());
        }
        out.extend_from_slice(&words[1..]);
        return out;
    }
    if let Some(rest) = match_prefix(say, "that", words) {
        return rest.to_vec();
    }
    words.to_vec()
}

fn parse_duration_spoken(say: &[&Words], rest: &[String]) -> Option<i64> {
    if rest.is_empty() {
        return None;
    }
    let norm = numbers(say, rest);
    // Support single English article "a minute" / "an hour" / "a second".
    let norm: Vec<String> = norm.into_iter().map(|w| if matches!(w.as_str(), "a" | "an") { "1".to_string() } else { w }).collect();
    // "une demi-heure" / "half an hour" -> 30 minutes
    let joined = norm.join(" ");
    if joined.contains("demi-heure") || joined.contains("demie heure") || joined.contains("half 1 hour") || joined.contains("half hour") {
        return Some(30 * 60);
    }
    // "1 minute et demie" -> 90s
    if norm.len() == 4 && matches!(norm[2].as_str(), "et" | "and") && matches!(norm[3].as_str(), "demie" | "demi" | "half") {
        if let Ok(n) = norm[0].parse::<i64>() {
            let unit = norm[1].as_str();
            if matches!(unit, "h" | "heure" | "heures" | "hour" | "hours") {
                return Some(n * 3600 + 1800);
            }
            if matches!(unit, "min" | "mn" | "minute" | "minutes") {
                return Some(n * 60 + 30);
            }
        }
    }
    quickadd::duration(&joined)
}

fn parse_in_reminder(say: &[&Words], words: &[String]) -> Option<(i64, String)> {
    let rest = match_prefix(say, "in", words)?;
    if rest.len() < 2 {
        return None;
    }
    // Try prefixes of length 1..=5 as duration, leaving the rest as the title.
    for split in (1..=rest.len().min(5)).rev() {
        let dur_part = &rest[..split];
        // Require a unit word or colon so "in 10 cats" does not become a 10-minute reminder.
        let looks_like_dur = dur_part.iter().any(|w| {
            w.contains(':')
                || matches!(
                    w.as_str(),
                    "s" | "sec"
                        | "seconde"
                        | "secondes"
                        | "second"
                        | "seconds"
                        | "m"
                        | "min"
                        | "mn"
                        | "minute"
                        | "minutes"
                        | "h"
                        | "hr"
                        | "hrs"
                        | "heure"
                        | "heures"
                        | "hour"
                        | "hours"
                        | "demi-heure"
                        | "demie"
                )
        });
        if !looks_like_dur {
            continue;
        }
        if let Some(secs) = parse_duration_spoken(say, dur_part) {
            let title = strip_connector(say, &rest[split..]).join(" ").trim().to_string();
            return Some((secs, title));
        }
    }
    None
}

fn parse_volume_percent(say: &[&Words], rest: &[String]) -> Option<u8> {
    if rest.is_empty() {
        return None;
    }
    // Strip trailing "pour cent" / "percent" / "%" before converting number words so French "cent" does not become 100.
    let mut trimmed = rest;
    for p in say.iter().flat_map(|w| w.voice_list("percent")) {
        let p_words: Vec<&str> = p.split_whitespace().collect();
        if !p_words.is_empty() && p_words.len() < trimmed.len() {
            let tail = &trimmed[trimmed.len() - p_words.len()..];
            if p_words.iter().zip(tail.iter()).all(|(a, b)| a.eq_ignore_ascii_case(b)) {
                trimmed = &trimmed[..trimmed.len() - p_words.len()];
                break;
            }
        }
    }
    let norm = numbers(say, trimmed);
    if norm.len() != 1 {
        return None;
    }
    let first = norm[0].trim_end_matches('%');
    let n = first.parse::<i32>().ok()?;
    (0..=100).contains(&n).then_some(n as u8)
}

fn parse_volume_step(say: &[&Words], rest: &[String], sign: i32) -> Option<i32> {
    if rest.is_empty() {
        return Some(10 * sign);
    }
    let rest = match rest.first().map(String::as_str) {
        Some("de" | "by" | "of") => &rest[1..],
        _ => rest,
    };
    let n = parse_volume_percent(say, rest)?;
    Some(n as i32 * sign)
}

fn parse_calc(say: &[&Words], words: &[String], c: &Context, explicit: bool) -> Option<(String, f64)> {
    let body = if explicit { match_prefix(say, "calc", words)? } else { words };
    if body.is_empty() {
        return None;
    }
    // Replace math operator phrases (including "pour cent" -> "%") before number conversion so "cent" is not read as 100.
    let mut pre = vec![];
    let mut i = 0;
    while i < body.len() {
        let slice = &body[i..];
        let matched = [("times", "*"), ("over", "/"), ("plus", "+"), ("minus", "-"), ("percent", "%")].into_iter().find_map(|(k, sym)| {
            let rest = match_prefix(say, k, slice)?;
            let used = slice.len() - rest.len();
            Some((used, sym))
        });
        if let Some((used, sym)) = matched {
            pre.push(sym.to_string());
            i += used;
        } else {
            pre.push(body[i].clone());
            i += 1;
        }
    }
    let norm = numbers(say, &pre);
    let expr = norm.join(" ");
    // Implicit calc must look like an actual arithmetic expression (contains an operator or `%`).
    if !explicit && !expr.chars().any(|ch| matches!(ch, '+' | '-' | '*' | '/' | '^' | '%' | '×' | '÷')) {
        return None;
    }
    let value = calc::eval(&expr, c.comma, c.points)?;
    let shown = calc::show(value, c.comma);
    Some((shown, value))
}

/// Reject vague French/English time modifiers that v1 does not understand (e.g., "moins le quart", "quarter to").
fn has_unsupported_time(words: &[String]) -> bool {
    let joined = words.join(" ");
    joined.contains("moins le quart") || joined.contains("quarter to") || joined.contains("quarter past") || joined.contains("et quart")
}

/// Read what the user said or typed into possible command readings.
pub fn read(say: &[&Words], text: &str, c: &Context) -> Vec<Reading> {
    let words = clean(say, text);
    if words.is_empty() || has_leading_negation(say, &words) {
        return vec![];
    }
    let mut out = vec![];
    let push = |out: &mut Vec<Reading>, intent: Intent, whole: bool| {
        if !out.iter().any(|r| r.intent == intent) {
            out.push(Reading { intent, whole });
        }
    };

    // 1. Exact no-argument commands: session, recycle bin, media, stopwatch, timer stop, panels.
    let exact_session = [("shutdown", Power::ShutDown), ("restart", Power::Restart), ("signout", Power::SignOut), ("sleep", Power::Sleep), ("lock", Power::Lock)];
    for (k, p) in exact_session {
        if is_exact_phrase(say, k, &words) {
            push(&mut out, Intent::Session(p), true);
            return out;
        }
    }
    if is_exact_phrase(say, "bin", &words) {
        push(&mut out, Intent::EmptyBin, true);
        return out;
    }
    if is_exact_phrase(say, "stop", &words) {
        push(&mut out, Intent::TimerStop, true);
        return out;
    }
    if is_exact_phrase(say, "stopwatch", &words) {
        push(&mut out, Intent::Stopwatch, true);
        return out;
    }
    for (k, p) in [("play", Playback::Play), ("pause", Playback::Pause), ("next", Playback::Next), ("previous", Playback::Previous)] {
        if is_exact_phrase(say, k, &words) {
            push(&mut out, Intent::Media(p), true);
            return out;
        }
    }
    for (k, p) in [("screenshot", Panel::Screenshot), ("weather", Panel::Weather), ("calendar", Panel::Calendar), ("settings", Panel::Settings)] {
        if is_exact_phrase(say, k, &words) {
            push(&mut out, Intent::Show(p), true);
            return out;
        }
    }

    // 2. Volume commands.
    if is_exact_phrase(say, "unmute", &words) {
        push(&mut out, Intent::Mute(false), true);
        return out;
    }
    if is_exact_phrase(say, "mute", &words) {
        push(&mut out, Intent::Mute(true), true);
        return out;
    }
    if let Some(rest) = match_prefix(say, "louder", &words) {
        if let Some(step) = parse_volume_step(say, rest, 1) {
            push(&mut out, Intent::VolumeStep(step), true);
            return out;
        }
    }
    if let Some(rest) = match_prefix(say, "softer", &words) {
        if let Some(step) = parse_volume_step(say, rest, -1) {
            push(&mut out, Intent::VolumeStep(step), true);
            return out;
        }
    }
    if let Some(rest) = match_prefix(say, "volume", &words) {
        if let Some(pct) = parse_volume_percent(say, rest) {
            push(&mut out, Intent::VolumeSet(pct), true);
            return out;
        }
    }

    // 3. Timer ("minuteur 5 minutes", "set a timer for 10m").
    if let Some(rest) = match_prefix(say, "timer_start", &words) {
        if let Some(secs) = parse_duration_spoken(say, rest) {
            push(&mut out, Intent::Timer(secs), true);
            return out;
        }
    }

    // 4. Reminder ("rappelle-moi dans 10 minutes de ...", "remind me to ...").
    if let Some(rest) = match_prefix(say, "remind", &words) {
        if has_unsupported_time(rest) {
            return vec![];
        }
        if let Some((secs, title)) = parse_in_reminder(say, rest) {
            push(&mut out, Intent::In { secs, title }, true);
            return out;
        }
        let body = strip_connector(say, rest);
        if !body.is_empty() {
            let norm = normalize_clock(say, &numbers(say, &body));
            let text_body = norm.join(" ");
            if let Some(wish) = daily::alarm(&text_body, c.now) {
                push(&mut out, Intent::Alarm(wish), true);
                return out;
            }
            let today = Date::of(c.now);
            let title = body.join(" ").trim().to_string();
            let entry = quickadd::parse(&title, today, today).unwrap_or(quickadd::Entry { title, day: today, minutes: None });
            push(&mut out, Intent::Todo(entry), true);
            return out;
        }
    }

    // 5. Alarm ("alarme à 7h30", "set an alarm for 8am").
    if let Some(rest) = match_prefix(say, "alarm", &words) {
        if has_unsupported_time(rest) {
            return vec![];
        }
        let norm = normalize_clock(say, &numbers(say, rest));
        let text_body = norm.join(" ");
        if let Some(wish) = daily::alarm(&text_body, c.now) {
            push(&mut out, Intent::Alarm(wish), true);
            return out;
        }
    }

    // 6. To-do ("ajoute une tâche acheter du pain", "add todo buy milk").
    if let Some(rest) = match_prefix(say, "todo", &words) {
        let body = strip_connector(say, rest);
        if !body.is_empty() {
            let today = Date::of(c.now);
            let title = body.join(" ");
            let entry = quickadd::parse(&title, today, today).unwrap_or(quickadd::Entry { title, day: today, minutes: None });
            push(&mut out, Intent::Todo(entry), true);
            return out;
        }
    }

    // 7. Relative reminder without "remind me": "dans 10 minutes appeler Paul" / "in 5 minutes check oven".
    if let Some((secs, title)) = parse_in_reminder(say, &words) {
        if !title.is_empty() {
            push(&mut out, Intent::In { secs, title }, true);
            return out;
        }
    }

    // 8. Explicit calc ("calcule 12 fois 7", "calculate 5 + 3").
    if let Some((shown, value)) = parse_calc(say, &words, c, true) {
        push(&mut out, Intent::Calc { shown, value }, true);
        return out;
    }

    // 9. Search ("cherche météo paris", "search rust async").
    if let Some(rest) = match_prefix(say, "search", &words) {
        let q = rest.join(" ").trim().to_string();
        if !q.is_empty() {
            push(&mut out, Intent::Search(q), true);
            return out;
        }
    }

    // 10. Open an app ("ouvre firefox", "open notepad").
    if let Some(rest) = match_prefix(say, "open", &words) {
        let q = rest.join(" ").trim().to_string();
        if !q.is_empty() {
            push(&mut out, Intent::Open(q), true);
            return out;
        }
    }

    // 11. Implicit calc ("12 * 7", "15 + 27", "12 fois 7").
    if let Some((shown, value)) = parse_calc(say, &words, c, false) {
        push(&mut out, Intent::Calc { shown, value }, true);
    }

    out
}

/// Format an `alarm` wish's next timestamp into a readable timestamp using `now`.
pub fn alarm_when(w: &daily::Wish, now: i64) -> Option<i64> {
    let a = daily::Alarm { id: 0, title: w.title.clone(), minute: w.minute, repeat: w.repeat, on: true, ring: true, last: now - 1, passing: false };
    a.next(now).or_else(|| {
        let d = Date::of(now);
        let t = d.at(w.minute);
        Some(if t > now { t } else { d.add(1).at(w.minute) })
    })
}

/// Format a minute of day as `HH:MM`.
pub fn clock_hhmm(at: i64) -> String {
    let m = minutes(at);
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Result of feeding one audio chunk into [`Endpoint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Go,
    Done,
    Nobody,
}

/// Simple adaptive energy endpoint detector for single-utterance voice commands.
/// Stops ~1.2 s after speech ends, aborts after 6 s with no speech, caps at 15 s total.
#[derive(Clone, Debug)]
pub struct Endpoint {
    noise: f32,
    total: usize,
    speech: usize,
    silence: usize,
    heard: bool,
    settled: usize,
}
impl Default for Endpoint {
    fn default() -> Self {
        Self::new()
    }
}
impl Endpoint {
    pub const MAX_SAMPLES: usize = 15 * RATE;
    pub const NO_SPEECH_SAMPLES: usize = 6 * RATE;
    pub const END_SILENCE_SAMPLES: usize = RATE * 12 / 10;
    pub const MIN_SPEECH_SAMPLES: usize = RATE / 10;

    pub fn new() -> Self {
        Self { noise: 0.005, total: 0, speech: 0, silence: 0, heard: false, settled: 0 }
    }
    pub fn heard_speech(&self) -> bool {
        self.heard
    }
    pub fn feed(&mut self, rms: f32, samples: usize) -> Step {
        self.total = self.total.saturating_add(samples);
        let thresh = (self.noise * 3.0).max(0.015);
        if rms >= thresh {
            self.speech = self.speech.saturating_add(samples);
            self.silence = 0;
            if self.speech >= Self::MIN_SPEECH_SAMPLES {
                self.heard = true;
            }
        } else {
            // Adapt noise floor slowly during initial non-speech.
            if !self.heard {
                self.noise = if self.settled == 0 { rms.clamp(0.002, 0.08) } else { (self.noise * 0.9 + rms * 0.1).clamp(0.002, 0.08) };
                self.settled += 1;
            }
            if self.heard {
                self.silence = self.silence.saturating_add(samples);
            } else {
                self.speech = 0;
            }
        }
        if self.total >= Self::MAX_SAMPLES {
            return if self.heard { Step::Done } else { Step::Nobody };
        }
        if self.heard && self.silence >= Self::END_SILENCE_SAMPLES {
            return Step::Done;
        }
        if !self.heard && self.total >= Self::NO_SPEECH_SAMPLES {
            return Step::Nobody;
        }
        Step::Go
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    static LANG_LOCK: Mutex<()> = Mutex::new(());

    fn say(codes: &[&str]) -> Vec<&'static Words> {
        codes.iter().filter_map(|c| i18n::find(c).map(|l| l.words())).collect()
    }
    fn ctx() -> Context {
        // 2027-01-02 10:00:00 local-ish integer timestamp
        let now = Date::new(2027, 1, 2).at(10 * 60);
        Context { now, comma: true, points: false }
    }
    fn one(s: &[&Words], text: &str, c: &Context) -> Option<Intent> {
        read(s, text, c).into_iter().next().map(|r| r.intent)
    }

    #[test]
    fn nothing_is_on_by_itself() {
        let cfg = VoiceCfg::default();
        assert!(!cfg.on);
        assert!(cfg.keys.is_empty());
        assert_eq!(cfg.hotkey(), None);
        assert_eq!(cfg.engine, Engine::Auto);
        assert_eq!(cfg.model, WhisperModel::Base);
        assert!(cfg.run_at_once);
    }

    #[test]
    fn repair_clears_invalid_hotkey_and_language() {
        let mut cfg = VoiceCfg { on: true, keys: "a".into(), language: "zz".into(), ..Default::default() };
        cfg.repair();
        assert!(cfg.keys.is_empty());
        assert!(cfg.language.is_empty());
        let mut cfg2 = VoiceCfg { on: true, keys: "ctrl+alt+v".into(), language: "FR".into(), ..Default::default() };
        cfg2.repair();
        assert_eq!(cfg2.hotkey(), Hotkey::parse("ctrl+alt+v"));
        assert_eq!(cfg2.language, "fr");
    }

    #[test]
    fn pinned_files_use_https_and_64_hex_sha256() {
        for m in ["base", "small"] {
            let list = files(m);
            assert!(list.len() >= 4, "{m}");
            for f in list {
                assert!(f.url.starts_with("https://"), "{}", f.url);
                assert_eq!(f.sha256.len(), 64, "{}", f.name);
                assert!(f.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", f.name);
                assert!(f.size > 0, "{}", f.name);
            }
        }
        assert!(total_size("small") > total_size("base"));
    }

    #[test]
    fn numbers_fr_and_en() {
        let fr = say(&["fr"]);
        let en = say(&["en"]);
        let conv = |s: &[&Words], t: &str| numbers(s, &t.split_whitespace().map(String::from).collect::<Vec<_>>()).join(" ");
        assert_eq!(conv(&fr, "zéro"), "0");
        assert_eq!(conv(&fr, "vingt-et-un"), "21");
        assert_eq!(conv(&fr, "soixante-quinze"), "75");
        assert_eq!(conv(&fr, "quatre-vingts"), "80");
        assert_eq!(conv(&fr, "quatre-vingt-dix-sept"), "97");
        assert_eq!(conv(&fr, "cent vingt"), "120");
        assert_eq!(conv(&fr, "mille neuf cent quatre-vingt-dix-neuf"), "1999");
        assert_eq!(conv(&en, "twenty one"), "21");
        assert_eq!(conv(&en, "one hundred twenty"), "120");
        assert_eq!(conv(&en, "one thousand nine hundred ninety nine"), "1999");
    }

    #[test]
    fn noise_hallucinations_and_negations_give_nothing() {
        let both = say(&["fr", "en"]);
        let c = ctx();
        for text in [
            "",
            "   ",
            "...",
            "[musique]",
            "(applaudissements)",
            "♪ la la la ♪",
            "Merci.",
            "Merci beaucoup !",
            "Thank you.",
            "Thanks for watching!",
            "Sous-titres réalisés par la communauté",
            "n'éteins pas l'ordinateur",
            "ne redémarre pas le pc",
            "don't shut down",
            "do not restart the computer",
            "éteins la lumière",
        ] {
            assert!(read(&both, text, &c).is_empty(), "expected nothing for {text:?}");
        }
    }

    #[test]
    fn french_commands_cover_all_intents() {
        let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_language("fr");
        let fr = say(&["fr", "en"]);
        let c = ctx();

        assert_eq!(one(&fr, "Mets un minuteur de cinq minutes.", &c), Some(Intent::Timer(300)));
        assert_eq!(one(&fr, "Minuteur 10 min", &c), Some(Intent::Timer(600)));
        assert_eq!(one(&fr, "Lance le chronomètre", &c), Some(Intent::Stopwatch));
        assert_eq!(one(&fr, "Arrête le minuteur", &c), Some(Intent::TimerStop));

        assert_eq!(one(&fr, "Ouvre Firefox !", &c), Some(Intent::Open("firefox".into())));
        assert_eq!(one(&fr, "Cherche météo Paris", &c), Some(Intent::Search("météo paris".into())));

        assert_eq!(one(&fr, "Monte le son", &c), Some(Intent::VolumeStep(10)));
        assert_eq!(one(&fr, "Baisse le volume", &c), Some(Intent::VolumeStep(-10)));
        assert_eq!(one(&fr, "Mets le volume à quarante pour cent.", &c), Some(Intent::VolumeSet(40)));
        assert_eq!(one(&fr, "Coupe le son", &c), Some(Intent::Mute(true)));
        assert_eq!(one(&fr, "Rétablis le son", &c), Some(Intent::Mute(false)));

        assert_eq!(one(&fr, "Lecture", &c), Some(Intent::Media(Playback::Play)));
        assert_eq!(one(&fr, "Pause", &c), Some(Intent::Media(Playback::Pause)));
        assert_eq!(one(&fr, "Chanson suivante", &c), Some(Intent::Media(Playback::Next)));
        assert_eq!(one(&fr, "Piste précédente", &c), Some(Intent::Media(Playback::Previous)));

        assert_eq!(one(&fr, "Verrouille l'ordinateur", &c), Some(Intent::Session(Power::Lock)));
        assert_eq!(one(&fr, "Mets en veille", &c), Some(Intent::Session(Power::Sleep)));
        assert_eq!(one(&fr, "Redémarre le PC", &c), Some(Intent::Session(Power::Restart)));
        assert_eq!(one(&fr, "Éteins l'ordinateur", &c), Some(Intent::Session(Power::ShutDown)));
        assert_eq!(one(&fr, "Déconnexion", &c), Some(Intent::Session(Power::SignOut)));
        assert_eq!(one(&fr, "Vide la corbeille", &c), Some(Intent::EmptyBin));

        assert_eq!(one(&fr, "Fais une capture d'écran", &c), Some(Intent::Show(Panel::Screenshot)));
        assert_eq!(one(&fr, "Quelle est la météo ?", &c), Some(Intent::Show(Panel::Weather)));
        assert_eq!(one(&fr, "Ouvre le calendrier", &c), Some(Intent::Show(Panel::Calendar)));
        assert_eq!(one(&fr, "Ouvre les paramètres", &c), Some(Intent::Show(Panel::Settings)));

        assert_eq!(one(&fr, "Calcule douze fois sept", &c), Some(Intent::Calc { shown: "84".into(), value: 84.0 }));
        assert_eq!(one(&fr, "15 + 27", &c), Some(Intent::Calc { shown: "42".into(), value: 42.0 }));

        assert_eq!(one(&fr, "Rappelle-moi dans 10 minutes d'appeler Paul", &c), Some(Intent::In { secs: 600, title: "appeler paul".into() }));
        assert!(matches!(one(&fr, "Rappelle-moi d'acheter du lait", &c), Some(Intent::Todo(_))));
        assert!(matches!(one(&fr, "Alarme à huit heures et demie", &c), Some(Intent::Alarm(_))));
        assert!(read(&fr, "Alarme à huit heures moins le quart", &c).is_empty());
        assert!(matches!(one(&fr, "Ajoute une tâche acheter du pain", &c), Some(Intent::Todo(_))));
        i18n::set_language("en");
    }

    #[test]
    fn english_commands_cover_all_intents() {
        let _g = LANG_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        i18n::set_language("en");
        let en = say(&["en"]);
        let c = Context { comma: false, ..ctx() };

        assert_eq!(one(&en, "Set a timer for five minutes", &c), Some(Intent::Timer(300)));
        assert_eq!(one(&en, "Start stopwatch", &c), Some(Intent::Stopwatch));
        assert_eq!(one(&en, "Stop the timer", &c), Some(Intent::TimerStop));
        assert_eq!(one(&en, "Open Notepad", &c), Some(Intent::Open("notepad".into())));
        assert_eq!(one(&en, "Search for rust tutorials", &c), Some(Intent::Search("rust tutorials".into())));
        assert_eq!(one(&en, "Volume up", &c), Some(Intent::VolumeStep(10)));
        assert_eq!(one(&en, "Turn down the volume", &c), Some(Intent::VolumeStep(-10)));
        assert_eq!(one(&en, "Set volume to 65 percent", &c), Some(Intent::VolumeSet(65)));
        assert_eq!(one(&en, "Mute", &c), Some(Intent::Mute(true)));
        assert_eq!(one(&en, "Unmute", &c), Some(Intent::Mute(false)));
        assert_eq!(one(&en, "Play", &c), Some(Intent::Media(Playback::Play)));
        assert_eq!(one(&en, "Pause music", &c), Some(Intent::Media(Playback::Pause)));
        assert_eq!(one(&en, "Next track", &c), Some(Intent::Media(Playback::Next)));
        assert_eq!(one(&en, "Previous song", &c), Some(Intent::Media(Playback::Previous)));
        assert_eq!(one(&en, "Lock screen", &c), Some(Intent::Session(Power::Lock)));
        assert_eq!(one(&en, "Go to sleep", &c), Some(Intent::Session(Power::Sleep)));
        assert_eq!(one(&en, "Restart computer", &c), Some(Intent::Session(Power::Restart)));
        assert_eq!(one(&en, "Shut down", &c), Some(Intent::Session(Power::ShutDown)));
        assert_eq!(one(&en, "Sign out", &c), Some(Intent::Session(Power::SignOut)));
        assert_eq!(one(&en, "Empty the recycle bin", &c), Some(Intent::EmptyBin));
        assert_eq!(one(&en, "Take a screenshot", &c), Some(Intent::Show(Panel::Screenshot)));
        assert_eq!(one(&en, "Show weather", &c), Some(Intent::Show(Panel::Weather)));
        assert_eq!(one(&en, "Open calendar", &c), Some(Intent::Show(Panel::Calendar)));
        assert_eq!(one(&en, "Open settings", &c), Some(Intent::Show(Panel::Settings)));
        assert_eq!(one(&en, "Calculate twelve times seven", &c), Some(Intent::Calc { shown: "84".into(), value: 84.0 }));
        assert_eq!(one(&en, "Remind me in 10 minutes to call Paul", &c), Some(Intent::In { secs: 600, title: "call paul".into() }));
        assert!(matches!(one(&en, "Set an alarm for 7:30", &c), Some(Intent::Alarm(_))));
    }

    #[test]
    fn needs_yes_covers_every_risky_case() {
        assert!(needs_yes(&Intent::Session(Power::ShutDown), false));
        assert!(needs_yes(&Intent::Session(Power::Restart), false));
        assert!(needs_yes(&Intent::Session(Power::SignOut), false));
        assert!(needs_yes(&Intent::EmptyBin, false));
        assert!(needs_yes(&Intent::TimerStop, false));
        assert!(needs_yes(&Intent::TimerStop, true));
        assert!(needs_yes(&Intent::Timer(60), true));
        assert!(!needs_yes(&Intent::Timer(60), false));
        assert!(!needs_yes(&Intent::Session(Power::Lock), false));
        assert!(!needs_yes(&Intent::Session(Power::Sleep), false));
        assert!(!needs_yes(&Intent::VolumeStep(10), false));
        assert!(!needs_yes(&Intent::Media(Playback::Pause), false));
        assert!(!needs_yes(&Intent::Stopwatch, false));
    }

    #[test]
    fn pick_handles_exact_several_close_and_none() {
        let apps = [("Firefox", "C:\\Mozilla\\firefox.exe"), ("Notepad", "C:\\Windows\\notepad.exe"), ("Notes", "C:\\Apps\\notes.exe"), ("Notes", "C:\\Other\\notes.exe")];
        assert_eq!(pick("firefox", &apps), Pick::One(0));
        assert_eq!(pick("notepad.exe", &apps), Pick::One(1));
        assert_eq!(pick("notes", &apps), Pick::Several(vec![2, 3]));
        assert_eq!(pick("firfox", &apps), Pick::Close(vec![0]));
        assert_eq!(pick("nonexistentapp", &apps), Pick::None);
    }

    #[test]
    fn endpoint_detects_speech_end_and_silence_timeout() {
        let chunk = RATE / 10; // 100 ms
        let mut ep = Endpoint::new();
        // Pure silence for 6 seconds -> Nobody.
        let mut last = Step::Go;
        for _ in 0..60 {
            last = ep.feed(0.001, chunk);
        }
        assert_eq!(last, Step::Nobody);
        assert!(!ep.heard_speech());

        // Noise floor, then speech (0.5 s), then 1.2 s silence -> Done.
        let mut ep = Endpoint::new();
        for _ in 0..5 {
            assert_eq!(ep.feed(0.004, chunk), Step::Go);
        }
        for _ in 0..5 {
            assert_eq!(ep.feed(0.08, chunk), Step::Go);
        }
        assert!(ep.heard_speech());
        for _ in 0..11 {
            assert_eq!(ep.feed(0.004, chunk), Step::Go);
        }
        assert_eq!(ep.feed(0.004, chunk), Step::Done);

        // Continuous speech hits 15 s cap -> Done.
        let mut ep = Endpoint::new();
        for _ in 0..149 {
            assert_eq!(ep.feed(0.1, chunk), Step::Go);
        }
        assert_eq!(ep.feed(0.1, chunk), Step::Done);
    }
}
