//! Which session of Windows this is, and whether Windows opens programs again by itself.
use crate::util::reg_u32;
use windows::Win32::Foundation::{CloseHandle, HANDLE, LUID};
use windows::Win32::Security::Authentication::Identity::{LsaFreeReturnBuffer, LsaGetLogonSessionData, SECURITY_LOGON_SESSION_DATA};
use windows::Win32::Security::{GetTokenInformation, TokenStatistics, TOKEN_QUERY, TOKEN_STATISTICS};
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

/// A stable identifier for the current Windows logon session.
/// Changes on every logon (including Fast Startup) and stays identical if Bar restarts or crashes.
pub fn logon_key() -> Option<String> {
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).ok()?;
        let mut stats = TOKEN_STATISTICS::default();
        let mut out_len = 0u32;
        let ok = GetTokenInformation(tok, TokenStatistics, Some(&mut stats as *mut _ as _), size_of::<TOKEN_STATISTICS>() as u32, &mut out_len).is_ok();
        let _ = CloseHandle(tok);
        if !ok {
            return None;
        }
        let luid: LUID = stats.AuthenticationId;
        let mut data: *mut SECURITY_LOGON_SESSION_DATA = std::ptr::null_mut();
        let status = LsaGetLogonSessionData(&luid, &mut data);
        if status.0 != 0 || data.is_null() {
            return None;
        }
        let logon_time = (*data).LogonTime;
        let _ = LsaFreeReturnBuffer(data as _);
        Some(format!("{:08x}{:08x}-{logon_time}", luid.HighPart, luid.LowPart))
    }
}

/// Whether Windows is configured to restart apps automatically after signing back in.
pub fn windows_restarts() -> bool {
    reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon", "RestartApps") == Some(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn logon_key_is_stable_and_non_empty() {
        let a = logon_key().expect("logon key");
        let b = logon_key().expect("logon key");
        assert!(!a.is_empty());
        assert_eq!(a, b);
    }
}
