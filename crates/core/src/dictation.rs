//! Which of the speech models that OpenBot has put on this PC writes down what is said, and what of a recording it gets to hear.
use serde_json::Value;
use std::ops::Range;

/// Samples in a second. All of the models want that many.
pub const RATE: usize = 16_000;

/// A model in its folder below `runtimes` (or Bar's own `voice\models`).
#[derive(Clone, Debug, PartialEq)]
pub struct Model {
    pub folder: &'static str,
    pub engine: Engine,
    /// Silence that it needs before the first word and after the last one, in samples.
    pub before: usize,
    pub after: usize,
    /// Explicit Whisper files `[encoder, decoder, tokens]` when they do not use OpenBot's `turbo-*` layout.
    pub whisper_files: Option<[&'static str; 3]>,
}
impl Model {
    pub fn files(&self) -> Vec<String> {
        match (&self.engine, self.whisper_files) {
            (Engine::Whisper(_), Some(files)) => files.map(String::from).into(),
            _ => self.engine.files(),
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub enum Engine {
    /// The language, or nothing if it is to find out.
    Whisper(String),
    /// Finds out the language by itself.
    Parakeet,
    /// The name of each language and the file it is in, the likeliest first.
    Tiny(Vec<(String, String)>),
}
impl Engine {
    /// The most it understands at a time, in samples.
    pub fn most(&self) -> usize {
        match self {
            Engine::Whisper(_) => 28 * RATE,
            _ => 60 * RATE,
        }
    }
    pub fn files(&self) -> Vec<String> {
        match self {
            Engine::Whisper(_) => ["turbo-encoder.int8.onnx", "turbo-decoder.onnx", "turbo-tokens.txt"].map(String::from).into(),
            Engine::Parakeet => ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"].map(String::from).into(),
            Engine::Tiny(of) => of.iter().map(|(_, f)| f.clone()).collect(),
        }
    }
}
/// Tells which of several languages is spoken.
pub const TINY_TELLS: &str = "tinylid.bin";
/// Sets full stops and capital letters.
pub const TINY_MARKS: &str = "tinypar.tpar";
const TINY: &str = "tinyasr-v1";

/// The files of TinyASR, and the languages OpenBot takes each of them for.
const PACKS: [(&str, &str); 32] = [
    ("en-ru-uk", "en ru uk"),
    ("en-es-it-pt", "es it pt"),
    ("fr-de", "fr de"),
    ("pl-cs-sk", "pl cs sk"),
    ("nl-sv-no-da-is-af", "nl sv no da is af"),
    ("bg-sr-hr-bs-sl-mk", "bg sr hr bs sl mk"),
    ("hu-fi-et", "hu fi et"),
    ("ro-sq", "ro sq"),
    ("lt-lv", "lt lv"),
    ("el", "el"),
    ("be", "be"),
    ("tr-az", "tr az"),
    ("ar", "ar"),
    ("he", "he"),
    ("fa", "fa"),
    ("zh", "zh"),
    ("yue", "yue"),
    ("ja", "ja"),
    ("ko", "ko"),
    ("vi", "vi"),
    ("th-lo", "th lo"),
    ("id-ms", "id ms"),
    ("en-km", "km"),
    ("my", "my"),
    ("hi-mr-ur", "hi mr ur"),
    ("bn", "bn"),
    ("gu-bn-pa-si-or-as", "gu pa si"),
    ("ka-hy", "ka hy"),
    ("kk-ky", "kk"),
    ("uz", "uz"),
    ("mn", "mn"),
    ("am", "am"),
];
/// The name of a language in TinyASR, and its file.
fn pack(tag: &str) -> Option<(String, String)> {
    let code = match main(tag).as_str() {
        "nb" | "nn" => "no".to_string(),
        "iw" => "he".to_string(),
        c => c.to_string(),
    };
    let file = PACKS.iter().find(|(_, l)| l.split(' ').any(|l| l == code))?.0;
    let name = match code.as_str() {
        "no" => "no-Bokmål",
        "zh" => "zh-Hans",
        "uz" => "uz-Latn",
        c => c,
    };
    Some((name.to_string(), format!("{file}.tzf")))
}
fn main(tag: &str) -> String {
    tag.split(['-', '_']).next().unwrap_or_default().to_lowercase()
}

/// The model the user has chosen in OpenBot, or another one that is there if that one is not on this PC. `settings`: what
/// OpenBot keeps about its dictation. `tag`: the language of the interface. `has`: is that file there, below `runtimes`?
pub fn choose(settings: &str, tag: &str, has: impl Fn(&str) -> bool) -> Option<Model> {
    let v: Value = serde_json::from_str(settings).unwrap_or_default();
    let spoken = v["language"].as_str().filter(|l| *l != "automatic").unwrap_or_default();
    let plain = |folder, engine| Model { folder, engine, before: 0, after: 0, whisper_files: None };
    let whisper = || plain("whisper-turbo-int8", Engine::Whisper(main(spoken)));
    let tiny = || {
        let mut of: Vec<(String, String)> = vec![];
        let liked = v["preferredLanguages"].as_array().into_iter().flatten().filter_map(|l| l.as_str());
        let any: Vec<&str> = if spoken.is_empty() { liked.chain([tag, "en"]).collect() } else { vec![spoken] };
        for p in any.into_iter().filter_map(pack) {
            if !of.contains(&p) && has(&format!("{TINY}/{}", p.1)) {
                of.push(p);
            }
        }
        plain(TINY, Engine::Tiny(of))
    };
    let chosen = match v["modelId"].as_str().unwrap_or("tinyasr") {
        "whisper-turbo" => Some(whisper()),
        "parakeet-tdt-0.6b-v3" => Some(plain("parakeet-tdt-0.6b-v3-int8", Engine::Parakeet)),
        "parakeet-ultra" => Some(plain("parakeet-ultra-int8", Engine::Parakeet)),
        "parakeet-unified-en-0.6b" => Some(Model { after: RATE / 2, ..plain("parakeet-unified-en-0.6b-int8", Engine::Parakeet) }),
        "bark-3.0-plus" => Some(Model { before: RATE / 4, ..plain("bark-3.0-plus-int8", Engine::Parakeet) }),
        "tinyasr" => Some(tiny()),
        _ => None,
    };
    let there = |m: &Model| {
        let files = m.engine.files();
        !files.is_empty() && files.iter().all(|f| has(&format!("{}/{f}", m.folder)))
    };
    chosen.into_iter().chain([whisper(), tiny()]).find(there)
}

/// What a model hears at a time: the stretches with speech in them, with a little around each, and as many together as it
/// understands at once. `len`: how long the recording is.
pub fn parts(speech: &[Range<usize>], len: usize, most: usize) -> Vec<Range<usize>> {
    const AROUND: usize = RATE * 45 / 100;
    let mut out: Vec<Range<usize>> = vec![];
    for s in speech {
        let s = s.start.saturating_sub(AROUND).min(len)..(s.end + AROUND).min(len);
        match out.last_mut() {
            Some(l) if s.end.saturating_sub(l.start) <= most => l.end = s.end.max(l.end),
            Some(l) => {
                // No word is heard twice.
                let start = s.start.max(l.end);
                out.push(start..s.end.max(start));
            }
            None => out.push(s),
        }
    }
    out.retain(|r| !r.is_empty());
    out
}
/// Puts what was understood of each part together. Not every script has spaces between words.
pub fn join(parts: &[String]) -> String {
    let close = |c: Option<char>| c.is_some_and(|c| matches!(c as u32, 0x0e00..=0x0eff | 0x1000..=0x109f | 0x1780..=0x17ff | 0x3000..=0x30ff | 0x3400..=0x9fff | 0xff01..=0xff60));
    let mut out = String::new();
    for p in parts.iter().map(|p| p.trim()).filter(|p| !p.is_empty()) {
        if !out.is_empty() && !(close(out.chars().last()) && close(p.chars().next())) {
            out.push(' ');
        }
        out += p;
    }
    out
}
/// What TinyASR says: a list of words, some of which belong to the one before.
pub fn words(json: &str) -> String {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    v.as_array().into_iter().flatten().filter_map(|w| Some((w["text"].as_str()?, w["join"] == true))).fold(String::new(), |all, (w, close)| {
        if all.is_empty() || close || all.ends_with([' ', '\n']) {
            all + w
        } else {
            all + " " + w
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(settings: &str, tag: &str, files: &[&str]) -> Option<(&'static str, Engine)> {
        choose(settings, tag, |f| files.iter().any(|x| f.starts_with(x))).map(|m| (m.folder, m.engine))
    }
    #[test]
    fn the_model_chosen_in_openbot_listens() {
        let all = ["whisper", "parakeet-tdt", "tinyasr-v1"];
        let own = r#"{"version":1,"modelId":"whisper-turbo","language":"fr"}"#;
        assert_eq!(with(own, "en", &all), Some(("whisper-turbo-int8", Engine::Whisper("fr".into()))));
        let own = r#"{"modelId":"parakeet-tdt-0.6b-v3","language":"automatic"}"#;
        assert_eq!(with(own, "fr", &all), Some(("parakeet-tdt-0.6b-v3-int8", Engine::Parakeet)));
    }
    #[test]
    fn another_one_takes_the_place_of_one_that_is_not_here() {
        let cloud = r#"{"modelId":"elevenlabs-scribe-v2-realtime","language":"automatic"}"#;
        assert_eq!(with(cloud, "fr", &["whisper"]), Some(("whisper-turbo-int8", Engine::Whisper(String::new()))));
        // One that knows only some languages is not taken unasked.
        assert_eq!(with(cloud, "ja", &["parakeet"]), None);
        assert_eq!([with(cloud, "fr", &[]), with("", "fr", &[])], [None, None]);
        let half = choose(r#"{"modelId":"whisper-turbo"}"#, "fr", |f| !f.ends_with("tokens.txt") && f.starts_with("whisper"));
        assert_eq!(half, None, "still being fetched");
    }
    #[test]
    fn the_small_model_gets_the_languages_that_are_here() {
        let of = |settings, tag, files: &[&str]| match with(settings, tag, files) {
            Some((_, Engine::Tiny(of))) => of.into_iter().map(|(c, f)| format!("{c} {f}")).collect::<Vec<_>>(),
            _ => vec![],
        };
        // Whoever has never opened its settings has this one.
        assert_eq!(of("", "fr-FR", &["tinyasr-v1/en", "tinyasr-v1/fr"]), ["fr fr-de.tzf", "en en-ru-uk.tzf"]);
        assert_eq!(of("", "fr", &["tinyasr-v1/en"]), ["en en-ru-uk.tzf"]);
        assert_eq!(of(r#"{"modelId":"tinyasr","language":"nb"}"#, "fr", &["tinyasr-v1"]), ["no-Bokmål nl-sv-no-da-is-af.tzf"]);
        let liked = r#"{"modelId":"tinyasr","language":"automatic","preferredLanguages":["de","fr"]}"#;
        assert_eq!(of(liked, "fr", &["tinyasr-v1"]), ["de fr-de.tzf", "fr fr-de.tzf", "en en-ru-uk.tzf"]);
    }
    #[test]
    #[allow(clippy::single_range_in_vec_init)]
    fn only_speech_is_listened_to() {
        let s = RATE;
        assert_eq!(parts(&[], 9 * s, 28 * s), []);
        assert_eq!(parts(&[s..2 * s], 9 * s, 28 * s), [s - 7200..2 * s + 7200]);
        // A short break stays, what would be too long is cut in it, and nothing is heard twice.
        assert_eq!(parts(&[0..10 * s, 11 * s..20 * s], 21 * s, 28 * s), [0..20 * s + 7200]);
        let two = parts(&[0..20 * s, 20 * s + 100..39 * s], 39 * s, 28 * s);
        assert_eq!(two, [0..20 * s + 7200, 20 * s + 7200..39 * s]);
    }
    #[test]
    fn parts_become_one_text() {
        let j = |p: &[&str]| join(&p.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!([j(&[" Hello. ", "", "How are you?"]), j(&["今日は", "元気"]), j(&[])], ["Hello. How are you?", "今日は元気", ""]);
        assert_eq!(words(r#"[{"text":"Bon"},{"text":"jour","join":true},{"text":"Max"}]"#), "Bonjour Max");
        assert_eq!(words("no list"), "");
    }
}
