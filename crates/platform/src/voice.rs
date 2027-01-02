//! Speech to text without OpenBot: downloading, verifying and removing the local Whisper model and sherpa-onnx runtime.
use crate::{speech, util, web};
use bar_core::dictation::{Engine, Model};
use bar_core::voice::{self, ENGINE_DLLS, ENGINE_FILE, VAD_NAME};
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use windows::core::HSTRING;
use windows::Win32::Foundation::ERROR_CANCELLED;
use windows::Win32::Security::Cryptography::{
    BCryptCloseAlgorithmProvider, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCryptOpenAlgorithmProvider, BCRYPT_ALG_HANDLE, BCRYPT_HASH_HANDLE, BCRYPT_SHA256_ALGORITHM,
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fault {
    Offline,
    Space,
    BadHash,
    Cancelled,
    Io(String),
    Http(String),
}

pub fn folder() -> PathBuf {
    util::data_dir().join("voice")
}

fn engine_dir(root: &Path) -> PathBuf {
    root.join("engine")
}

fn models_dir(root: &Path) -> PathBuf {
    root.join("models")
}

pub fn installed(model: &str) -> bool {
    installed_in(&folder(), model)
}

pub(crate) fn installed_in(root: &Path, model: &str) -> bool {
    let eng = engine_dir(root);
    if !ENGINE_DLLS.iter().all(|dll| eng.join(dll).is_file()) {
        return false;
    }
    let vad = eng.join(VAD_NAME);
    if vad.metadata().ok().map(|m| m.len()) != Some(voice::VAD_FILE.size) {
        return false;
    }
    for f in voice::files(model).iter().filter(|f| f.name.starts_with("models/")) {
        let p = root.join(f.name);
        if p.metadata().ok().map(|m| m.len()) != Some(f.size) {
            return false;
        }
    }
    true
}

pub fn remove() -> std::io::Result<()> {
    let dir = folder();
    if dir.exists() {
        std::fs::remove_dir_all(dir)?;
    }
    Ok(())
}

/// Local Whisper `Place`, forcing `tag` as language (never empty auto-detect on short commands).
pub fn place(model: &str, tag: &str) -> Option<speech::Place> {
    place_in(&folder(), model, tag)
}

pub(crate) fn place_in(root: &Path, model: &str, tag: &str) -> Option<speech::Place> {
    if !installed_in(root, model) {
        return None;
    }
    let wm = if model == "small" { voice::WhisperModel::Small } else { voice::WhisperModel::Base };
    let lang = tag.split(['-', '_']).next().unwrap_or("en").to_ascii_lowercase();
    let m = Model { folder: wm.folder(), engine: Engine::Whisper(if lang.is_empty() { "en".into() } else { lang }), before: 0, after: 0, whisper_files: Some(wm.whisper_files()) };
    Some(speech::Place::new(engine_dir(root), models_dir(root), m))
}

/// Whether Windows allows online speech recognition (used by Win+H).
/// Key: `HKCU\Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy\HasAccepted`.
pub fn online_speech() -> Option<bool> {
    util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Speech_OneCore\Settings\OnlineSpeechPrivacy", "HasAccepted").map(|v| v != 0)
}

fn free_bytes(dir: &Path) -> Option<u64> {
    let probe = if dir.exists() { dir } else { dir.parent().unwrap_or(dir) };
    let wide = HSTRING::from(probe);
    let mut avail = 0u64;
    unsafe { GetDiskFreeSpaceExW(&wide, Some(&mut avail), None, None).ok()? };
    Some(avail)
}

/// Download and verify the runtime archive, VAD and selected Whisper model into Bar's `voice` folder.
/// Nothing is executed or kept on disk if its SHA-256 does not match the pinned hash.
pub fn fetch(model: &str, stop: Arc<AtomicBool>, tell: impl Fn(u64, u64)) -> Result<(), Fault> {
    let root = folder();
    std::fs::create_dir_all(&root).map_err(|e| Fault::Io(e.to_string()))?;
    let list = voice::files(model);
    let total: u64 = list.iter().map(|f| f.size).sum();
    // Leave room for extraction alongside the downloaded archive.
    if let Some(avail) = free_bytes(&root) {
        if avail < total.saturating_add(40 << 20) {
            return Err(Fault::Space);
        }
    }
    let mut done_before = 0u64;
    for f in list {
        if stop.load(Relaxed) {
            return Err(Fault::Cancelled);
        }
        let target = if f.name == ENGINE_FILE.name {
            root.join(f.name)
        } else if f.name == VAD_NAME {
            engine_dir(&root).join(VAD_NAME)
        } else {
            root.join(f.name)
        };
        if f.name == ENGINE_FILE.name {
            let eng = engine_dir(&root);
            if ENGINE_DLLS.iter().all(|dll| eng.join(dll).is_file()) {
                done_before += f.size;
                tell(done_before, total);
                continue;
            }
        } else if target.metadata().ok().map(|m| m.len()) == Some(f.size) && verify_sha256_file(&target, f.sha256).unwrap_or(false) {
            done_before += f.size;
            tell(done_before, total);
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent).map_err(|e| Fault::Io(e.to_string()))?;
        }
        let part = target.with_extension(format!("{}.part", target.extension().and_then(|e| e.to_str()).unwrap_or("bin")));
        let _ = std::fs::remove_file(&part);
        let save_res = web::save(f.url, &part, f.size.saturating_add(1024 * 1024), &stop, |got, _| {
            tell(done_before.saturating_add(got), total);
        });
        if let Err(e) = save_res {
            let _ = std::fs::remove_file(&part);
            if e.code() == ERROR_CANCELLED.to_hresult() || stop.load(Relaxed) {
                return Err(Fault::Cancelled);
            }
            let msg = e.message();
            return Err(if msg.starts_with("HTTP ") { Fault::Http(msg) } else { Fault::Offline });
        }
        let ok = verify_sha256_file(&part, f.sha256).unwrap_or(false);
        if !ok {
            let _ = std::fs::remove_file(&part);
            return Err(Fault::BadHash);
        }
        if f.name == ENGINE_FILE.name {
            let ext = extract_engine(&part, &engine_dir(&root));
            let _ = std::fs::remove_file(&part);
            ext?;
        } else {
            let _ = std::fs::remove_file(&target);
            std::fs::rename(&part, &target).map_err(|e| {
                let _ = std::fs::remove_file(&part);
                Fault::Io(e.to_string())
            })?;
        }
        done_before += f.size;
        tell(done_before, total);
    }
    Ok(())
}

/// Extract the pinned archive into a temporary folder and copy ONLY the explicitly named DLLs.
fn extract_engine(archive: &Path, dest: &Path) -> Result<(), Fault> {
    let staging = dest.with_file_name("engine.tmp");
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| Fault::Io(e.to_string()))?;
    std::fs::create_dir_all(dest).map_err(|e| Fault::Io(e.to_string()))?;
    let status = Command::new(util::system("tar.exe")).args(["-xjf"]).arg(archive).arg("-C").arg(&staging).creation_flags(CREATE_NO_WINDOW.0).status().map_err(|e| Fault::Io(e.to_string()))?;
    if !status.success() {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(Fault::Io("tar extraction failed".into()));
    }
    let copied = (|| -> std::io::Result<()> {
        for dll in ENGINE_DLLS {
            let found = find_file(&staging, dll).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, *dll))?;
            std::fs::copy(found, dest.join(dll))?;
        }
        Ok(())
    })();
    let _ = std::fs::remove_dir_all(&staging);
    copied.map_err(|e| Fault::Io(e.to_string()))
}

fn find_file(dir: &Path, wanted: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(dir).ok()?.flatten() {
        let p = entry.path();
        if p.is_dir() {
            if let Some(f) = find_file(&p, wanted) {
                return Some(f);
            }
        } else if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case(wanted)) {
            return Some(p);
        }
    }
    None
}

/// Hardware-accelerated streaming SHA-256 via Windows BCrypt.
pub(crate) fn verify_sha256_file(path: &Path, expected_hex: &str) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let got = sha256_reader(&mut file)?;
    Ok(got.eq_ignore_ascii_case(expected_hex))
}

fn sha256_reader(r: &mut impl Read) -> std::io::Result<String> {
    let mut alg = BCRYPT_ALG_HANDLE::default();
    let status = unsafe { BCryptOpenAlgorithmProvider(&mut alg, BCRYPT_SHA256_ALGORITHM, None, Default::default()) };
    if status.is_err() {
        return Err(std::io::Error::other("BCryptOpenAlgorithmProvider failed"));
    }
    let mut hash = BCRYPT_HASH_HANDLE::default();
    let created = unsafe { BCryptCreateHash(alg, &mut hash, None, None, 0) };
    if created.is_err() {
        unsafe {
            let _ = BCryptCloseAlgorithmProvider(alg, 0);
        }
        return Err(std::io::Error::other("BCryptCreateHash failed"));
    }
    let mut buf = vec![0u8; 64 * 1024];
    let mut digest = [0u8; 32];
    let res = (|| -> std::io::Result<()> {
        loop {
            let n = r.read(&mut buf)?;
            if n == 0 {
                break;
            }
            if unsafe { BCryptHashData(hash, &buf[..n], 0) }.is_err() {
                return Err(std::io::Error::other("BCryptHashData failed"));
            }
        }
        if unsafe { BCryptFinishHash(hash, &mut digest, 0) }.is_err() {
            return Err(std::io::Error::other("BCryptFinishHash failed"));
        }
        Ok(())
    })();
    unsafe {
        let _ = BCryptDestroyHash(hash);
        let _ = BCryptCloseAlgorithmProvider(alg, 0);
    }
    res?;
    Ok(digest.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_matches_nist_vectors_and_rejects_wrong_hash() {
        assert_eq!(sha256_reader(&mut &b""[..]).unwrap(), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
        assert_eq!(sha256_reader(&mut &b"abc"[..]).unwrap(), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");

        let dir = std::env::temp_dir().join(format!("bar-voice-hash-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sample.bin");
        std::fs::write(&file, b"abc").unwrap();
        assert!(verify_sha256_file(&file, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad").unwrap());
        assert!(!verify_sha256_file(&file, "0000000000000000000000000000000000000000000000000000000000000000").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_or_incomplete_install_returns_none() {
        let dir = std::env::temp_dir().join(format!("bar-voice-missing-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!installed_in(&dir, "base"));
        assert!(place_in(&dir, "base", "fr").is_none());
    }

    /// Evaluates transcription accuracy & latency on a folder of WAV files (16 kHz mono 16-bit PCM).
    /// Set `VOICE_TEST_DIR` (containing `engine/`, `models/whisper-<model>-int8/`), `VOICE_MODEL` (`base`/`small`),
    /// `VOICE_LANG` (`fr`/`en`), and `VOICE_WAVS` (pipe-separated `path=expected_substr` lines file).
    #[test]
    #[ignore]
    fn evaluates_local_whisper_on_wav_list() {
        let root = PathBuf::from(std::env::var("VOICE_TEST_DIR").unwrap());
        let model = std::env::var("VOICE_MODEL").unwrap_or_else(|_| "base".into());
        let lang = std::env::var("VOICE_LANG").unwrap_or_else(|_| "fr".into());
        let list_path = std::env::var("VOICE_WAVS").unwrap();
        let p = place_in(&root, &model, &lang).expect("local model installed in VOICE_TEST_DIR");
        let t_load = std::time::Instant::now();
        let mut w = speech::Writer::new(&p).expect("Writer::new");
        println!("model={model} lang={lang} load={:?}", t_load.elapsed());
        let content = std::fs::read_to_string(list_path).unwrap();
        let mut total = 0usize;
        let mut exact = 0usize;
        let mut intents = 0usize;
        let mut max_ms = 0u128;
        let mut sum_ms = 0u128;
        let say: Vec<_> = bar_core::i18n::find(&lang).map(|l| l.words()).into_iter().collect();
        bar_core::i18n::set_language(&lang);
        let comma = lang == "fr";
        let now = bar_core::date::Date::new(2027, 1, 2).at(10 * 60);
        let ctx = bar_core::voice::Context { now, comma, points: false };
        for line in content.lines().filter(|l| !l.trim().is_empty()) {
            let (wav, expected) = line.split_once('|').unwrap();
            let b = std::fs::read(wav).unwrap();
            let at = b.windows(4).position(|x| x == b"data").unwrap() + 8;
            let sound: Vec<f32> = b[at..].as_chunks::<2>().0.iter().map(|s| i16::from_le_bytes(*s) as f32 / 32768.0).collect();
            let t0 = std::time::Instant::now();
            let out = w.text(&sound).unwrap_or_default();
            let ms = t0.elapsed().as_millis();
            sum_ms += ms;
            max_ms = max_ms.max(ms);
            total += 1;
            let norm = |s: &str| bar_core::search::plain(s).split_whitespace().filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
            let ok = norm(&out).contains(&norm(expected)) || norm(expected).contains(&norm(&out));
            if ok {
                exact += 1;
            }
            let want = bar_core::voice::read(&say, expected, &ctx);
            let heard = bar_core::voice::read(&say, &out, &ctx);
            let same = !want.is_empty() && want.first().map(|r| &r.intent) == heard.first().map(|r| &r.intent);
            if same {
                intents += 1;
            }
            println!("[{}] {ms}ms intent={} expected={expected:?} got={out:?}", if ok { "OK" } else { "MISS" }, if same { "YES" } else { "NO" });
        }
        println!("SUMMARY model={model} lang={lang} text={exact}/{total} intent={intents}/{total} avg_ms={} max_ms={max_ms}", sum_ms / total.max(1) as u128);
    }
}
