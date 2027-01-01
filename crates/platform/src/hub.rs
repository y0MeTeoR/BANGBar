//! Batteries of wireless devices whose dongle does not tell Windows.
//!
//! Only the vendor collection is opened, and only long enough to ask. The mouse and keyboard
//! interfaces are left alone, so the pointer keeps moving. A mouse that has gone to sleep keeps its
//! last reading for a while: the dongle answers "not here" the whole time it is asleep.
//!
//! The two frames used here are the public ones. Pulsar's XS-1 dongle (8K Dongle Gen.2) speaks the
//! 17-byte Kysona report: command 4 answers with the percent and the charging flag. SteelSeries
//! Nova 3 answers `00 B0` on usage page `FFC0`. Model names are Pulsar's own customer and model ids.

use bar_core::bluetooth::DeviceKind;
use bar_core::hub::Cell;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
/// How long a sleeping mouse may keep the level it had.
const REMEMBER: Duration = Duration::from_secs(30 * 60);
/// One stuck dongle must not hold the network thread.
const BUDGET: Duration = Duration::from_millis(1200);

struct Kept {
    cell: Cell,
    at: Instant,
}

static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

#[derive(Clone, Copy, PartialEq)]
enum Family {
    Pulsar,
    Nova,
}

/// What the dongles plugged in right now are willing to say.
pub fn read() -> Vec<Cell> {
    let paths = interfaces();
    let present = |f: Family| paths.iter().any(|p| family(p) == Some(f));
    let mut out = Vec::new();
    let started = Instant::now();
    if present(Family::Pulsar) {
        if let Some(cell) = ask(&paths, Family::Pulsar, started) {
            remember(cell.clone());
            out.push(cell);
        } else if let Some(cell) = recall("hid:3710:5406") {
            out.push(cell);
        }
    }
    if present(Family::Nova) && started.elapsed() < BUDGET {
        if let Some(cell) = ask(&paths, Family::Nova, started) {
            remember(cell.clone());
            out.push(cell);
        } else if let Some(cell) = recall("hid:1038:2269") {
            out.push(cell);
        }
    }
    out
}

fn remember(cell: Cell) {
    let Ok(mut kept) = KEPT.lock() else { return };
    kept.retain(|k| k.cell.key != cell.key);
    kept.push(Kept { cell, at: Instant::now() });
}

fn recall(key: &str) -> Option<Cell> {
    let Ok(kept) = KEPT.lock() else { return None };
    kept.iter().find(|k| k.cell.key == key && k.at.elapsed() < REMEMBER).map(|k| k.cell.clone())
}

fn family(path: &str) -> Option<Family> {
    let p = path.to_ascii_lowercase();
    if p.contains("vid_3710&pid_5406") {
        Some(Family::Pulsar)
    } else if p.contains("vid_1038&pid_2269") {
        Some(Family::Nova)
    } else {
        None
    }
}

struct Candidate {
    path: String,
    page: u16,
    usage: u16,
    input: u16,
    output: u16,
}

fn ask(paths: &[String], want: Family, started: Instant) -> Option<Cell> {
    let mut found: Vec<Candidate> = paths
        .iter()
        .filter(|p| family(p) == Some(want))
        .filter_map(|p| caps_of(p))
        .filter(|c| c.page >= 0xFF00 && c.output > 0 && c.output <= 128 && c.input > 0 && c.input <= 128)
        .collect();
    // The battery channel, where this dongle has one, is the FF02 collection.
    found.sort_by_key(|c| (c.page != 0xFF02 || c.usage != 0x0002, c.page));
    for c in found {
        if started.elapsed() >= BUDGET {
            break;
        }
        let Some(dev) = Dev::open(&c.path) else { continue };
        match want {
            Family::Pulsar if c.input >= 17 && c.output >= 17 => {
                if let Some(cell) = pulsar(&dev, &c) {
                    return Some(cell);
                }
            }
            Family::Nova if c.page == 0xFFC0 => {
                if let Some(cell) = nova(&dev, &c) {
                    return Some(cell);
                }
            }
            _ => {}
        }
    }
    None
}

fn pulsar(dev: &Dev, c: &Candidate) -> Option<Cell> {
    let online = dev.query(0x03, c)?;
    if online.get(6).copied().unwrap_or(0) == 0 {
        // Asleep, or not on the dongle. The last level stays until it answers again.
        return None;
    }
    let bat = dev.query(0x04, c)?;
    let percent = *bat.get(6)?;
    if percent > 100 {
        return None;
    }
    let mut name = dev.product();
    if let Some(id) = dev.query(0x10, c) {
        if id.get(2).copied() == Some(0) && id.get(5).copied().unwrap_or(0) >= 2 {
            if let Some(model) = pulsar_name(id[6], id[7]) {
                name = model.to_string();
            }
        }
    }
    if name.is_empty() {
        name = "Pulsar".into();
    }
    Some(Cell { key: "hid:3710:5406".into(), name, kind: DeviceKind::Mouse, percent, charging: bat.get(7).copied().unwrap_or(0) != 0 })
}

fn nova(dev: &Dev, c: &Candidate) -> Option<Cell> {
    if c.output < 2 {
        return None;
    }
    let mut req = vec![0u8; c.output as usize];
    req[1] = 0xB0;
    dev.write(&req)?;
    let reply = dev.read(c.input, 400)?;
    let (percent, charging) = nova_level(&reply)?;
    let mut name = dev.product();
    if name.is_empty() {
        name = "SteelSeries Arctis Nova 3".into();
    }
    Some(Cell { key: "hid:1038:2269".into(), name, kind: DeviceKind::Headphones, percent, charging })
}

/// Report id 0, then the command echo, then the status the protocol numbers from that echo.
fn nova_level(reply: &[u8]) -> Option<(u8, bool)> {
    let body = if reply.first() == Some(&0x00) { &reply[1..] } else { reply };
    if body.len() < 5 || body[1] == 0x02 || body[3] > 100 {
        return None;
    }
    Some((body[3], body[4] == 0x01))
}

struct Dev {
    handle: HANDLE,
}

impl Drop for Dev {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}

impl Dev {
    fn open(path: &str) -> Option<Self> {
        let wide = HSTRING::from(path);
        let handle = unsafe {
            CreateFileW(&wide, GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).ok()?
        };
        Some(Self { handle })
    }

    fn product(&self) -> String {
        let mut buf = [0u8; 254];
        let ok = unsafe { HidD_GetProductString(self.handle, buf.as_mut_ptr().cast(), buf.len() as u32) };
        if !ok {
            return String::new();
        }
        clean_name(&crate::util::utf16(&buf))
    }

    /// Command `cmd` on report 8, and the checksummed reply of the same command.
    fn query(&self, cmd: u8, c: &Candidate) -> Option<Vec<u8>> {
        let mut req = vec![0u8; c.output as usize];
        req[0] = 0x08;
        req[1] = cmd;
        req[16] = checksum(&req);
        unsafe { HidD_FlushQueue(self.handle) };
        self.write(&req)?;
        let deadline = Instant::now() + Duration::from_millis(450);
        while Instant::now() < deadline {
            let left = deadline.saturating_duration_since(Instant::now()).as_millis().clamp(1, 450) as u32;
            let got = self.read(c.input, left)?;
            if got.len() >= 17 && got[0] == 0x08 && got[1] == cmd && got[16] == checksum(&got) {
                return Some(got);
            }
        }
        None
    }

    fn write(&self, buf: &[u8]) -> Option<()> {
        let mut owned = buf.to_vec();
        transfer(self.handle, true, &mut owned, 250).map(|_| ())
    }

    fn read(&self, len: u16, timeout_ms: u32) -> Option<Vec<u8>> {
        let mut buf = vec![0u8; len as usize];
        let n = transfer(self.handle, false, &mut buf, timeout_ms)?;
        if n == 0 {
            return None;
        }
        buf.truncate(n as usize);
        Some(buf)
    }
}

fn transfer(handle: HANDLE, write: bool, buf: &mut [u8], timeout_ms: u32) -> Option<u32> {
    let event = unsafe { CreateEventW(None, true, false, PCWSTR::null()).ok()? };
    let mut ov = OVERLAPPED { hEvent: event, ..OVERLAPPED::default() };
    let mut inline = 0u32;
    let started = unsafe {
        if write {
            WriteFile(handle, Some(buf), Some(&mut inline), Some(&mut ov))
        } else {
            ReadFile(handle, Some(buf), Some(&mut inline), Some(&mut ov))
        }
    };
    let pending = match started {
        Ok(()) => {
            unsafe { let _ = CloseHandle(event); }
            return Some(inline);
        }
        Err(e) if pending_io(&e) => true,
        Err(_) => {
            unsafe { let _ = CloseHandle(event); }
            return None;
        }
    };
    if pending && unsafe { WaitForSingleObject(event, timeout_ms) }.0 != WAIT_OBJECT_0.0 {
        unsafe {
            let _ = CancelIoEx(handle, Some(&ov));
            let _ = WaitForSingleObject(event, 50);
            let _ = CloseHandle(event);
        }
        return None;
    }
    let mut n = 0u32;
    let ok = unsafe { GetOverlappedResult(handle, &ov, &mut n, false).is_ok() };
    unsafe { let _ = CloseHandle(event); }
    ok.then_some(n)
}

fn pending_io(e: &windows::core::Error) -> bool {
    let c = e.code().0 as u32;
    c == ERROR_IO_PENDING.0 || c == ERROR_IO_PENDING.0 | 0x8007_0000
}

fn caps_of(path: &str) -> Option<Candidate> {
    let dev = Dev::open(path)?;
    let mut pre = PHIDP_PREPARSED_DATA::default();
    if !unsafe { HidD_GetPreparsedData(dev.handle, &mut pre) } {
        return None;
    }
    let mut caps = HIDP_CAPS::default();
    let status = unsafe { HidP_GetCaps(pre, &mut caps) };
    unsafe { HidD_FreePreparsedData(pre) };
    (status.0 == HIDP_STATUS_SUCCESS).then_some(Candidate { path: path.to_string(), page: caps.UsagePage, usage: caps.Usage, input: caps.InputReportByteLength, output: caps.OutputReportByteLength })
}

fn interfaces() -> Vec<String> {
    let guid = unsafe { HidD_GetHidGuid() };
    let Ok(set) = (unsafe { SetupDiGetClassDevsW(Some(&guid), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) }) else { return vec![] };
    let mut out = Vec::new();
    let mut i = 0u32;
    loop {
        let mut data = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
        if unsafe { SetupDiEnumDeviceInterfaces(set, None, &guid, i, &mut data) }.is_err() {
            break;
        }
        i += 1;
        let mut needed = 0u32;
        let _ = unsafe { SetupDiGetDeviceInterfaceDetailW(set, &data, None, 0, Some(&mut needed), None) };
        if needed < 8 {
            continue;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            let detail = buf.as_mut_ptr().cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
            (*detail).cbSize = 8;
            SetupDiGetDeviceInterfaceDetailW(set, &data, Some(detail), needed, None, None).is_ok()
        };
        if !ok {
            continue;
        }
        let path = wide_at(&buf, 4);
        let path = if path.starts_with(r"\\") { path } else { wide_at(&buf, 8) };
        if family(&path).is_some() {
            out.push(path);
        }
    }
    unsafe { let _ = SetupDiDestroyDeviceInfoList(set); }
    out
}

fn wide_at(buf: &[u8], offset: usize) -> String {
    let words: Vec<u16> = buf.get(offset..).unwrap_or_default().chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|c| *c != 0).collect();
    String::from_utf16_lossy(&words)
}

fn clean_name(raw: &str) -> String {
    let mut name = raw.trim().trim_end_matches('\0').trim().to_string();
    // The dongle's own name is not the mouse. The model query replaces it.
    if name.eq_ignore_ascii_case("8K Dongle Gen.2") {
        return String::new();
    }
    for suffix in [" Wireless Receiver", " Receiver", " Dongle", " 2.4G"] {
        if let Some(rest) = name.strip_suffix(suffix) {
            name = rest.trim().to_string();
        }
    }
    name
}

/// `0x55` minus the sum of the first sixteen bytes. The reply repeats it, so a mouse report is ignored.
fn checksum(frame: &[u8]) -> u8 {
    let sum = frame.iter().take(16).fold(0u16, |n, b| n.wrapping_add(*b as u16));
    0x55u8.wrapping_sub(sum as u8)
}

/// Customer 87 is Pulsar's XS-1 generation. Colourways of one shape share its name.
fn pulsar_name(customer: u8, model: u8) -> Option<&'static str> {
    if customer != 87 || model == 0 {
        return None;
    }
    const MODELS: &[(&str, &[u8])] = &[
        ("Pulsar X2 CrazyLight Mini", &[1, 2, 3, 4, 5, 6, 9, 10, 12, 13, 14, 15, 16, 43, 44, 82, 85, 86, 95, 96, 130, 131, 132]),
        ("Pulsar X2 CrazyLight Medium", &[27, 70, 79, 80, 81, 83, 84, 87, 88, 89, 90, 109]),
        ("Pulsar X2 CrazyLight 5th Anniversary Edition", &[41]),
        ("Pulsar X2 CrazyLight WildScape Desert Edition", &[42]),
        ("Pulsar X2 CrazyLight 2 Mini", &[139, 146]),
        ("Pulsar X2 CrazyLight 2 Medium", &[140, 147]),
        ("Pulsar X2H CrazyLight Mini", &[23, 24, 97, 117]),
        ("Pulsar X2H CrazyLight Medium", &[29, 76, 98, 119]),
        ("Pulsar X2N CrazyLight Mini", &[25, 26, 105]),
        ("Pulsar X2N CrazyLight Medium", &[77, 78, 106]),
        ("Pulsar X2F CrazyLight", &[126]),
        ("Pulsar X3 CrazyLight Mini", &[19, 20, 102]),
        ("Pulsar X3 CrazyLight Medium", &[72, 73, 103]),
        ("Pulsar X3 LHD CrazyLight Mini", &[21, 22]),
        ("Pulsar X3 LHD CrazyLight Medium", &[74, 75, 104]),
        ("Pulsar Xlite CrazyLight Mini", &[17, 18, 116]),
        ("Pulsar Xlite CrazyLight Medium", &[34, 71, 118]),
        ("Pulsar X2 Mini By You XS-1", &[28]),
        ("Pulsar X2H Medium By You XS-1", &[30]),
        ("Pulsar X2A Medium By You XS-1", &[31]),
        ("Pulsar X2A Mini By You XS-1", &[32]),
        ("Pulsar Xlite Mini By You XS-1", &[33]),
        ("Pulsar Xlite Large By You XS-1", &[35]),
        ("Pulsar Lab. X2F", &[36, 67]),
        ("Pulsar eS FS-1", &[91, 127, 128, 129]),
        ("Pulsar Feinmann F01", &[101]),
        ("Pulsar TenZ", &[7, 8, 37, 40]),
        ("Pulsar TenZ 2.0", &[107, 123]),
        ("Pulsar TenZ Signature Edition 2.0", &[110, 122]),
        ("Pulsar ZywOo The Chosen Mouse Gen.2", &[68, 69, 100]),
        ("Pulsar ZywOo The Chosen Mouse Gen.3", &[133, 134, 135, 136]),
        ("Pulsar JV-X", &[38]),
        ("Pulsar Susanto-X", &[39]),
        ("Pulsar Susanto-X 2.0", &[112, 120, 124, 125]),
        ("Pulsar BUZZ-X", &[92]),
        ("Pulsar STA-X", &[93]),
        ("Pulsar CARPE-X", &[94]),
        ("Pulsar Jinggg-X", &[99]),
        ("Pulsar X VSPO!", &[11, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 56, 57, 58, 59, 60, 61, 62, 63, 64, 65, 66]),
    ];
    MODELS.iter().find(|(_, ids)| ids.contains(&model)).map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kysona_checksum_matches_its_own_reply() {
        let mut frame = [0u8; 17];
        frame[0] = 0x08;
        frame[1] = 0x04;
        frame[16] = checksum(&frame);
        assert_eq!(frame[16], checksum(&frame));
        frame[6] = 30;
        assert_ne!(frame[16], checksum(&frame));
    }

    #[test]
    fn a_nova_reply_is_the_percent_after_the_report_id() {
        let reply = [0x00, 0xB0, 0x03, 0x02, 0x62, 0x03, 0x64];
        assert_eq!(nova_level(&reply), Some((98, false)));
        assert_eq!(nova_level(&[0x00, 0xB0, 0x03, 0x02]), None);
    }

    #[test]
    fn a_pulsar_model_id_names_the_mouse() {
        assert_eq!(pulsar_name(87, 1), Some("Pulsar X2 CrazyLight Mini"));
        assert_eq!(pulsar_name(1, 1), None);
        assert_eq!(clean_name("8K Dongle Gen.2"), "");
    }
}
