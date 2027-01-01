//! Which wireless batteries are worth a place next to the clock.
//!
//! The dongle readings and the Bluetooth ones Windows already knows are one list. A device the user
//! switched off stays in the settings and leaves the bar.

use crate::bluetooth::{Bluetooth, DeviceKind};

/// One battery a dongle reported. The key stays the same when it is unplugged and put back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    pub key: String,
    pub name: String,
    pub kind: DeviceKind,
    pub percent: u8,
    pub charging: bool,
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
    all.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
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
    let mut all: Vec<Reading> = hid
        .iter()
        .filter(|c| !hidden(&c.key) && c.percent <= 100)
        .map(|c| Reading { key: c.key.clone(), name: c.name.clone(), kind: c.kind, percent: c.percent, charging: c.charging })
        .collect();
    for d in bluetooth.iter().filter(|d| d.connected) {
        let Some(percent) = d.battery else { continue };
        let key = bluetooth_key(d);
        if hidden(&key) || all.iter().any(|r| r.name.eq_ignore_ascii_case(&d.name)) {
            continue;
        }
        all.push(Reading { key, name: d.name.clone(), kind: d.kind, percent, charging: false });
    }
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
        Cell { key: key.into(), name: name.into(), kind: DeviceKind::Mouse, percent, charging: false }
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
