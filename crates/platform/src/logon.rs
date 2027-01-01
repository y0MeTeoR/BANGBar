//! Starting with Windows, by a task for the moment somebody signs in.
//!
//! What is in the `Run` key starts one after the other, and only once Explorer has been there for some seconds. A slow
//! program before us keeps the bar away for ten seconds and more. A task of one's own needs no administrator.
use windows::core::{Interface, Result, BSTR, PWSTR};
use windows::Win32::Foundation::VARIANT_BOOL;
use windows::Win32::Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

fn folder() -> Result<ITaskFolder> {
    unsafe {
        let s: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        let none = VARIANT::default();
        s.Connect(&none, &none, &none, &none)?;
        s.GetFolder(&BSTR::from("\\"))
    }
}
/// `COMPUTER\name`
fn user() -> String {
    let (mut b, mut n) = ([0u16; 512], 512u32);
    let ok = unsafe { GetUserNameExW(NameSamCompatible, Some(PWSTR(b.as_mut_ptr())), &mut n) };
    if ok {
        String::from_utf16_lossy(&b[..n as usize])
    } else {
        std::env::var("USERNAME").unwrap_or_default()
    }
}
/// All users of a computer share the folder.
fn name() -> BSTR {
    BSTR::from(format!("Bar {}", user().replace(['\\', '/', ':', '*', '?', '"', '<', '>', '|'], " ")))
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}
fn xml(user: &str, exe: &str) -> String {
    let (user, exe) = (escape(user), escape(exe));
    // The usual priority of a task is below that of other programs, and everything started from the bar would inherit it.
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Bar</Description></RegistrationInfo>
<Triggers><LogonTrigger><Enabled>true</Enabled><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings><MultipleInstancesPolicy>Parallel</MultipleInstancesPolicy><DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries><StopIfGoingOnBatteries>false</StopIfGoingOnBatteries><AllowHardTerminate>false</AllowHardTerminate><ExecutionTimeLimit>PT0S</ExecutionTimeLimit><Priority>4</Priority></Settings>
<Actions Context="Author"><Exec><Command>{exe}</Command></Exec></Actions>
</Task>"#
    )
}

/// The program that is started, and whether the task is switched on.
pub fn get() -> Option<(String, bool)> {
    unsafe {
        let t = folder().ok()?.GetTask(&name()).ok()?;
        let a: IExecAction = t.Definition().ok()?.Actions().ok()?.get_Item(1).ok()?.cast().ok()?;
        let mut path = BSTR::new();
        a.Path(&mut path).ok()?;
        Some((path.to_string().trim_matches('"').to_string(), t.Enabled().ok()? != VARIANT_BOOL(0)))
    }
}
pub fn set(exe: &str) -> Result<()> {
    let none = VARIANT::default();
    unsafe { folder()?.RegisterTask(&name(), &BSTR::from(xml(&user(), exe)), TASK_CREATE_OR_UPDATE.0, &none, &none, TASK_LOGON_INTERACTIVE_TOKEN, &none).map(drop) }
}
pub fn remove() {
    let _ = folder().and_then(|f| unsafe { f.DeleteTask(&name(), 0) });
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_cannot_break_the_task() {
        let t = super::xml(r"PC\A&B", r"C:\R&D <1>\bar.exe");
        assert!(t.contains(r"<Command>C:\R&amp;D &lt;1&gt;\bar.exe</Command>") && t.contains(r"<UserId>PC\A&amp;B</UserId>"));
    }
}
