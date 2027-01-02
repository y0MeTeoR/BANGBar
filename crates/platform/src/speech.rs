//! Turning what is said into text, on this PC, with the speech engine and the model that OpenBot has put here for its own
//! dictation. That happens in a process of its own: the model takes a lot of memory, which is free again afterwards, and nothing
//! that goes wrong in there can take the bar with it. The microphone is on only while that process records, and the sound never
//! leaves its memory.
use crate::util;
use bar_core::dictation::{self, Engine, Model, RATE};
use std::ffi::{c_char, c_void, CStr, CString};
use std::io::{BufRead, BufReader, Write};
use std::ops::Range;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::ptr::null_mut;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Mutex;
use std::time::Duration;
use windows::core::{Result as Done, HSTRING, PCSTR};
use windows::Win32::Devices::Properties::DEVPKEY_Device_FriendlyName;
use windows::Win32::Foundation::{ERROR_NOT_FOUND, E_ACCESSDENIED, HMODULE, PROPERTYKEY};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// What this program is started with to be that process.
pub const ARG: &str = "--hear";
/// Whoever speaks for longer has forgotten that it listens.
const LONGEST: usize = 300 * RATE;

#[derive(Clone, Debug, PartialEq)]
pub enum Heard {
    /// The microphone hears something.
    Sound,
    /// It has stopped by itself, and turns what it has into text.
    Full,
    /// All that was said.
    Text(String),
    /// There will be no text.
    Nothing(Trouble),
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// Programs may not use the microphone.
    Denied,
    /// There is none.
    Missing,
    /// Nobody has said anything. The name of the microphone.
    Silence(String),
    /// The engine of OpenBot is not one that we know how to use.
    Engine,
    Other,
}

/// Where the engine and a model for it are.
#[derive(Clone, Debug)]
pub struct Place {
    engine: PathBuf,
    models: PathBuf,
    model: Model,
}
impl Place {
    pub(crate) fn new(engine: PathBuf, models: PathBuf, model: Model) -> Self {
        Self { engine, models, model }
    }
}
/// `None` if OpenBot does not run or has no model on this PC that we know how to use. `tag`: the language of the interface.
pub fn place(root: &Path, tag: &str) -> Option<Place> {
    let engine = Path::new(&util::running("OpenBot.exe")?).parent()?.join(r"resources\voice\runtime");
    if !engine.join(SHERPA).is_file() {
        return None;
    }
    let models = root.join("runtimes");
    let settings = util::read(root.join("voice-preference.json")).unwrap_or_default();
    let model = dictation::choose(&settings, tag, |f| models.join(f).is_file())?;
    Some(Place { engine, models, model })
}

/// Listens until it is stopped, and is silent at once when it is dropped.
pub struct Ear {
    process: Child,
    ask: Mutex<Option<ChildStdin>>,
}
impl Ear {
    /// That was all. The text comes after a moment.
    pub fn stop(&self) {
        if let Some(i) = self.ask.lock().unwrap().as_mut() {
            let _ = writeln!(i, "stop").and_then(|_| i.flush());
        }
    }
}
impl Drop for Ear {
    fn drop(&mut self) {
        let _ = self.process.kill();
    }
}
/// `tell` hears everything up to a text or that there is none.
pub fn listen(tag: &str, tell: impl Fn(Heard) + Send + 'static) -> Option<Ear> {
    let exe = std::env::current_exe().ok()?;
    let mut process = Command::new(exe).args([ARG, tag]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let (ask, out) = (process.stdin.take(), process.stdout.take()?);
    util::thread("speech", move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let Some(h) = read(&l) else { continue };
            let last = matches!(h, Heard::Text(_) | Heard::Nothing(_));
            tell(h);
            if last {
                return;
            }
        }
        tell(Heard::Nothing(Trouble::Other));
    });
    Some(Ear { process, ask: Mutex::new(ask) })
}
/// One line for each thing that is heard.
fn write(h: &Heard) -> String {
    let flat = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
    match h {
        Heard::Sound => "sound".into(),
        Heard::Full => "full".into(),
        Heard::Text(s) => format!("text {}", flat(s)),
        Heard::Nothing(Trouble::Denied) => "denied".into(),
        Heard::Nothing(Trouble::Missing) => "missing".into(),
        Heard::Nothing(Trouble::Silence(name)) => format!("silence {}", flat(name)),
        Heard::Nothing(Trouble::Engine) => "engine".into(),
        Heard::Nothing(Trouble::Other) => "other".into(),
    }
}
fn read(line: &str) -> Option<Heard> {
    let (what, rest) = line.split_once(' ').unwrap_or((line, ""));
    Some(match what {
        "sound" => Heard::Sound,
        "full" => Heard::Full,
        "text" => Heard::Text(rest.into()),
        "denied" => Heard::Nothing(Trouble::Denied),
        "missing" => Heard::Nothing(Trouble::Missing),
        "silence" => Heard::Nothing(Trouble::Silence(rest.into())),
        "engine" => Heard::Nothing(Trouble::Engine),
        "other" => Heard::Nothing(Trouble::Other),
        _ => return None,
    })
}

/// Events emitted by single-utterance command listening (`listen_command`).
#[derive(Clone, Debug, PartialEq)]
pub enum CommandEvent {
    /// Capture has started on the microphone (safe to show "Listening…", even on Bluetooth headsets).
    Ready,
    /// Normal recognition lifecycle event.
    Heard(Heard),
}

/// Listens for one voice command using either `"auto"` (OpenBot if available, else local model) or `"local"`.
pub fn listen_command(tag: &str, source: &str, model: &str, tell: impl Fn(CommandEvent) + Send + 'static) -> Option<Ear> {
    let exe = std::env::current_exe().ok()?;
    let mut process =
        Command::new(exe).args([ARG, tag, "command", source, model]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
    let (ask, out) = (process.stdin.take(), process.stdout.take()?);
    util::thread("voice-cmd", move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            if l == "ready" {
                tell(CommandEvent::Ready);
                continue;
            }
            let Some(h) = read(&l) else { continue };
            let last = matches!(h, Heard::Text(_) | Heard::Nothing(_));
            tell(CommandEvent::Heard(h));
            if last {
                return;
            }
        }
        tell(CommandEvent::Heard(Heard::Nothing(Trouble::Other)));
    });
    Some(Ear { process, ask: Mutex::new(ask) })
}

/// The other process. A line says that it is enough; when nobody is there any more to send one, nobody wants the text either.
pub fn serve(tag: &str) {
    unsafe {
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let command = std::env::args().nth(2).is_some_and(|a| a == "command");
    let source = std::env::args().nth(3).unwrap_or_else(|| "auto".into());
    let model = std::env::args().nth(4).unwrap_or_else(|| "base".into());
    let tell_raw = |line: &str| {
        let mut out = std::io::stdout();
        if writeln!(out, "{line}").and_then(|_| out.flush()).is_err() {
            std::process::exit(0);
        }
    };
    let tell = |h: Heard| tell_raw(&write(&h));
    let (enough, stop) = channel();
    std::thread::spawn(move || {
        for l in std::io::stdin().lock().lines() {
            if l.is_err() || enough.send(()).is_err() {
                break;
            }
        }
        std::process::exit(0);
    });
    let found = if command && source == "local" {
        crate::voice::place(&model, tag)
    } else if command {
        crate::openbot::root().and_then(|r| place(&r, tag)).or_else(|| crate::voice::place(&model, tag))
    } else {
        crate::openbot::root().and_then(|r| place(&r, tag))
    };
    let Some(place) = found else { return tell(Heard::Nothing(Trouble::Engine)) };
    // It gets ready while the user speaks.
    let (ready, writer) = channel();
    let loads = std::thread::Builder::new().stack_size(8 << 20).spawn(move || {
        let w = Writer::new(&place);
        let fails = w.is_none();
        let _ = ready.send(fails);
        w
    });
    let Ok(loads) = loads else { return tell(Heard::Nothing(Trouble::Other)) };
    let recorded = if command { record_command(&stop, &writer, &tell_raw) } else { record(&stop, &writer, &tell) };
    let sound = match recorded {
        Ok(Some(s)) => s,
        Ok(None) => return tell(Heard::Nothing(Trouble::Engine)),
        Err(e) if e.code() == E_ACCESSDENIED => return tell(Heard::Nothing(Trouble::Denied)),
        Err(e) if e.code() == ERROR_NOT_FOUND.to_hresult() => return tell(Heard::Nothing(Trouble::Missing)),
        Err(_) => return tell(Heard::Nothing(Trouble::Other)),
    };
    if sound.is_empty() {
        return tell(Heard::Nothing(Trouble::Silence(microphone().and_then(|d| name(&d)).unwrap_or_default())));
    }
    let Some(mut w) = loads.join().ok().flatten() else { return tell(Heard::Nothing(Trouble::Engine)) };
    tell(match w.text(&sound) {
        Some(t) if !t.is_empty() => Heard::Text(t),
        Some(_) => Heard::Nothing(Trouble::Silence(microphone().and_then(|d| name(&d)).unwrap_or_default())),
        None => Heard::Nothing(Trouble::Other),
    });
}

/// The one that Windows takes unless it is told otherwise.
fn microphone() -> Done<IMMDevice> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        e.GetDefaultAudioEndpoint(eCapture, eConsole)
    }
}
fn name(d: &IMMDevice) -> Done<String> {
    let key = PROPERTYKEY { fmtid: DEVPKEY_Device_FriendlyName.fmtid, pid: DEVPKEY_Device_FriendlyName.pid };
    unsafe { Ok(d.OpenPropertyStore(STGM_READ)?.GetValue(&key)?.to_string()) }
}
/// Single-utterance recording with adaptive endpoint detection (silence stops after ~1.2 s, no speech aborts at 6 s, max 15 s).
fn record_command(stop: &Receiver<()>, fails: &Receiver<bool>, tell_raw: &impl Fn(&str)) -> Done<Option<Vec<f32>>> {
    let mut all: Vec<f32> = vec![];
    let mut ep = bar_core::voice::Endpoint::new();
    let mut told_sound = false;
    unsafe {
        let c: IAudioClient = microphone()?.Activate(CLSCTX_ALL, None)?;
        let f = WAVEFORMATEX { wFormatTag: 3, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 4, nBlockAlign: 4, wBitsPerSample: 32, cbSize: 0 };
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 5_000_000, 0, &f, None)?;
        let cap: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        tell_raw("ready");
        loop {
            let enough = !matches!(stop.try_recv(), Err(TryRecvError::Empty));
            let mut step = bar_core::voice::Step::Go;
            while cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                let rms = if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null() {
                    all.resize(all.len() + n as usize, 0.0);
                    0.0
                } else {
                    let new = std::slice::from_raw_parts(p as *const f32, n as usize);
                    all.extend_from_slice(new);
                    let sum: f32 = new.iter().map(|s| s * s).sum();
                    (sum / new.len().max(1) as f32).sqrt()
                };
                cap.ReleaseBuffer(n)?;
                step = ep.feed(rms, n as usize);
                if !told_sound && ep.heard_speech() {
                    told_sound = true;
                    tell_raw("sound");
                }
            }
            if fails.try_recv() == Ok(true) {
                let _ = c.Stop();
                return Ok(None);
            }
            if enough || step != bar_core::voice::Step::Go {
                let _ = c.Stop();
                if step == bar_core::voice::Step::Nobody && !enough {
                    return Ok(Some(vec![]));
                }
                if !enough {
                    tell_raw("full");
                }
                return Ok(Some(all));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

/// Everything from now on until it is enough. `None` if there is nobody to write it down.
fn record(stop: &Receiver<()>, fails: &Receiver<bool>, tell: &impl Fn(Heard)) -> Done<Option<Vec<f32>>> {
    /// Louder than the noise of a room.
    const LOUD: f32 = 0.02;
    let mut all: Vec<f32> = vec![];
    unsafe {
        let c: IAudioClient = microphone()?.Activate(CLSCTX_ALL, None)?;
        // Windows turns whatever the microphone gives into what the models want.
        let f = WAVEFORMATEX { wFormatTag: 3, nChannels: 1, nSamplesPerSec: RATE as u32, nAvgBytesPerSec: RATE as u32 * 4, nBlockAlign: 4, wBitsPerSample: 32, cbSize: 0 };
        c.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, 5_000_000, 0, &f, None)?;
        let cap: IAudioCaptureClient = c.GetService()?;
        c.Start()?;
        let mut told = false;
        loop {
            // Looked at before the last sound is fetched, so that no word is cut off.
            let enough = !matches!(stop.try_recv(), Err(TryRecvError::Empty));
            while cap.GetNextPacketSize()? > 0 {
                let (mut p, mut n, mut flags) = (null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut p, &mut n, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || p.is_null() {
                    all.resize(all.len() + n as usize, 0.0);
                } else {
                    let new = std::slice::from_raw_parts(p as *const f32, n as usize);
                    if !told && new.iter().any(|s| s.abs() > LOUD) {
                        told = true;
                        tell(Heard::Sound);
                    }
                    all.extend_from_slice(new);
                }
                cap.ReleaseBuffer(n)?;
            }
            if fails.try_recv() == Ok(true) {
                return Ok(None);
            }
            if enough || all.len() >= LONGEST {
                let _ = c.Stop();
                if !enough {
                    tell(Heard::Full);
                }
                return Ok(Some(all));
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    }
}

// The engine: sherpa-onnx, and TinyASR beside it. Both are called as their headers say.

const SHERPA: &str = "sherpa-onnx-c-api.dll";
const TINY: &str = "tinyasr.dll";
/// Tells speech from other sounds.
const SPEECH: &str = "silero_vad_v5.onnx";
/// What the settings below look like has changed between versions before. In all of 2.0 they are the same.
const KNOWN: &str = "2.0.";

type Text = *const c_char;
type Thing = *mut c_void;

#[repr(C)]
struct Whisper {
    encoder: Text,
    decoder: Text,
    language: Text,
    task: Text,
    tail_paddings: i32,
    token_timestamps: i32,
    segment_timestamps: i32,
}
#[repr(C)]
struct FunAsr {
    texts: [Text; 6],
    max_new_tokens: i32,
    temperature: f32,
    top_p: f32,
    seed: i32,
    language: Text,
    itn: i32,
    hotwords: Text,
}
#[repr(C)]
struct Qwen {
    texts: [Text; 4],
    max_total_len: i32,
    max_new_tokens: i32,
    temperature: f32,
    top_p: f32,
    seed: i32,
    hotwords: Text,
}
/// `SherpaOnnxOfflineRecognizerConfig`, with the parts that stay empty put together where that changes nothing.
#[repr(C)]
struct Settings {
    sample_rate: i32,
    feature_dim: i32,
    /// Encoder, decoder, joiner.
    transducer: [Text; 3],
    paraformer: Text,
    nemo_ctc: Text,
    whisper: Whisper,
    tdnn: Text,
    tokens: Text,
    num_threads: i32,
    debug: i32,
    provider: Text,
    model_type: Text,
    modeling_unit: Text,
    bpe_vocab: Text,
    telespeech_ctc: Text,
    sense_voice: (Text, Text, i32),
    moonshine: [Text; 5],
    fire_red_asr: [Text; 2],
    dolphin: Text,
    zipformer_ctc: Text,
    canary: [Text; 4],
    canary_pnc: i32,
    wenet_ctc: Text,
    omnilingual: Text,
    medasr: Text,
    funasr_nano: FunAsr,
    fire_red_asr_ctc: Text,
    qwen3_asr: Qwen,
    cohere: [Text; 3],
    cohere_punct: i32,
    cohere_itn: i32,
    lm: Text,
    lm_scale: f32,
    decoding_method: Text,
    max_active_paths: i32,
    hotwords_file: Text,
    hotwords_score: f32,
    rule_fsts: Text,
    rule_fars: Text,
    blank_penalty: f32,
    homophones: [Text; 3],
    graph: Text,
    graph_active: i32,
}
#[repr(C)]
struct Detector {
    model: Text,
    threshold: f32,
    min_silence: f32,
    min_speech: f32,
    window: i32,
    max_speech: f32,
}
#[repr(C)]
struct DetectorSettings {
    silero: Detector,
    sample_rate: i32,
    num_threads: i32,
    provider: Text,
    debug: i32,
    ten: Detector,
}
#[repr(C)]
struct Stretch {
    start: i64,
    samples: *mut f32,
    n: i32,
}

/// A library that stays loaded for as long as this process lives.
#[derive(Clone, Copy)]
struct Library(HMODULE);
impl Library {
    /// Windows has an older `onnxruntime.dll` itself. The one beside the library comes first.
    fn open(path: &Path) -> Option<Library> {
        unsafe { LoadLibraryExW(&HSTRING::from(path), None, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS).ok().map(Library) }
    }
    /// `F` has to be the type of that function.
    unsafe fn get<F: Copy>(self, name: &CStr) -> Option<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        unsafe { GetProcAddress(self.0, PCSTR(name.as_ptr() as _)).map(|f| std::mem::transmute_copy(&f)) }
    }
}
fn text(path: &Path) -> Option<CString> {
    CString::new(path.to_str()?).ok()
}
fn threads() -> i32 {
    let n = std::thread::available_parallelism().map_or(4, |n| n.get());
    (n / 2).clamp(4, 6).min(n) as i32
}

pub(crate) struct Writer {
    place: Place,
    speech: Option<Library>,
    how: How,
}
/// It is made in one thread and used in another, but never in two at once.
unsafe impl Send for Writer {}
enum How {
    Sherpa { lib: Library, recogniser: Thing },
    Tiny { lib: Library, packs: Vec<(CString, Thing)>, tells: Option<Thing> },
}
impl Writer {
    pub(crate) fn new(place: &Place) -> Option<Writer> {
        let speech = Library::open(&place.engine.join(SHERPA)).filter(|l| known(*l));
        // Downloaded Whisper models require Silero VAD so silence/noise never becomes hallucinated commands.
        if place.model.whisper_files.is_some() && !place.engine.join(SPEECH).is_file() {
            return None;
        }
        let how = match &place.model.engine {
            Engine::Tiny(of) => tiny(place, of)?,
            e => sherpa(place, speech?, e)?,
        };
        Some(Writer { place: place.clone(), speech, how })
    }
    /// Empty if nobody has said anything.
    pub(crate) fn text(&mut self, sound: &[f32]) -> Option<String> {
        // Without this the models take noise for words, and some make up whole sentences.
        let speech = match self.speech {
            Some(l) => stretches(l, &self.place.engine.join(SPEECH), sound)?,
            None => std::iter::once(0..sound.len()).collect(),
        };
        let parts = dictation::parts(&speech, sound.len(), self.place.model.engine.most());
        let mut out = vec![];
        for p in parts {
            let m = &self.place.model;
            // Whisper needs to hear that it is over.
            let after = if matches!(m.engine, Engine::Whisper(_)) { RATE } else { m.after };
            let part = [vec![0.0; m.before], sound[p].to_vec(), vec![0.0; after]].concat();
            out.push(unsafe {
                match &self.how {
                    How::Sherpa { lib, recogniser } => decode(*lib, *recogniser, &part, matches!(m.engine, Engine::Whisper(_)))?,
                    How::Tiny { lib, packs, tells } => decode_tiny(*lib, packs, *tells, &part)?,
                }
            });
        }
        Some(dictation::join(&out))
    }
}
fn known(l: Library) -> bool {
    unsafe { l.get::<extern "C" fn() -> Text>(c"SherpaOnnxGetVersionStr").is_some_and(|f| CStr::from_ptr(f()).to_string_lossy().starts_with(KNOWN)) }
}

fn sherpa(place: &Place, lib: Library, engine: &Engine) -> Option<How> {
    let folder = place.models.join(place.model.folder);
    let files: Vec<CString> = place.model.files().iter().map(|f| text(&folder.join(f))).collect::<Option<_>>()?;
    let file = |n: usize| files[n].as_ptr();
    unsafe {
        let create: extern "C" fn(*const Settings) -> Thing = lib.get(c"SherpaOnnxCreateOfflineRecognizer")?;
        let mut s: Settings = std::mem::zeroed();
        (s.sample_rate, s.feature_dim, s.num_threads, s.provider, s.decoding_method) = (RATE as i32, 80, threads(), c"cpu".as_ptr(), c"greedy_search".as_ptr());
        let language;
        if let Engine::Whisper(l) = engine {
            language = CString::new(l.as_str()).ok()?;
            s.whisper = Whisper { encoder: file(0), decoder: file(1), language: language.as_ptr(), task: c"transcribe".as_ptr(), tail_paddings: -1, token_timestamps: 0, segment_timestamps: 0 };
            s.tokens = file(2);
        } else {
            s.transducer = [file(0), file(1), file(2)];
            (s.tokens, s.model_type) = (file(3), c"nemo_transducer".as_ptr());
        }
        let recogniser = create(&s);
        (!recogniser.is_null()).then_some(How::Sherpa { lib, recogniser })
    }
}
unsafe fn decode(lib: Library, recogniser: Thing, sound: &[f32], whisper: bool) -> Option<String> {
    unsafe {
        let new: extern "C" fn(Thing) -> Thing = lib.get(c"SherpaOnnxCreateOfflineStream")?;
        let option: extern "C" fn(Thing, Text, Text) = lib.get(c"SherpaOnnxOfflineStreamSetOption")?;
        let accept: extern "C" fn(Thing, i32, *const f32, i32) = lib.get(c"SherpaOnnxAcceptWaveformOffline")?;
        let decode: extern "C" fn(Thing, Thing) = lib.get(c"SherpaOnnxDecodeOfflineStream")?;
        // The text is the first thing in what comes back.
        let result: extern "C" fn(Thing) -> *const Text = lib.get(c"SherpaOnnxGetOfflineStreamResult")?;
        let free: extern "C" fn(*const Text) = lib.get(c"SherpaOnnxDestroyOfflineRecognizerResult")?;
        let end: extern "C" fn(Thing) = lib.get(c"SherpaOnnxDestroyOfflineStream")?;
        let s = new(recogniser);
        if s.is_null() {
            return None;
        }
        if whisper {
            // More than anybody can say: it has lost itself in a loop.
            option(s, c"max_tokens_per_second".as_ptr(), c"15".as_ptr());
        }
        accept(s, RATE as i32, sound.as_ptr(), sound.len() as i32);
        decode(recogniser, s);
        let r = result(s);
        let t = (!r.is_null() && !(*r).is_null()).then(|| CStr::from_ptr(*r).to_string_lossy().into_owned());
        if !r.is_null() {
            free(r);
        }
        end(s);
        t
    }
}
/// Where somebody speaks.
fn stretches(lib: Library, model: &Path, sound: &[f32]) -> Option<Vec<Range<usize>>> {
    const WINDOW: usize = 512;
    let model = text(model)?;
    unsafe {
        let create: extern "C" fn(*const DetectorSettings, f32) -> Thing = lib.get(c"SherpaOnnxCreateVoiceActivityDetector")?;
        let accept: extern "C" fn(Thing, *const f32, i32) = lib.get(c"SherpaOnnxVoiceActivityDetectorAcceptWaveform")?;
        let empty: extern "C" fn(Thing) -> i32 = lib.get(c"SherpaOnnxVoiceActivityDetectorEmpty")?;
        let front: extern "C" fn(Thing) -> *const Stretch = lib.get(c"SherpaOnnxVoiceActivityDetectorFront")?;
        let free: extern "C" fn(*const Stretch) = lib.get(c"SherpaOnnxDestroySpeechSegment")?;
        let pop: extern "C" fn(Thing) = lib.get(c"SherpaOnnxVoiceActivityDetectorPop")?;
        let flush: extern "C" fn(Thing) = lib.get(c"SherpaOnnxVoiceActivityDetectorFlush")?;
        let end: extern "C" fn(Thing) = lib.get(c"SherpaOnnxDestroyVoiceActivityDetector")?;
        let mut s: DetectorSettings = std::mem::zeroed();
        s.silero = Detector { model: model.as_ptr(), threshold: 0.5, min_silence: 0.25, min_speech: 0.1, window: WINDOW as i32, max_speech: 20.0 };
        (s.sample_rate, s.num_threads, s.provider) = (RATE as i32, 1, c"cpu".as_ptr());
        let d = create(&s, 30.0);
        if d.is_null() {
            return None;
        }
        let mut out = vec![];
        let mut fetch = || {
            while empty(d) == 0 {
                let f = front(d);
                if f.is_null() {
                    break;
                }
                let start = ((*f).start.max(0) as usize).min(sound.len());
                out.push(start..(start + (*f).n.max(0) as usize).min(sound.len()));
                free(f);
                pop(d);
            }
        };
        for w in sound.as_chunks::<WINDOW>().0 {
            accept(d, w.as_ptr(), WINDOW as i32);
            fetch();
        }
        flush(d);
        fetch();
        end(d);
        Some(out)
    }
}

fn tiny(place: &Place, of: &[(String, String)]) -> Option<How> {
    let folder = place.models.join(place.model.folder);
    let speech = text(&place.engine.join(SPEECH))?;
    let lib = Library::open(&place.engine.join(TINY))?;
    unsafe {
        let load: extern "C" fn(Text, Text, *mut u8, usize) -> Thing = lib.get(c"tinyasr_load_file")?;
        let marks: extern "C" fn(Thing, Text, *mut u8, usize) -> i32 = lib.get(c"tinyasr_set_para_file")?;
        let threads_of: extern "C" fn(Thing, u32) = lib.get(c"tinyasr_set_threads")?;
        let mut wrong = [0u8; 512];
        let mut files: Vec<(&str, Thing)> = vec![];
        let mut packs = vec![];
        for (code, file) in of {
            let model = match files.iter().find(|(f, _)| f == file) {
                Some((_, m)) => *m,
                None => {
                    let m = load(text(&folder.join(file))?.as_ptr(), speech.as_ptr(), wrong.as_mut_ptr(), wrong.len());
                    if m.is_null() {
                        return None;
                    }
                    let para = folder.join(dictation::TINY_MARKS);
                    if para.is_file() {
                        marks(m, text(&para)?.as_ptr(), wrong.as_mut_ptr(), wrong.len());
                    }
                    threads_of(m, 4);
                    files.push((file, m));
                    m
                }
            };
            packs.push((CString::new(code.as_str()).ok()?, model));
        }
        let tells = if packs.len() > 1 { teller(lib, &folder.join(dictation::TINY_TELLS), &place.engine.join(SPEECH)) } else { None };
        Some(How::Tiny { lib, packs, tells })
    }
}
/// What tells the languages apart. Without it the likeliest one is taken.
fn teller(lib: Library, file: &Path, speech: &Path) -> Option<Thing> {
    let (file, speech) = (std::fs::read(file).ok()?, std::fs::read(speech).ok()?);
    unsafe {
        let load: extern "C" fn(*const u8, usize) -> Thing = lib.get(c"tinylid_load")?;
        let listen: extern "C" fn(Thing, *const u8, usize) -> i32 = lib.get(c"tinylid_set_vad")?;
        let threads_of: extern "C" fn(Thing, u32) = lib.get(c"tinylid_set_threads")?;
        let t = load(file.as_ptr(), file.len());
        if t.is_null() {
            return None;
        }
        listen(t, speech.as_ptr(), speech.len());
        threads_of(t, 4);
        // It may go on reading from both.
        std::mem::forget((file, speech));
        Some(t)
    }
}
unsafe fn decode_tiny(lib: Library, packs: &[(CString, Thing)], tells: Option<Thing>, sound: &[f32]) -> Option<String> {
    unsafe {
        let mut one = packs.first()?;
        if let Some(t) = tells {
            let detect: extern "C" fn(Thing, *const f32, usize, Text, *mut u8, usize, *mut f32) -> i32 = lib.get(c"tinylid_detect")?;
            let all = CString::new(packs.iter().map(|(c, _)| c.to_string_lossy()).collect::<Vec<_>>().join(",")).ok()?;
            let (mut code, mut sure) = ([0u8; 64], 0f32);
            if detect(t, sound.as_ptr(), sound.len(), all.as_ptr(), code.as_mut_ptr(), code.len(), &mut sure) == 1 {
                let code = CStr::from_bytes_until_nul(&code).ok()?;
                one = packs.iter().find(|(c, _)| c.to_bytes().eq_ignore_ascii_case(code.to_bytes())).unwrap_or(one);
            }
        }
        let new: extern "C" fn(Thing, Text, u32, *mut u8, usize) -> Thing = lib.get(c"tinyasr_file_new")?;
        let push: extern "C" fn(Thing, *const f32, usize) = lib.get(c"tinyasr_file_push")?;
        let finish: extern "C" fn(Thing) = lib.get(c"tinyasr_file_finish")?;
        let next: extern "C" fn(Thing) -> Text = lib.get(c"tinyasr_file_next")?;
        let end: extern "C" fn(Thing) = lib.get(c"tinyasr_file_free")?;
        let mut wrong = [0u8; 512];
        let f = new(one.1, one.0.as_ptr(), 4, wrong.as_mut_ptr(), wrong.len());
        if f.is_null() {
            return None;
        }
        push(f, sound.as_ptr(), sound.len());
        finish(f);
        let mut out = vec![];
        loop {
            let w = next(f);
            if w.is_null() {
                break;
            }
            out.push(dictation::words(&CStr::from_ptr(w).to_string_lossy()));
        }
        end(f);
        Some(dictation::join(&out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_processes_speak_the_same_way() {
        for h in [Heard::Sound, Heard::Full, Heard::Text("Bonjour, ça va ?".into()), Heard::Nothing(Trouble::Silence("Mic (USB)".into()))] {
            assert_eq!(read(&write(&h)), Some(h));
        }
        for t in [Trouble::Denied, Trouble::Missing, Trouble::Engine, Trouble::Other] {
            assert_eq!(read(&write(&Heard::Nothing(t.clone()))), Some(Heard::Nothing(t)));
        }
        assert_eq!(write(&Heard::Text("one\r\ntwo".into())), "text one two");
        assert_eq!(read("something else"), None);
    }
    #[test]
    fn the_settings_are_as_long_as_in_the_header() {
        // Counted by hand from c-api.h of 2.0.3: every member at the offset the compiler of the engine gives it.
        assert_eq!([size_of::<Whisper>(), size_of::<FunAsr>(), size_of::<Qwen>(), size_of::<Detector>(), size_of::<DetectorSettings>(), size_of::<Stretch>()], [48, 88, 64, 32, 88, 24]);
    }
    /// Writes down a file with 16-bit sound at 16 kHz, without any microphone: `WAV`, and `MODELS`, a folder like that of OpenBot,
    /// if it is not to be OpenBot itself.
    #[test]
    #[ignore]
    fn writes_down_a_file() {
        let b = std::fs::read(std::env::var("WAV").unwrap()).unwrap();
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let sound: Vec<f32> = b[at..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s) as f32 / 32768.0).collect();
        let root = std::env::var("MODELS").map(PathBuf::from).ok().or_else(crate::openbot::root).unwrap();
        let p = place(&root, "fr").expect("OpenBot runs and has a model");
        println!("{:?}", p.model);
        let t = std::time::Instant::now();
        let mut w = Writer::new(&p).expect("an engine");
        println!("ready after {:?}", t.elapsed());
        for s in [&sound[..], &vec![0.0; 3 * RATE]] {
            let t = std::time::Instant::now();
            let out = w.text(s);
            println!("{:.1} s of sound took {:?}: {out:?}", s.len() as f32 / RATE as f32, t.elapsed());
        }
    }
}
