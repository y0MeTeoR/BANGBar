#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod acts;
mod android;
mod app;
mod ask;
mod calls;
mod clips;
mod daily;
mod drop;
mod features;
mod guard;
mod icons;
mod input;
mod install;
mod jobs;
mod layout;
mod mail;
mod notebooks;
mod overlay;
mod pick;
mod render;
mod search;
mod session;
mod spaces;
mod start;
mod state;
mod surface;
mod take;
mod tiling;
mod transfers;
mod ui;
mod uia;
mod update;
mod views;
mod voice;
mod win;

use bar_platform::{taskbar, util};
use std::time::{Duration, Instant};
use windows::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
use windows::Win32::UI::HiDpi::*;

const HELP: &str = "bar [option]
  (nothing)     start, or open the settings of the running copy
  --try         start beside the Windows taskbar: nothing is hidden, no keys are taken
  --quit        end the running copy
  --restore     bring the Windows taskbar back
  --install     copy to your programs, with a shortcut
  --uninstall   remove that copy
  --version";

/// How long to wait for Explorer where there is nothing else to do.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long it may take to put up its taskbar after signing in.
const EXPLORER: Duration = Duration::from_secs(20);

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |i: usize| args.get(i).map_or("", |s| s.as_str());
    let first = arg(0);
    if matches!(first, "--render" | "--help" | "-h" | "/?" | "--version") {
        // A program without a console can still write to the one it was started from.
        let _ = unsafe { AttachConsole(ATTACH_PARENT_PROCESS) };
    }
    let end = |r: windows::core::Result<()>| {
        if let Err(e) = r {
            install::failed(&e);
            std::process::exit(1);
        }
    };
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    bar_core::i18n::set_language(util::system_look().language);
    // Bar-Setup.exe is the same program. A double-click installs it instead of taking the taskbar.
    if first.is_empty() && named_setup() {
        end(install::install());
        return;
    }
    match first {
        "" | "--try" => run(first == "--try"),
        "--render" => {
            if let Err(e) = render::run(&args[1..]) {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        "--guard" => guard::detach(arg(1).parse().unwrap_or(0)),
        "--watch" => guard::watch(arg(1).parse().unwrap_or(0)),
        "--handover" => update::hand_over(arg(1).parse().unwrap_or(0), arg(2), &args[3.min(args.len())..]),
        bar_platform::hub::ARG => bar_platform::hub::serve(),
        bar_platform::speech::ARG => bar_platform::speech::serve(arg(1)),
        "--restore" => guard::give_back(),
        "--quit" => {
            // Come back only when it is gone, so that whatever follows can start a new one.
            if let Some(pid) = win::call(win::Call::Quit) {
                guard::ended(pid, Duration::from_secs(10));
            }
        }
        "--install" => end(install::install()),
        "--uninstall" => end(install::uninstall()),
        "--claude-statusline" => install::claude_line(),
        "--version" => println!("{} {}", bar_core::APP, env!("CARGO_PKG_VERSION")),
        "--help" | "-h" | "/?" => println!("{HELP}"),
        other => {
            eprintln!("unknown option: {other}\n{HELP}");
            std::process::exit(2);
        }
    }
}

/// The installer is this program under a name that says so. The copy it writes is `bar.exe`, and that one starts the bar.
fn named_setup() -> bool {
    std::env::current_exe().ok().and_then(|p| p.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase())).is_some_and(|n| n.contains("setup"))
}

fn run(trial: bool) {
    let since = Instant::now();
    while !guard::alone() {
        // One that is about to end no longer answers. Then this one takes its place.
        if win::call(win::Call::Show).is_some() || since.elapsed() > Duration::from_secs(5) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let var = |k: &str| std::env::var(k).ok();
    let screens = var("BAR_SCREEN").map_or(0, |s| s.split(',').filter_map(|n| n.trim().parse::<u32>().ok()).filter(|n| *n < 32).fold(0, |bits, n| bits | 1 << n));
    let how = app::Run { trial, hands_off: var("BAR_TEST").is_some(), screens };
    if !trial {
        // Right after signing in this can be quicker than Explorer. Everything here goes by its taskbar.
        while taskbar::main_bar() == 0 && since.elapsed() < EXPLORER {
            std::thread::sleep(Duration::from_millis(20));
        }
        // A copy that did not end properly may have left the taskbar hidden.
        taskbar::give_back(PATIENCE);
        guard::start();
        // Here goes what a copy that did not end properly may have left of the larger features.
        features::mend();
        if !how.hands_off {
            util::thread("autostart", install::mend_autostart);
        }
    }
    let before = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |p| {
        let text = format!("{} {}\n{p}\n{}\n", bar_core::APP, env!("CARGO_PKG_VERSION"), std::backtrace::Backtrace::force_capture());
        let _ = std::fs::write(util::data_dir().join("crash.txt"), text);
        before(p);
        panicked()
    }));
    if let Err(e) = app::start(how) {
        taskbar::give_back(PATIENCE);
        install::failed(&e);
        std::process::exit(1);
    }
}

/// Ends what cannot go on, without going back up the stack: the code for that would be a third of the program.
fn panicked() -> ! {
    // Our own threads have names, and each does one thing. That one stops then, the rest goes on.
    if std::thread::current().name().is_some_and(|n| n != "main") {
        util::end_thread();
    }
    bar_core::store::finish_writing();
    taskbar::give_back(PATIENCE);
    util::end_process(guard::PANIC)
}
