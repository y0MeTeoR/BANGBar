//! What is seen of `transfers`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::List;
use crate::features::{Deed, Input, Panel};
use crate::state::*;
use crate::transfers::Do;
use crate::ui::*;
use bar_core::i18n::{plural, tr};
use bar_core::rect;
use bar_core::transfers::{shorten_middle, Source, State as TrState, Transfer};
use bar_platform::transfers::QbitError;
use std::rc::Rc;

const W: f32 = 380.0;
const PAD: f32 = 16.0;
const HEAD: f32 = 34.0;
const ROW_BAR: f32 = 66.0;
const ROW_PLAIN: f32 = 58.0;
const GAP: f32 = 8.0;
const EMPTY_H: f32 = 120.0;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["transfers.on", "transfers.folders", "transfers.records", "transfers.steam", "transfers.qbit", "transfers.qbit_port"];
#[cfg(test)]
pub const STAYS: &[&str] = &["transfers.extra"];

pub fn section(l: &mut List) {
    let st = l.ui.st;
    let cfg = &st.cfg.transfers;
    let m = &st.more.transfers;
    l.section(tr("Downloads in progress"));
    l.toggle(tr("Show downloads in progress"), tr("Shows active downloads in the pill and in a card"), cfg.on, |c| c.transfers.on ^= true);
    if !cfg.on {
        return;
    }
    l.toggle(tr("Follow the Downloads folder"), tr("Detects partial files without guessing a percentage"), cfg.folders, |c| c.transfers.folders ^= true);
    l.toggle(tr("Read browser download records"), tr("Reads names and sizes in place, read-only, without URLs. Hides names missing from records"), cfg.records, |c| c.transfers.records ^= true);
    l.toggle("Steam", tr("Shows active game installs and updates across Steam libraries"), cfg.steam, |c| c.transfers.steam ^= true);
    l.toggle("qBittorrent", tr("Uses the local web API (5.2 or newer). Without it, only .!qB partial files are visible"), cfg.qbit, |c| c.transfers.qbit ^= true);
    if cfg.qbit {
        let ports: Vec<_> = [("8080", 8080u16), ("8081", 8081), ("8090", 8090), ("9090", 9090)]
            .into_iter()
            .map(|(s, p)| (s, cfg.qbit_port == p, Rc::new(move |c: &mut bar_core::config::Config| c.transfers.qbit_port = p) as Change))
            .collect();
        let port_sub = if let Some(err) = m.qbit_error {
            match err {
                QbitError::WrongProgram => tr("Another program is using this port; key was not sent"),
                QbitError::Unauthorized => tr("API key refused by qBittorrent"),
                QbitError::Unreachable => tr("qBittorrent web API is not reachable"),
                QbitError::BadPort => tr("Invalid port"),
            }
        } else {
            tr("Local port of the qBittorrent web interface (127.0.0.1 only)")
        };
        l.pick(tr("qBittorrent port"), port_sub, &ports);
        let key_sub = if m.key_error {
            tr("Invalid API key")
        } else if m.has_key && m.key_memory_only {
            tr("Kept in memory only (Windows vault unavailable here)")
        } else if m.has_key {
            tr("Sealed with the Windows vault")
        } else {
            tr("Stored outside config.toml, sealed with Windows")
        };
        l.field(tr("qBittorrent API key"), key_sub, Field::Feature(Input::TransferKey), if m.has_key { "••••••••" } else { tr("API key") });
        if !st.draft(Field::Feature(Input::TransferKey)).trim().is_empty() {
            l.button(tr("Save API key"), "", tr("Save"), Act::Feature(Deed::Transfers(Do::SaveKey)));
        } else if m.has_key {
            l.button(tr("Forget API key"), "", tr("Remove"), Act::Feature(Deed::Transfers(Do::ForgetKey)));
        }
    }
    for (i, dir) in cfg.extra.iter().enumerate() {
        l.button(dir, tr("Extra watched folder"), tr("Remove"), Act::Feature(Deed::Transfers(Do::RemoveExtra(i))));
    }
    l.button(tr("Other folders"), tr("Watch extra folders for partial downloads"), tr("Add folder"), Act::Feature(Deed::Transfers(Do::AddExtra)));
}

/// What the search finds.
pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    if !st.cfg.transfers.on {
        return vec![];
    }
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return vec![];
    }
    let title = tr("Downloads in progress");
    if title.to_lowercase().contains(&q) || tr("Downloads").to_lowercase().contains(&q) {
        vec![Hit {
            title: title.into(),
            sub: plural(st.more.transfers.list.len() as u64, "download", "downloads"),
            icon: IconRef::Glyph(g::DOWNLOAD),
            act: Act::Open(What::Feature(Panel::Transfers)),
            kind: tr("Downloads"),
            more: vec![],
            score: 40,
        }]
    } else {
        vec![]
    }
}

fn row_height(t: &Transfer) -> f32 {
    if t.percent.is_some() {
        ROW_BAR
    } else {
        ROW_PLAIN
    }
}

fn content_height(list: &[Transfer]) -> f32 {
    if list.is_empty() {
        EMPTY_H
    } else {
        list.iter().map(row_height).sum::<f32>() + (list.len().saturating_sub(1) as f32) * GAP
    }
}

pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let chrome = PAD * 2.0 + HEAD + 12.0;
    let room = (crate::layout::room(st, ctx) - chrome).max(ROW_BAR * 1.5);
    let body = content_height(&st.more.transfers.list).min(room);
    (W, chrome + body)
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(HEAD);
    ui.icon_button(head.cut_right(32.0).center(30.0, 30.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Alerts)));
    ui.p.icon(g::DOWNLOAD, head.cut_left(22.0), 16.0, c.accent);
    head.cut_left(8.0);
    let list = &st.more.transfers.list;
    ui.text(tr("Downloads in progress"), head, 15.5, 600, c.text);
    a.cut_top(12.0);
    if list.is_empty() {
        ui.empty(a, g::DOWNLOAD, tr("No active downloads"), tr("Active downloads appear here"));
        return;
    }
    ui.out.body = Some((a, content_height(list)));
}

/// The scrolled part, if `draw` declared one.
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let list = &st.more.transfers.list;
    let shared = st.more.transfers.shared;
    let mut a = ui.p.area();
    for (i, t) in list.iter().enumerate() {
        if i > 0 {
            a.cut_top(GAP);
        }
        let h = row_height(t);
        let r = a.cut_top(h);
        if !ui.p.sees(r) {
            continue;
        }
        ui.plate(r, 12.0, c.card);
        let mut q = r.inset(12.0, 10.0);

        // Right-hand "Show in folder" button (never launches an executable).
        let target = t.path.clone().or_else(|| t.folder.clone());
        if let Some(dest) = target.filter(|_| t.source != Source::Icon) {
            let btn = q.cut_right(32.0).center(30.0, 30.0);
            ui.icon_button(btn, g::FOLDER, tr("Show in folder"), Act::Reveal(dest));
            q.cut_right(6.0);
        }

        let glyph = match t.state {
            TrState::Paused => g::PAUSE,
            TrState::Stalled | TrState::Failed => g::INFO,
            TrState::Going => g::DOWNLOAD,
        };
        let glyph_col = match t.state {
            TrState::Failed => c.bad,
            TrState::Stalled => c.warn,
            TrState::Paused => c.dim,
            TrState::Going => c.accent,
        };
        ui.p.icon(glyph, q.cut_left(22.0).center(20.0, 20.0), 15.0, glyph_col);
        q.cut_left(10.0);

        let mut top = q.cut_top(20.0);
        let name = card_name(t, shared);
        let src_tag = match t.source {
            Source::Icon => "",
            Source::Steam => "Steam",
            Source::Qbit => "qBittorrent",
            s => tr(s.label()),
        };
        if !src_tag.is_empty() {
            let sw = ui.p.measure(src_tag, 11.5, 400) + 4.0;
            ui.right(src_tag, top.cut_right(sw), 11.5, 400, c.faint);
            top.cut_right(8.0);
        }
        ui.text(&name, top, 13.0, 600, c.text);

        if let Some(pct) = t.percent {
            q.cut_top(5.0);
            let bar = q.cut_top(4.0);
            ui.p.fill(bar, 2.0, c.track);
            let fill_w = (bar.w * (pct as f32 / 100.0)).max(if pct > 0 { 3.0 } else { 0.0 });
            if fill_w > 0.0 {
                ui.p.fill(ui.fixed(rect(bar.x, bar.y, fill_w, bar.h), bar), 2.0, glyph_col);
            }
            q.cut_top(5.0);
        } else {
            q.cut_top(4.0);
        }

        let meta = card_meta(t);
        ui.text(&meta, q.cut_top(16.0), 11.5, 400, c.dim);
    }
}

fn card_name(t: &Transfer, shared: bool) -> String {
    if t.source == Source::Icon {
        let browser = t.name.as_deref().unwrap_or_else(|| tr("Browser"));
        return if t.count > 1 { format!("{browser} · {}", tr("total")) } else { browser.to_string() };
    }
    if shared {
        return tr("Download").to_string();
    }
    match &t.name {
        Some(n) if !n.trim().is_empty() => shorten_middle(n, 36),
        _ => tr("Download").to_string(),
    }
}

fn card_meta(t: &Transfer) -> String {
    let mut parts = vec![];
    match (t.done, t.total) {
        (Some(d), Some(tot)) => parts.push(format!("{} / {}", bytes(d), bytes(tot))),
        (Some(d), None) => parts.push(bytes(d)),
        (None, Some(tot)) => parts.push(bytes(tot)),
        _ => {}
    }
    if let Some(pct) = t.percent {
        parts.push(bar_core::i18n::percent(pct));
    }
    match t.state {
        TrState::Paused => parts.push(tr("Paused").to_string()),
        TrState::Stalled => parts.push(tr("Stalled").to_string()),
        TrState::Failed => parts.push(tr("Failed").to_string()),
        TrState::Going => {
            if let Some(sp) = t.speed.filter(|&s| s > 0) {
                parts.push(format!("{}/{}", bytes(sp), tr("s")));
            }
            if let Some(secs) = t.left {
                parts.push(format_eta(secs));
            }
        }
    }
    parts.join(" · ")
}

fn format_eta(secs: u64) -> String {
    if secs < 60 {
        format!("{} {}", secs.max(1), tr("s"))
    } else if secs < 3600 {
        format!("{} {}", secs.div_ceil(60), tr("min"))
    } else {
        let h = secs / 3600;
        let m = (secs % 3600).div_ceil(60);
        if m == 0 {
            format!("{h} {}", tr("h"))
        } else {
            format!("{h} {} {m} {}", tr("h"), tr("min"))
        }
    }
}

/// Whether it has something for the pill while nothing has just happened.
pub fn in_pill(st: &State) -> bool {
    st.cfg.transfers.on && !st.more.transfers.list.is_empty()
}

/// What the pill says aloud, and what a click on it does.
pub fn pill_act(st: &State) -> (String, Act) {
    let text = pill_text(st);
    (text, Act::Toggle(What::Feature(Panel::Transfers)))
}

fn pill_text(st: &State) -> String {
    let list = &st.more.transfers.list;
    let shared = st.more.transfers.shared;
    if list.len() == 1 {
        let t = &list[0];
        let mut parts = vec![];
        if t.source == Source::Icon {
            parts.push(t.name.clone().unwrap_or_else(|| tr("Browser").to_string()));
        } else if t.confirmed && !shared {
            if let Some(n) = &t.name {
                parts.push(shorten_middle(n, 22));
            } else {
                parts.push(tr("Download").to_string());
            }
        } else if let Some(d) = t.done.filter(|_| t.percent.is_none()) {
            parts.push(bytes(d));
        } else {
            parts.push(tr("Download").to_string());
        }
        if let Some(pct) = t.percent {
            parts.push(bar_core::i18n::together(bar_core::i18n::percent(pct)));
            if let Some(secs) = t.left.filter(|_| t.state == TrState::Going) {
                parts.push(format_eta(secs));
            }
        } else if let Some(sp) = t.speed.filter(|&s| s > 0 && t.state == TrState::Going) {
            parts.push(bar_core::i18n::together(format!("{}/{}", bytes(sp), tr("s"))));
        }
        parts.join(" · ")
    } else {
        let total_speed: u64 = list.iter().filter(|t| t.state == TrState::Going).filter_map(|t| t.speed).sum();
        let count = plural(list.len() as u64, "download", "downloads");
        if total_speed > 0 {
            format!("{count} · {}/{}", bytes(total_speed), tr("s"))
        } else {
            count
        }
    }
}

/// In the pill of a bar that lies.
pub fn pill(f: &mut Flow, st: &State) {
    let c = f.c;
    let text = pill_text(st);
    f.gap(13.0);
    f.icon(g::DOWNLOAD, 14.0, c.accent);
    f.gap(8.0);
    let show_bar = st.more.transfers.list.len() == 1;
    let pct = show_bar.then(|| st.more.transfers.list[0].percent).flatten();
    if let Some(p) = pct {
        f.text(&text, 12.5, 600, c.text);
        f.gap(8.0);
        f.add(38.0, |ui, r| {
            let b = r.center(38.0, 4.0);
            ui.p.fill(b, 2.0, c.track);
            let fw = (b.w * (p as f32 / 100.0)).max(if p > 0 { 2.0 } else { 0.0 });
            if fw > 0.0 {
                ui.p.fill(ui.fixed(rect(b.x, b.y, fw, b.h), b), 2.0, c.accent);
            }
        });
    } else {
        f.text(&text, 12.5, 600, c.text);
    }
    f.gap(14.0);
}

/// On an upright bar.
pub fn pill_upright(f: &mut Flow, st: &State) {
    let c = f.c;
    let list = &st.more.transfers.list;
    f.gap(9.0);
    f.icon(g::DOWNLOAD, 15.0, c.accent);
    f.gap(3.0);
    let label = if list.len() == 1 { list[0].percent.map_or_else(|| "1".to_string(), bar_core::i18n::percent) } else { list.len().to_string() };
    f.text(&label, 12.5, 600, c.text);
    f.gap(8.0);
}

fn sample_list() -> Vec<Transfer> {
    vec![
        Transfer {
            key: "rec:1".into(),
            source: Source::Chromium,
            name: Some("setup-installer-v2.4.exe".into()),
            done: Some(420_000_000),
            total: Some(1_000_000_000),
            percent: Some(42),
            speed: Some(4_200_000),
            left: Some(138),
            folder: Some(r"C:\Users\Demo\Downloads".into()),
            path: Some(r"C:\Users\Demo\Downloads\setup-installer-v2.4.exe.crdownload".into()),
            state: TrState::Going,
            confirmed: true,
            count: 1,
        },
        Transfer {
            key: "dir:2".into(),
            source: Source::Folder,
            name: Some("archive-without-total.tar.gz".into()),
            done: Some(230_686_720),
            total: None,
            percent: None,
            speed: Some(4_194_304),
            left: None,
            folder: Some(r"C:\Users\Demo\Downloads".into()),
            path: Some(r"C:\Users\Demo\Downloads\archive-without-total.tar.gz.part".into()),
            state: TrState::Going,
            confirmed: false,
            count: 1,
        },
        Transfer {
            key: "steam:570".into(),
            source: Source::Steam,
            name: Some("Example Game Update".into()),
            done: Some(1_200_000_000),
            total: Some(3_000_000_000),
            percent: Some(40),
            speed: None,
            left: None,
            folder: None,
            path: None,
            state: TrState::Paused,
            confirmed: true,
            count: 1,
        },
        Transfer {
            key: "qbit:abc".into(),
            source: Source::Qbit,
            name: Some("linux-live-amd64.iso".into()),
            done: Some(2_400_000_000),
            total: Some(4_000_000_000),
            percent: Some(60),
            speed: Some(8_500_000),
            left: Some(188),
            folder: Some(r"D:\Downloads".into()),
            path: None,
            state: TrState::Going,
            confirmed: true,
            count: 1,
        },
        Transfer {
            key: "icon:Chrome".into(),
            source: Source::Icon,
            name: Some("Chrome".into()),
            done: None,
            total: None,
            percent: Some(68),
            speed: None,
            left: None,
            folder: None,
            path: None,
            state: TrState::Going,
            confirmed: true,
            count: 2,
        },
    ]
}

/// An example for `--render`.
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    let clear_pill = |st: &mut State| {
        st.code = None;
        st.toast = None;
        st.shot = None;
        st.timer = None;
        st.track = None;
        st.events.clear();
        st.own.clear();
        st.agents = None;
        st.volume_until = None;
        st.keyboard_until = None;
        st.light = None;
        st.hint = None;
    };
    match name {
        "transfers" => {
            st.cfg.transfers.on = true;
            st.more.transfers.list = sample_list();
            Some(What::Feature(Panel::Transfers))
        }
        "transfers-pill" => {
            clear_pill(st);
            st.cfg.transfers.on = true;
            st.more.transfers.list = vec![sample_list().remove(0)];
            Some(What::Island(bar_core::config::Island::Pill))
        }
        "transfers-pill-unknown" => {
            clear_pill(st);
            st.cfg.transfers.on = true;
            st.more.transfers.list = vec![sample_list().remove(1)];
            Some(What::Island(bar_core::config::Island::Pill))
        }
        "transfers-settings" => {
            st.cfg.transfers.on = true;
            st.cfg.transfers.qbit = true;
            st.more.transfers.has_key = true;
            st.more.transfers.qbit_error = Some(QbitError::WrongProgram);
            Some(What::Settings(Page::Alerts))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::state;

    #[test]
    fn pill_hides_name_when_unconfirmed_or_shared() {
        let mut st = state();
        st.cfg.transfers.on = true;
        let mut unconf = sample_list().remove(1);
        unconf.confirmed = false;
        st.more.transfers.list = vec![unconf];
        let text = pill_text(&st);
        assert!(!text.contains("archive-without-total"), "unconfirmed name must stay out of pill: {text}");
        assert!(!text.contains('%'), "unknown total must not show percent: {text}");

        let mut conf = sample_list().remove(0);
        conf.confirmed = true;
        st.more.transfers.list = vec![conf];
        st.more.transfers.shared = true;
        let text = pill_text(&st);
        assert!(!text.contains("setup-installer"), "shared screen must hide filename: {text}");
    }

    #[test]
    fn pill_upright_never_invents_percent() {
        let st = state();
        assert!(!in_pill(&st));
        let mut t = sample_list().remove(1);
        t.percent = None;
        assert!(card_meta(&t).contains("220") && !card_meta(&t).contains('%'));
    }
}
