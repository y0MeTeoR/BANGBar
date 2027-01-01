//! Which wireless batteries are worth a place next to the clock.
//!
//! What the drivers read and the Bluetooth batteries Windows already knows are one list. A device the user
//! switched off stays in the settings and leaves the bar.

use crate::bluetooth::{Bluetooth, DeviceKind};

/// A wireless device the drivers know. The key stays the same when it is unplugged and put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    /// `None`: it is there, but does not say.
    pub percent: Option<u8>,
    pub charging: bool,
    /// Its number in Windows, if it is connected by Bluetooth; otherwise 0.
    pub container: u128,
}

/// The answer of the drivers: a list in JSON.
pub fn read(json: &str) -> Option<Vec<Cell>> {
    let all: serde_json::Value = serde_json::from_str(json).ok()?;
    let one = |v: &serde_json::Value| {
        let text = |k: &str| v[k].as_str().unwrap_or_default();
        let hex: String = text("container").chars().filter(char::is_ascii_hexdigit).collect();
        let kind = match v["kind"].as_i64()? {
            1 | 8 => DeviceKind::Mouse,
            2 => DeviceKind::Headphones,
            3 => DeviceKind::Keyboard,
            4 => DeviceKind::Gamepad,
            5 => DeviceKind::Phone,
            7 => DeviceKind::Speaker,
            _ => DeviceKind::Other,
        };
        let percent = v["percent"].as_i64().and_then(|p| u8::try_from(p).ok()).filter(|p| *p <= 100);
        let container = u128::from_str_radix(&hex, 16).unwrap_or(0);
        (!text("key").is_empty()).then(|| Cell { key: text("key").into(), name: text("name").into(), kind, percent, charging: v["charging"] == true, container })
    };
    Some(all.as_array()?.iter().filter_map(one).collect())
}

/// One row in settings, or one mark on the bar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reading {
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    pub percent: u8,
    pub charging: bool,
}

/// Everything that has reported a battery, in name order, including what was switched off.
pub fn catalog(hid: &[Cell], bluetooth: &[Bluetooth]) -> Vec<Reading> {
    let mut all = gather(hid, bluetooth, &[]);
    all.sort_by_key(|r| r.name.to_lowercase());
    all
}

/// What the bar draws next to the clock. The fullest ones give up their place first, and four is the most that fit.
pub fn on_the_bar(hid: &[Cell], bluetooth: &[Bluetooth], off: &[String]) -> Vec<Reading> {
    let mut all = gather(hid, bluetooth, off);
    all.sort_by_key(|r| r.percent);
    all.truncate(4);
    all
}

/// Every battery that is still on, the emptiest first. The island shows them all.
pub fn every(hid: &[Cell], bluetooth: &[Bluetooth], off: &[String]) -> Vec<Reading> {
    let mut all = gather(hid, bluetooth, off);
    all.sort_by_key(|r| r.percent);
    all
}

/// One device's level over time. The anchor is the last point a discharge started from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slope {
    pub key: String,
    pub anchor: u8,
    pub anchor_at: i64,
    pub percent: u8,
    pub at: i64,
    pub charging: bool,
}

/// Remember a reading. A charge, or a level that went up, starts the count again.
pub fn note(slopes: &mut Vec<Slope>, key: &str, percent: u8, charging: bool, now: i64) {
    if let Some(s) = slopes.iter_mut().find(|s| s.key == key) {
        let reset = s.charging != charging || (!charging && percent > s.percent);
        if reset {
            s.anchor = percent;
            s.anchor_at = now;
            s.percent = percent;
            s.at = now;
        } else if percent != s.percent {
            s.percent = percent;
            s.at = now;
        }
        s.charging = charging;
    } else {
        slopes.push(Slope { key: key.to_string(), anchor: percent, anchor_at: now, percent, at: now, charging });
    }
}

/// Seconds until it is empty, once the level has fallen and at least two minutes have passed.
/// Charging has no discharge time.
pub fn remaining(s: &Slope) -> Option<i64> {
    if s.charging || s.percent == 0 || s.percent >= s.anchor {
        return None;
    }
    let dt = s.at.saturating_sub(s.anchor_at);
    if dt < 120 {
        return None;
    }
    let lost = (s.anchor - s.percent) as i64;
    Some(dt * s.percent as i64 / lost)
}

fn gather(hid: &[Cell], bluetooth: &[Bluetooth], off: &[String]) -> Vec<Reading> {
    let hidden = |k: &str| off.iter().any(|x| x == k);
    let mut all: Vec<Reading> =
        hid.iter().filter(|c| !hidden(&c.key)).filter_map(|c| Some(Reading { key: c.key.clone(), name: c.name.clone(), kind: c.kind, percent: c.percent?, charging: c.charging })).collect();
    for d in bluetooth.iter().filter(|d| d.connected) {
        let Some(percent) = d.battery else { continue };
        let key = bluetooth_key(d);
        // Also where the drivers have it and it was switched off.
        if hidden(&key) || hid.iter().any(|c| c.percent.is_some() && same(c, d)) {
            continue;
        }
        all.push(Reading { key, name: d.name.clone(), kind: d.kind, percent, charging: false });
    }
    all
}

fn same(c: &Cell, d: &Bluetooth) -> bool {
    if c.container != 0 && d.container != 0 {
        c.container == d.container
    } else {
        !c.name.is_empty() && c.name.eq_ignore_ascii_case(&d.name)
    }
}

/// What is connected but does not tell how full it is, in name order.
pub fn silent(hid: &[Cell], bluetooth: &[Bluetooth]) -> Vec<(DeviceKind, String)> {
    let mut all: Vec<_> = hid
        .iter()
        .filter(|c| {
            c.percent.is_none()
                && !hid.iter().any(|o| o.percent.is_some() && !o.name.is_empty() && o.name.eq_ignore_ascii_case(&c.name))
                && !bluetooth.iter().any(|d| d.connected && same(c, d))
        })
        .map(|c| (c.kind, c.name.clone()))
        .collect();
    all.extend(bluetooth.iter().filter(|d| d.connected && d.battery.is_none() && !hid.iter().any(|c| c.percent.is_some() && same(c, d))).map(|d| (d.kind, d.name.clone())));
    all.sort_by_key(|d| d.1.to_lowercase());
    all
}

/// Stable name for a Bluetooth device in the off list.
pub fn bluetooth_key(d: &Bluetooth) -> String {
    if d.container != 0 {
        format!("bt:{:032x}", d.container)
    } else {
        format!("bt:{}", d.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(key: &str, name: &str, percent: u8) -> Cell {
        Cell { key: key.into(), name: name.into(), kind: DeviceKind::Mouse, percent: Some(percent), charging: false, container: 0 }
    }
    fn buds(percent: u8) -> Bluetooth {
        Bluetooth { name: "Buds".into(), connected: true, battery: Some(percent), kind: DeviceKind::Headphones, container: 7, audio: true }
    }

    #[test]
    fn the_bar_keeps_the_lowest_and_drops_what_was_switched_off() {
        let hid = [cell("hid:3710:5406", "Pulsar", 80), cell("hid:1038:2269", "Arctis", 15)];
        let on = on_the_bar(&hid, &[buds(40)], &[]);
        assert_eq!(on.iter().map(|r| r.percent).collect::<Vec<_>>(), [15, 40, 80]);
        let off = on_the_bar(&hid, &[buds(40)], &["hid:1038:2269".into()]);
        assert_eq!(off.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), ["Buds", "Pulsar"]);
        let many = [cell("a", "A", 90), cell("b", "B", 10), cell("c", "C", 20), cell("d", "D", 30), cell("e", "E", 40)];
        assert_eq!(on_the_bar(&many, &[], &[]).len(), 4);
        assert_eq!(every(&many, &[], &[]).iter().map(|r| r.percent).collect::<Vec<_>>(), [10, 20, 30, 40, 90]);
    }

    #[test]
    fn reads_what_the_drivers_say() {
        let all = read(r#"[{"key":"a","name":"Pad","kind":4,"percent":70,"charging":true,"container":"{0000000A-0000-0000-0000-000000000001}"},{"key":"b","name":"Board","kind":3,"percent":-1,"charging":false,"container":""}]"#).unwrap();
        assert_eq!((all[0].percent, all[0].charging, all[0].kind), (Some(70), true, DeviceKind::Gamepad));
        assert_eq!(all[0].container, 0xA_0000_0000_0000_0000_0000_0001);
        assert_eq!((all[1].percent, all[1].container), (None, 0));
        assert_eq!(read(""), None);
    }
    #[test]
    fn a_device_is_listed_once_and_says_when_it_has_no_level() {
        let known = Cell { container: 7, ..cell("sony", "WH-1000XM5", 60) };
        // The drivers and Windows both have it, under two names.
        assert_eq!(catalog(std::slice::from_ref(&known), &[buds(50)]).len(), 1);
        let quiet = Bluetooth { battery: None, ..buds(0) };
        assert_eq!(silent(&[], std::slice::from_ref(&quiet)), [(DeviceKind::Headphones, "Buds".to_string())]);
        assert!(silent(&[known], std::slice::from_ref(&quiet)).is_empty());
        assert!(catalog(&[], &[quiet]).is_empty());
    }
    #[test]
    fn settings_still_list_a_device_that_left_the_bar() {
        let hid = [cell("hid:3710:5406", "Pulsar", 30)];
        let rows = catalog(&hid, &[buds(10)]);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].name, "Buds");
    }

    #[test]
    fn a_dongle_and_bluetooth_with_the_same_name_are_one_device() {
        let hid = [cell("hid:1", "Buds", 50)];
        assert_eq!(catalog(&hid, &[buds(10)]).len(), 1);
    }

    #[test]
    fn two_identical_devices_with_distinct_containers_stay_separate() {
        let first = Cell { container: 1, ..cell("hid:1", "Buds", 80) };
        let second = Bluetooth { container: 2, ..buds(40) };
        assert_eq!(catalog(std::slice::from_ref(&first), std::slice::from_ref(&second)).len(), 2);
        assert_eq!(every(&[first], &[second], &[]).len(), 2);
        let unnamed_hid = Cell { container: 0, ..cell("hid:unnamed", "", 70) };
        let unnamed_bt = Bluetooth { name: String::new(), container: 0, ..buds(30) };
        assert_eq!(catalog(&[unnamed_hid], &[unnamed_bt]).len(), 2);
    }

    #[test]
    fn silent_usb_receivers_appear_in_settings_but_not_on_the_bar() {
        let cells = read(
            r#"[{"key":"steelseries:2269","name":"SteelSeries Arctis Nova 3P Wireless","kind":2,"percent":-1,"charging":false,"container":""},{"key":"receiver:3710:5406","name":"8K Dongle Gen.2","kind":1,"percent":-1,"charging":false,"container":""}]"#,
        )
        .unwrap();
        assert!(on_the_bar(&cells, &[], &[]).is_empty());
        assert!(every(&cells, &[], &[]).is_empty());
        assert!(catalog(&cells, &[]).is_empty());
        assert_eq!(
            silent(&cells, &[]),
            vec![(DeviceKind::Mouse, "8K Dongle Gen.2".to_string()), (DeviceKind::Headphones, "SteelSeries Arctis Nova 3P Wireless".to_string())]
        );
    }

    #[test]
    fn a_drop_says_how_long_is_left_and_a_charge_does_not() {
        let mut s = vec![];
        note(&mut s, "m", 80, false, 0);
        assert!(remaining(&s[0]).is_none());
        note(&mut s, "m", 80, false, 500);
        assert!(remaining(&s[0]).is_none());
        note(&mut s, "m", 78, false, 3600);
        assert_eq!(remaining(&s[0]), Some(3600 * 78 / 2));
        note(&mut s, "m", 78, false, 9000);
        assert_eq!(remaining(&s[0]), Some(3600 * 78 / 2));
        note(&mut s, "m", 79, false, 9100);
        assert!(remaining(&s[0]).is_none());
        note(&mut s, "m", 79, true, 9200);
        assert!(remaining(&s[0]).is_none());
    }
}
