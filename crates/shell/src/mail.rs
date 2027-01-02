//! What the program does for `mail`. Where it is called from: `features.rs`.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::features::{Feature, Goto, Input, Moment, News as FeatNews, Panel};
use crate::jobs::Msg;
use crate::state::*;
use crate::views::topic;
use bar_core::config::Config;
use bar_core::edit::TextBox;
use bar_core::hotkey::Hotkey;
use bar_core::i18n::{pair, tr};
use bar_core::mail::{self, Account, Kept, Kind, Mail, Tls, Trouble, MAX_ACCOUNTS};
use bar_core::stash::StashKind;
use bar_platform as os;
use bar_platform::mail::{Cmd, Now, Secret};
use std::collections::HashMap;
use std::time::{Duration, Instant};

const UNDO_MS: u64 = 8_000;
const MAIL_GLYPH: char = '\u{E715}';

/// What can be clicked.
#[derive(Clone, Debug, PartialEq)]
pub enum Do {
    Toggle,
    ToggleTell,
    ToggleWords,
    ToggleInPill,
    SetEvery(u32),
    OpenAdd,
    CloseAdd,
    PickKind(Kind),
    ToggleTls,
    Help(Kind),
    TryAdd,
    OpenMsg { id: String, uid: u32 },
    MarkSeen { id: String, uid: u32 },
    UndoSeen,
    LookNow(String),
    Forget(String),
    EditPassword(String),
    Settings,
}

/// What other threads tell.
pub enum News {
    Updated(Now),
    Tried(Result<Account, Trouble>),
}

/// Why an account was not added. Only the last one comes from a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AddError {
    Missing(Vec<Input>),
    Wrong(Input),
    NotOffered,
    Limit,
    Server(Trouble),
}

#[derive(Clone, Debug)]
pub struct UndoSeen {
    pub id: String,
    pub validity: u32,
    pub uid: u32,
    pub until: Instant,
}

/// What the views show.
pub struct Model {
    pub accounts: Vec<Now>,
    pub add_open: bool,
    pub add_kind: Kind,
    pub add_tls: Tls,
    pub add_port: u16,
    pub add_for: Option<String>,
    pub trying: bool,
    pub add_error: Option<AddError>,
    pub memory_only: bool,
    pub undo: Option<UndoSeen>,
    pub prev_online: Option<bool>,
}
impl Default for Model {
    fn default() -> Self {
        Self {
            accounts: Vec::new(),
            add_open: false,
            add_kind: Kind::Gmail,
            add_tls: Tls::Direct,
            add_port: 993,
            add_for: None,
            trying: false,
            add_error: None,
            memory_only: false,
            undo: None,
            prev_online: None,
        }
    }
}
impl Model {
    pub fn total_unread(&self) -> u32 {
        self.accounts.iter().fold(0u32, |acc, n| acc.saturating_add(n.unread))
    }
    pub fn status(&self, id: &str) -> Option<&Now> {
        self.accounts.iter().find(|n| n.id == id)
    }
}

/// What runs, and is only there while it is switched on.
#[derive(Default)]
pub struct Service {
    pub handles: Vec<(String, os::mail::Handle)>,
    pub kept: HashMap<String, Kept>,
    pub turns: HashMap<String, u64>,
    pub pending: Option<(u64, Account, Secret)>,
    pub pending_turn: u64,
    pub loaded: bool,
}

/// Why an account with this address cannot be added at all.
pub fn not_offered(address: &str) -> Option<&'static str> {
    if mail::is_outlook(address) {
        Some(tr("Outlook.com and Hotmail require OAuth and cannot be added with an app password."))
    } else if mail::is_proton(address) {
        Some(tr("Proton Mail is not offered in this version."))
    } else {
        None
    }
}

/// What is wrong with the form, before any server is asked.
fn unfit(kind: Kind, address: &str, host: &str, password: &str) -> Option<AddError> {
    if not_offered(address).is_some() {
        return Some(AddError::NotOffered);
    }
    let other = kind == Kind::Other;
    let all = [(Input::MailAddress, address, true), (Input::MailHost, host, other), (Input::MailPassword, password, true)];
    let missing: Vec<_> = all.iter().filter(|(_, text, asked)| *asked && text.is_empty()).map(|(f, ..)| *f).collect();
    if !missing.is_empty() {
        return Some(AddError::Missing(missing));
    }
    if other && !mail::valid_host(host) {
        return Some(AddError::Wrong(Input::MailHost));
    }
    [(Input::MailAddress, address), (Input::MailPassword, password)].into_iter().find(|(_, text)| mail::has_control(text)).map(|(f, _)| AddError::Wrong(f))
}

pub fn trouble_text(t: Trouble) -> &'static str {
    match t {
        Trouble::Offline => tr("No connection to mail server"),
        Trouble::Refused => tr("Password refused — stopped to protect your account"),
        Trouble::Expired => tr("Password expired — create a new app password"),
        Trouble::NeedsAppPassword => tr("An app password is required for this account"),
        Trouble::Busy => tr("Server is temporarily unavailable"),
        Trouble::Certificate => tr("Untrusted or intercepted certificate — password was not sent"),
        Trouble::PinChanged => tr("Server certificate changed — stopped"),
        Trouble::NoTls => tr("Server does not offer secure TLS 1.2+"),
        Trouble::Odd => tr("Unexpected answer from mail server"),
        Trouble::Vault => tr("Windows vault could not protect the password"),
        Trouble::NoCode => tr("Login rejected without a reason"),
    }
}

fn account_limit_error(existing: usize, editing: bool) -> Option<AddError> {
    (!editing && existing >= MAX_ACCOUNTS).then_some(AddError::Limit)
}

impl App {
    /// The bar is there. Never called for a trial copy or a test.
    pub fn mail_start(&mut self) {
        self.st.more.mail.prev_online = Some(self.st.net.online);
        self.mail_sync_workers();
    }
    /// The settings are others than `was`.
    pub fn mail_changed(&mut self, was: &Config) {
        if was.mail == self.st.cfg.mail {
            return;
        }
        if was.mail.every != self.st.cfg.mail.every {
            for (_, h) in &self.to.more.mail.handles {
                h.send(Cmd::Every(self.st.cfg.mail.every));
            }
        }
        self.mail_sync_workers();
    }
    pub fn mail_moment(&mut self, m: Moment) {
        if !self.st.cfg.mail.on {
            return;
        }
        match m {
            Moment::Resumed => {
                for (_, h) in &self.to.more.mail.handles {
                    h.send(Cmd::Resume);
                }
            }
            Moment::Net => {
                let now_on = self.st.net.online;
                let was_on = self.st.more.mail.prev_online.replace(now_on);
                if now_on && was_on == Some(false) {
                    for (_, h) in &self.to.more.mail.handles {
                        h.send(Cmd::Online);
                    }
                }
            }
            _ => {}
        }
    }
    pub fn mail_tick(&mut self, n: u8) {
        if n == 0 {
            self.st.more.mail.undo = None;
            self.dirty |= topic::NOTES;
        }
    }
    pub fn mail_news(&mut self, n: News) {
        match n {
            News::Updated(now) => self.mail_updated(now),
            News::Tried(res) => self.mail_tried(res),
        }
    }
    pub fn mail_do(&mut self, d: Do, _at: At) {
        match d {
            Do::Toggle => self.set(|c| c.mail.on ^= true),
            Do::ToggleTell => self.set(|c| c.mail.tell ^= true),
            Do::ToggleWords => self.set(|c| c.mail.words ^= true),
            Do::ToggleInPill => self.set(|c| c.mail.in_pill ^= true),
            Do::SetEvery(m) => self.set(|c| c.mail.every = m.clamp(mail::MIN_EVERY, mail::MAX_EVERY)),
            Do::OpenAdd => {
                self.st.more.mail.add_open = true;
                self.st.more.mail.add_for = None;
                self.st.more.mail.add_error = None;
                self.st.more.mail.trying = false;
                self.clear_mail_password();
                self.dirty |= topic::VIEW;
            }
            Do::CloseAdd => {
                self.mail_cancel_add();
                self.dirty |= topic::VIEW;
            }
            Do::PickKind(k) => {
                let m = &mut self.st.more.mail;
                m.add_kind = k;
                m.add_tls = Tls::Direct;
                m.add_port = 993;
                m.add_error = None;
                self.dirty |= topic::VIEW;
            }
            Do::ToggleTls => {
                let m = &mut self.st.more.mail;
                if m.add_kind == Kind::Other {
                    m.add_tls = match m.add_tls {
                        Tls::Direct => {
                            m.add_port = 143;
                            Tls::Start
                        }
                        Tls::Start => {
                            m.add_port = 993;
                            Tls::Direct
                        }
                    };
                    self.dirty |= topic::VIEW;
                }
            }
            Do::Help(k) => {
                if let Some(url) = mail::help_page(k) {
                    os::util::open(url);
                }
            }
            Do::TryAdd => self.mail_try_add(),
            Do::OpenMsg { id, uid } => self.mail_open_msg(&id, uid),
            Do::MarkSeen { id, uid } => self.mail_mark_seen(&id, uid),
            Do::UndoSeen => self.mail_undo_seen(),
            Do::LookNow(id) => {
                for (hid, h) in &self.to.more.mail.handles {
                    if id.is_empty() || hid == &id {
                        h.send(Cmd::Look);
                    }
                }
            }
            Do::Forget(id) => self.mail_forget(&id),
            Do::EditPassword(id) => {
                if let Some(acc) = self.st.cfg.mail.accounts.iter().find(|a| a.id == id).cloned() {
                    let m = &mut self.st.more.mail;
                    m.add_open = true;
                    m.add_for = Some(id);
                    m.add_kind = acc.kind;
                    m.add_tls = acc.tls;
                    m.add_port = acc.port;
                    m.add_error = None;
                    m.trying = false;
                    self.st.drafts.insert(Field::Feature(Input::MailAddress), TextBox::new(&acc.address));
                    self.st.drafts.insert(Field::Feature(Input::MailUser), TextBox::new(&acc.user));
                    self.st.drafts.insert(Field::Feature(Input::MailHost), TextBox::new(&acc.host));
                    self.clear_mail_password();
                    self.dirty |= topic::VIEW;
                }
            }
            Do::Settings => self.open(What::Settings(Page::Feeds), Some(self.st.monitor), None),
        }
    }
    /// The panel is about to open.
    pub fn mail_open(&mut self) {
        if self.st.more.mail.undo.as_ref().is_some_and(|u| u.until <= Instant::now()) {
            self.st.more.mail.undo = None;
        }
    }
    /// Enter in one of its fields, or the button next to it.
    pub fn mail_submit(&mut self, f: Input, _text: &str) {
        if matches!(f, Input::MailPassword | Input::MailAddress | Input::MailHost | Input::MailUser) {
            self.mail_try_add();
        }
    }
    /// The user has pressed this for the shortcut with that number. `false`: it cannot be one.
    pub fn mail_key(&mut self, _n: u8, _h: Hotkey) -> bool {
        false
    }
    /// The program ends.
    pub fn mail_leave(&mut self) {
        self.mail_stop_all();
        self.to.more.mail.pending = None;
        self.clear_mail_password();
    }

    fn clear_mail_password(&mut self) {
        let raw = self.st.draft(Field::Feature(Input::MailPassword)).to_string();
        self.scrub_stash_password(&raw);
        self.st.drafts.remove(&Field::Feature(Input::MailPassword));
    }

    fn mail_cancel_add(&mut self) {
        self.st.more.mail.add_open = false;
        self.st.more.mail.add_for = None;
        self.st.more.mail.add_error = None;
        self.st.more.mail.trying = false;
        self.to.more.mail.pending = None;
        self.to.more.mail.pending_turn = self.to.more.mail.pending_turn.wrapping_add(1);
        self.clear_mail_password();
    }

    pub(crate) fn scrub_stash_password(&mut self, password: &str) {
        if self.st.stash.drop_password(password) {
            self.unsaved.stash = true;
        }
    }

    fn mail_stop_all(&mut self) {
        for (_, h) in self.to.more.mail.handles.drain(..) {
            h.send(Cmd::Stop);
        }
        self.to.more.mail.turns.clear();
    }

    fn mail_sync_workers(&mut self) {
        if !self.st.cfg.mail.on || self.st.cfg.mail.accounts.is_empty() {
            self.mail_stop_all();
            self.st.more.mail.accounts.clear();
            self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
            return;
        }
        if !self.to.more.mail.loaded {
            self.to.more.mail.kept = os::mail::load_kept();
            self.to.more.mail.loaded = true;
        }
        // Only read `mail.key` once mail is actually enabled with accounts.
        let mut secrets = os::mail::secrets();
        let wanted: Vec<Account> = self.st.cfg.mail.accounts.clone();

        // Stop workers for removed accounts.
        self.to.more.mail.handles.retain(|(id, h)| {
            let keep = wanted.iter().any(|a| &a.id == id);
            if !keep {
                h.send(Cmd::Stop);
            }
            keep
        });
        self.st.more.mail.accounts.retain(|n| wanted.iter().any(|a| a.id == n.id));
        self.to.more.mail.kept.retain(|id, _| wanted.iter().any(|a| &a.id == id));

        let every = self.st.cfg.mail.every;
        for acc in wanted {
            if self.to.more.mail.handles.iter().any(|(id, _)| id == &acc.id) {
                continue;
            }
            let Some(secret) = secrets.remove(&acc.id) else {
                // Key missing or from another PC/user: ask user again without connecting.
                if !self.st.more.mail.accounts.iter().any(|n| n.id == acc.id) {
                    self.st.more.mail.accounts.push(Now { id: acc.id.clone(), trouble: Some(Trouble::Vault), ..Default::default() });
                }
                continue;
            };
            let kept = self.to.more.mail.kept.get(&acc.id).cloned().unwrap_or_default();
            let post = self.link.post(|n| Msg::Feature(FeatNews::Mail(News::Updated(n))));
            let h = os::mail::start(acc.clone(), secret, kept, every, post);
            self.to.more.mail.handles.push((acc.id, h));
        }
        self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
    }

    fn mail_try_add(&mut self) {
        if self.st.more.mail.trying {
            return;
        }
        let kind = self.st.more.mail.add_kind;
        let addr = self.st.draft(Field::Feature(Input::MailAddress)).trim().to_string();
        let raw_pw = self.st.draft(Field::Feature(Input::MailPassword)).to_string();
        let pw = mail::clean_password(kind, &raw_pw);
        let host = self.st.draft(Field::Feature(Input::MailHost)).trim().to_string();
        if let Some(why) = unfit(kind, &addr, &host, &pw) {
            self.st.more.mail.add_error = Some(why);
            self.dirty |= topic::VIEW;
            return;
        }
        let mut acc = mail::preset(kind, &addr);
        if kind == Kind::Other {
            let user = self.st.draft(Field::Feature(Input::MailUser)).trim().to_string();
            acc.host = host;
            acc.user = if user.is_empty() { addr.clone() } else { user };
            acc.tls = self.st.more.mail.add_tls;
            acc.port = self.st.more.mail.add_port;
        }
        if let Some(id) = &self.st.more.mail.add_for {
            acc.id = id.clone();
        } else if let Some(why) = account_limit_error(self.st.cfg.mail.accounts.len(), false) {
            self.st.more.mail.add_error = Some(why);
            self.dirty |= topic::VIEW;
            return;
        } else {
            acc.id = next_account_id(&self.st.cfg.mail.accounts);
        }

        // Remove any pasted copy of this password from Bar's own clipboard stash.
        self.clear_mail_password();

        let turn = self.to.more.mail.pending_turn.wrapping_add(1);
        self.to.more.mail.pending_turn = turn;
        let secret = Secret::from_text(&pw);
        let probe_secret = Secret::from_text(&pw);
        self.to.more.mail.pending = Some((turn, acc.clone(), secret));
        self.st.more.mail.trying = true;
        self.st.more.mail.add_error = None;
        let post = self.link.post(|r| Msg::Feature(FeatNews::Mail(News::Tried(r))));
        os::mail::try_out(acc, probe_secret, post);
        self.dirty |= topic::VIEW;
    }

    fn mail_tried(&mut self, res: Result<Account, Trouble>) {
        let Some((_pending_turn, _orig, secret)) = self.to.more.mail.pending.take() else {
            return;
        };
        self.st.more.mail.trying = false;
        match res {
            Ok(acc) => {
                // Save password strictly through DPAPI (`seal_strict`). Never plaintext on disk.
                let sealed = os::mail::keep(&acc.id, &secret);
                self.st.more.mail.memory_only = !sealed;
                // Clear any previous permanent stop for this account.
                self.to.more.mail.kept.insert(acc.id.clone(), Kept::default());
                os::mail::save_kept(&self.to.more.mail.kept);

                let id = acc.id.clone();
                if let Some(pos) = self.to.more.mail.handles.iter().position(|(hid, _)| hid == &id) {
                    let (_, old) = self.to.more.mail.handles.remove(pos);
                    old.send(Cmd::Stop);
                }
                self.set(|c| {
                    if let Some(existing) = c.mail.accounts.iter_mut().find(|a| a.id == acc.id) {
                        *existing = acc;
                    } else if c.mail.accounts.len() < MAX_ACCOUNTS {
                        c.mail.accounts.push(acc);
                    }
                    c.mail.on = true;
                });
                self.st.more.mail.add_open = false;
                self.st.more.mail.add_for = None;
                self.st.more.mail.add_error = None;
                self.st.drafts.remove(&Field::Feature(Input::MailAddress));
                self.st.drafts.remove(&Field::Feature(Input::MailHost));
                self.st.drafts.remove(&Field::Feature(Input::MailUser));
                self.mail_sync_workers();
            }
            Err(t) => {
                self.st.more.mail.add_error = Some(AddError::Server(t));
            }
        }
        self.dirty |= topic::VIEW | topic::NOTES;
    }

    fn mail_updated(&mut self, now: Now) {
        if !self.st.cfg.mail.on || !self.st.cfg.mail.accounts.iter().any(|a| a.id == now.id) {
            return;
        }
        if let Some(prev) = self.to.more.mail.turns.get(&now.id).copied() {
            if now.turn < prev {
                return;
            }
        }
        self.to.more.mail.turns.insert(now.id.clone(), now.turn);

        // Persist UIDVALIDITY, last UID and permanent stop flag (never senders, subjects or bodies).
        if self.to.more.mail.kept.get(&now.id) != Some(&now.kept) {
            self.to.more.mail.kept.insert(now.id.clone(), now.kept.clone());
            os::mail::save_kept(&self.to.more.mail.kept);
        }

        let new_ids = now.new.clone();
        let fresh: Vec<Mail> = now.list.iter().filter(|m| new_ids.contains(&m.uid)).cloned().collect();
        let id = now.id.clone();

        if let Some(slot) = self.st.more.mail.accounts.iter_mut().find(|n| n.id == now.id) {
            *slot = now;
        } else {
            self.st.more.mail.accounts.push(now);
        }

        if self.st.cfg.mail.tell && !fresh.is_empty() && !self.quiet() {
            self.mail_announce(&id, &fresh);
        }
        self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
    }

    fn mail_announce(&mut self, account_id: &str, fresh: &[Mail]) {
        if self.shared() {
            // While sharing the screen, never show sender names, subjects or previews.
            return;
        }
        let secs = Duration::from_secs(u64::from(self.st.cfg.alerts.seconds).max(4));
        let (title, body, to_uid) = if fresh.len() > 3 {
            let t = tr("{} new emails").replace("{}", &fresh.len().to_string());
            (t, String::new(), 0)
        } else if let Some(m) = fresh.first() {
            let title = if self.st.cfg.mail.words { m.name.clone() } else { tr("New mail").into() };
            let body = if self.st.cfg.mail.words {
                if m.start.is_empty() {
                    m.subject.clone()
                } else {
                    format!("{}\n{}", m.subject, m.start)
                }
            } else {
                String::new()
            };
            (title, body, m.uid)
        } else {
            return;
        };

        // Check login codes only on the sanitized subject + preview.
        if self.st.cfg.alerts.codes && self.st.cfg.mail.words {
            if let Some(m) = fresh.first() {
                if let Some(d) = bar_core::codes::find(&format!("{}\n{}", m.subject, m.start)) {
                    let from = if m.name.is_empty() { tr("Mail").into() } else { m.name.clone() };
                    self.keep(StashKind::Code { code: d.clone(), from: from.clone() });
                    self.st.code = Some(Code { digits: d, from, copied: false, until: Instant::now() + Duration::from_secs(20) });
                    self.st.told_on = self.mail_teller();
                    self.dirty |= topic::PILL;
                    return;
                }
            }
        }

        let note =
            os::notify::Note { id: 0, app: tr("Mail").into(), aumid: String::new(), title, body, at: os::util::now(), face: None, click: None, source: None, tray: None, asks: false, reply: None };
        let act = if to_uid > 0 { crate::features::Deed::Mail(Do::OpenMsg { id: account_id.to_string(), uid: to_uid }) } else { crate::features::Deed::Mail(Do::Settings) };
        self.st.toast = Some(Toast { note, until: Instant::now() + secs, to: To::Feature(Goto { act, button: None }) });
        self.st.told_on = self.mail_teller();
        self.dirty |= topic::NOTES;
    }

    fn mail_teller(&self) -> Option<isize> {
        match self.st.cfg.alerts.screen {
            bar_core::config::TellOn::All => None,
            _ => Some(self.st.main),
        }
    }

    fn mail_open_msg(&mut self, id: &str, uid: u32) {
        let Some(acc) = self.st.cfg.mail.accounts.iter().find(|a| a.id == id) else {
            return;
        };
        let msg = self.st.more.mail.status(id).and_then(|n| n.list.iter().find(|m| m.uid == uid));
        if let mail::Open::App(target) = &acc.open {
            if !target.is_empty() {
                os::util::open(target);
                return;
            }
        }
        if let Some(url) = mail::web_page(acc, msg) {
            os::util::open(&url);
        }
    }

    fn mail_mark_seen(&mut self, id: &str, uid: u32) {
        let Some(status) = self.st.more.mail.status(id) else {
            return;
        };
        let validity = status.validity;
        if validity == 0 {
            return;
        }
        if let Some((_, h)) = self.to.more.mail.handles.iter().find(|(hid, _)| hid == id) {
            h.send(Cmd::Seen { validity, uid, seen: true });
        }
        if let Some(slot) = self.st.more.mail.accounts.iter_mut().find(|n| n.id == id) {
            slot.list.retain(|m| m.uid != uid);
            slot.unread = slot.unread.saturating_sub(1);
        }
        self.st.more.mail.undo = Some(UndoSeen { id: id.to_string(), validity, uid, until: Instant::now() + Duration::from_millis(UNDO_MS) });
        self.after(Tick::Feature(Feature::Mail, 0), UNDO_MS);
        self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
    }

    fn mail_undo_seen(&mut self) {
        let Some(undo) = self.st.more.mail.undo.take() else {
            return;
        };
        self.cancel(Tick::Feature(Feature::Mail, 0));
        if let Some((_, h)) = self.to.more.mail.handles.iter().find(|(hid, _)| hid == &undo.id) {
            h.send(Cmd::Seen { validity: undo.validity, uid: undo.uid, seen: false });
            h.send(Cmd::Look);
        }
        self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
    }

    fn mail_forget(&mut self, id: &str) {
        if let Some(pos) = self.to.more.mail.handles.iter().position(|(hid, _)| hid == id) {
            let (_, h) = self.to.more.mail.handles.remove(pos);
            h.send(Cmd::Stop);
        }
        os::mail::forget(id);
        self.to.more.mail.kept.remove(id);
        os::mail::save_kept(&self.to.more.mail.kept);
        self.st.more.mail.accounts.retain(|n| n.id != id);
        let id_owned = id.to_string();
        self.set(|c| c.mail.accounts.retain(|a| a.id != id_owned));
        self.dirty |= topic::NOTES | topic::PILL | topic::VIEW;
    }
}

fn next_account_id(accounts: &[Account]) -> String {
    let mut n = 1usize;
    loop {
        let cand = format!("mail-{n}");
        if !accounts.iter().any(|a| a.id == cand) {
            return cand;
        }
        n += 1;
    }
}

pub fn glyph() -> char {
    MAIL_GLYPH
}
pub fn panel_what() -> What {
    What::Feature(Panel::Mail)
}
pub fn unread_label(n: u32) -> String {
    pair(tr("Mail"), tr("{} unread").replace("{}", &n.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_field_is_secret_and_masked() {
        let f = Field::Feature(Input::MailPassword);
        assert!(f.secret());
        let st = State::new(Config::default(), os::util::system_look());
        assert!(st.masked(f));
        assert!(!st.masked(Field::Feature(Input::MailAddress)));
        assert!(!st.masked(Field::Feature(Input::MailHost)));
        assert!(!st.masked(Field::Feature(Input::MailUser)));
    }

    #[test]
    fn the_form_says_what_it_needs_before_any_server_is_asked() {
        use Input::{MailAddress, MailHost, MailPassword};
        let none = |f: &[Input]| Some(AddError::Missing(f.to_vec()));
        assert_eq!(unfit(Kind::Gmail, "", "", ""), none(&[MailAddress, MailPassword]));
        assert_eq!(unfit(Kind::Other, "", "", ""), none(&[MailAddress, MailHost, MailPassword]));
        assert_eq!(unfit(Kind::Gmail, "ann@gmail.com", "", ""), none(&[MailPassword]));
        assert_eq!(unfit(Kind::Other, "ann@example.com", "https://example.com", "x"), Some(AddError::Wrong(MailHost)));
        assert_eq!(unfit(Kind::Gmail, "ann\u{7}@gmail.com", "", "x"), Some(AddError::Wrong(MailAddress)));
        // With a password or without one.
        assert_eq!(unfit(Kind::Gmail, "ann@outlook.com", "", ""), Some(AddError::NotOffered));
        assert_eq!(unfit(Kind::Other, "ann@proton.me", "", "x"), Some(AddError::NotOffered));
        assert_eq!(unfit(Kind::Gmail, "ann@gmail.com", "", "x"), None);
        assert_eq!(unfit(Kind::Other, "ann@example.com", "imap.example.com", "x"), None);
    }
    #[test]
    fn account_ids_are_unique() {
        let a1 = Account { id: "mail-1".into(), ..Default::default() };
        let a2 = Account { id: "mail-2".into(), ..Default::default() };
        assert_eq!(next_account_id(&[]), "mail-1");
        assert_eq!(next_account_id(&[a1, a2]), "mail-3");
    }

    #[test]
    fn account_limit_is_specific_and_does_not_block_edits() {
        assert_eq!(account_limit_error(MAX_ACCOUNTS, false), Some(AddError::Limit));
        assert_eq!(account_limit_error(MAX_ACCOUNTS - 1, false), None);
        assert_eq!(account_limit_error(MAX_ACCOUNTS, true), None);
    }

    #[test]
    fn views_do_not_offer_proton() {
        assert!(!Kind::OFFERED.iter().any(|k| k.name().to_lowercase().contains("proton")));
    }

    #[test]
    fn no_secrets_or_mail_subjects_in_default_config_json() {
        let cfg = bar_core::config::Config::default();
        assert!(!cfg.mail.on);
        assert!(cfg.mail.accounts.is_empty());
        let json = serde_json::to_string(&cfg.mail).unwrap();
        assert!(!json.contains("password") && !json.contains("secret"));
    }
}
