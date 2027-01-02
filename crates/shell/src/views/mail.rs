//! What is seen of `mail`. Where it is called from: `views/features.rs`.
use super::bar::Flow;
use super::settings::List;
use crate::features::{Deed, Input, Panel};
use crate::mail::{self, AddError, Do};
use crate::state::*;
use crate::ui::*;
use bar_core::date::minutes;
use bar_core::i18n::tr;
use bar_core::mail::{self as core_mail, Account, Kind as MailKind, Mail, Tls, Trouble};
use bar_platform::mail::Now;
use std::time::Instant;

/// The settings that start over with their page, and those that people have put together themselves.
pub const KEYS: &[&str] = &["mail.on", "mail.tell", "mail.words", "mail.in_pill", "mail.every"];
#[cfg(test)]
pub const STAYS: &[&str] = &["mail.accounts"];

const PANEL_W: f32 = 420.0;
const PANEL_MAX_H: f32 = 540.0;

fn act(d: Do) -> Act {
    Act::Feature(Deed::Mail(d))
}

pub fn section(l: &mut List) {
    let cfg = &l.ui.st.cfg.mail;
    l.section(tr("Mail"));
    l.switch(tr("Show my mail"), tr("Checks your inbox over IMAP with an app password"), cfg.on, act(Do::Toggle));
    if !cfg.on {
        return;
    }
    l.switch(tr("Announce new mail"), tr("Your browser or mail app may also notify you"), cfg.tell, act(Do::ToggleTell));
    l.switch(tr("Show subject and preview in announcements"), tr("Always hidden while sharing the screen"), cfg.words, act(Do::ToggleWords));
    l.switch(tr("Unread count in pill at rest"), tr("Shows only the number, never names or subjects"), cfg.in_pill, act(Do::ToggleInPill));
    let cur = cfg.every;
    let items: Vec<(String, bool, Act)> = [5u32, 10, 15, 30, 60].into_iter().map(|m| (format!("{m} {}", tr("min")), cur == m, act(Do::SetEvery(m)))).collect();
    l.choose(tr("Check every"), tr("Used when the server does not send live updates"), &items);

    if l.ui.st.more.mail.memory_only {
        l.note(tr("Windows vault is unavailable here: passwords are kept in memory only."));
    }
    l.note(tr("IMAP with an app password only. Outlook.com/Hotmail, OAuth and Proton Bridge are not included in this version."));

    let accounts = cfg.accounts.clone();
    // Whoever has found the account or the button by searching gets the form that it opens.
    let mut found = false;
    for a in &accounts {
        let status = l.ui.st.more.mail.status(&a.id);
        let sub = match status.and_then(|s| s.trouble) {
            Some(t) => mail::trouble_text(t).to_string(),
            None => {
                let unread = status.map_or(0, |s| s.unread);
                format!("{} · {}", a.kind.name(), tr("{} unread").replace("{}", &unread.to_string()))
            }
        };
        found |= l.ui.st.more.mail.add_for.as_ref() == Some(&a.id) && l.wanted(&a.address, &sub);
        if status.and_then(|s| s.trouble).is_some_and(|t| t.auth_failed() || t == Trouble::Vault) {
            l.button(&a.address, &sub, tr("Password…"), act(Do::EditPassword(a.id.clone())));
        } else {
            l.button(&a.address, &sub, tr("Remove"), act(Do::Forget(a.id.clone())));
        }
    }

    let (title, sub) = (tr("Add a mail account"), tr("Nothing is saved until the connection succeeds"));
    if !l.ui.st.more.mail.add_open {
        l.button(title, sub, tr("Add account"), act(Do::OpenAdd));
    } else if found || l.wanted(title, sub) {
        l.together(form);
    } else {
        form(l);
    }
}

fn form(l: &mut List) {
    let m = &l.ui.st.more.mail;
    let kind = m.add_kind;
    let kind_items: Vec<(String, bool, Act)> = MailKind::OFFERED.into_iter().map(|k| (k.name().to_string(), k == kind, act(Do::PickKind(k)))).collect();
    l.choose(tr("Provider"), tr("Outlook.com/Hotmail and Proton are not offered here"), &kind_items);

    if let Some(url) = core_mail::help_page(kind) {
        let _ = url;
        l.button(tr("App password"), tr("Create a dedicated app password on the provider's site"), tr("How to get one"), act(Do::Help(kind)));
    }

    l.field(tr("Email address"), "", Field::Feature(Input::MailAddress), "name@example.com");
    let typed_addr = l.ui.st.draft(Field::Feature(Input::MailAddress));
    let not_offered = mail::not_offered(typed_addr);
    // Once it was tried, this is said next to the button instead.
    if let Some(why) = not_offered.filter(|_| m.add_error != Some(AddError::NotOffered)) {
        l.alert(why);
    }

    if kind == MailKind::Other {
        l.field(tr("IMAP server"), tr("Certificate must be trusted by Windows"), Field::Feature(Input::MailHost), "imap.example.com");
        l.field(tr("Username"), tr("Defaults to your email address"), Field::Feature(Input::MailUser), "name@example.com");
        let tls_items = [("TLS 993".to_string(), m.add_tls == Tls::Direct, act(Do::ToggleTls)), ("STARTTLS 143".to_string(), m.add_tls == Tls::Start, act(Do::ToggleTls))];
        l.choose(tr("Encryption"), tr("TLS 1.2 or 1.3 required"), &tls_items);
    }

    l.field(tr("App password"), tr("Never stored in clear text"), Field::Feature(Input::MailPassword), "•••• •••• •••• ••••");

    match &m.add_error {
        Some(AddError::NotOffered) => not_offered.into_iter().for_each(|why| l.alert(why)),
        Some(AddError::Missing(fields)) => l.alert(&tr("Missing: {}").replace("{}", &fields.iter().map(|f| field_name(*f)).collect::<Vec<_>>().join(", "))),
        Some(AddError::Wrong(f)) => l.alert(&tr("Not valid: {}").replace("{}", field_name(*f))),
        Some(AddError::Server(t)) => l.alert(mail::trouble_text(*t)),
        Some(AddError::Limit) => l.alert(tr("Maximum of 8 mail accounts already reached. Remove an account before adding another.")),
        None => {}
    }
    let test_label = if m.trying { tr("Testing…") } else { tr("Test and add") };
    l.button(tr("Check connection"), tr("Connects with TLS, reads inbox status, then logs out"), test_label, act(Do::TryAdd));
    l.button("", "", tr("Cancel"), act(Do::CloseAdd));
}

fn field_name(f: Input) -> &'static str {
    match f {
        Input::MailHost => tr("IMAP server"),
        Input::MailUser => tr("Username"),
        Input::MailPassword => tr("App password"),
        _ => tr("Email address"),
    }
}

/// What the search finds.
pub fn hits(st: &State, query: &str) -> Vec<Hit> {
    if !st.cfg.mail.on {
        return vec![];
    }
    let q = query.trim().to_lowercase();
    if q.is_empty() || !("mail".contains(&q) || tr("Mail").to_lowercase().contains(&q)) {
        return vec![];
    }
    let unread = st.more.mail.total_unread();
    vec![Hit {
        title: tr("Mail").into(),
        sub: tr("{} unread").replace("{}", &unread.to_string()),
        icon: IconRef::Glyph(mail::glyph()),
        act: Act::Open(What::Feature(Panel::Mail)),
        kind: tr("Mail"),
        more: vec![],
        score: 70,
    }]
}

pub fn size(st: &State, _ctx: Ctx) -> (f32, f32) {
    let mut h: f32 = 64.0;
    if st.more.mail.undo.as_ref().is_some_and(|u| u.until > Instant::now()) {
        h += 42.0;
    }
    if !st.cfg.mail.on || st.cfg.mail.accounts.is_empty() {
        return (PANEL_W, (h + 120.0).min(PANEL_MAX_H));
    }
    for acc in &st.cfg.mail.accounts {
        h += 38.0;
        let st_acc = st.more.mail.status(&acc.id);
        if let Some(s) = st_acc {
            if s.trouble.is_some() {
                h += 52.0;
            }
            if s.list.is_empty() {
                h += 34.0;
            } else {
                h += s.list.len().min(20) as f32 * 96.0;
            }
        } else {
            h += 34.0;
        }
    }
    (PANEL_W, h.clamp(180.0, PANEL_MAX_H))
}

pub fn draw(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area().inset(14.0, 12.0);
    let mut head = a.cut_top(34.0);
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::SETTINGS, tr("Settings"), act(Do::Settings));
    ui.icon_button(head.cut_right(30.0).center(28.0, 28.0), g::REFRESH, tr("Check now"), act(Do::LookNow(String::new())));
    ui.p.icon(mail::glyph(), head.cut_left(22.0).center(18.0, 18.0), 16.0, c.accent);
    head.cut_left(8.0);
    let unread = st.more.mail.total_unread();
    let title = if unread > 0 { format!("{} · {unread}", tr("Mail")) } else { tr("Mail").into() };
    ui.text(&title, head, 15.0, 600, c.text);

    if st.more.mail.undo.as_ref().is_some_and(|u| u.until > Instant::now()) {
        a.cut_top(6.0);
        let mut bar = a.cut_top(34.0);
        ui.plate(bar, 10.0, c.card);
        bar = bar.inset(10.0, 0.0);
        let lbl = tr("Undo");
        let w = ui.p.measure(lbl, 12.0, 600) + 20.0;
        ui.button(bar.cut_right(w).center(w, 24.0), None, lbl, Kind::Normal, act(Do::UndoSeen));
        ui.text(tr("Marked as read"), bar, 12.5, 400, c.text);
    }

    a.cut_top(8.0);
    let content_h = measure_body(st);
    ui.out.body = Some((a, content_h));
}

fn measure_body(st: &State) -> f32 {
    if !st.cfg.mail.on || st.cfg.mail.accounts.is_empty() {
        return 100.0;
    }
    let mut h = 0.0;
    for acc in &st.cfg.mail.accounts {
        h += 34.0;
        match st.more.mail.status(&acc.id) {
            Some(s) => {
                if s.trouble.is_some() {
                    h += 52.0;
                }
                if s.list.is_empty() {
                    h += 32.0;
                } else {
                    h += s.list.len().min(20) as f32 * 96.0;
                }
            }
            None => h += 32.0,
        }
        h += 8.0;
    }
    h
}

/// The scrolled part, if `draw` declared one.
pub fn body(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if !st.cfg.mail.on || st.cfg.mail.accounts.is_empty() {
        let msg = if !st.cfg.mail.on { tr("Mail is turned off in settings.") } else { tr("No mail account added yet.") };
        ui.center(msg, a.cut_top(48.0), 13.0, 400, c.dim);
        let lbl = tr("Open settings");
        let w = ui.p.measure(lbl, 12.5, 600) + 28.0;
        ui.button(a.cut_top(36.0).center(w, 30.0), None, lbl, Kind::Primary, act(Do::Settings));
        return;
    }

    for acc in &st.cfg.mail.accounts {
        let status = st.more.mail.status(&acc.id);
        let mut hdr = a.cut_top(28.0);
        let unread = status.map_or(0, |s| s.unread);
        let badge = unread.to_string();
        let bw = ui.p.measure(&badge, 11.5, 600) + 14.0;
        let br = hdr.cut_right(bw).center(bw, 20.0);
        ui.plate(br, 10.0, if unread > 0 { c.accent.alpha(0.2) } else { c.card });
        ui.center(&badge, br, 11.5, 600, if unread > 0 { c.accent } else { c.dim });
        hdr.cut_right(6.0);
        ui.text(&acc.address, hdr, 12.5, 600, c.dim);
        a.cut_top(4.0);

        if let Some(t) = status.and_then(|s| s.trouble) {
            let text = mail::trouble_text(t);
            let auth = t.auth_failed() || t == Trouble::Vault;
            let lbl = tr("Password…");
            // The button draws its label at 13px inside 8px of padding on each side.
            let bw = if auth { ui.p.measure(lbl, 13.0, 600) + 20.0 } else { 0.0 };
            let gap = if auth { 8.0 } else { 0.0 };
            let text_w = (a.w - 16.0 - bw - gap).max(80.0);
            let th = ui.p.shared().measure(text, 11.5, 400, Some(text_w)).1;
            let mut er = a.cut_top(th.max(28.0) + 12.0);
            ui.plate(er, 8.0, c.warn.alpha(0.15));
            er = er.inset(8.0, 4.0);
            if auth {
                ui.button(er.cut_right(bw).center(bw, 26.0), None, lbl, Kind::Normal, act(Do::EditPassword(acc.id.clone())));
                er.cut_right(gap);
            }
            ui.para(text, er, 11.5, c.warn);
            a.cut_top(4.0);
        }

        let msgs: &[Mail] = status.map_or(&[], |s| s.list.as_slice());
        if msgs.is_empty() {
            ui.text(tr("No unread messages"), a.cut_top(28.0).inset(6.0, 0.0), 12.5, 400, c.faint);
        } else {
            for m in msgs.iter().take(20) {
                let inner_w = (a.w - 20.0).max(40.0);
                let ph = if m.start.is_empty() { 0.0 } else { ui.p.shared().measure(&m.start, 11.5, 400, Some(inner_w)).1 };
                let card = a.cut_top(14.0 + 18.0 + 18.0 + ph + 4.0);
                a.cut_top(6.0);
                ui.plate(card, 11.0, c.card);
                let mut q = card.inset(10.0, 7.0);
                let mut top = q.cut_top(18.0);
                let time = if m.at > 0 { st.clock(minutes(m.at)) } else { String::new() };
                let tw = ui.p.measure(&time, 11.0, 400) + 4.0;
                if !time.is_empty() {
                    ui.right(&time, top.cut_right(tw), 11.0, 400, c.faint);
                }
                ui.icon_button(top.cut_right(22.0).center(20.0, 20.0), g::CHECK, tr("Mark as read"), act(Do::MarkSeen { id: acc.id.clone(), uid: m.uid }));
                ui.icon_button(top.cut_right(22.0).center(20.0, 20.0), g::WINDOW, tr("Open"), act(Do::OpenMsg { id: acc.id.clone(), uid: m.uid }));
                let from_line = core_mail::sender_line(&m.name, &m.address, top.w, |s| ui.p.measure(s, 12.0, 600));
                ui.text(&from_line, top, 12.0, 600, c.text);

                let subj = if m.subject.is_empty() { tr("(No subject)") } else { &m.subject };
                ui.text(subj, q.cut_top(18.0), 12.5, 500, c.text);
                if !m.start.is_empty() {
                    ui.para(&m.start, q, 11.5, c.dim);
                }
            }
        }
        a.cut_top(8.0);
    }
}

/// Whether it has something for the pill while nothing has just happened.
pub fn in_pill(st: &State) -> bool {
    st.cfg.mail.on && st.cfg.mail.in_pill && st.more.mail.total_unread() > 0 && !(st.cfg.alerts.quiet_shared && bar_platform::privacy::shared())
}
/// What the pill says aloud, and what a click on it does.
pub fn pill_act(st: &State) -> (String, Act) {
    (mail::unread_label(st.more.mail.total_unread()), Act::Open(mail::panel_what()))
}
/// In the pill of a bar that lies, and on an upright one.
pub fn pill(f: &mut Flow, st: &State) {
    let n = st.more.mail.total_unread().to_string();
    f.gap(12.0);
    f.icon(mail::glyph(), 14.0, f.c.accent);
    f.step(6.0);
    f.text(&n, 12.5, 600, f.c.text);
    f.gap(12.0);
}
pub fn pill_upright(f: &mut Flow, st: &State) {
    let n = st.more.mail.total_unread().to_string();
    f.gap(8.0);
    f.icon(mail::glyph(), 14.0, f.c.accent);
    f.step(2.0);
    f.text(&n, 11.5, 600, f.c.text);
    f.gap(8.0);
}

/// An example for `--render`.
pub fn sample(st: &mut State, name: &str) -> Option<What> {
    match name {
        "mail" | "mail-error" | "mail-empty" | "mail-settings" | "mail-pill" | "mail-pill-up" => {
            st.cfg.mail.on = true;
            st.cfg.mail.in_pill = true;
            if name == "mail-empty" {
                st.cfg.mail.accounts.clear();
                st.more.mail.accounts.clear();
                return Some(What::Feature(Panel::Mail));
            }
            let a1 = Account {
                id: "mail-1".into(),
                kind: MailKind::Gmail,
                address: "alice@example.org".into(),
                user: "alice@example.org".into(),
                host: "imap.gmail.com".into(),
                port: 993,
                ..Default::default()
            };
            let a2 =
                Account { id: "mail-2".into(), kind: MailKind::ICloud, address: "studio@icloud.com".into(), user: "studio".into(), host: "imap.mail.me.com".into(), port: 993, ..Default::default() };
            st.cfg.mail.accounts = vec![a1.clone(), a2.clone()];
            let now = st.now;
            let n1 = Now {
                id: "mail-1".into(),
                unread: 4,
                validity: 12,
                at: now,
                list: vec![
                    Mail {
                        uid: 101,
                        name: "Claire Moreau".into(),
                        address: "claire@atelier.example".into(),
                        subject: "Plans pour le jardin".into(),
                        start: "Voici la dernière version du dessin avec la terrasse côté sud et l'allée en pierre.".into(),
                        at: now - 420,
                        thread: Some(0xabc123),
                    },
                    Mail {
                        uid: 102,
                        name: "Nordic Print".into(),
                        address: "orders@print.example".into(),
                        subject: "Your parcel has shipped".into(),
                        start: "Expected delivery tomorrow morning between 9:00 and 12:00.".into(),
                        at: now - 3600,
                        thread: None,
                    },
                ],
                ..Default::default()
            };
            let n2 = if name == "mail-error" {
                Now { id: "mail-2".into(), trouble: Some(Trouble::Refused), at: now - 900, ..Default::default() }
            } else {
                Now {
                    id: "mail-2".into(),
                    unread: 1,
                    validity: 8,
                    at: now,
                    list: vec![Mail {
                        uid: 201,
                        name: "Karim Haddad".into(),
                        address: "karim@example.net".into(),
                        subject: "Réunion jeudi".into(),
                        start: "On confirme 14h dans la petite salle avec les notes de synthèse.".into(),
                        at: now - 7200,
                        thread: None,
                    }],
                    ..Default::default()
                }
            };
            st.more.mail.accounts = vec![n1, n2];
            match name {
                "mail-settings" => {
                    st.more.mail.add_open = true;
                    st.more.mail.add_kind = MailKind::Other;
                    Some(What::Settings(Page::Feeds))
                }
                "mail-pill" | "mail-pill-up" => {
                    st.track = None;
                    st.timer = None;
                    st.code = None;
                    st.agents = None;
                    st.events.clear();
                    st.own.clear();
                    if name == "mail-pill-up" {
                        st.cfg.bar.edge = bar_core::config::Edge::Left;
                    }
                    Some(What::Island(bar_core::config::Island::Pill))
                }
                _ => Some(What::Feature(Panel::Mail)),
            }
        }
        _ => None,
    }
}
