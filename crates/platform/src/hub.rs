//! Batteries of wireless devices whose dongle does not tell Windows.
//!
//! Only vendor or battery HID collections are opened, and only long enough to ask. Mouse and
//! keyboard collections are left alone, so the pointer keeps moving. A sleeping wireless device
//! keeps its last reading for a while until it answers again.
//!
//! Supported native protocols:
//! - Pulsar / Kysona / Compx 2.4GHz dongles (17-byte report 8, cmd 4)
//! - SteelSeries wireless headsets (usage page `FFC0`, Nova `00 B0` and Arctis `06 18`)
//! - Logitech HID++ 2.0 (LIGHTSPEED, Unifying, Bolt, direct/BT: Unified Battery `0x1004`,
//!   Battery Status `0x1000`, Battery Voltage `0x1001`)
//! - Razer wireless devices (90-byte feature report, class `0x07`, cmd `0x80`/`0x84`)
//! - Sony DualSense / DualShock 4 controllers
//! - Xbox Wireless controllers (via `xinput1_4.dll`, 0ms)
//! - Standard HID Battery Strength / Battery System feature reports (`0x06/0x20`, `0x85/0x66`)

use bar_core::bluetooth::DeviceKind;
use bar_core::hub::Cell;
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

const HIDP_STATUS_SUCCESS: i32 = 0x0011_0000;
/// How long a sleeping wireless device may keep the level it had.
const REMEMBER: Duration = Duration::from_secs(30 * 60);
/// Stuck dongles must not hold the network thread.
const BUDGET: Duration = Duration::from_millis(1800);

const VID_LOGITECH: u16 = 0x046D;
const VID_SONY: u16 = 0x054C;
const VID_STEELSERIES: u16 = 0x1038;
const VID_RAZER: u16 = 0x1532;
const VID_KYSONA: u16 = 0x3554;
const VID_PULSAR: u16 = 0x3710;

struct Kept {
    cell: Cell,
    at: Instant,
}

static KEPT: Mutex<Vec<Kept>> = Mutex::new(Vec::new());

/// What the wireless dongles and controllers plugged in right now are willing to say.
pub fn read() -> Vec<Cell> {
    let started = Instant::now();
    let mut out = Vec::new();
    let mut seen_keys: Vec<String> = Vec::new();

    // 1. Xbox wireless controllers via XInput (instant, no HID handle needed).
    for cell in xinput_batteries() {
        remember(cell.clone());
        seen_keys.push(cell.key.clone());
        out.push(cell);
    }

    // 2. Group present HID interfaces by (vid, pid).
    let mut groups: BTreeMap<(u16, u16), Vec<String>> = BTreeMap::new();
    for path in interfaces() {
        if let Some(vp) = vid_pid(&path) {
            groups.entry(vp).or_default().push(path);
        }
    }

    for ((vid, pid), paths) in groups {
        if started.elapsed() >= BUDGET {
            break;
        }
        let base_key = format!("hid:{vid:04x}:{pid:04x}");
        let mut found = match vid {
            VID_PULSAR | VID_KYSONA => ask_pulsar(&paths, vid, pid, started),
            VID_STEELSERIES => ask_steelseries(&paths, vid, pid, started),
            VID_LOGITECH => ask_logitech(&paths, vid, pid, started),
            VID_RAZER => ask_razer(&paths, vid, pid, started),
            VID_SONY => ask_sony(&paths, vid, pid, started),
            _ => Vec::new(),
        };
        if found.is_empty() && started.elapsed() < BUDGET {
            if let Some(cell) = ask_standard_hid(&paths, vid, pid) {
                found.push(cell);
            }
        }
        if !found.is_empty() {
            for cell in found {
                remember(cell.clone());
                if !seen_keys.contains(&cell.key) {
                    seen_keys.push(cell.key.clone());
                    out.push(cell);
                }
            }
        } else {
            // Device is still plugged in (or dongle present) but sleeping: recall recent readings.
            for cell in recall_prefix(&base_key) {
                if !seen_keys.contains(&cell.key) {
                    seen_keys.push(cell.key.clone());
                    out.push(cell);
                }
            }
        }
    }

    out
}

fn remember(cell: Cell) {
    let Ok(mut kept) = KEPT.lock() else { return };
    kept.retain(|k| k.cell.key != cell.key);
    kept.push(Kept { cell, at: Instant::now() });
}

fn recall_prefix(prefix: &str) -> Vec<Cell> {
    let Ok(kept) = KEPT.lock() else { return Vec::new() };
    kept.iter()
        .filter(|k| (k.cell.key == prefix || k.cell.key.starts_with(&format!("{prefix}:"))) && k.at.elapsed() < REMEMBER)
        .map(|k| k.cell.clone())
        .collect()
}

fn vid_pid(path: &str) -> Option<(u16, u16)> {
    let p = path.to_ascii_lowercase();
    let v = p.find("vid_")?;
    let vid = u16::from_str_radix(p.get(v + 4..v + 8)?, 16).ok()?;
    let q = p.find("pid_")?;
    let pid = u16::from_str_radix(p.get(q + 4..q + 8)?, 16).ok()?;
    Some((vid, pid))
}

struct Candidate {
    path: String,
    page: u16,
    usage: u16,
    input: u16,
    output: u16,
    feature: u16,
}

fn candidates(paths: &[String]) -> Vec<Candidate> {
    paths.iter().filter_map(|p| caps_of(p)).collect()
}

// ---------------------------------------------------------------------------
// Pulsar / Kysona / Compx (17-byte report 8, cmd 4)
// ---------------------------------------------------------------------------

fn ask_pulsar(paths: &[String], vid: u16, pid: u16, started: Instant) -> Vec<Cell> {
    let mut found: Vec<Candidate> = candidates(paths)
        .into_iter()
        .filter(|c| c.page >= 0xFF00 && c.input >= 17 && c.output >= 17 && c.output <= 128 && c.input <= 128)
        .collect();
    found.sort_by_key(|c| (c.page != 0xFF02 || c.usage != 0x0002, c.page));
    for c in found {
        if started.elapsed() >= BUDGET {
            break;
        }
        let Some(dev) = Dev::open(&c.path) else { continue };
        if let Some(cell) = pulsar(&dev, &c, vid, pid) {
            return vec![cell];
        }
    }
    Vec::new()
}

fn pulsar(dev: &Dev, c: &Candidate, vid: u16, pid: u16) -> Option<Cell> {
    let online = dev.kysona_query(0x03, c)?;
    if online.get(6).copied().unwrap_or(0) == 0 {
        return None;
    }
    let bat = dev.kysona_query(0x04, c)?;
    let percent = *bat.get(6)?;
    if percent > 100 {
        return None;
    }
    let mut name = dev.product();
    if let Some(id) = dev.kysona_query(0x10, c) {
        if id.get(2).copied() == Some(0) && id.get(5).copied().unwrap_or(0) >= 2 {
            if let Some(model) = pulsar_name(id[6], id[7]) {
                name = model.to_string();
            }
        }
    }
    if name.is_empty() {
        name = if vid == VID_PULSAR { "Pulsar" } else { "Wireless Mouse" }.into();
    }
    Some(Cell {
        key: format!("hid:{vid:04x}:{pid:04x}"),
        name,
        kind: DeviceKind::Mouse,
        percent,
        charging: bat.get(7).copied().unwrap_or(0) != 0,
    })
}

// ---------------------------------------------------------------------------
// SteelSeries (Nova & Arctis wireless headsets on usage page 0xFFC0)
// ---------------------------------------------------------------------------

fn ask_steelseries(paths: &[String], vid: u16, pid: u16, started: Instant) -> Vec<Cell> {
    let found: Vec<Candidate> = candidates(paths)
        .into_iter()
        .filter(|c| c.page == 0xFFC0 && c.output >= 2 && c.output <= 128 && c.input >= 5 && c.input <= 128)
        .collect();
    for c in found {
        if started.elapsed() >= BUDGET {
            break;
        }
        let Some(dev) = Dev::open(&c.path) else { continue };
        if let Some(cell) = steelseries_nova(&dev, &c, vid, pid) {
            return vec![cell];
        }
        if started.elapsed() < BUDGET {
            if let Some(cell) = steelseries_arctis(&dev, &c, vid, pid) {
                return vec![cell];
            }
        }
    }
    Vec::new()
}

fn steelseries_nova(dev: &Dev, c: &Candidate, vid: u16, pid: u16) -> Option<Cell> {
    let mut req = vec![0u8; c.output as usize];
    req[1] = 0xB0;
    dev.write(&req)?;
    let reply = dev.read(c.input, 350)?;
    let (percent, charging) = nova_level(&reply)?;
    let mut name = dev.product();
    if name.is_empty() {
        name = "SteelSeries Arctis".into();
    }
    Some(Cell {
        key: format!("hid:{vid:04x}:{pid:04x}"),
        name,
        kind: DeviceKind::Headphones,
        percent,
        charging,
    })
}

fn steelseries_arctis(dev: &Dev, c: &Candidate, vid: u16, pid: u16) -> Option<Cell> {
    if c.output < 3 {
        return None;
    }
    let mut req = vec![0u8; c.output as usize];
    req[0] = 0x06;
    req[1] = 0x18;
    dev.write(&req)?;
    let reply = dev.read(c.input, 300)?;
    let body = if reply.first() == Some(&0x06) { &reply[1..] } else { &reply };
    if body.len() < 3 || body[0] != 0x18 {
        return None;
    }
    let raw = body[1];
    let percent = if raw <= 4 { raw * 25 } else if raw <= 100 { raw } else { return None };
    let mut name = dev.product();
    if name.is_empty() {
        name = "SteelSeries Arctis".into();
    }
    Some(Cell {
        key: format!("hid:{vid:04x}:{pid:04x}"),
        name,
        kind: DeviceKind::Headphones,
        percent,
        charging: false,
    })
}

/// Report id 0, then the command echo, then the status the protocol numbers from that echo.
fn nova_level(reply: &[u8]) -> Option<(u8, bool)> {
    let body = if reply.first() == Some(&0x00) { &reply[1..] } else { reply };
    if body.len() < 5 || body[1] == 0x02 || body[3] > 100 {
        return None;
    }
    Some((body[3], body[4] == 0x01))
}

// ---------------------------------------------------------------------------
// Logitech HID++ 2.0 (LIGHTSPEED, Unifying, Bolt, direct/BT)
// ---------------------------------------------------------------------------

fn ask_logitech(paths: &[String], vid: u16, pid: u16, started: Instant) -> Vec<Cell> {
    let mut found: Vec<Candidate> = candidates(paths)
        .into_iter()
        .filter(|c| c.page == 0xFF00 && (c.output == 20 || c.output == 7) && c.input >= 7)
        .collect();
    // Prefer long HID++ 2.0 report (20 bytes) over short (7 bytes).
    found.sort_by_key(|c| c.output != 20);
    let Some(c) = found.first() else { return Vec::new() };
    let Some(dev) = Dev::open(&c.path) else { return Vec::new() };

    let mut out = Vec::new();
    let base_name = dev.product();
    // Direct / LIGHTSPEED uses 0xFF; Unifying/Bolt receivers (0xC5xx) also use slots 1..=6.
    let indices: &[u8] = if (pid & 0xFF00) == 0xC500 { &[0xFF, 1, 2, 3, 4, 5, 6] } else { &[0xFF, 1] };

    for &idx in indices {
        if started.elapsed() >= BUDGET {
            break;
        }
        if let Some((percent, charging)) = hidpp_battery(&dev, c, idx) {
            let mut name = hidpp_name(&dev, c, idx).unwrap_or_default();
            if name.is_empty() {
                name = base_name.clone();
            }
            if name.is_empty() {
                name = "Logitech".into();
            }
            let kind = infer_kind(&name);
            let key = if idx == 0xFF {
                format!("hid:{vid:04x}:{pid:04x}")
            } else {
                format!("hid:{vid:04x}:{pid:04x}:{idx}")
            };
            out.push(Cell { key, name, kind, percent, charging });
            if idx == 0xFF && (pid & 0xFF00) != 0xC500 {
                break;
            }
        }
    }
    out
}

fn hidpp_exchange(dev: &Dev, c: &Candidate, dev_idx: u8, feat_idx: u8, func_sw: u8, params: &[u8]) -> Option<Vec<u8>> {
    let report_id = if c.output >= 20 { 0x11 } else { 0x10 };
    let mut req = vec![0u8; c.output as usize];
    req[0] = report_id;
    req[1] = dev_idx;
    req[2] = feat_idx;
    req[3] = func_sw;
    for (i, &b) in params.iter().enumerate() {
        if 4 + i < req.len() {
            req[4 + i] = b;
        }
    }
    unsafe { HidD_FlushQueue(dev.handle) };
    dev.write(&req)?;
    let deadline = Instant::now() + Duration::from_millis(160);
    while Instant::now() < deadline {
        let left = deadline.saturating_duration_since(Instant::now()).as_millis().clamp(1, 160) as u32;
        let got = dev.read(c.input, left)?;
        if got.len() >= 7 && (got[0] == 0x10 || got[0] == 0x11) && got[1] == dev_idx {
            // HID++ 2.0 error reply (0xFF) or HID++ 1.0 error (0x8F)
            if got[2] == 0xFF || got[2] == 0x8F {
                return None;
            }
            if got[2] == feat_idx && (got[3] & 0x0F) == (func_sw & 0x0F) {
                return Some(got);
            }
        }
    }
    None
}

fn hidpp_feature(dev: &Dev, c: &Candidate, dev_idx: u8, feature_id: u16) -> Option<u8> {
    let reply = hidpp_exchange(dev, c, dev_idx, 0x00, 0x0A, &[(feature_id >> 8) as u8, feature_id as u8])?;
    let idx = *reply.get(4)?;
    (idx != 0).then_some(idx)
}

fn hidpp_battery(dev: &Dev, c: &Candidate, dev_idx: u8) -> Option<(u8, bool)> {
    // 0x1004: Unified Battery (modern G Pro / Superlight / MX 3S)
    if let Some(f) = hidpp_feature(dev, c, dev_idx, 0x1004) {
        if let Some(r) = hidpp_exchange(dev, c, dev_idx, f, 0x1A, &[]) {
            let pct = *r.get(4)?;
            let status = r.get(6).copied().unwrap_or(0);
            if pct <= 100 {
                return Some((pct, matches!(status, 1 | 2 | 3)));
            }
        }
    }
    // 0x1000: Battery Status (G305, MX Master, Unifying)
    if let Some(f) = hidpp_feature(dev, c, dev_idx, 0x1000) {
        if let Some(r) = hidpp_exchange(dev, c, dev_idx, f, 0x0A, &[]) {
            let pct = *r.get(4)?;
            let status = r.get(6).copied().unwrap_or(0);
            if pct <= 100 {
                return Some((pct, matches!(status, 1 | 2 | 3 | 4)));
            }
        }
    }
    // 0x1001: Battery Voltage (older G Pro / G703 / G903)
    if let Some(f) = hidpp_feature(dev, c, dev_idx, 0x1001) {
        if let Some(r) = hidpp_exchange(dev, c, dev_idx, f, 0x0A, &[]) {
            let mv = u16::from_be_bytes([*r.get(4)?, *r.get(5)?]);
            let flags = r.get(6).copied().unwrap_or(0);
            if (3000..=4500).contains(&mv) {
                let pct = ((mv.saturating_sub(3500) as u32 * 100) / 700).min(100) as u8;
                return Some((pct, (flags & 0x80) != 0));
            }
        }
    }
    None
}

fn hidpp_name(dev: &Dev, c: &Candidate, dev_idx: u8) -> Option<String> {
    let f = hidpp_feature(dev, c, dev_idx, 0x0005)?;
    let len_r = hidpp_exchange(dev, c, dev_idx, f, 0x0A, &[])?;
    let total = (*len_r.get(4)? as usize).min(48);
    if total == 0 {
        return None;
    }
    let mut bytes = Vec::with_capacity(total);
    while bytes.len() < total {
        let chunk = hidpp_exchange(dev, c, dev_idx, f, 0x1A, &[bytes.len() as u8])?;
        let slice = chunk.get(4..)?;
        let take = (total - bytes.len()).min(slice.len());
        bytes.extend_from_slice(&slice[..take]);
        if take == 0 {
            break;
        }
    }
    let s = String::from_utf8_lossy(&bytes).trim_matches('\0').trim().to_string();
    (!s.is_empty()).then_some(s)
}

// ---------------------------------------------------------------------------
// Razer (90-byte feature report, class 0x07, cmd 0x80 battery / 0x84 charging)
// ---------------------------------------------------------------------------

fn ask_razer(paths: &[String], vid: u16, pid: u16, started: Instant) -> Vec<Cell> {
    let found: Vec<Candidate> = candidates(paths)
        .into_iter()
        .filter(|c| c.feature >= 91)
        .collect();
    for c in found {
        if started.elapsed() >= BUDGET {
            break;
        }
        let Some(dev) = Dev::open(&c.path) else { continue };
        for tx in [0x1Fu8, 0x3F, 0xFF] {
            if let Some(rep) = razer_cmd(&dev, tx, 0x07, 0x80) {
                let raw = rep[10];
                let percent = ((raw as u16 * 100 + 127) / 255).min(100) as u8;
                let charging = razer_cmd(&dev, tx, 0x07, 0x84).is_some_and(|r| r[10] == 1);
                let mut name = dev.product();
                if name.is_empty() {
                    name = "Razer".into();
                }
                let kind = infer_kind(&name);
                return vec![Cell {
                    key: format!("hid:{vid:04x}:{pid:04x}"),
                    name,
                    kind,
                    percent,
                    charging,
                }];
            }
        }
    }
    Vec::new()
}

fn razer_cmd(dev: &Dev, tx: u8, class: u8, cmd: u8) -> Option<[u8; 91]> {
    let mut buf = [0u8; 91];
    buf[2] = tx;
    buf[6] = 0x02;
    buf[7] = class;
    buf[8] = cmd;
    buf[89] = razer_crc(&buf[1..91]);
    if !unsafe { HidD_SetFeature(dev.handle, buf.as_ptr().cast(), buf.len() as u32) } {
        return None;
    }
    std::thread::sleep(Duration::from_millis(25));
    let mut reply = [0u8; 91];
    if !unsafe { HidD_GetFeature(dev.handle, reply.as_mut_ptr().cast(), reply.len() as u32) } {
        return None;
    }
    if reply[1] == 0x02 && reply[7] == class && reply[8] == cmd {
        Some(reply)
    } else {
        None
    }
}

fn razer_crc(report: &[u8]) -> u8 {
    report.get(2..88).unwrap_or(&[]).iter().fold(0u8, |acc, &b| acc ^ b)
}

// ---------------------------------------------------------------------------
// Sony DualSense (PS5) & DualShock 4 (PS4)
// ---------------------------------------------------------------------------

fn ask_sony(paths: &[String], vid: u16, pid: u16, started: Instant) -> Vec<Cell> {
    let is_ds5 = matches!(pid, 0x0CE6 | 0x0DF2);
    let is_ds4 = matches!(pid, 0x05C4 | 0x09CC | 0x0BA0);
    if !is_ds5 && !is_ds4 {
        return Vec::new();
    }
    for c in candidates(paths) {
        if started.elapsed() >= BUDGET {
            break;
        }
        if c.input < 64 {
            continue;
        }
        let Some(dev) = Dev::open(&c.path) else { continue };
        let Some(rep) = dev.read(c.input, 120) else { continue };
        let parsed = if is_ds5 { sony_ds5_level(&rep) } else { sony_ds4_level(&rep) };
        if let Some((percent, charging)) = parsed {
            let mut name = dev.product();
            if name.is_empty() {
                name = if is_ds5 { "DualSense" } else { "DualShock 4" }.into();
            }
            return vec![Cell {
                key: format!("hid:{vid:04x}:{pid:04x}"),
                name,
                kind: DeviceKind::Gamepad,
                percent,
                charging,
            }];
        }
    }
    Vec::new()
}

fn sony_ds5_level(rep: &[u8]) -> Option<(u8, bool)> {
    // USB report 0x01: battery at index 53; BT report 0x31: battery at index 54.
    let b = match rep.first().copied()? {
        0x01 => *rep.get(53)?,
        0x31 => *rep.get(54)?,
        _ => return None,
    };
    let level = ((b & 0x0F).min(10) * 10).min(100);
    let state = (b >> 4) & 0x0F;
    let charging = state == 1;
    let percent = if state == 2 { 100 } else { level };
    Some((percent, charging))
}

fn sony_ds4_level(rep: &[u8]) -> Option<(u8, bool)> {
    // USB report 0x01: index 30; BT report 0x11: index 32.
    let b = match rep.first().copied()? {
        0x01 => *rep.get(30)?,
        0x11 => *rep.get(32)?,
        _ => return None,
    };
    let cable = (b & 0x10) != 0;
    let raw = b & 0x0F;
    let percent = if cable {
        (raw.min(10) * 10).min(100)
    } else {
        ((raw.min(10) + 1) * 10).min(100)
    };
    Some((percent, cable && raw < 11))
}

// ---------------------------------------------------------------------------
// Standard HID Battery Strength (UsagePage 0x06 Usage 0x20 or 0x85 Usage 0x66)
// ---------------------------------------------------------------------------

fn ask_standard_hid(paths: &[String], vid: u16, pid: u16) -> Option<Cell> {
    for path in paths {
        let Some(dev) = Dev::open(path) else { continue };
        let mut pre = PHIDP_PREPARSED_DATA::default();
        if !unsafe { HidD_GetPreparsedData(dev.handle, &mut pre) } {
            continue;
        }
        let mut caps = HIDP_CAPS::default();
        let ok = unsafe { HidP_GetCaps(pre, &mut caps) }.0 == HIDP_STATUS_SUCCESS;
        if !ok || caps.FeatureReportByteLength == 0 || caps.NumberFeatureValueCaps == 0 {
            unsafe { HidD_FreePreparsedData(pre) };
            continue;
        }
        let mut count = caps.NumberFeatureValueCaps;
        let mut vcaps = vec![HIDP_VALUE_CAPS::default(); count as usize];
        let got = unsafe { HidP_GetValueCaps(HidP_Feature, vcaps.as_mut_ptr(), &mut count, pre) }.0 == HIDP_STATUS_SUCCESS;
        if !got {
            unsafe { HidD_FreePreparsedData(pre) };
            continue;
        }
        for vc in &vcaps[..count as usize] {
            let is_battery = (vc.UsagePage == 0x06 && unsafe { vc.Anonymous.NotRange.Usage } == 0x20)
                || (vc.UsagePage == 0x85 && unsafe { vc.Anonymous.NotRange.Usage } == 0x66);
            if !is_battery {
                continue;
            }
            let mut buf = vec![0u8; caps.FeatureReportByteLength as usize];
            buf[0] = vc.ReportID;
            if unsafe { HidD_GetFeature(dev.handle, buf.as_mut_ptr().cast(), buf.len() as u32) } {
                let mut val = 0u32;
                let usage = unsafe { vc.Anonymous.NotRange.Usage };
                let st = unsafe { HidP_GetUsageValue(HidP_Feature, vc.UsagePage, Some(vc.LinkCollection), usage, &mut val, pre, &buf) };
                if st.0 == HIDP_STATUS_SUCCESS {
                    let max = if vc.LogicalMax > vc.LogicalMin { vc.LogicalMax as u32 } else { 100 };
                    let min = vc.LogicalMin.max(0) as u32;
                    let pct = if max > min {
                        ((val.saturating_sub(min) * 100) / (max - min)).min(100) as u8
                    } else {
                        val.min(100) as u8
                    };
                    let mut name = dev.product();
                    if name.is_empty() {
                        name = format!("HID {vid:04X}:{pid:04X}");
                    }
                    let kind = infer_kind(&name);
                    unsafe { HidD_FreePreparsedData(pre) };
                    return Some(Cell {
                        key: format!("hid:{vid:04x}:{pid:04x}"),
                        name,
                        kind,
                        percent: pct,
                        charging: false,
                    });
                }
            }
        }
        unsafe { HidD_FreePreparsedData(pre) };
    }
    None
}

// ---------------------------------------------------------------------------
// Xbox Wireless Controllers via XInput (xinput1_4.dll)
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Default)]
struct XInputBatteryInfo {
    battery_type: u8,
    battery_level: u8,
}

type XInputGetBatteryFn = unsafe extern "system" fn(u32, u8, *mut XInputBatteryInfo) -> u32;

fn xinput_batteries() -> Vec<Cell> {
    let mut out = Vec::new();
    let module = unsafe { LoadLibraryW(w!("xinput1_4.dll")) }.or_else(|_| unsafe { LoadLibraryW(w!("xinput9_1_0.dll")) });
    let Ok(module) = module else { return out };
    let proc = unsafe { GetProcAddress(module, s!("XInputGetBatteryInformation")) };
    let Some(proc) = proc else { return out };
    let get_bat: XInputGetBatteryFn = unsafe { std::mem::transmute(proc) };

    for idx in 0..4u32 {
        let mut info = XInputBatteryInfo::default();
        // 0 = BATTERY_DEVTYPE_GAMEPAD
        if unsafe { get_bat(idx, 0, &mut info) } != 0 {
            continue;
        }
        // 2 = ALKALINE, 3 = NIMH (skip 0=DISCONNECTED, 1=WIRED, 0xFF=UNKNOWN)
        if info.battery_type != 2 && info.battery_type != 3 {
            continue;
        }
        let percent = match info.battery_level {
            0 => 10,
            1 => 35,
            2 => 70,
            3 => 100,
            _ => continue,
        };
        let name = if idx == 0 { "Xbox Controller".to_string() } else { format!("Xbox Controller {}", idx + 1) };
        out.push(Cell {
            key: format!("xinput:{idx}"),
            name,
            kind: DeviceKind::Gamepad,
            percent,
            charging: false,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Low-level HID helpers
// ---------------------------------------------------------------------------

fn infer_kind(name: &str) -> DeviceKind {
    let low = name.to_ascii_lowercase();
    if ["headset", "arctis", "nova", "blackshark", "barracuda", "kraken", "cloud", "g733", "g435", "g535", "g pro x", "virtuoso", "hs80", "buds", "ear"]
        .iter()
        .any(|k| low.contains(k))
    {
        DeviceKind::Headphones
    } else if ["keyboard", "keychron", "mx keys", "g915", "g715", "huntsman", "blackwidow", "deathstalker", "k70", "k100", "apex"]
        .iter()
        .any(|k| low.contains(k))
    {
        DeviceKind::Keyboard
    } else if ["controller", "gamepad", "dualsense", "dualshock", "xbox", "8bitdo"]
        .iter()
        .any(|k| low.contains(k))
    {
        DeviceKind::Gamepad
    } else {
        DeviceKind::Mouse
    }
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

    /// Command `cmd` on report 8, and the checksummed reply of the same command (Kysona/Pulsar).
    fn kysona_query(&self, cmd: u8, c: &Candidate) -> Option<Vec<u8>> {
        let mut req = vec![0u8; c.output as usize];
        req[0] = 0x08;
        req[1] = cmd;
        req[16] = checksum(&req);
        unsafe { HidD_FlushQueue(self.handle) };
        self.write(&req)?;
        let deadline = Instant::now() + Duration::from_millis(400);
        while Instant::now() < deadline {
            let left = deadline.saturating_duration_since(Instant::now()).as_millis().clamp(1, 400) as u32;
            let got = self.read(c.input, left)?;
            if got.len() >= 17 && got[0] == 0x08 && got[1] == cmd && got[16] == checksum(&got) {
                return Some(got);
            }
        }
        None
    }

    fn write(&self, buf: &[u8]) -> Option<()> {
        let mut owned = buf.to_vec();
        transfer(self.handle, true, &mut owned, 200).map(|_| ())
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
    (status.0 == HIDP_STATUS_SUCCESS).then_some(Candidate {
        path: path.to_string(),
        page: caps.UsagePage,
        usage: caps.Usage,
        input: caps.InputReportByteLength,
        output: caps.OutputReportByteLength,
        feature: caps.FeatureReportByteLength,
    })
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
        if vid_pid(&path).is_some() {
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
    for suffix in [" Wireless Receiver", " USB Receiver", " Receiver", " Dongle", " 2.4G"] {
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

    #[test]
    fn vid_pid_parses_windows_hid_paths() {
        assert_eq!(vid_pid(r"\\?\hid#vid_046d&pid_c547&mi_02#7&123"), Some((0x046D, 0xC547)));
        assert_eq!(vid_pid(r"\\?\hid#vid_3710&pid_5406#1"), Some((0x3710, 0x5406)));
        assert_eq!(vid_pid(r"\\?\hid#unknown"), None);
    }

    #[test]
    fn sony_levels_decode_usb_reports() {
        let mut ds5 = [0u8; 64];
        ds5[0] = 0x01;
        ds5[53] = 0x17; // charging, 70%
        assert_eq!(sony_ds5_level(&ds5), Some((70, true)));
        ds5[53] = 0x20; // full
        assert_eq!(sony_ds5_level(&ds5), Some((100, false)));
    }
}
