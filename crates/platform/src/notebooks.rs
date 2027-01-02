//! Long texts from the clipboard, and the dialog that saves a note as a file.
use std::path::PathBuf;
use windows::core::*;
use windows::Win32::Foundation::HGLOBAL;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::*;

pub enum Paste {
    Text(String),
    TooLong,
    Nothing,
    Busy,
}

/// Reads plain Unicode text from the clipboard up to `most` characters, distinguishing empty, busy and too-long.
pub fn paste(owner: isize, most: usize) -> Paste {
    let mut open = false;
    for _ in 0..8 {
        if unsafe { OpenClipboard(Some(crate::util::hwnd(owner))) }.is_ok() {
            open = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    if !open {
        return Paste::Busy;
    }
    let out = unsafe { read_unicode(most) };
    unsafe {
        let _ = CloseClipboard();
    }
    out
}

unsafe fn read_unicode(most: usize) -> Paste {
    let Ok(data) = (unsafe { GetClipboardData(CF_UNICODETEXT.0 as u32) }) else {
        return Paste::Nothing;
    };
    let g = HGLOBAL(data.0);
    let ptr = unsafe { GlobalLock(g) } as *const u8;
    if ptr.is_null() {
        return Paste::Nothing;
    }
    let size = unsafe { GlobalSize(g) };
    let bytes = unsafe { std::slice::from_raw_parts(ptr, size) };
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).take_while(|u| *u != 0).collect();
    let _ = unsafe { GlobalUnlock(g) };
    let text = String::from_utf16_lossy(&units);
    if text.is_empty() {
        return Paste::Nothing;
    }
    // Count normalized characters (CRLF counts as one LF).
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    if normalized.chars().count() > most {
        return Paste::TooLong;
    }
    Paste::Text(normalized)
}

/// Opens a Save As dialog for `.md` or `.txt`. Blocking: call on its own thread.
/// Returns the chosen path and whether it is Markdown.
pub fn save_as(suggested: &str, md: bool) -> Option<(PathBuf, bool)> {
    unsafe {
        CoUninitialize();
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let d: IFileDialog = CoCreateInstance(&FileSaveDialog, None, CLSCTX_ALL).ok()?;
        let md_name = HSTRING::from("Markdown (*.md)");
        let txt_name = HSTRING::from("Text (*.txt)");
        let specs = [COMDLG_FILTERSPEC { pszName: PCWSTR(md_name.as_ptr()), pszSpec: w!("*.md") }, COMDLG_FILTERSPEC { pszName: PCWSTR(txt_name.as_ptr()), pszSpec: w!("*.txt") }];
        d.SetFileTypes(&specs).ok()?;
        d.SetFileTypeIndex(if md { 1 } else { 2 }).ok()?;
        let ext = if md { w!("md") } else { w!("txt") };
        d.SetDefaultExtension(ext).ok()?;
        let name = HSTRING::from(suggested);
        d.SetFileName(&name).ok()?;
        d.Show(None).ok()?;
        let idx = d.GetFileTypeIndex().unwrap_or(if md { 1 } else { 2 });
        let path = PathBuf::from(crate::util::take(d.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?));
        let is_md = match path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("md" | "markdown") => true,
            Some("txt") => false,
            _ => idx == 1,
        };
        Some((path, is_md))
    }
}
