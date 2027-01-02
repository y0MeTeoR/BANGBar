//! Safe shareable profile export/import (strict whitelist).
//!
//! Unlike a full `config.toml` backup, a shared profile NEVER contains personal or
//! local data: no name, notes, lists, IP addresses, ports, tokens, calendar URLs,
//! GitHub handle, weather location, AI accounts, Bluetooth device IDs, browser
//! profiles, app pins, monitor IDs, or local file paths.
use crate::config::{
    Animations, AtRest, Backing, Bar, Border, Calendar, Clock, Config, CursorCfg, CursorStyle, DateShows, Desks,
    DiskShows, Edge, Free, General, Glass, GpuShows, Hide, Island, Look, Marks, Meters, MotionSpeed, MotionStyle,
    Percentage, PillCfg, Previews, QuickCfg, Saving, Scrolling, Several, Shows, Status, Switcher, SwitcherAt,
    SwitcherDesktops, SwitcherSize, SwitcherStyle, Symbol, Theme, Tile, Week, Wheel,
};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub const VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShareProfile {
    pub version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub general: Option<ShareGeneral>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<Look>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bar: Option<ShareBar>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub switcher: Option<ShareSwitcher>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick: Option<QuickCfg>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ShareStatus>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pill: Option<SharePill>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cursor: Option<ShareCursor>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareGeneral {
    pub language: String,
    pub size: f32,
    pub clock: Clock,
    pub week: Week,
    pub calendar: Calendar,
    pub second_calendar: Calendar,
}
impl Default for ShareGeneral {
    fn default() -> Self {
        let g = General::default();
        Self {
            language: g.language,
            size: g.size,
            clock: g.clock,
            week: g.week,
            calendar: g.calendar,
            second_calendar: g.second_calendar,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareBar {
    pub edge: Edge,
    pub order: Vec<Island>,
    pub left: Vec<Island>,
    pub right: Vec<Island>,
    pub free: Vec<Free>,
    pub locked: bool,
    pub all_screens: bool,
    pub floating_panels: bool,
    pub hide: Hide,
    pub edge_glow: bool,
    pub line: bool,
    pub on_alert: bool,
    pub reserve_space: bool,
    pub distance: f32,
    pub backing: Backing,
    pub icon_size: f32,
    pub magnify: bool,
    pub growth: f32,
    pub hop: bool,
    pub round_icons: bool,
    pub recycle_bin: bool,
    pub middle_click_closes: bool,
    pub several: Several,
    pub wheel: Wheel,
    pub marks: Marks,
    pub recent: u8,
    pub titles: bool,
    pub labels: bool,
    pub jumps: bool,
    pub badges: bool,
    pub previews: Previews,
    pub peek: bool,
    pub meters: Meters,
    pub system_cpu: bool,
    pub system_memory: bool,
    pub system_disk: bool,
    pub system_gpu: bool,
    pub system_network: bool,
    pub disk: DiskShows,
    pub bits: bool,
    pub desktops: Desks,
    pub scrolling: Scrolling,
    pub gpu: GpuShows,
    pub tray_arrow: bool,
    pub gear: bool,
    pub gone: Vec<Island>,
}
impl Default for ShareBar {
    fn default() -> Self {
        Self::from_bar(&Bar::default())
    }
}
impl ShareBar {
    fn from_bar(b: &Bar) -> Self {
        Self {
            edge: b.edge,
            order: b.order.clone(),
            left: b.left.clone(),
            right: b.right.clone(),
            free: b.free.clone(),
            locked: b.locked,
            all_screens: b.all_screens,
            floating_panels: b.floating_panels,
            hide: b.hide,
            edge_glow: b.edge_glow,
            line: b.line,
            on_alert: b.on_alert,
            reserve_space: b.reserve_space,
            distance: b.distance,
            backing: b.backing,
            icon_size: b.icon_size,
            magnify: b.magnify,
            growth: b.growth,
            hop: b.hop,
            round_icons: b.round_icons,
            recycle_bin: b.recycle_bin,
            middle_click_closes: b.middle_click_closes,
            several: b.several,
            wheel: b.wheel,
            marks: b.marks,
            recent: b.recent,
            titles: b.titles,
            labels: b.labels,
            jumps: b.jumps,
            badges: b.badges,
            previews: b.previews,
            peek: b.peek,
            meters: b.meters,
            system_cpu: b.system_cpu,
            system_memory: b.system_memory,
            system_disk: b.system_disk,
            system_gpu: b.system_gpu,
            system_network: b.system_network,
            disk: b.disk,
            bits: b.bits,
            desktops: b.desktops,
            scrolling: b.scrolling,
            gpu: b.gpu,
            tray_arrow: b.tray_arrow,
            gear: b.gear,
            gone: b.gone.clone(),
        }
    }
    fn apply(&self, b: &mut Bar) {
        b.edge = self.edge;
        b.order = self.order.clone();
        b.left = self.left.clone();
        b.right = self.right.clone();
        b.free = self.free.iter().copied().filter(|f| f.at.is_finite() && (0.0..=1.0).contains(&f.at)).collect();
        b.locked = self.locked;
        b.all_screens = self.all_screens;
        b.floating_panels = self.floating_panels;
        b.hide = self.hide;
        b.edge_glow = self.edge_glow;
        b.line = self.line;
        b.on_alert = self.on_alert;
        b.reserve_space = self.reserve_space;
        b.distance = self.distance;
        b.backing = self.backing;
        b.icon_size = self.icon_size;
        b.magnify = self.magnify;
        b.growth = self.growth;
        b.hop = self.hop;
        b.round_icons = self.round_icons;
        b.recycle_bin = self.recycle_bin;
        b.middle_click_closes = self.middle_click_closes;
        b.several = self.several;
        b.wheel = self.wheel;
        b.marks = self.marks;
        b.recent = self.recent;
        b.titles = self.titles;
        b.labels = self.labels;
        b.jumps = self.jumps;
        b.badges = self.badges;
        b.previews = self.previews;
        b.peek = self.peek;
        b.meters = self.meters;
        b.system_cpu = self.system_cpu;
        b.system_memory = self.system_memory;
        b.system_disk = self.system_disk;
        b.system_gpu = self.system_gpu;
        b.system_network = self.system_network;
        b.disk = self.disk;
        b.bits = self.bits;
        b.desktops = self.desktops;
        b.scrolling = self.scrolling;
        b.gpu = self.gpu;
        b.tray_arrow = self.tray_arrow;
        b.gear = self.gear;
        b.gone = self.gone.clone();
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareSwitcher {
    pub place: SwitcherAt,
    pub style: SwitcherStyle,
    pub size: SwitcherSize,
    pub desktops: SwitcherDesktops,
    pub by_click: bool,
    pub this_screen: bool,
    pub same_app: bool,
    pub show_previews: bool,
    pub show_numbers: bool,
    pub show_minimized: bool,
    pub group_by_app: bool,
    pub instant: bool,
}
impl Default for ShareSwitcher {
    fn default() -> Self {
        let s = Switcher::default();
        Self::from_switcher(&s)
    }
}
impl ShareSwitcher {
    fn from_switcher(s: &Switcher) -> Self {
        Self {
            place: s.place,
            style: s.style,
            size: s.size,
            desktops: s.desktops,
            by_click: s.by_click,
            this_screen: s.this_screen,
            same_app: s.same_app,
            show_previews: s.show_previews,
            show_numbers: s.show_numbers,
            show_minimized: s.show_minimized,
            group_by_app: s.group_by_app,
            instant: s.instant,
        }
    }
    fn apply(&self, s: &mut Switcher) {
        s.place = self.place;
        s.style = self.style;
        s.size = self.size;
        s.desktops = self.desktops;
        s.by_click = self.by_click;
        s.this_screen = self.this_screen;
        s.same_app = self.same_app;
        s.show_previews = self.show_previews;
        s.show_numbers = self.show_numbers;
        s.show_minimized = self.show_minimized;
        s.group_by_app = self.group_by_app;
        s.instant = self.instant;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareStatus {
    pub seconds: bool,
    pub date: DateShows,
    pub two_lines: bool,
    pub calendar: bool,
    pub hidden: Vec<Symbol>,
    pub battery_percent: Percentage,
    pub devices: bool,
    pub battery_island: bool,
    pub keyboard: Shows,
    pub keyboard_pill: bool,
}
impl Default for ShareStatus {
    fn default() -> Self {
        Self::from_status(&Status::default())
    }
}
impl ShareStatus {
    fn from_status(s: &Status) -> Self {
        Self {
            seconds: s.seconds,
            date: s.date,
            two_lines: s.two_lines,
            calendar: s.calendar,
            hidden: s.hidden.clone(),
            battery_percent: s.battery_percent,
            devices: s.devices,
            battery_island: s.battery_island,
            keyboard: s.keyboard,
            keyboard_pill: s.keyboard_pill,
        }
    }
    fn apply(&self, s: &mut Status) {
        s.seconds = self.seconds;
        s.date = self.date;
        s.two_lines = self.two_lines;
        s.calendar = self.calendar;
        s.hidden = self.hidden.clone();
        s.battery_percent = self.battery_percent;
        s.devices = self.devices;
        s.battery_island = self.battery_island;
        s.keyboard = self.keyboard;
        s.keyboard_pill = self.keyboard_pill;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SharePill {
    pub at_rest: AtRest,
    pub brightness: bool,
    pub changes: bool,
    pub music: bool,
    pub keys: bool,
    pub progress: bool,
    pub player: bool,
}
impl Default for SharePill {
    fn default() -> Self {
        Self::from_pill(&PillCfg::default())
    }
}
impl SharePill {
    fn from_pill(p: &PillCfg) -> Self {
        Self {
            at_rest: p.at_rest,
            brightness: p.brightness,
            changes: p.changes,
            music: p.music,
            keys: p.keys,
            progress: p.progress,
            player: p.player,
        }
    }
    fn apply(&self, p: &mut PillCfg) {
        p.at_rest = self.at_rest;
        p.brightness = self.brightness;
        p.changes = self.changes;
        p.music = self.music;
        p.keys = self.keys;
        p.progress = self.progress;
        p.player = self.player;
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ShareCursor {
    pub style: CursorStyle,
    pub size: u32,
    pub color: String,
}
impl Default for ShareCursor {
    fn default() -> Self {
        Self::from_cursor(&CursorCfg::default())
    }
}
impl ShareCursor {
    fn from_cursor(c: &CursorCfg) -> Self {
        // Custom cursors point to a local .cur/.ani path, which is never shared.
        let style = if c.style == CursorStyle::Custom { CursorStyle::Default } else { c.style };
        Self { style, size: c.size, color: c.color.clone() }
    }
    fn apply(&self, c: &mut CursorCfg) {
        c.style = if self.style == CursorStyle::Custom { CursorStyle::Default } else { self.style };
        c.size = self.size.clamp(24, 64);
        c.color = self.color.clone();
    }
}

impl ShareProfile {
    pub fn from_config(cfg: &Config) -> Self {
        let mut look = cfg.look.clone();
        // Keep only non-empty safe values; sanitize types are already pure visual options.
        look.tint = look.tint.clamp(0.3, 0.95);
        look.shadows = look.shadows.clamp(0.0, 100.0);
        look.corners = look.corners.clamp(0.0, 100.0);
        Self {
            version: VERSION,
            general: Some(ShareGeneral {
                language: cfg.general.language.clone(),
                size: cfg.general.size,
                clock: cfg.general.clock,
                week: cfg.general.week,
                calendar: cfg.general.calendar,
                second_calendar: cfg.general.second_calendar,
            }),
            look: Some(look),
            bar: Some(ShareBar::from_bar(&cfg.bar)),
            switcher: Some(ShareSwitcher::from_switcher(&cfg.switcher)),
            quick: Some(cfg.quick.clone()),
            status: Some(ShareStatus::from_status(&cfg.status)),
            pill: Some(SharePill::from_pill(&cfg.pill)),
            cursor: Some(ShareCursor::from_cursor(&cfg.cursor)),
        }
    }

    pub fn to_toml(&self) -> Result<String, String> {
        let mut out = String::from("# Shareable Bar profile (no personal data, notes, IP, tokens or local paths)\n");
        let body = toml::to_string_pretty(self).map_err(|e| e.to_string())?;
        out.push_str(&body);
        Ok(out)
    }

    pub fn parse(raw: &str) -> Result<Self, String> {
        let p: ShareProfile = toml::from_str(raw).map_err(|e| format!("Invalid profile file: {e}"))?;
        if p.version != VERSION {
            return Err(format!("Unsupported profile version: {}", p.version));
        }
        Ok(p)
    }

    pub fn sections(&self) -> Vec<&'static str> {
        let mut v = Vec::new();
        if self.general.is_some() { v.push("general"); }
        if self.look.is_some() { v.push("look"); }
        if self.bar.is_some() { v.push("bar"); }
        if self.switcher.is_some() { v.push("switcher"); }
        if self.quick.is_some() { v.push("quick"); }
        if self.status.is_some() { v.push("status"); }
        if self.pill.is_some() { v.push("pill"); }
        if self.cursor.is_some() { v.push("cursor"); }
        v
    }

    /// Merges ONLY whitelisted visual/layout settings onto `base`.
    /// All personal and local fields in `base` remain completely untouched.
    pub fn apply_to(&self, base: &Config) -> Config {
        let mut out = base.clone();
        if let Some(g) = &self.general {
            out.general.language = g.language.clone();
            out.general.size = g.size;
            out.general.clock = g.clock;
            out.general.week = g.week;
            out.general.calendar = g.calendar;
            out.general.second_calendar = g.second_calendar;
        }
        if let Some(l) = &self.look {
            out.look = l.clone();
        }
        if let Some(b) = &self.bar {
            b.apply(&mut out.bar);
        }
        if let Some(sw) = &self.switcher {
            sw.apply(&mut out.switcher);
        }
        if let Some(q) = &self.quick {
            out.quick = q.clone();
        }
        if let Some(s) = &self.status {
            s.apply(&mut out.status);
        }
        if let Some(p) = &self.pill {
            p.apply(&mut out.pill);
        }
        if let Some(c) = &self.cursor {
            c.apply(&mut out.cursor);
        }
        out.repair();
        out
    }
}

/// Export `cfg` into a safe, shareable TOML string.
pub fn export(cfg: &Config) -> Result<String, String> {
    ShareProfile::from_config(cfg).to_toml()
}

/// Parse a shareable profile and apply only its whitelisted fields onto `base`.
pub fn import(raw: &str, base: &Config) -> Result<Config, String> {
    let profile = ShareProfile::parse(raw)?;
    Ok(profile.apply_to(base))
}

/// Back up an existing `config.toml` to `config.before-import.toml` beside it.
pub fn backup_config(config_path: &Path) -> std::io::Result<Option<std::path::PathBuf>> {
    if !config_path.is_file() {
        return Ok(None);
    }
    let backup = config_path.with_file_name("config.before-import.toml");
    let tmp = config_path.with_file_name("config.before-import.toml.tmp");
    std::fs::copy(config_path, &tmp)?;
    std::fs::rename(&tmp, &backup)?;
    Ok(Some(backup))
}

// Re-export check helper to keep unused import lint clean across targets.
#[allow(dead_code)]
fn _types_ok(
    _a: (Animations, Border, Glass, MotionSpeed, MotionStyle, Saving, Theme, Tile),
) {
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dirty_config() -> Config {
        let mut c = Config::default();
        // Personal / secret / local fields that must NEVER leak
        c.general.name = "ThomasSecretName".into();
        c.phone.enabled = true;
        c.phone.bind = "100.64.12.34".into();
        c.phone.port = 39999;
        c.phone.token = "SUPER_SECRET_IPHONE_TOKEN_12345".into();
        c.feeds.github = "secret-gh-user".into();
        c.feeds.calendars = vec!["https://private.example/cal?key=TOPSECRET".into()];
        c.weather.town = Some(crate::feeds::Town {
            name: "ParisSecretCity".into(),
            region: "75001".into(),
            lat: 48.85,
            lon: 2.35,
        });
        c.tools.file_manager = r"C:\Users\secret\my-explorer.exe".into();
        c.cursor.style = CursorStyle::Custom;
        c.cursor.file = r"C:\Users\secret\custom.cur".into();
        c.bar.icons.insert("app".into(), r"C:\Users\secret\icon.png".into());
        c.bar.pins = Some(vec!["SecretPinnedApp".into()]);
        c.bar.adapter = "eth-secret-guid".into();
        c.bar.card = "RTX-SECRET-NAME".into();
        c.bar.drive = "Z".into();
        c.status.hub_off = vec!["bt-serial-9876".into()];
        c.pill.words = "Private greeting note".into();
        c.pill.quiet = vec!["PrivatePlayer".into()];
        c.alerts.muted = vec!["PrivateMutedApp".into()];

        // Safe visual/layout fields that SHOULD be shared
        c.general.language = "fr".into();
        c.general.size = 112.0;
        c.look.theme = Theme::Dark;
        c.look.accent = "#7aa2f7".into();
        c.look.corners = 75.0;
        c.bar.icon_size = 42.0;
        c.bar.free = vec![Free { island: Island::Status, at: 0.85 }];
        c.status.seconds = true;
        c.pill.music = false;
        c.cursor.size = 40;
        c.cursor.color = "#f97316".into();
        c
    }

    #[test]
    fn export_never_leaks_personal_or_secret_data() {
        let exported = export(&dirty_config()).unwrap();
        for forbidden in [
            "ThomasSecretName",
            "100.64.12.34",
            "39999",
            "SUPER_SECRET_IPHONE_TOKEN_12345",
            "secret-gh-user",
            "TOPSECRET",
            "private.example",
            "ParisSecretCity",
            "my-explorer.exe",
            "custom.cur",
            "icon.png",
            "SecretPinnedApp",
            "eth-secret-guid",
            "RTX-SECRET-NAME",
            "bt-serial-9876",
            "Private greeting note",
            "PrivatePlayer",
            "PrivateMutedApp",
            "[phone]",
            "[feeds]",
            "[weather]",
            "[tools]",
            "[ai]",
        ] {
            assert!(!exported.contains(forbidden), "leaked forbidden string: {forbidden}");
        }
        assert!(exported.contains("version = 1"));
        assert!(exported.contains("#7aa2f7"));
        assert!(exported.contains("fr"));
    }

    #[test]
    fn import_merges_visuals_and_keeps_receiver_private_data() {
        let sender = dirty_config();
        let exported = export(&sender).unwrap();

        let mut receiver = Config::default();
        receiver.general.name = "Alice".into();
        receiver.phone.token = "ALICE_TOKEN".into();
        receiver.phone.bind = "127.0.0.1".into();
        receiver.feeds.calendars = vec!["https://alice.example/cal".into()];
        receiver.bar.pins = Some(vec!["AliceApp".into()]);
        receiver.cursor.file = r"C:\Alice\keep.cur".into();
        receiver.status.hub_off = vec!["alice-bt".into()];

        let merged = import(&exported, &receiver).unwrap();

        // Shared fields applied
        assert_eq!(merged.general.language, "fr");
        assert_eq!(merged.general.size, 112.0);
        assert_eq!(merged.look.accent, "#7aa2f7");
        assert_eq!(merged.look.corners, 75.0);
        assert_eq!(merged.bar.icon_size, Bar::ICON_SIZE_MAX);
        assert_eq!(merged.bar.free, vec![Free { island: Island::Status, at: 0.85 }]);
        assert!(merged.status.seconds);
        assert!(!merged.pill.music);
        assert_eq!(merged.cursor.style, CursorStyle::Default); // Custom downgraded safely
        assert_eq!(merged.cursor.size, 40);
        assert_eq!(merged.cursor.color, "#f97316");

        // Receiver private/local fields untouched
        assert_eq!(merged.general.name, "Alice");
        assert_eq!(merged.phone.token, "ALICE_TOKEN");
        assert_eq!(merged.phone.bind, "127.0.0.1");
        assert_eq!(merged.feeds.calendars, vec!["https://alice.example/cal".to_string()]);
        assert_eq!(merged.bar.pins, Some(vec!["AliceApp".to_string()]));
        assert_eq!(merged.cursor.file, r"C:\Alice\keep.cur");
        assert_eq!(merged.status.hub_off, vec!["alice-bt".to_string()]);
    }

    #[test]
    fn import_ignores_injected_secret_sections_and_rejects_bad_version() {
        let mut base = Config::default();
        base.phone.token = "KEEP_ME".into();
        base.general.name = "KeepName".into();
        let injected = r#"
version = 1
[general]
language = "en"
name = "EvilName"
[phone]
token = "EVIL_TOKEN"
bind = "0.0.0.0"
[feeds]
github = "evil"
[cursor]
style = "custom"
file = "C:\\evil.cur"
"#;
        let out = import(injected, &base).unwrap();
        assert_eq!(out.general.language, "en");
        assert_eq!(out.general.name, "KeepName");
        assert_eq!(out.phone.token, "KEEP_ME");
        assert_eq!(out.feeds.github, "");
        assert_eq!(out.cursor.style, CursorStyle::Default);
        assert_eq!(out.cursor.file, "");

        assert!(import("version = 99\n", &base).is_err());
        assert!(import("not valid toml {{{", &base).is_err());

        let bad_floats = "version = 1\n[bar]\ndistance = nan\nicon_size = inf\ngrowth = -5.0\n";
        let repaired = import(bad_floats, &base).unwrap();
        assert!(repaired.bar.distance.is_finite() && repaired.bar.icon_size.is_finite() && repaired.bar.growth.is_finite());
        assert_eq!(repaired.bar.growth, Bar::GROWTH_MIN);
    }

    #[test]
    fn backup_config_copies_existing_file() {
        let dir = std::env::temp_dir().join(format!("bar-share-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = dir.join("config.toml");
        std::fs::write(&cfg, "hello = 1\n").unwrap();
        let bk = backup_config(&cfg).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&bk).unwrap(), "hello = 1\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
