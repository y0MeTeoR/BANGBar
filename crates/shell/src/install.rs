//! Everything written outside the data folder: starting with Windows, the installed copy, and
//! the connection to Claude Code. All of it belongs to the current user and can be undone.
use crate::win::{call, Call};
use bar_core::i18n::{pair, tr};
use bar_core::store::write_atomic;
use bar_core::APP;
use bar_platform::{apps, logon, taskbar, util};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use windows::core::{Error, HSTRING};
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS};
use windows::Win32::UI::WindowsAndMessaging::*;

type Done = windows::core::Result<()>;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Task Manager's switch for it.
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const REMOVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Bar";

fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}
fn wrong(m: impl std::fmt::Display) -> Error {
    Error::new(E_FAIL, m.to_string())
}

/// Whether what stands there still starts something.
fn starts(entry: &str) -> bool {
    let there = |p: &str| Path::new(p).is_file();
    there(&bar_core::removal::split(entry, there).0)
}
/// What the `Run` key starts, unless it was switched off in Task Manager.
fn in_run_key() -> Option<String> {
    let off = util::reg_bytes(HKEY_CURRENT_USER, APPROVED, APP).is_some_and(|b| b.first().is_some_and(|b| b & 1 != 0));
    util::reg_text(HKEY_CURRENT_USER, RUN, APP).filter(|_| !off)
}
fn leave_run_key() {
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    util::reg_delete(HKEY_CURRENT_USER, RUN, APP);
}
/// Needs COM.
pub fn autostart() -> bool {
    logon::get().is_some_and(|(exe, on)| on && Path::new(&exe).is_file()) || in_run_key().is_some_and(|e| starts(&e))
}
/// The copy that was to start with Windows is gone or lies elsewhere now: then it is this one. Another copy that is
/// still there was chosen, and stays. Whoever still waits for their turn in the `Run` key gets the task instead.
pub fn mend_autostart() {
    mend_with(
        logon::get(),
        in_run_key(),
        &exe(),
        |p| Path::new(p).is_file(),
        |p| logon::set(&p.to_string_lossy()).is_ok(),
        |p| {
            util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
            let _ = util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", p.display()));
        },
        leave_run_key,
    );
}
fn mend_with(
    task: Option<(String, bool)>,
    run_key: Option<String>,
    own: &Path,
    exists: impl Fn(&str) -> bool,
    mut set_task: impl FnMut(&Path) -> bool,
    mut set_run: impl FnMut(&Path),
    mut clear_run: impl FnMut(),
) {
    if let Some((there, on)) = task {
        if !on {
            return;
        }
        if exists(&there) || set_task(own) {
            // Two entries would start it twice, and the second start opens the settings.
            clear_run();
        } else {
            set_run(own);
        }
        return;
    }
    let Some(entry) = run_key else { return };
    let there = bar_core::removal::split(&entry, &exists).0.to_string();
    let to = if exists(&there) { PathBuf::from(there) } else { own.to_path_buf() };
    if set_task(&to) {
        clear_run();
    } else {
        set_run(&to);
    }
}
/// By the task, or in the `Run` key where a company does not allow tasks.
fn start_with_windows(exe: &Path) -> Done {
    if logon::set(&exe.to_string_lossy()).is_ok() {
        leave_run_key();
        return Ok(());
    }
    util::reg_delete(HKEY_CURRENT_USER, APPROVED, APP);
    util::reg_set_text(HKEY_CURRENT_USER, RUN, APP, &format!("\"{}\"", exe.display()))
}
pub fn set_autostart(on: bool) -> Done {
    if on {
        return start_with_windows(&exe());
    }
    logon::remove();
    leave_run_key();
    Ok(())
}

fn folder(var: &str, rest: &str) -> PathBuf {
    PathBuf::from(std::env::var_os(var).unwrap_or_default()).join(rest)
}
fn home() -> PathBuf {
    folder("LOCALAPPDATA", r"Programs\Bar")
}
fn shortcut() -> PathBuf {
    folder("APPDATA", r"Microsoft\Windows\Start Menu\Programs\Bar.lnk")
}
fn write_shortcut(link: &Path, exe: &str, about: &str) -> Done {
    if let Some(dir) = link.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(wrong)?;
    }
    apps::write_link(link, exe, "", about)
}

/// Ask the running copy to leave, and wait until its file is free.
fn stop(file: &Path) -> Done {
    call(Call::Quit);
    for _ in 0..60 {
        if !file.exists() || std::fs::OpenOptions::new().write(true).open(file).is_ok() {
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    Err(wrong(tr("Bar is still running")))
}

/// Whether two Windows paths refer to the same file regardless of drive/folder casing or slash direction.
fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase();
    norm(a) == norm(b)
}

/// Whether this is the installed copy, and not one that runs from where it was downloaded to.
pub fn installed() -> bool {
    same_path(&exe(), &home().join("bar.exe"))
}
/// Install from inside the running program. A second process does it, as this one has to leave for the installed copy.
pub fn begin() -> Done {
    Command::new(exe()).arg("--install").spawn().map(drop).map_err(wrong)
}
/// Start `--uninstall` detached so the running bar can close cleanly and be removed.
pub fn begin_uninstall() -> Done {
    let spawn = |flags: u32| Command::new(exe()).arg("--uninstall").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).spawn();
    let base = CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0;
    spawn(base | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| spawn(base)).map(drop).map_err(wrong)
}
/// Copy this program to the user's programs, with a shortcut and an entry in Installed apps.
pub fn install() -> Done {
    // Shortcuts are written by a COM object.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let (from, to) = (exe(), home().join("bar.exe"));
    if !same_path(&from, &to) {
        stop(&to)?;
        std::fs::create_dir_all(home()).map_err(wrong)?;
        std::fs::copy(&from, &to).map_err(wrong)?;
    }
    let path = to.to_string_lossy();
    write_shortcut(&shortcut(), &path, tr("A shell for Windows 11"))?;
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    for (k, v) in [
        ("DisplayName", APP),
        ("DisplayVersion", env!("CARGO_PKG_VERSION")),
        ("Publisher", env!("CARGO_PKG_AUTHORS")),
        ("DisplayIcon", &path),
        ("InstallLocation", &home().to_string_lossy()),
        ("UninstallString", &format!("\"{path}\" --uninstall")),
    ] {
        util::reg_set_text(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    for (k, v) in [("EstimatedSize", size), ("NoModify", 1), ("NoRepair", 1)] {
        util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, k, v)?;
    }
    if !same_path(&from, &to) {
        // From now on Windows starts the installed copy, not the downloaded one.
        if autostart() {
            start_with_windows(&to)?;
        }
        let spawn = |flags: u32| Command::new(&to).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).creation_flags(flags).spawn();
        let base = CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0;
        spawn(base | CREATE_BREAKAWAY_FROM_JOB.0).or_else(|_| spawn(base)).map_err(wrong)?;
    }
    Ok(())
}

/// After an update: *Installed apps* in Windows should show the version that is there now.
pub fn refresh() {
    let to = home().join("bar.exe");
    if !same_path(&exe(), &to) || util::reg_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion").is_none() {
        return;
    }
    let size = to.metadata().map(|m| m.len() / 1024).unwrap_or(0) as u32;
    let _ = util::reg_set_text(HKEY_CURRENT_USER, REMOVE, "DisplayVersion", env!("CARGO_PKG_VERSION"));
    let _ = util::reg_set_u32(HKEY_CURRENT_USER, REMOVE, "EstimatedSize", size);
}

/// Undo all of it. Settings and lists are deleted only when the user says so.
pub fn uninstall() -> Done {
    let ask = |text: &str, kind| unsafe { MessageBoxW(None, &HSTRING::from(text), &HSTRING::from(APP), kind | MB_SETFOREGROUND) };
    if ask(tr("Remove Bar from this computer?"), MB_YESNO | MB_ICONQUESTION) != IDYES {
        return Ok(());
    }
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let to = home().join("bar.exe");
    let _ = stop(&to);
    std::thread::sleep(Duration::from_millis(500));
    taskbar::restore();
    if claude_undo().is_ok() {
        // Both were only there to give the status line back.
        for f in [earlier_line(), before_us(&claude_settings())] {
            let _ = std::fs::remove_file(f);
        }
    }
    set_autostart(false)?;
    let _ = std::fs::remove_file(shortcut());
    crate::update::clean_beside(&to);
    util::reg_delete_tree(HKEY_CURRENT_USER, REMOVE);
    // A folder chosen by a variable may hold more than our files.
    let ours = std::env::var_os("BAR_HOME").is_none() && util::data_dir().exists();
    if ours && ask(tr("Delete your notes, lists and caches?"), MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2) == IDYES {
        if ask(tr("Keep your settings file (config.toml)?"), MB_YESNO | MB_ICONQUESTION) == IDYES {
            bar_core::store::keep_only_config(&util::data_dir());
        } else {
            let _ = std::fs::remove_dir_all(util::data_dir());
        }
    } else if ours {
        bar_core::store::forget(&util::data_dir());
        let _ = std::fs::remove_dir_all(util::data_dir().join("voice"));
    }
    ask(tr("Bar has been removed."), MB_OK | MB_ICONINFORMATION);
    if same_path(&exe(), &to) {
        // A running program cannot delete itself, so a command does it a moment later:
        // this one file, and its folder if nothing else is in it.
        let line = format!("/C ping -n 4 127.0.0.1 >nul & del /q \"{}\" & rmdir \"{}\"", to.display(), home().display());
        Command::new(util::system("cmd.exe")).raw_arg(line).current_dir(std::env::temp_dir()).creation_flags(CREATE_NO_WINDOW.0).spawn().map_err(wrong)?;
    } else {
        let _ = std::fs::remove_file(&to);
        let _ = std::fs::remove_dir(home());
    }
    Ok(())
}

pub fn failed(e: &Error) {
    if std::env::var_os("BAR_TEST").is_some() {
        return eprintln!("{e}");
    }
    unsafe {
        MessageBoxW(None, &HSTRING::from(e.message()), &HSTRING::from(APP), MB_OK | MB_ICONERROR);
    }
}

// Claude Code tells its status line command how much of the limits is used. Being that command
// is the documented way to know, and needs no access to the user's account.

const FLAG: &str = "--claude-statusline";

fn claude_settings() -> PathBuf {
    std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".claude")).join("settings.json")
}
/// Whose limits a status line tells. Who has several accounts gives each a folder of its own; the usual one is where every program is sent.
fn claude_account() -> String {
    let usual = util::reg_text(HKEY_CURRENT_USER, "Environment", "CLAUDE_CONFIG_DIR").map_or_else(|| folder("USERPROFILE", ".claude"), PathBuf::from);
    let dir = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).filter(|d| *d != usual);
    dir.map_or(String::new(), |d| bar_core::usage::claude_account(&d.to_string_lossy()))
}
/// How the settings of Claude Code were before Bar first changed them.
fn before_us(settings: &Path) -> PathBuf {
    settings.with_extension("json.before-bar")
}
/// The status line the user had before, which keeps working.
fn earlier_line() -> PathBuf {
    util::data_dir().join("claude-line.txt")
}
fn read_settings() -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let p = claude_settings();
    match std::fs::read_to_string(&p) {
        Ok(t) if t.trim().is_empty() => Ok(Default::default()),
        Ok(t) => match serde_json::from_str(t.trim_start_matches('\u{feff}')) {
            Ok(serde_json::Value::Object(m)) => Ok(m),
            // Better not to touch a file we do not understand.
            _ => Err(pair(tr("This file cannot be read"), p.display())),
        },
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
    }
}
fn write_settings(m: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    let text = serde_json::to_string_pretty(&serde_json::Value::Object(m)).map_err(|e| e.to_string())?;
    write_atomic(&claude_settings(), (text + "\n").as_bytes()).map_err(|e| e.to_string())
}
fn line_of(m: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    m.get("statusLine")?.get("command")?.as_str()
}
/// Connected, and to a copy of Bar that is still there: whoever moves or deletes it can connect again.
pub fn claude_ready() -> bool {
    read_settings().is_ok_and(|m| line_of(&m).is_some_and(|l| l.contains(FLAG) && copy(l).is_none_or(|p| p.is_file())))
}
/// Which copy of Bar a status line runs. `None` if that is not plain to see: whoever has put a command of their own around it knows better.
fn copy(line: &str) -> Option<&Path> {
    let before = line.split_once(FLAG)?.0.trim();
    let p = before.strip_prefix('"').and_then(|p| p.strip_suffix('"')).unwrap_or(before);
    (Path::new(p).is_absolute() && !p.contains('"') && p.matches(':').count() == 1).then_some(Path::new(p))
}
/// Called only when the user asks for it.
pub fn claude_setup() -> Result<(), String> {
    let mut m = read_settings()?;
    let p = claude_settings();
    if !p.parent().is_some_and(|d| d.is_dir()) {
        return Err(tr("Claude Code was not found on this computer").into());
    }
    match line_of(&m) {
        Some(c) if c.contains(FLAG) => {}
        Some(c) => write_atomic(&earlier_line(), c.as_bytes()).map_err(|e| e.to_string())?,
        None => {
            let _ = std::fs::remove_file(earlier_line());
        }
    }
    let copy = before_us(&p);
    if p.exists() && !copy.exists() {
        std::fs::copy(&p, &copy).map_err(|e| e.to_string())?;
    }
    // Runs in whatever shell Claude Code uses: forward slashes work in all of them.
    let path = util::short_path(&exe()).replace('\\', "/");
    let path = if path.contains(' ') { format!("\"{path}\"") } else { path };
    let mut line = m.get("statusLine").and_then(|l| l.as_object()).cloned().unwrap_or_default();
    line.insert("type".into(), "command".into());
    line.insert("command".into(), format!("{path} {FLAG}").into());
    m.insert("statusLine".into(), line.into());
    write_settings(m)
}
/// Give the user their own status line back, and forget what Claude Code told.
pub fn claude_undo() -> Result<(), String> {
    for (_, f) in bar_core::store::claude_files(&util::data_dir()) {
        let _ = std::fs::remove_file(f);
    }
    let mut m = read_settings()?;
    if !line_of(&m).is_some_and(|c| c.contains(FLAG)) {
        return Ok(());
    }
    match std::fs::read_to_string(earlier_line()) {
        Ok(c) => m["statusLine"]["command"] = c.into(),
        Err(_) => {
            m.shift_remove("statusLine");
        }
    }
    write_settings(m)
}

/// Windows would look in its own folder first and find the `bash` of its Linux subsystem there.
fn git_bash() -> Option<PathBuf> {
    let windows = std::env::var("SystemRoot").unwrap_or("C:\\Windows".into()).to_lowercase();
    let path = std::env::var_os("PATH")?;
    let told = std::env::var_os("CLAUDE_CODE_GIT_BASH_PATH").map(PathBuf::from);
    let found = std::env::split_paths(&path).filter(|d| {
        let d = d.to_string_lossy().to_lowercase();
        !d.starts_with(&windows) && !d.contains("windowsapps")
    });
    told.into_iter().chain(found.map(|d| d.join("bash.exe"))).find(|p| p.is_file())
}

/// The status line itself: remember the limits, then print what the user's own line prints.
pub fn claude_line() {
    let mut json = String::new();
    let _ = std::io::stdin().read_to_string(&mut json);
    let plan = bar_core::usage::claude(&json, util::now());
    let file = crate::jobs::claude_file(&claude_account());
    if let Some(note) = bar_core::usage::claude_note(&std::fs::read_to_string(&file).unwrap_or_default(), &json) {
        let _ = write_atomic(&file, note.as_bytes());
    }
    if let Ok(line) = std::fs::read_to_string(earlier_line()) {
        let bash = (std::env::var_os("MSYSTEM").is_some() || std::env::var_os("SHELL").is_some()).then(git_bash).flatten();
        let args = if bash.is_some() { &["-c"][..] } else { &["-NoProfile", "-Command"][..] };
        let mut c = Command::new(bash.unwrap_or_else(|| util::system(r"WindowsPowerShell\v1.0\powershell.exe").into()));
        c.args(args).arg(line).stdin(Stdio::piped()).creation_flags(CREATE_NO_WINDOW.0);
        if let Ok(mut p) = c.spawn() {
            if let Some(mut i) = p.stdin.take() {
                let _ = i.write_all(json.as_bytes());
            }
            let _ = p.wait();
            return;
        }
    }
    let v: serde_json::Value = serde_json::from_str(&json).unwrap_or_default();
    let ai = bar_core::config::Config::load(&crate::app::file("config.toml")).ai;
    let what = if ai.count == bar_core::config::Count::Left { "left" } else { "used" };
    let mut out = v.pointer("/model/display_name").and_then(|m| m.as_str()).unwrap_or("Claude").to_string();
    for w in plan.iter().flat_map(|p| &p.windows) {
        out += &format!(" · {} {:.0}% {what}", if w.length < 86400 { "5h" } else { "7d" }, ai.shown(w.used / 100.0) * 100.0);
    }
    println!("{out}");
}

#[cfg(test)]
mod tests {
    use super::{copy, mend_with, same_path, starts};
    use std::path::Path;

    #[test]
    fn installed_path_comparison_is_case_insensitive_on_windows() {
        assert!(same_path(Path::new(r"C:\Users\Élodie\AppData\Local\Programs\Bar\bar.exe"), Path::new(r"c:\users\élodie\AppData\Local\Programs\Bar\Bar.exe")));
        assert!(same_path(Path::new(r"C:/Users/O'Connor & Co/Programs/Bar/bar.exe"), Path::new(r"C:\Users\O'Connor & Co\Programs\Bar\bar.exe")));
        assert!(!same_path(Path::new(r"C:\Downloads\bar.exe"), Path::new(r"C:\Users\A\AppData\Local\Programs\Bar\bar.exe")));
    }

    #[test]
    fn mend_autostart_respects_disabled_task_and_falls_back_to_run_key() {
        let own = Path::new(r"C:\Apps\bar.exe");
        // 1. Disabled task pointing to a missing file must NOT be re-enabled, even if a Run key is still present.
        let (mut task_set, mut run_set, mut run_cleared) = (false, false, false);
        mend_with(
            Some((r"C:\Old\bar.exe".into(), false)),
            None,
            own,
            |_| false,
            |_| {
                task_set = true;
                true
            },
            |_| run_set = true,
            || run_cleared = true,
        );
        assert!(!task_set && !run_set && !run_cleared, "disabled task must not be re-enabled");

        let (mut task_set, mut run_set, mut run_cleared) = (false, false, false);
        mend_with(
            Some((r"C:\Old\bar.exe".into(), false)),
            Some(r#""C:\Apps\bar.exe""#.into()),
            own,
            |p| p == r"C:\Apps\bar.exe",
            |_| {
                task_set = true;
                true
            },
            |_| run_set = true,
            || run_cleared = true,
        );
        assert!(!task_set && !run_set && !run_cleared, "disabled task with active Run key must touch neither task nor Run key");

        // 2. Enabled task pointing to a missing file when Task Scheduler refuses must fall back to Run key, not clear it.
        let (mut task_set, mut run_set, mut run_cleared) = (false, false, false);
        mend_with(
            Some((r"C:\Old\bar.exe".into(), true)),
            Some(r#""C:\Apps\bar.exe""#.into()),
            own,
            |p| p == r"C:\Apps\bar.exe",
            |_| {
                task_set = true;
                false
            },
            |_| run_set = true,
            || run_cleared = true,
        );
        assert!(task_set && run_set && !run_cleared, "must fall back to Run key when Task Scheduler refuses");
    }

    #[test]
    fn notices_that_the_copy_to_start_is_gone() {
        let here = std::env::current_exe().unwrap().display().to_string();
        assert!(starts(&format!("\"{here}\"")) && starts(&here) && starts(&format!("\"{here}\" --later")));
        for gone in [format!("\"{here}.gone.exe\""), String::new(), r#""C:\Nowhere\bar.exe"#.into()] {
            assert!(!starts(&gone), "{gone}");
        }
    }
    #[test]
    fn knows_which_copy_a_status_line_runs() {
        assert_eq!(copy("C:/Apps/bar.exe --claude-statusline"), Some(Path::new("C:/Apps/bar.exe")));
        assert_eq!(copy("\"C:/My Apps/bar.exe\" --claude-statusline"), Some(Path::new("C:/My Apps/bar.exe")));
        for own in [
            "bash -c 'C:/Apps/bar.exe --claude-statusline | head -1'",
            "& \"C:/Apps/bar.exe\" --claude-statusline",
            "C:/wrap.exe C:/Apps/bar.exe --claude-statusline",
            "~/bar.exe --claude-statusline",
            "ccusage statusline",
        ] {
            assert_eq!(copy(own), None, "{own}");
        }
    }
    #[test]
    fn shortcut_creates_missing_parent_folder() {
        let _ = unsafe { super::CoInitializeEx(None, super::COINIT_APARTMENTTHREADED) };
        let base = std::env::temp_dir().join(format!("bar-install-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let link = base.join(r"Microsoft\Windows\Start Menu\Programs\Bar.lnk");
        let exe = std::env::current_exe().unwrap();
        let res = super::write_shortcut(&link, &exe.to_string_lossy(), "Bar");
        let exists = link.is_file();
        let _ = std::fs::remove_dir_all(&base);
        assert!(res.is_ok() && exists, "shortcut creation failed: {res:?}");
    }
}
