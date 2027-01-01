//! Batteries of wireless devices, whatever they are connected with.
//!
//! The drivers (`bar_batteries`) talk to hardware of all sorts. They run in a small process of their own, so that one
//! that hangs or fails takes nothing with it. That process answers a line with a line, and ends when its input does.
use crate::util;
use bar_core::hub::{self, Cell};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

/// What this program is started with to be that process.
pub const ARG: &str = "--batteries";
/// Most devices answer within a second. A driver that waits longer than this does not come back.
const PATIENCE: Duration = Duration::from_secs(25);
/// Devices that are asked too often never get to sleep.
const REST: Duration = Duration::from_secs(28);
/// Right after the start some are not awake yet, so the first looks follow each other more quickly.
const FIRST: u32 = 5;

/// The process itself.
pub fn serve() {
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX) };
    let mut out = std::io::stdout();
    for line in std::io::stdin().lock().lines() {
        if line.is_err() || writeln!(out, "{}", bar_batteries::poll()).and_then(|_| out.flush()).is_err() {
            break;
        }
    }
    bar_batteries::end();
}

struct Helper {
    process: Child,
    ask: ChildStdin,
    answers: Receiver<String>,
}
impl Helper {
    fn start() -> Option<Helper> {
        let mut process = Command::new(std::env::current_exe().ok()?).arg(ARG).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(CREATE_NO_WINDOW.0).spawn().ok()?;
        let (ask, out) = (process.stdin.take()?, process.stdout.take()?);
        let (tx, answers) = channel();
        util::thread("battery-lines", move || {
            for l in BufReader::new(out).lines().map_while(Result::ok) {
                if tx.send(l).is_err() {
                    break;
                }
            }
        });
        Some(Helper { process, ask, answers })
    }
    fn look(&mut self) -> Option<Vec<Cell>> {
        writeln!(self.ask, "?").ok()?;
        hub::read(&self.answers.recv_timeout(PATIENCE).ok()?)
    }
}
impl Drop for Helper {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Whoever sends asks for a look. `post` hears what came of it.
pub fn start(post: impl Fn(Vec<Cell>) + Send + 'static) -> Sender<()> {
    let (tx, rx) = channel();
    util::thread("batteries", move || {
        let mut helper: Option<Helper> = None;
        let (mut looks, mut failed) = (0u32, 0u32);
        let mut next = Instant::now();
        while rx.recv().is_ok() {
            while rx.try_recv().is_ok() {}
            if Instant::now() < next {
                continue;
            }
            if helper.is_none() {
                helper = Helper::start();
            }
            match helper.as_mut().and_then(Helper::look) {
                Some(cells) => {
                    (looks, failed) = (looks + 1, 0);
                    next = Instant::now() + if looks < FIRST { Duration::ZERO } else { REST };
                    post(cells);
                }
                None => {
                    helper = None;
                    failed += 1;
                    // What fails every time is left alone for longer and longer.
                    next = Instant::now() + Duration::from_secs(30 << failed.min(5));
                }
            }
        }
    });
    tx
}

/// What is connected, by its numbers, for whoever wants a device to be added.
pub fn list() -> String {
    bar_batteries::list()
}
