//! New mail: the protocol and the letters, without the network.
#![cfg_attr(not(test), deny(clippy::indexing_slicing, clippy::string_slice, clippy::unwrap_used))]
use crate::date::Date;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::time::Duration;

// Hard protocol and display limits. Anything larger closes the connection with `Trouble::Odd`.
pub const MAX_ACCOUNTS: usize = 8;
pub const MAX_LINE: usize = 64 * 1024;
pub const MAX_LITERAL: usize = 32 * 1024;
pub const MAX_RESPONSE: usize = 2 * 1024 * 1024;
pub const MAX_HEADERS: usize = 16 * 1024;
pub const MAX_BODY: usize = 12 * 1024;
pub const MAX_MESSAGES: usize = 20;
pub const MAX_SUBJECT: usize = 200;
pub const MAX_NAME: usize = 80;
pub const MAX_START: usize = 300;
pub const MAX_IMAP_DEPTH: usize = 16;
pub const MAX_MIME_DEPTH: usize = 4;
pub const MAX_MIME_PARTS: usize = 20;
pub const CMD_TIMEOUT: Duration = Duration::from_secs(30);
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
pub const RECENT_DAYS: i64 = 30;
pub const MIN_EVERY: u32 = 5;
pub const MAX_EVERY: u32 = 60;
pub const DEFAULT_EVERY: u32 = 10;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MailCfg {
    pub on: bool,
    pub tell: bool,
    pub words: bool,
    pub in_pill: bool,
    pub every: u32,
    pub accounts: Vec<Account>,
}
impl Default for MailCfg {
    fn default() -> Self {
        Self { on: false, tell: true, words: true, in_pill: false, every: DEFAULT_EVERY, accounts: Vec::new() }
    }
}
impl MailCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {
        self.every = if self.every == 0 { DEFAULT_EVERY } else { self.every.clamp(MIN_EVERY, MAX_EVERY) };
        self.accounts.truncate(MAX_ACCOUNTS);
        let mut seen = HashSet::new();
        for (idx, a) in self.accounts.iter_mut().enumerate() {
            a.address = harmless(&a.address, 254).trim().to_string();
            a.user = harmless(&a.user, 254).trim().to_string();
            if a.user.is_empty() {
                a.user = a.address.clone();
            }
            a.host = a.host.trim().to_string();
            if !valid_host(&a.host) {
                a.host = preset_host(a.kind).to_string();
            }
            if a.port == 0 {
                a.port = match a.tls {
                    Tls::Direct => 993,
                    Tls::Start => 143,
                };
            }
            // StartTLS is only allowed for custom servers.
            if a.kind != Kind::Other {
                a.tls = Tls::Direct;
                a.port = 993;
                a.host = preset_host(a.kind).to_string();
            }
            a.auth = Auth::AppPassword;
            a.pin.clear();
            if let Open::Web(u) = &a.open {
                if !u.is_empty() && !valid_https(u) {
                    a.open = Open::Web(String::new());
                }
            }
            if a.id.is_empty() || !a.id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') || seen.contains(&a.id) {
                let mut n = idx + 1;
                loop {
                    let cand = format!("mail-{n}");
                    if seen.insert(cand.clone()) {
                        a.id = cand;
                        break;
                    }
                    n += 1;
                }
            } else {
                seen.insert(a.id.clone());
            }
        }
        self.accounts.retain(|a| valid_host(&a.host) && !a.user.is_empty());
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Gmail,
    ICloud,
    Yahoo,
    Other,
}
impl Kind {
    pub const OFFERED: [Kind; 4] = [Kind::Gmail, Kind::ICloud, Kind::Yahoo, Kind::Other];
    pub fn name(self) -> &'static str {
        match self {
            Kind::Gmail => "Gmail",
            Kind::ICloud => "iCloud",
            Kind::Yahoo => "Yahoo",
            Kind::Other => "IMAP",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tls {
    #[default]
    Direct,
    Start,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Auth {
    #[default]
    AppPassword,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Open {
    Web(String),
    App(String),
}
impl Default for Open {
    fn default() -> Self {
        Open::Web(String::new())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Account {
    pub id: String,
    pub kind: Kind,
    pub address: String,
    pub user: String,
    pub host: String,
    pub port: u16,
    pub tls: Tls,
    pub auth: Auth,
    pub open: Open,
    /// Reserved for a future release with local bridge certificate pinning.
    pub pin: String,
}

fn preset_host(kind: Kind) -> &'static str {
    match kind {
        Kind::Gmail => "imap.gmail.com",
        Kind::ICloud => "imap.mail.me.com",
        Kind::Yahoo => "imap.mail.yahoo.com",
        Kind::Other => "",
    }
}

pub fn preset(kind: Kind, address: &str) -> Account {
    let addr = harmless(address, 254).trim().to_string();
    let user = if kind == Kind::ICloud { addr.split('@').next().unwrap_or(&addr).to_string() } else { addr.clone() };
    Account {
        id: String::new(),
        kind,
        address: addr,
        user,
        host: preset_host(kind).to_string(),
        port: 993,
        tls: Tls::Direct,
        auth: Auth::AppPassword,
        open: Open::Web(String::new()),
        pin: String::new(),
    }
}

pub fn guess(address: &str) -> Kind {
    let domain = address.trim().rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    match domain.as_str() {
        "gmail.com" | "googlemail.com" => Kind::Gmail,
        "icloud.com" | "me.com" | "mac.com" => Kind::ICloud,
        "yahoo.com" | "yahoo.fr" | "yahoo.co.uk" | "yahoo.de" | "yahoo.es" | "yahoo.it" | "yahoo.ca" | "yahoo.co.jp" | "ymail.com" | "rocketmail.com" => Kind::Yahoo,
        _ => Kind::Other,
    }
}

pub fn is_outlook(address: &str) -> bool {
    let domain = address.trim().rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    matches!(
        domain.as_str(),
        "outlook.com"
            | "outlook.fr"
            | "outlook.de"
            | "outlook.co.uk"
            | "outlook.es"
            | "outlook.it"
            | "hotmail.com"
            | "hotmail.fr"
            | "hotmail.de"
            | "hotmail.co.uk"
            | "live.com"
            | "live.fr"
            | "msn.com"
    ) || domain.starts_with("outlook.")
        || domain.starts_with("hotmail.")
}

pub fn is_proton(address: &str) -> bool {
    let domain = address.trim().rsplit('@').next().unwrap_or("").to_ascii_lowercase();
    matches!(domain.as_str(), "proton.me" | "protonmail.com" | "protonmail.ch" | "pm.me")
}

pub fn help_page(kind: Kind) -> Option<&'static str> {
    match kind {
        Kind::Gmail => Some("https://support.google.com/accounts/answer/185833"),
        Kind::ICloud => Some("https://support.apple.com/102654"),
        Kind::Yahoo => Some("https://help.yahoo.com/kb/SLN15241"),
        Kind::Other => None,
    }
}

/// Strips spaces from app passwords (Google, Apple and Yahoo display them in groups), except for custom IMAP servers.
pub fn clean_password(kind: Kind, typed: &str) -> String {
    match kind {
        Kind::Other => typed.to_string(),
        _ => typed.chars().filter(|c| !c.is_whitespace()).collect(),
    }
}

pub fn valid_host(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 {
        return false;
    }
    if host.contains("://") || host.contains('/') || host.contains('\\') || host.contains(':') || host.contains('@') {
        return false;
    }
    if !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-') {
        return false;
    }
    if host.starts_with('.') || host.ends_with('.') || host.starts_with('-') || host.ends_with('-') || host.contains("..") {
        return false;
    }
    true
}

pub fn valid_https(url: &str) -> bool {
    if !url.starts_with("https://") || url.len() > 512 {
        return false;
    }
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host_port = rest.split('/').next().unwrap_or("");
    let host = host_port.split(':').next().unwrap_or("");
    valid_host(host)
}

pub fn has_control(s: &str) -> bool {
    s.chars().any(|c| c.is_control())
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mail {
    pub uid: u32,
    pub name: String,
    pub address: String,
    pub subject: String,
    pub start: String,
    pub at: i64,
    pub thread: Option<u64>,
}

/// Errors carry no server text, address, subject or secret so logs and panic files never leak mail data.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trouble {
    Offline,
    Refused,
    Expired,
    NeedsAppPassword,
    Busy,
    Certificate,
    PinChanged,
    NoTls,
    Odd,
    Vault,
    NoCode,
}
impl Trouble {
    pub fn permanent(self) -> bool {
        matches!(self, Trouble::Refused | Trouble::Expired | Trouble::NeedsAppPassword | Trouble::Certificate | Trouble::PinChanged | Trouble::NoTls | Trouble::Vault)
    }
    pub fn auth_failed(self) -> bool {
        matches!(self, Trouble::Refused | Trouble::Expired | Trouble::NeedsAppPassword)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    pub idle: bool,
    pub esearch: bool,
    pub starttls: bool,
    pub auth_plain: bool,
    pub sasl_ir: bool,
    pub gmail: bool,
    pub logindisabled: bool,
}
impl Caps {
    pub fn from_items(items: &[Item]) -> Self {
        let mut c = Caps::default();
        for item in items {
            let b = match item {
                Item::Atom(b) | Item::Text(b) => b.as_slice(),
                Item::List(_) | Item::Nil => continue,
            };
            if b.eq_ignore_ascii_case(b"IDLE") {
                c.idle = true;
            } else if b.eq_ignore_ascii_case(b"ESEARCH") {
                c.esearch = true;
            } else if b.eq_ignore_ascii_case(b"STARTTLS") {
                c.starttls = true;
            } else if b.eq_ignore_ascii_case(b"AUTH=PLAIN") {
                c.auth_plain = true;
            } else if b.eq_ignore_ascii_case(b"SASL-IR") {
                c.sasl_ir = true;
            } else if b.eq_ignore_ascii_case(b"X-GM-EXT-1") {
                c.gmail = true;
            } else if b.eq_ignore_ascii_case(b"LOGINDISABLED") {
                c.logindisabled = true;
            }
        }
        c
    }
    pub fn merge(&mut self, other: &Caps) {
        self.idle |= other.idle;
        self.esearch |= other.esearch;
        self.starttls |= other.starttls;
        self.auth_plain |= other.auth_plain;
        self.sasl_ir |= other.sasl_ir;
        self.gmail |= other.gmail;
        self.logindisabled |= other.logindisabled;
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Atom(Vec<u8>),
    Text(Vec<u8>),
    List(Vec<Item>),
    Nil,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Ok,
    No,
    Bad,
    Bye,
    PreAuth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RespCode {
    AuthFailed,
    Expired,
    AuthorizationFailed,
    Unavailable,
    InUse,
    Limit,
    UidValidity(u32),
    Capability,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    Tagged {
        tag: u32,
        status: Status,
        code: Option<RespCode>,
        caps: Option<Caps>,
        text: Vec<u8>,
    },
    UntaggedStatus {
        status: Status,
        code: Option<RespCode>,
        caps: Option<Caps>,
        text: Vec<u8>,
    },
    Capability(Caps),
    Exists(u32),
    Recent(u32),
    Expunge(u32),
    Fetch(u32, Vec<Item>),
    /// Streaming count of UIDs from `SEARCH` (never stores 50 000 UIDs).
    SearchCount(u32),
    /// Tail of UIDs from `SEARCH` (largest/newest `MAX_MESSAGES` UIDs) + total count.
    SearchList(u32, Vec<u32>),
    ESearchCount(u32),
    Continue,
    Other,
}

/// Streaming IMAP response reader with strict memory and nesting limits.
pub struct Reader {
    buf: Vec<u8>,
    pos: usize,
    total_read: usize,
    search_uids: bool,
    streaming_search: Option<StreamSearch>,
}
struct StreamSearch {
    count: u32,
    cur: Option<u32>,
    overflow: bool,
    /// Keeps at most `MAX_MESSAGES` largest UIDs seen in this SEARCH response.
    top: Vec<u32>,
}
impl Default for Reader {
    fn default() -> Self {
        Self::new()
    }
}
impl Reader {
    pub fn new() -> Self {
        Self { buf: Vec::new(), pos: 0, total_read: 0, search_uids: false, streaming_search: None }
    }
    /// Enables streaming counting of `SEARCH` responses (call before sending `UID SEARCH`).
    pub fn expect_search(&mut self) {
        self.search_uids = true;
    }
    /// Resets per-command byte accounting after a tagged completion line.
    pub fn reset_total(&mut self) {
        self.total_read = 0;
    }
    pub fn is_empty(&self) -> bool {
        self.pos >= self.buf.len()
    }
    pub fn clear(&mut self) {
        self.buf.clear();
        self.pos = 0;
        self.total_read = 0;
        self.search_uids = false;
        self.streaming_search = None;
    }
    pub fn feed(&mut self, b: &[u8]) -> Result<(), Trouble> {
        self.compact();
        self.total_read = self.total_read.checked_add(b.len()).ok_or(Trouble::Odd)?;
        if self.total_read > MAX_RESPONSE {
            return Err(Trouble::Odd);
        }
        // If we are inside a long SEARCH response line, consume digits without buffering the whole line.
        if self.streaming_search.is_some() {
            let mut done = false;
            let mut consumed = 0usize;
            for (i, &byte) in b.iter().enumerate() {
                consumed = i + 1;
                if let Some(st) = self.streaming_search.as_mut() {
                    if byte.is_ascii_digit() {
                        let d = u32::from(byte.wrapping_sub(b'0'));
                        match st.cur.unwrap_or(0).checked_mul(10).and_then(|v| v.checked_add(d)) {
                            Some(n) => st.cur = Some(n),
                            None => st.overflow = true,
                        }
                    } else if byte == b' ' || byte == b'\t' || byte == b'\r' {
                        st.flush();
                    } else if byte == b'\n' {
                        st.flush();
                        done = true;
                        break;
                    } else {
                        return Err(Trouble::Odd);
                    }
                }
            }
            if done {
                let rest = b.get(consumed..).unwrap_or(&[]);
                if rest.len() > MAX_RESPONSE {
                    return Err(Trouble::Odd);
                }
                self.buf.extend_from_slice(rest);
            }
            return Ok(());
        }
        // Check unbuffered line size so endless lines without CRLF fail fast.
        let new_len = self.buf.len().checked_add(b.len()).ok_or(Trouble::Odd)?;
        if new_len > MAX_RESPONSE {
            return Err(Trouble::Odd);
        }
        self.buf.extend_from_slice(b);
        Ok(())
    }
    fn compact(&mut self) {
        if self.pos > 0 {
            if self.pos >= self.buf.len() {
                self.buf.clear();
                self.pos = 0;
            } else if self.pos >= 4096 || self.pos * 2 >= self.buf.len() {
                let tail = self.buf.get(self.pos..).unwrap_or(&[]).to_vec();
                self.buf = tail;
                self.pos = 0;
            }
        }
    }
    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> Result<Option<Answer>, Trouble> {
        loop {
            if let Some(st) = self.streaming_search.as_mut() {
                // Drain bytes already in `buf` if any.
                let slice = self.buf.get(self.pos..).unwrap_or(&[]);
                if slice.is_empty() {
                    return Ok(None);
                }
                let mut done = false;
                let mut used = 0usize;
                for (i, &byte) in slice.iter().enumerate() {
                    used = i + 1;
                    if byte.is_ascii_digit() {
                        let d = u32::from(byte.wrapping_sub(b'0'));
                        match st.cur.unwrap_or(0).checked_mul(10).and_then(|v| v.checked_add(d)) {
                            Some(n) => st.cur = Some(n),
                            None => st.overflow = true,
                        }
                    } else if byte == b' ' || byte == b'\t' || byte == b'\r' {
                        st.flush();
                    } else if byte == b'\n' {
                        st.flush();
                        done = true;
                        break;
                    } else {
                        return Err(Trouble::Odd);
                    }
                }
                self.pos = self.pos.saturating_add(used);
                if done {
                    if let Some(st) = self.streaming_search.take() {
                        self.search_uids = false;
                        if st.overflow {
                            return Err(Trouble::Odd);
                        }
                        return Ok(Some(Answer::SearchList(st.count, st.top)));
                    }
                }
                return Ok(None);
            }

            let avail = self.buf.get(self.pos..).unwrap_or(&[]);
            if avail.is_empty() {
                return Ok(None);
            }

            // Fast path for huge `* SEARCH 1 2 3 ...` lines: stream digits without hitting MAX_LINE.
            if self.search_uids && avail.len() >= 9 {
                let starts_search = avail.starts_with(b"* SEARCH ") || avail.starts_with(b"* search ");
                let starts_empty = avail.starts_with(b"* SEARCH\r\n") || avail.starts_with(b"* search\r\n");
                if starts_empty {
                    self.pos = self.pos.saturating_add(10);
                    self.search_uids = false;
                    return Ok(Some(Answer::SearchList(0, Vec::new())));
                }
                if starts_search {
                    self.pos = self.pos.saturating_add(9);
                    self.streaming_search = Some(StreamSearch { count: 0, cur: None, overflow: false, top: Vec::new() });
                    continue;
                }
            } else if self.search_uids && avail.len() < 9 && b"* SEARCH ".starts_with(avail) {
                return Ok(None);
            }

            let Some(rel_nl) = avail.iter().position(|&c| c == b'\n') else {
                if avail.len() > MAX_LINE {
                    return Err(Trouble::Odd);
                }
                return Ok(None);
            };
            if rel_nl > MAX_LINE {
                return Err(Trouble::Odd);
            }

            let Some(parsed) = parse_response_at(avail)? else {
                // Need more bytes (e.g. for a literal `{N}\r\n<N bytes>`).
                return Ok(None);
            };
            let (ans, consumed) = parsed;
            self.pos = self.pos.saturating_add(consumed);
            if matches!(ans, Answer::Tagged { .. }) {
                self.total_read = 0;
                self.search_uids = false;
            }
            return Ok(Some(ans));
        }
    }
}

impl StreamSearch {
    fn flush(&mut self) {
        if let Some(uid) = self.cur.take() {
            if uid > 0 {
                self.count = self.count.saturating_add(1);
                if self.top.len() < MAX_MESSAGES {
                    self.top.push(uid);
                    self.top.sort_unstable();
                } else if let Some(first) = self.top.first().copied() {
                    if uid > first {
                        if let Some(slot) = self.top.first_mut() {
                            *slot = uid;
                        }
                        self.top.sort_unstable();
                    }
                }
            }
        }
    }
}

fn parse_response_at(input: &[u8]) -> Result<Option<(Answer, usize)>, Trouble> {
    let mut cur = Cursor::new(input);
    let Some(first_line) = cur.peek_line()? else { return Ok(None) };
    if first_line.starts_with(b"+") {
        let _ = cur.take_line()?;
        return Ok(Some((Answer::Continue, cur.pos)));
    }
    if first_line.starts_with(b"* ") {
        cur.advance(2)?;
        let ans = parse_untagged(&mut cur)?;
        return Ok(ans.map(|a| (a, cur.pos)));
    }
    if first_line.starts_with(b"A") || first_line.starts_with(b"a") {
        cur.advance(1)?;
        let tag = cur.read_u32_atom().ok_or(Trouble::Odd)?;
        cur.skip_spaces();
        let status = parse_status(&mut cur).ok_or(Trouble::Odd)?;
        cur.skip_spaces();
        let (code, caps, text) = parse_resp_code_and_text(&mut cur)?;
        return Ok(Some((Answer::Tagged { tag, status, code, caps, text }, cur.pos)));
    }
    // Skip blank CRLF lines from odd servers, otherwise reject.
    if first_line.is_empty() {
        let _ = cur.take_line()?;
        return Ok(Some((Answer::Other, cur.pos)));
    }
    Err(Trouble::Odd)
}

fn parse_untagged(cur: &mut Cursor<'_>) -> Result<Option<Answer>, Trouble> {
    let Some(word) = cur.peek_atom() else {
        let _ = cur.take_line()?;
        return Ok(Some(Answer::Other));
    };
    if word.eq_ignore_ascii_case(b"OK") || word.eq_ignore_ascii_case(b"NO") || word.eq_ignore_ascii_case(b"BAD") || word.eq_ignore_ascii_case(b"BYE") || word.eq_ignore_ascii_case(b"PREAUTH") {
        let status = parse_status(cur).ok_or(Trouble::Odd)?;
        cur.skip_spaces();
        let (code, caps, text) = parse_resp_code_and_text(cur)?;
        return Ok(Some(Answer::UntaggedStatus { status, code, caps, text }));
    }
    if word.eq_ignore_ascii_case(b"CAPABILITY") {
        cur.advance(word.len())?;
        let line = cur.take_line()?.ok_or(Trouble::Odd)?;
        let mut items = Vec::new();
        for part in line.split(|&b| b == b' ' || b == b'\t') {
            if !part.is_empty() {
                items.push(Item::Atom(part.to_vec()));
            }
        }
        return Ok(Some(Answer::Capability(Caps::from_items(&items))));
    }
    if word.eq_ignore_ascii_case(b"ESEARCH") {
        cur.advance(word.len())?;
        let line = cur.take_line()?.ok_or(Trouble::Odd)?;
        let mut count = 0u32;
        let mut iter = line.split(|&b| b == b' ' || b == b'\t' || b == b'(' || b == b')').filter(|s| !s.is_empty());
        while let Some(tok) = iter.next() {
            if tok.eq_ignore_ascii_case(b"COUNT") {
                if let Some(val) = iter.next() {
                    count = parse_u32_bytes(val).unwrap_or(0);
                }
            }
        }
        return Ok(Some(Answer::ESearchCount(count)));
    }
    if word.eq_ignore_ascii_case(b"SEARCH") {
        cur.advance(word.len())?;
        let line = cur.take_line()?.ok_or(Trouble::Odd)?;
        let mut st = StreamSearch { count: 0, cur: None, overflow: false, top: Vec::new() };
        for part in line.split(|&b| b == b' ' || b == b'\t').filter(|s| !s.is_empty()) {
            if let Some(uid) = parse_u32_bytes(part) {
                st.cur = Some(uid);
                st.flush();
            }
        }
        return Ok(Some(Answer::SearchCount(st.count)));
    }
    if let Some(n) = parse_u32_bytes(word) {
        cur.advance(word.len())?;
        cur.skip_spaces();
        let Some(kind) = cur.peek_atom() else {
            let _ = cur.take_line()?;
            return Ok(Some(Answer::Other));
        };
        if kind.eq_ignore_ascii_case(b"EXISTS") {
            let _ = cur.take_line()?;
            return Ok(Some(Answer::Exists(n)));
        }
        if kind.eq_ignore_ascii_case(b"RECENT") {
            let _ = cur.take_line()?;
            return Ok(Some(Answer::Recent(n)));
        }
        if kind.eq_ignore_ascii_case(b"EXPUNGE") {
            let _ = cur.take_line()?;
            return Ok(Some(Answer::Expunge(n)));
        }
        if kind.eq_ignore_ascii_case(b"FETCH") {
            cur.advance(kind.len())?;
            cur.skip_spaces();
            let Some(list) = cur.read_item(0)? else { return Ok(None) };
            let items = match list {
                Item::List(v) => v,
                _ => return Err(Trouble::Odd),
            };
            // Consume trailing spaces and CRLF if present.
            cur.skip_spaces();
            if cur.take_crlf() == Need::More {
                return Ok(None);
            }
            return Ok(Some(Answer::Fetch(n, items)));
        }
    }
    let _ = cur.take_line()?;
    Ok(Some(Answer::Other))
}

fn parse_status(cur: &mut Cursor<'_>) -> Option<Status> {
    let w = cur.peek_atom()?;
    let st = if w.eq_ignore_ascii_case(b"OK") {
        Status::Ok
    } else if w.eq_ignore_ascii_case(b"NO") {
        Status::No
    } else if w.eq_ignore_ascii_case(b"BAD") {
        Status::Bad
    } else if w.eq_ignore_ascii_case(b"BYE") {
        Status::Bye
    } else if w.eq_ignore_ascii_case(b"PREAUTH") {
        Status::PreAuth
    } else {
        return None;
    };
    let _ = cur.advance(w.len());
    Some(st)
}

type StatusLine = (Option<RespCode>, Option<Caps>, Vec<u8>);

fn parse_resp_code_and_text(cur: &mut Cursor<'_>) -> Result<StatusLine, Trouble> {
    let line = cur.take_line()?.ok_or(Trouble::Odd)?;
    let (code, caps, rest) = if let Some(after) = line.strip_prefix(b"[") {
        if let Some(end) = after.iter().position(|&b| b == b']') {
            let inside = after.get(..end).unwrap_or(&[]);
            let rest = after.get(end.saturating_add(1)..).unwrap_or(&[]);
            let (c, cp) = parse_code(inside);
            (Some(c), cp, rest.trim_ascii_start().to_vec())
        } else {
            (None, None, line.to_vec())
        }
    } else {
        (None, None, line.to_vec())
    };
    Ok((code, caps, rest))
}

fn parse_code(b: &[u8]) -> (RespCode, Option<Caps>) {
    let mut parts = b.split(|&c| c == b' ' || c == b'\t').filter(|s| !s.is_empty());
    let first = parts.next().unwrap_or(&[]);
    if first.eq_ignore_ascii_case(b"AUTHENTICATIONFAILED") {
        (RespCode::AuthFailed, None)
    } else if first.eq_ignore_ascii_case(b"EXPIRED") {
        (RespCode::Expired, None)
    } else if first.eq_ignore_ascii_case(b"AUTHORIZATIONFAILED") {
        (RespCode::AuthorizationFailed, None)
    } else if first.eq_ignore_ascii_case(b"UNAVAILABLE") {
        (RespCode::Unavailable, None)
    } else if first.eq_ignore_ascii_case(b"INUSE") {
        (RespCode::InUse, None)
    } else if first.eq_ignore_ascii_case(b"LIMIT") {
        (RespCode::Limit, None)
    } else if first.eq_ignore_ascii_case(b"UIDVALIDITY") {
        let v = parts.next().and_then(parse_u32_bytes).unwrap_or(0);
        (RespCode::UidValidity(v), None)
    } else if first.eq_ignore_ascii_case(b"CAPABILITY") {
        let items: Vec<Item> = parts.map(|p| Item::Atom(p.to_vec())).collect();
        (RespCode::Capability, Some(Caps::from_items(&items)))
    } else {
        (RespCode::Other, None)
    }
}

#[derive(PartialEq, Eq)]
enum Need {
    Done,
    More,
}

struct Cursor<'a> {
    b: &'a [u8],
    pos: usize,
}
impl<'a> Cursor<'a> {
    fn new(b: &'a [u8]) -> Self {
        Self { b, pos: 0 }
    }
    fn rest(&self) -> &'a [u8] {
        self.b.get(self.pos..).unwrap_or(&[])
    }
    fn peek(&self) -> Option<u8> {
        self.b.get(self.pos).copied()
    }
    fn advance(&mut self, n: usize) -> Result<(), Trouble> {
        let next = self.pos.checked_add(n).ok_or(Trouble::Odd)?;
        if next > self.b.len() {
            return Err(Trouble::Odd);
        }
        self.pos = next;
        Ok(())
    }
    fn skip_spaces(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t')) {
            self.pos = self.pos.saturating_add(1);
        }
    }
    fn take_crlf(&mut self) -> Need {
        match self.peek() {
            // A CR without the following LF is not a finished line. Emitting now would turn that LF into a blank response.
            Some(b'\r') => match self.b.get(self.pos.saturating_add(1)) {
                Some(&b'\n') => {
                    self.pos = self.pos.saturating_add(2);
                    Need::Done
                }
                Some(_) => {
                    self.pos = self.pos.saturating_add(1);
                    Need::Done
                }
                None => Need::More,
            },
            Some(b'\n') => {
                self.pos = self.pos.saturating_add(1);
                Need::Done
            }
            None => Need::More,
            Some(_) => Need::Done,
        }
    }
    fn peek_line(&self) -> Result<Option<&'a [u8]>, Trouble> {
        let rest = self.rest();
        let Some(nl) = rest.iter().position(|&c| c == b'\n') else {
            if rest.len() > MAX_LINE {
                return Err(Trouble::Odd);
            }
            return Ok(None);
        };
        if nl > MAX_LINE {
            return Err(Trouble::Odd);
        }
        let end = if nl > 0 && rest.get(nl.saturating_sub(1)) == Some(&b'\r') { nl.saturating_sub(1) } else { nl };
        Ok(Some(rest.get(..end).unwrap_or(&[])))
    }
    fn take_line(&mut self) -> Result<Option<&'a [u8]>, Trouble> {
        let rest = self.rest();
        let Some(nl) = rest.iter().position(|&c| c == b'\n') else {
            if rest.len() > MAX_LINE {
                return Err(Trouble::Odd);
            }
            return Ok(None);
        };
        if nl > MAX_LINE {
            return Err(Trouble::Odd);
        }
        let end = if nl > 0 && rest.get(nl.saturating_sub(1)) == Some(&b'\r') { nl.saturating_sub(1) } else { nl };
        let line = rest.get(..end).unwrap_or(&[]);
        self.pos = self.pos.saturating_add(nl.saturating_add(1));
        Ok(Some(line))
    }
    fn peek_atom(&self) -> Option<&'a [u8]> {
        let rest = self.rest();
        let end = rest.iter().position(|&c| matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')' | b'"' | b'{')).unwrap_or(rest.len());
        (end > 0).then(|| rest.get(..end).unwrap_or(&[]))
    }
    fn read_u32_atom(&mut self) -> Option<u32> {
        let w = self.peek_atom()?;
        let v = parse_u32_bytes(w)?;
        let _ = self.advance(w.len());
        Some(v)
    }
    fn read_item(&mut self, depth: usize) -> Result<Option<Item>, Trouble> {
        if depth > MAX_IMAP_DEPTH {
            return Err(Trouble::Odd);
        }
        self.skip_spaces();
        let Some(b) = self.peek() else { return Ok(None) };
        match b {
            b'(' => {
                self.pos = self.pos.saturating_add(1);
                let mut items = Vec::new();
                loop {
                    self.skip_spaces();
                    let Some(c) = self.peek() else { return Ok(None) };
                    if c == b')' {
                        self.pos = self.pos.saturating_add(1);
                        return Ok(Some(Item::List(items)));
                    }
                    if c == b'\r' || c == b'\n' {
                        return Err(Trouble::Odd);
                    }
                    let Some(item) = self.read_item(depth.saturating_add(1))? else { return Ok(None) };
                    items.push(item);
                    if items.len() > 512 {
                        return Err(Trouble::Odd);
                    }
                }
            }
            b'"' => self.read_quoted(),
            b'{' => self.read_literal(),
            b'\r' | b'\n' | b')' => Err(Trouble::Odd),
            _ => self.read_fetch_atom(),
        }
    }
    fn read_quoted(&mut self) -> Result<Option<Item>, Trouble> {
        self.pos = self.pos.saturating_add(1);
        let mut out = Vec::new();
        while let Some(c) = self.peek() {
            self.pos = self.pos.saturating_add(1);
            if c == b'"' {
                return Ok(Some(Item::Text(out)));
            }
            if c == b'\\' {
                let Some(esc) = self.peek() else { return Ok(None) };
                self.pos = self.pos.saturating_add(1);
                out.push(esc);
            } else if c == b'\r' || c == b'\n' {
                return Err(Trouble::Odd);
            } else {
                out.push(c);
            }
            if out.len() > MAX_LITERAL {
                return Err(Trouble::Odd);
            }
        }
        Ok(None)
    }
    fn read_literal(&mut self) -> Result<Option<Item>, Trouble> {
        self.pos = self.pos.saturating_add(1);
        let rest = self.rest();
        let Some(end) = rest.iter().position(|&c| c == b'}') else {
            if rest.len() > 16 {
                return Err(Trouble::Odd);
            }
            return Ok(None);
        };
        let digits = rest.get(..end).unwrap_or(&[]);
        // Reject literal+ or oversized literals immediately.
        let len_u32 = parse_u32_bytes(digits).ok_or(Trouble::Odd)?;
        let len = usize::try_from(len_u32).map_err(|_| Trouble::Odd)?;
        if len > MAX_LITERAL {
            return Err(Trouble::Odd);
        }
        self.pos = self.pos.saturating_add(end.saturating_add(1));
        match self.peek() {
            Some(b'\r') => {
                self.pos = self.pos.saturating_add(1);
                match self.peek() {
                    Some(b'\n') => self.pos = self.pos.saturating_add(1),
                    None => return Ok(None),
                    Some(_) => return Err(Trouble::Odd),
                }
            }
            Some(b'\n') => self.pos = self.pos.saturating_add(1),
            None => return Ok(None),
            Some(_) => return Err(Trouble::Odd),
        }
        let avail = self.rest();
        if avail.len() < len {
            return Ok(None);
        }
        let data = avail.get(..len).unwrap_or(&[]).to_vec();
        self.pos = self.pos.saturating_add(len);
        Ok(Some(Item::Text(data)))
    }
    /// Reads an atom, including bracketed sections like `BODY[HEADER.FIELDS (FROM SUBJECT)]<0>`.
    fn read_fetch_atom(&mut self) -> Result<Option<Item>, Trouble> {
        let start = self.pos;
        let mut brackets = 0usize;
        while let Some(c) = self.peek() {
            if c == b'[' {
                brackets = brackets.saturating_add(1);
                if brackets > 4 {
                    return Err(Trouble::Odd);
                }
                self.pos = self.pos.saturating_add(1);
                continue;
            }
            if c == b']' {
                brackets = brackets.saturating_sub(1);
                self.pos = self.pos.saturating_add(1);
                continue;
            }
            if brackets == 0 && matches!(c, b' ' | b'\t' | b'\r' | b'\n' | b'(' | b')' | b'"' | b'{') {
                break;
            }
            if c == b'\r' || c == b'\n' {
                return Err(Trouble::Odd);
            }
            self.pos = self.pos.saturating_add(1);
            if self.pos.saturating_sub(start) > MAX_LINE {
                return Err(Trouble::Odd);
            }
        }
        if brackets != 0 {
            return Ok(None);
        }
        let word = self.b.get(start..self.pos).unwrap_or(&[]);
        if word.is_empty() {
            return Err(Trouble::Odd);
        }
        if word.eq_ignore_ascii_case(b"NIL") {
            Ok(Some(Item::Nil))
        } else {
            Ok(Some(Item::Atom(word.to_vec())))
        }
    }
}

fn parse_u32_bytes(b: &[u8]) -> Option<u32> {
    if b.is_empty() || !b.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let mut n = 0u32;
    for &c in b {
        n = n.checked_mul(10)?.checked_add(u32::from(c.wrapping_sub(b'0')))?;
    }
    Some(n)
}

pub enum Command<'a> {
    Capability,
    StartTls,
    Login { user: &'a str, pass: &'a str },
    AuthPlain { user: &'a str, pass: &'a str },
    Examine,
    Select,
    CountUnread,
    RecentUnread { since: Date },
    Fetch(Vec<u32>),
    Seen(u32, bool),
    Idle,
    Done,
    Noop,
    Logout,
}

fn imap_quote(s: &str) -> Result<Vec<u8>, Trouble> {
    if has_control(s) {
        return Err(Trouble::Odd);
    }
    let mut out = Vec::with_capacity(s.len().saturating_add(2));
    out.push(b'"');
    for b in s.bytes() {
        if b == b'"' || b == b'\\' {
            out.push(b'\\');
        }
        out.push(b);
    }
    out.push(b'"');
    Ok(out)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn imap_date(d: Date) -> String {
    let m = usize::from(d.m.saturating_sub(1));
    let mon = MONTHS.get(m).copied().unwrap_or("Jan");
    format!("{:02}-{mon}-{:04}", d.d, d.y)
}

pub fn write(c: &Command<'_>, tag: u32, caps: &Caps) -> Result<Vec<u8>, Trouble> {
    let mut out = Vec::new();
    match c {
        Command::Done => {
            out.extend_from_slice(b"DONE\r\n");
            return Ok(out);
        }
        Command::Capability => out.extend_from_slice(format!("a{tag} CAPABILITY\r\n").as_bytes()),
        Command::StartTls => out.extend_from_slice(format!("a{tag} STARTTLS\r\n").as_bytes()),
        Command::Login { user, pass } => {
            if has_control(user) || has_control(pass) || user.is_empty() || pass.is_empty() {
                return Err(Trouble::Odd);
            }
            out.extend_from_slice(format!("a{tag} LOGIN ").as_bytes());
            out.extend_from_slice(&imap_quote(user)?);
            out.push(b' ');
            out.extend_from_slice(&imap_quote(pass)?);
            out.extend_from_slice(b"\r\n");
        }
        Command::AuthPlain { user, pass } => {
            if has_control(user) || has_control(pass) || user.is_empty() || pass.is_empty() {
                return Err(Trouble::Odd);
            }
            if !caps.auth_plain {
                return Err(Trouble::Odd);
            }
            let mut raw = Vec::with_capacity(user.len().saturating_add(pass.len()).saturating_add(2));
            raw.push(0);
            raw.extend_from_slice(user.as_bytes());
            raw.push(0);
            raw.extend_from_slice(pass.as_bytes());
            let b64 = encode_base64(&raw);
            // Zero the temporary raw credential buffer.
            for byte in &mut raw {
                unsafe { std::ptr::write_volatile(byte, 0) };
            }
            if caps.sasl_ir {
                out.extend_from_slice(format!("a{tag} AUTHENTICATE PLAIN {b64}\r\n").as_bytes());
            } else {
                out.extend_from_slice(format!("a{tag} AUTHENTICATE PLAIN\r\n").as_bytes());
            }
        }
        Command::Examine => out.extend_from_slice(format!("a{tag} EXAMINE INBOX\r\n").as_bytes()),
        Command::Select => out.extend_from_slice(format!("a{tag} SELECT INBOX\r\n").as_bytes()),
        Command::CountUnread => {
            if caps.esearch {
                out.extend_from_slice(format!("a{tag} UID SEARCH RETURN (COUNT) UNSEEN\r\n").as_bytes());
            } else {
                out.extend_from_slice(format!("a{tag} UID SEARCH UNSEEN\r\n").as_bytes());
            }
        }
        Command::RecentUnread { since } => {
            let d = imap_date(*since);
            out.extend_from_slice(format!("a{tag} UID SEARCH UNSEEN SINCE {d}\r\n").as_bytes());
        }
        Command::Fetch(uids) => {
            if uids.is_empty() {
                return Err(Trouble::Odd);
            }
            let set: Vec<String> = uids.iter().take(MAX_MESSAGES).map(u32::to_string).collect();
            let gm = if caps.gmail { " X-GM-THRID" } else { "" };
            out.extend_from_slice(
                format!(
                    "a{tag} UID FETCH {} (UID INTERNALDATE{gm} BODY.PEEK[HEADER.FIELDS (FROM SUBJECT DATE CONTENT-TYPE CONTENT-TRANSFER-ENCODING)]<0.{MAX_HEADERS}> BODY.PEEK[TEXT]<0.{MAX_BODY}>)\r\n",
                    set.join(",")
                )
                .as_bytes(),
            );
        }
        Command::Seen(uid, seen) => {
            let op = if *seen { "+FLAGS.SILENT" } else { "-FLAGS.SILENT" };
            out.extend_from_slice(format!("a{tag} UID STORE {uid} {op} (\\Seen)\r\n").as_bytes());
        }
        Command::Idle => out.extend_from_slice(format!("a{tag} IDLE\r\n").as_bytes()),
        Command::Noop => out.extend_from_slice(format!("a{tag} NOOP\r\n").as_bytes()),
        Command::Logout => out.extend_from_slice(format!("a{tag} LOGOUT\r\n").as_bytes()),
    }
    Ok(out)
}

pub fn encode_plain_sasl(user: &str, pass: &str) -> Result<Vec<u8>, Trouble> {
    if has_control(user) || has_control(pass) || user.is_empty() || pass.is_empty() {
        return Err(Trouble::Odd);
    }
    let mut raw = Vec::with_capacity(user.len().saturating_add(pass.len()).saturating_add(2));
    raw.push(0);
    raw.extend_from_slice(user.as_bytes());
    raw.push(0);
    raw.extend_from_slice(pass.as_bytes());
    let mut out = encode_base64(&raw).into_bytes();
    for byte in &mut raw {
        unsafe { std::ptr::write_volatile(byte, 0) };
    }
    out.extend_from_slice(b"\r\n");
    Ok(out)
}

pub fn encode_base64(input: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3).saturating_mul(4));
    let mut i = 0usize;
    while i < input.len() {
        let b0 = input.get(i).copied().unwrap_or(0);
        let b1 = input.get(i.saturating_add(1)).copied();
        let b2 = input.get(i.saturating_add(2)).copied();
        let n = (u32::from(b0) << 16) | (u32::from(b1.unwrap_or(0)) << 8) | u32::from(b2.unwrap_or(0));
        let idx = |shift: u32| usize::try_from((n >> shift) & 63).unwrap_or(0);
        for (k, ch) in [(18, true), (12, true), (6, b1.is_some()), (0, b2.is_some())] {
            if ch {
                if let Some(&byte) = T.get(idx(k)) {
                    out.push(char::from(byte));
                }
            } else {
                out.push('=');
            }
        }
        i = i.saturating_add(3);
    }
    out
}

pub fn decode_base64(input: &[u8], limit: usize) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for &b in input {
        let v = match b {
            b'A'..=b'Z' => b.wrapping_sub(b'A'),
            b'a'..=b'z' => b.wrapping_sub(b'a').wrapping_add(26),
            b'0'..=b'9' => b.wrapping_sub(b'0').wrapping_add(52),
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | u32::from(v);
        bits = bits.saturating_add(6);
        if bits >= 8 {
            bits = bits.saturating_sub(8);
            out.push(((buf >> bits) & 0xFF) as u8);
            if out.len() >= limit {
                break;
            }
        }
    }
    out
}

pub fn decode_qp(input: &[u8], limit: usize, underscore_space: bool) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < input.len() && out.len() < limit {
        let b = input.get(i).copied().unwrap_or(0);
        if underscore_space && b == b'_' {
            out.push(b' ');
            i = i.saturating_add(1);
        } else if b == b'=' {
            let b1 = input.get(i.saturating_add(1)).copied();
            let b2 = input.get(i.saturating_add(2)).copied();
            match (b1, b2) {
                (Some(b'\r'), Some(b'\n')) => i = i.saturating_add(3),
                (Some(b'\n'), _) => i = i.saturating_add(2),
                (Some(h1), Some(h2)) => {
                    if let (Some(v1), Some(v2)) = (hex_val(h1), hex_val(h2)) {
                        out.push((v1 << 4) | v2);
                        i = i.saturating_add(3);
                    } else {
                        out.push(b'=');
                        i = i.saturating_add(1);
                    }
                }
                _ => {
                    out.push(b'=');
                    i = i.saturating_add(1);
                }
            }
        } else {
            out.push(b);
            i = i.saturating_add(1);
        }
    }
    out
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b.wrapping_sub(b'0')),
        b'A'..=b'F' => Some(b.wrapping_sub(b'A').wrapping_add(10)),
        b'a'..=b'f' => Some(b.wrapping_sub(b'a').wrapping_add(10)),
        _ => None,
    }
}

/// Converts a `FETCH` item list into a sanitized `Mail`. Never panics on malformed server data.
pub fn mail(items: &[Item], decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> Option<Mail> {
    let mut uid = 0u32;
    let mut thread = None;
    let mut at = 0i64;
    let mut headers = Vec::new();
    let mut body = Vec::new();
    let mut i = 0usize;
    while i.saturating_add(1) < items.len() {
        let key = match items.get(i) {
            Some(Item::Atom(b) | Item::Text(b)) => String::from_utf8_lossy(b).to_ascii_uppercase(),
            _ => {
                i = i.saturating_add(2);
                continue;
            }
        };
        let val = items.get(i.saturating_add(1));
        if key == "UID" {
            if let Some(Item::Atom(b) | Item::Text(b)) = val {
                uid = parse_u32_bytes(b).unwrap_or(0);
            }
        } else if key == "X-GM-THRID" {
            if let Some(Item::Atom(b) | Item::Text(b)) = val {
                thread = String::from_utf8_lossy(b).parse::<u64>().ok();
            }
        } else if key == "INTERNALDATE" {
            if let Some(Item::Text(b) | Item::Atom(b)) = val {
                at = parse_internal_date(&String::from_utf8_lossy(b)).unwrap_or(0);
            }
        } else if key.starts_with("BODY[HEADER") {
            if let Some(Item::Text(b)) = val {
                headers = b.iter().copied().take(MAX_HEADERS).collect();
            }
        } else if key.starts_with("BODY[TEXT") {
            if let Some(Item::Text(b)) = val {
                body = b.iter().copied().take(MAX_BODY).collect();
            }
        }
        i = i.saturating_add(2);
    }
    if uid == 0 {
        return None;
    }
    let hdrs = parse_headers(&headers);
    let raw_from = header_val(&hdrs, "from").unwrap_or("");
    let raw_subject = header_val(&hdrs, "subject").unwrap_or("");
    let ctype = header_val(&hdrs, "content-type").unwrap_or("text/plain; charset=utf-8");
    let cte = header_val(&hdrs, "content-transfer-encoding").unwrap_or("");
    if at == 0 {
        if let Some(d) = header_val(&hdrs, "date") {
            at = parse_rfc2822_date(d).unwrap_or(0);
        }
    }
    let (name, address) = parse_from(&decode_words(raw_from, decode));
    let subject = harmless(&decode_words(raw_subject, decode), MAX_SUBJECT);
    let start = start_of(ctype, cte, &body, decode);
    Some(Mail { uid, name, address, subject, start, at, thread })
}

fn parse_headers(raw: &[u8]) -> Vec<(String, String)> {
    let text = String::from_utf8_lossy(raw);
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            break;
        }
        if line.starts_with(' ') || line.starts_with('\t') {
            if let Some(last) = out.last_mut() {
                if last.1.len() < 4096 {
                    last.1.push(' ');
                    last.1.push_str(line.trim());
                }
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            out.push((k.trim().to_ascii_lowercase(), v.trim().to_string()));
            if out.len() >= 64 {
                break;
            }
        }
    }
    out
}

fn header_val<'a>(hdrs: &'a [(String, String)], name: &str) -> Option<&'a str> {
    hdrs.iter().find(|(k, _)| k == name).map(|(_, v)| v.as_str())
}

/// Decodes RFC 2047 encoded words `=?charset?B/Q?...?=` without panicking on malformed tokens.
pub fn decode_words(input: &str, decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> String {
    let mut out = String::new();
    let mut rest = input;
    let mut last_was_word = false;
    while let Some(pos) = rest.find("=?") {
        let before = rest.get(..pos).unwrap_or("");
        if !(last_was_word && before.chars().all(|c| c.is_whitespace())) {
            out.push_str(before);
        }
        let after = rest.get(pos.saturating_add(2)..).unwrap_or("");
        let Some((charset, tail)) = after.split_once('?') else {
            out.push_str("=?");
            rest = after;
            last_was_word = false;
            continue;
        };
        let Some((enc, tail2)) = tail.split_once('?') else {
            out.push_str("=?");
            rest = after;
            last_was_word = false;
            continue;
        };
        let Some((payload, tail3)) = tail2.split_once("?=") else {
            out.push_str("=?");
            rest = after;
            last_was_word = false;
            continue;
        };
        let decoded = if enc.eq_ignore_ascii_case("B") {
            let bytes = decode_base64(payload.as_bytes(), MAX_LINE);
            decode_charset(charset, &bytes, decode)
        } else if enc.eq_ignore_ascii_case("Q") {
            let bytes = decode_qp(payload.as_bytes(), MAX_LINE, true);
            decode_charset(charset, &bytes, decode)
        } else {
            None
        };
        if let Some(s) = decoded {
            out.push_str(&s);
            last_was_word = true;
        } else {
            out.push_str("=?");
            out.push_str(charset);
            out.push('?');
            out.push_str(enc);
            out.push('?');
            out.push_str(payload);
            out.push_str("?=");
            last_was_word = false;
        }
        rest = tail3;
        if out.len() > MAX_LINE {
            break;
        }
    }
    out.push_str(rest);
    out
}

fn decode_charset(charset: &str, bytes: &[u8], decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> Option<String> {
    let cs = charset.trim().to_ascii_lowercase();
    if cs.is_empty() || cs == "utf-8" || cs == "utf8" || cs == "us-ascii" || cs == "ascii" {
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    decode(&cs, bytes).or_else(|| Some(String::from_utf8_lossy(bytes).into_owned()))
}

fn parse_from(raw: &str) -> (String, String) {
    let clean = harmless(raw, MAX_NAME.saturating_add(254));
    let (name_part, addr_part) = if let (Some(lt), Some(gt)) = (clean.rfind('<'), clean.rfind('>')) {
        if lt < gt {
            (clean.get(..lt).unwrap_or("").trim().trim_matches('"'), clean.get(lt.saturating_add(1)..gt).unwrap_or("").trim())
        } else {
            ("", clean.as_str())
        }
    } else if clean.contains('@') {
        ("", clean.as_str())
    } else {
        (clean.as_str(), "")
    };
    let address = harmless(addr_part, 254).trim().to_string();
    let name = harmless(name_part, MAX_NAME).trim().to_string();
    safe_sender(&name, &address)
}

/// If a display name contains another email address, show the real address instead of the deceptive name.
pub fn safe_sender(name: &str, address: &str) -> (String, String) {
    let clean_addr = harmless(address, 254).trim().to_string();
    let clean_name = harmless(name, MAX_NAME).trim().to_string();
    if clean_name.is_empty() {
        return (clean_addr.clone(), clean_addr);
    }
    if contains_other_email(&clean_name, &clean_addr) {
        return (clean_addr.clone(), clean_addr);
    }
    (clean_name, clean_addr)
}

/// Fullwidth and small-form `@` / `.`, plus the ideographic full stop, folded so a lookalike address is still an address.
fn fold_email_marks(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\u{FF20}' | '\u{FE6B}' => '@',
            '\u{FF0E}' | '\u{FE52}' | '\u{3002}' => '.',
            c => c,
        })
        .collect()
}

fn contains_other_email(text: &str, real: &str) -> bool {
    let real_lower = fold_email_marks(real).to_ascii_lowercase();
    let text = fold_email_marks(text);
    for tok in text.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '[' | ']' | '"' | '\'' | ',' | ';')) {
        if let Some((local, domain)) = tok.split_once('@') {
            if !local.is_empty() && !domain.is_empty() && domain.contains('.') && tok.to_ascii_lowercase() != real_lower {
                return true;
            }
        }
    }
    false
}

/// One From line. The real address is kept whole; only the display name is shortened to `max_w`.
pub fn sender_line(name: &str, address: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    if name.is_empty() || name == address {
        return address.to_string();
    }
    let suffix = format!(" <{address}>");
    let whole = format!("{name}{suffix}");
    if max_w.is_nan() || max_w <= 0.0 || measure(&whole) <= max_w + 0.05 {
        return whole;
    }
    let chars: Vec<char> = name.chars().collect();
    let mut lo = 0usize;
    let mut hi = chars.len();
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        let prefix: String = chars.iter().take(mid).collect();
        let candidate = format!("{prefix}…{suffix}");
        if measure(&candidate) <= max_w + 0.05 {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    if lo > 0 {
        let prefix: String = chars.iter().take(lo).collect();
        return format!("{prefix}…{suffix}");
    }
    let ell = format!("…{suffix}");
    if measure(&ell) <= max_w + 0.05 {
        ell
    } else {
        address.to_string()
    }
}

/// The typed IMAP password, a copy of it, or the same letters with the spaces removed.
/// Shorter than 8 non-space characters, only the text itself (spaces ignored) matches, so ordinary words stay.
pub fn holds_password(text: &str, password: &str) -> bool {
    let pw = password.trim();
    if pw.is_empty() {
        return false;
    }
    if text.trim() == pw {
        return true;
    }
    let needle: String = pw.chars().filter(|c| !c.is_whitespace()).collect();
    if needle.is_empty() {
        return false;
    }
    let hay: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    hay == needle || (needle.len() >= 8 && hay.contains(&needle))
}

/// Extracts plain preview text from a single MIME part or multipart body. Never follows URLs or loads images.
pub fn start_of(kind: &str, encoding: &str, body: &[u8], decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> String {
    let mut parts_seen = 0usize;
    let body = body.get(..body.len().min(MAX_BODY)).unwrap_or(body);
    let text = extract_mime(kind, encoding, body, 0, &mut parts_seen, decode).unwrap_or_default();
    harmless(&text, MAX_START)
}

fn extract_mime(kind: &str, encoding: &str, body: &[u8], depth: usize, parts_seen: &mut usize, decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> Option<String> {
    if depth > MAX_MIME_DEPTH || *parts_seen >= MAX_MIME_PARTS {
        return None;
    }
    let lower = kind.to_ascii_lowercase();
    let main = lower.split(';').next().unwrap_or("").trim();
    if main.starts_with("multipart/") {
        let boundary = mime_param(kind, "boundary")?;
        if boundary.is_empty() || boundary.len() > 128 {
            return None;
        }
        let delim = format!("--{boundary}");
        let text = String::from_utf8_lossy(body);
        let mut html_fallback: Option<String> = None;
        for chunk in text.split(delim.as_str()).skip(1) {
            if chunk.starts_with("--") {
                break;
            }
            *parts_seen = parts_seen.saturating_add(1);
            if *parts_seen > MAX_MIME_PARTS {
                break;
            }
            let chunk = chunk.strip_prefix("\r\n").or_else(|| chunk.strip_prefix('\n')).unwrap_or(chunk);
            let (raw_hdr, raw_body) = split_header_body(chunk);
            let hdrs = parse_headers(raw_hdr.as_bytes());
            let ct = header_val(&hdrs, "content-type").unwrap_or("text/plain; charset=utf-8");
            let cte = header_val(&hdrs, "content-transfer-encoding").unwrap_or("");
            let ct_main = ct.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            if ct_main == "text/plain" {
                let s = decode_part(ct, cte, raw_body.as_bytes(), decode);
                if !s.trim().is_empty() {
                    return Some(s);
                }
            } else if ct_main == "text/html" && html_fallback.is_none() {
                let s = decode_part(ct, cte, raw_body.as_bytes(), decode);
                let plain = html_text(&s, MAX_START);
                if !plain.is_empty() {
                    html_fallback = Some(plain);
                }
            } else if ct_main.starts_with("multipart/") {
                if let Some(s) = extract_mime(ct, cte, raw_body.as_bytes(), depth.saturating_add(1), parts_seen, decode) {
                    if !s.trim().is_empty() {
                        return Some(s);
                    }
                }
            }
        }
        return html_fallback;
    }
    if main == "text/plain" || main.is_empty() {
        return Some(decode_part(kind, encoding, body, decode));
    }
    if main == "text/html" {
        let s = decode_part(kind, encoding, body, decode);
        return Some(html_text(&s, MAX_START));
    }
    None
}

fn decode_part(kind: &str, encoding: &str, body: &[u8], decode: &dyn Fn(&str, &[u8]) -> Option<String>) -> String {
    let enc = encoding.trim().to_ascii_lowercase();
    let bytes = if enc == "base64" {
        decode_base64(body, MAX_BODY)
    } else if enc == "quoted-printable" {
        decode_qp(body, MAX_BODY, false)
    } else {
        body.get(..body.len().min(MAX_BODY)).unwrap_or(body).to_vec()
    };
    let charset = mime_param(kind, "charset").unwrap_or_else(|| "utf-8".into());
    decode_charset(&charset, &bytes, decode).unwrap_or_else(|| String::from_utf8_lossy(&bytes).into_owned())
}

fn split_header_body(s: &str) -> (&str, &str) {
    if let Some((h, b)) = s.split_once("\r\n\r\n") {
        (h, b)
    } else if let Some((h, b)) = s.split_once("\n\n") {
        (h, b)
    } else {
        ("", s)
    }
}

fn mime_param(header: &str, name: &str) -> Option<String> {
    for part in header.split(';').skip(1) {
        let (k, v) = part.split_once('=')?;
        if k.trim().eq_ignore_ascii_case(name) {
            return Some(v.trim().trim_matches('"').to_string());
        }
    }
    None
}

/// Pulls plain text out of HTML while skipping `script`, `style`, `head`, `noscript`, `svg` and comments.
pub fn html_text(html: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut skip_tag: Option<&'static str> = None;
    let mut chars = html.chars().peekable();
    while let Some(c) = chars.next() {
        if out.chars().count() >= limit.saturating_mul(2) {
            break;
        }
        if c == '<' {
            // Check comment <!-- ... -->
            let mut tag = String::new();
            let mut closed = false;
            for tc in chars.by_ref() {
                if tc == '>' {
                    closed = true;
                    break;
                }
                if tag.len() < 128 {
                    tag.push(tc);
                }
                if tag.starts_with("!--") && tag.ends_with("--") {
                    // Consume until '>'
                    for cc in chars.by_ref() {
                        if cc == '>' {
                            closed = true;
                            break;
                        }
                    }
                    break;
                }
            }
            if !closed {
                break;
            }
            if tag.starts_with("!--") {
                continue;
            }
            let ttrim = tag.trim();
            let is_end = ttrim.starts_with('/');
            let name: String = ttrim.trim_start_matches('/').chars().take_while(|ch| ch.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
            if let Some(st) = skip_tag {
                if is_end && name == st {
                    skip_tag = None;
                }
                continue;
            }
            if !is_end {
                match name.as_str() {
                    "script" => skip_tag = Some("script"),
                    "style" => skip_tag = Some("style"),
                    "head" => skip_tag = Some("head"),
                    "noscript" => skip_tag = Some("noscript"),
                    "template" => skip_tag = Some("template"),
                    "svg" => skip_tag = Some("svg"),
                    "br" | "p" | "div" | "li" | "tr" | "td" | "th" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => out.push(' '),
                    _ => {}
                }
            } else if matches!(name.as_str(), "p" | "div" | "li" | "tr" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6") {
                out.push(' ');
            }
            continue;
        }
        if skip_tag.is_some() {
            continue;
        }
        if c == '&' {
            let mut ent = String::new();
            let mut found = false;
            while let Some(&ec) = chars.peek() {
                if ec == ';' {
                    chars.next();
                    found = true;
                    break;
                }
                if ent.len() >= 10 || ec.is_whitespace() || ec == '<' {
                    break;
                }
                ent.push(ec);
                chars.next();
            }
            if found {
                if let Some(ch) = html_entity(&ent) {
                    out.push(ch);
                    continue;
                }
            }
            out.push('&');
            out.push_str(&ent);
            continue;
        }
        out.push(c);
    }
    harmless(&out, limit)
}

fn html_entity(e: &str) -> Option<char> {
    match e {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" | "#39" => Some('\''),
        "nbsp" => Some(' '),
        "ndash" => Some('–'),
        "mdash" => Some('—'),
        "hellip" => Some('…'),
        s if s.starts_with("#x") || s.starts_with("#X") => {
            let hex = s.get(2..)?;
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        }
        s if s.starts_with('#') => {
            let dec = s.get(1..)?;
            dec.parse::<u32>().ok().and_then(char::from_u32)
        }
        _ => None,
    }
}

/// Removes control, bidi override and invisible characters, collapses to one line, and truncates to `limit` chars.
pub fn harmless(s: &str, limit: usize) -> String {
    let mut out = String::new();
    let mut space = false;
    let mut count = 0usize;
    for c in s.chars() {
        if count >= limit {
            break;
        }
        if is_hidden(c) {
            continue;
        }
        if c.is_control() || c.is_whitespace() {
            if !out.is_empty() {
                space = true;
            }
            continue;
        }
        if space {
            out.push(' ');
            count = count.saturating_add(1);
            if count >= limit {
                break;
            }
            space = false;
        }
        out.push(c);
        count = count.saturating_add(1);
    }
    out
}

fn is_hidden(c: char) -> bool {
    matches!(
        c,
        '\u{00AD}'
            | '\u{034F}'
            | '\u{061C}'
            | '\u{115F}'
            | '\u{1160}'
            | '\u{17B4}'
            | '\u{17B5}'
            | '\u{180E}'
            | '\u{200B}'..='\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2060}'..='\u{2069}'
            | '\u{3164}'
            | '\u{FEFF}'
            | '\u{FFA0}'
    )
}

/// Builds a fixed HTTPS webmail link. Never uses any URL read from a message.
pub fn web_page(a: &Account, m: Option<&Mail>) -> Option<String> {
    match a.kind {
        Kind::Gmail => {
            let mut url = String::from("https://mail.google.com/mail/");
            if !a.address.is_empty() {
                url.push_str("?authuser=");
                url.push_str(&percent_encode(&a.address));
            }
            if let Some(tid) = m.and_then(|x| x.thread) {
                url.push_str(&format!("#all/{tid:x}"));
            }
            Some(url)
        }
        Kind::ICloud => Some("https://www.icloud.com/mail/".to_string()),
        Kind::Yahoo => Some("https://mail.yahoo.com/".to_string()),
        Kind::Other => match &a.open {
            Open::Web(u) if valid_https(u) => Some(u.clone()),
            _ => None,
        },
    }
}

fn percent_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Backoff schedule. `None` means stop retrying until the user acts.
#[derive(Clone, Debug, Default)]
pub struct Retry {
    pub tries: u32,
}
impl Retry {
    pub fn worked(&mut self) {
        self.tries = 0;
    }
    /// `chance` is a value in `0.0..=1.0` for +/-20% jitter.
    pub fn after(&mut self, t: Trouble, chance: f32) -> Option<Duration> {
        if t.permanent() {
            return None;
        }
        let c = chance.clamp(0.0, 1.0);
        let jitter = 0.8 + 0.4 * f64::from(c);
        match t {
            Trouble::NoCode | Trouble::Odd => {
                // Up to 3 tries: right away, 15 min, 4 h, then stop.
                let secs = match self.tries {
                    0 => 0.0,
                    1 => 15.0 * 60.0,
                    2 => 4.0 * 3600.0,
                    _ => return None,
                };
                self.tries = self.tries.saturating_add(1);
                Some(Duration::from_secs_f64(secs * jitter))
            }
            Trouble::Offline | Trouble::Busy => {
                let secs = match self.tries {
                    0 => 15.0,
                    1 => 30.0,
                    2 => 60.0,
                    3 => 120.0,
                    4 => 300.0,
                    _ => 900.0,
                };
                self.tries = self.tries.saturating_add(1);
                Some(Duration::from_secs_f64(secs * jitter))
            }
            _ => None,
        }
    }
}

/// Persisted per-account state (`mail.json`). Never stores senders, subjects or bodies.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Kept {
    pub validity: u32,
    pub last: u32,
    pub stopped: Option<Trouble>,
}
impl Kept {
    /// Returns UIDs that are genuinely new and should be announced.
    /// First sync and `UIDVALIDITY` changes never announce old mail.
    pub fn news(&mut self, validity: u32, all: &[Mail]) -> Vec<u32> {
        let max_uid = all.iter().map(|m| m.uid).max().unwrap_or(0);
        if self.validity == 0 || self.validity != validity {
            self.validity = validity;
            self.last = max_uid;
            return Vec::new();
        }
        let mut fresh: Vec<u32> = all.iter().map(|m| m.uid).filter(|&u| u > self.last).collect();
        fresh.sort_unstable();
        if max_uid > self.last {
            self.last = max_uid;
        }
        fresh
    }
}

fn parse_internal_date(s: &str) -> Option<i64> {
    // Example: 02-Jan-2027 12:34:56 +0100
    let mut parts = s.split_whitespace();
    let dmy = parts.next()?;
    let hms = parts.next()?;
    let tz = parts.next().unwrap_or("+0000");
    let mut dp = dmy.split('-');
    let day = dp.next()?.parse::<u8>().ok()?;
    let mon_s = dp.next()?;
    let year = dp.next()?.parse::<i32>().ok()?;
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(mon_s))? as u8 + 1;
    let mut tp = hms.split(':');
    let hh = tp.next()?.parse::<i64>().ok()?;
    let mm = tp.next()?.parse::<i64>().ok()?;
    let ss = tp.next()?.parse::<i64>().ok()?;
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = Date::new(year, month, day).days();
    let offset = parse_tz_offset(tz);
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - offset)
}

fn parse_rfc2822_date(s: &str) -> Option<i64> {
    // Example: Sat, 02 Jan 2027 12:34:56 +0100
    let after = s.split_once(',').map_or(s, |(_, r)| r);
    let mut parts = after.split_whitespace();
    let day = parts.next()?.parse::<u8>().ok()?;
    let mon_s = parts.next()?;
    let year = parts.next()?.parse::<i32>().ok()?;
    let hms = parts.next()?;
    let tz = parts.next().unwrap_or("+0000");
    let month = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(mon_s))? as u8 + 1;
    let mut tp = hms.split(':');
    let hh = tp.next()?.parse::<i64>().ok()?;
    let mm = tp.next()?.parse::<i64>().ok()?;
    let ss = tp.next().and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    if !(1970..=9999).contains(&year) || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let days = Date::new(year, month, day).days();
    let offset = parse_tz_offset(tz);
    Some(days * 86_400 + hh * 3600 + mm * 60 + ss - offset)
}

fn parse_tz_offset(tz: &str) -> i64 {
    if tz.len() != 5 {
        return 0;
    }
    let sign = match tz.as_bytes().first() {
        Some(b'+') => 1i64,
        Some(b'-') => -1i64,
        _ => return 0,
    };
    let hh = tz.get(1..3).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    let mm = tz.get(3..5).and_then(|x| x.parse::<i64>().ok()).unwrap_or(0);
    sign * (hh * 3600 + mm * 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn noop_decode(_: &str, b: &[u8]) -> Option<String> {
        Some(String::from_utf8_lossy(b).into_owned())
    }

    #[test]
    fn nothing_is_on_by_itself() {
        let cfg = MailCfg::default();
        assert!(!cfg.on);
        assert!(cfg.tell && cfg.words && !cfg.in_pill);
        assert_eq!(cfg.every, 10);
        assert!(cfg.accounts.is_empty());
    }

    #[test]
    fn repair_bounds_and_uniqueness() {
        let mut cfg = MailCfg {
            every: 1,
            accounts: (0..12)
                .map(|i| Account {
                    id: "dup".into(),
                    kind: Kind::Gmail,
                    address: format!("user{i}@gmail.com"),
                    host: "evil.example\r\n".into(),
                    port: 143,
                    tls: Tls::Start,
                    open: Open::Web("javascript:alert(1)".into()),
                    pin: "abc".into(),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        cfg.repair();
        assert_eq!(cfg.every, 5);
        assert_eq!(cfg.accounts.len(), 8);
        let ids: HashSet<_> = cfg.accounts.iter().map(|a| a.id.as_str()).collect();
        assert_eq!(ids.len(), 8);
        for a in &cfg.accounts {
            assert_eq!(a.host, "imap.gmail.com");
            assert_eq!(a.port, 993);
            assert_eq!(a.tls, Tls::Direct);
            assert!(a.pin.is_empty());
            assert_eq!(a.open, Open::Web(String::new()));
        }
    }

    #[test]
    fn reader_handles_every_byte_split() {
        let hdr = b"From: Alice <a@b.c>\r\nSubject: Hi\r\n\r\n";
        let body = b"Hello";
        let sample_s = format!(
            "* OK [CAPABILITY IMAP4rev1 IDLE AUTH=PLAIN SASL-IR] ready\r\n* 2 FETCH (UID 42 INTERNALDATE \"02-Jan-2027 10:00:00 +0000\" X-GM-THRID 255 BODY[HEADER.FIELDS (FROM SUBJECT)] {{{}}}\r\n{} BODY[TEXT]<0> {{{}}}\r\n{})\r\na1 OK done\r\n",
            hdr.len(),
            String::from_utf8_lossy(hdr),
            body.len(),
            String::from_utf8_lossy(body)
        );
        let sample = sample_s.as_bytes();
        for split in 1..sample.len() {
            let mut r = Reader::new();
            r.feed(&sample[..split]).unwrap();
            let mut got = Vec::new();
            while let Some(a) = r.next().unwrap() {
                got.push(a);
            }
            r.feed(&sample[split..]).unwrap();
            while let Some(a) = r.next().unwrap() {
                got.push(a);
            }
            assert_eq!(got.len(), 3, "split={split}");
            assert!(matches!(got[0], Answer::UntaggedStatus { status: Status::Ok, .. }));
            assert!(matches!(got[1], Answer::Fetch(2, _)));
            assert!(matches!(got[2], Answer::Tagged { tag: 1, status: Status::Ok, .. }));
        }
    }

    #[test]
    fn reader_enforces_limits() {
        let mut r = Reader::new();
        assert_eq!(r.feed(&vec![b'x'; MAX_LINE + 10]).and_then(|_| r.next()), Err(Trouble::Odd));

        let mut r = Reader::new();
        assert_eq!(r.feed(b"* 1 FETCH (BODY[TEXT] {9999999}\r\n").and_then(|_| r.next()), Err(Trouble::Odd));

        let mut r = Reader::new();
        let nested = format!("* 1 FETCH {}\r\n", "(".repeat(MAX_IMAP_DEPTH + 4));
        assert_eq!(r.feed(nested.as_bytes()).and_then(|_| r.next()), Err(Trouble::Odd));

        let mut r = Reader::new();
        assert_eq!(r.feed(&vec![b'a'; MAX_RESPONSE + 1]), Err(Trouble::Odd));
    }

    #[test]
    fn reader_streams_fifty_thousand_uids() {
        let mut r = Reader::new();
        r.expect_search();
        r.feed(b"* SEARCH").unwrap();
        let mut chunk = String::new();
        for u in 1..=50_000u32 {
            chunk.push(' ');
            chunk.push_str(&u.to_string());
            if chunk.len() > 2048 {
                r.feed(chunk.as_bytes()).unwrap();
                chunk.clear();
            }
        }
        chunk.push_str("\r\n");
        r.feed(chunk.as_bytes()).unwrap();
        match r.next().unwrap() {
            Some(Answer::SearchList(count, top)) => {
                assert_eq!(count, 50_000);
                assert_eq!(top.len(), MAX_MESSAGES);
                assert_eq!(*top.last().unwrap(), 50_000);
                assert_eq!(*top.first().unwrap(), 50_000 - MAX_MESSAGES as u32 + 1);
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn reader_survives_hundred_thousand_random_inputs() {
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        let alphabet = b"*+a0123456789()[]{}\r\n\"\\ OKNOBADBYEUTFCHISRH\0\xff";
        for _ in 0..100_000 {
            let len = (next() % 48) as usize;
            let mut data = Vec::with_capacity(len);
            for _ in 0..len {
                data.push(alphabet[(next() as usize) % alphabet.len()]);
            }
            let mut r = Reader::new();
            if r.feed(&data).is_ok() {
                let _ = r.next();
            }
        }
    }

    #[test]
    fn command_rejects_control_injection() {
        let caps = Caps { auth_plain: true, sasl_ir: true, ..Default::default() };
        assert_eq!(write(&Command::Login { user: "a\r\nb", pass: "pw" }, 1, &caps), Err(Trouble::Odd));
        assert_eq!(write(&Command::Login { user: "a", pass: "p\nw" }, 1, &caps), Err(Trouble::Odd));
        assert_eq!(write(&Command::AuthPlain { user: "a\0b", pass: "pw" }, 1, &caps), Err(Trouble::Odd));
        let fetch = String::from_utf8(write(&Command::Fetch(vec![1, 2]), 3, &caps).unwrap()).unwrap();
        assert!(fetch.contains("BODY.PEEK["));
        assert!(!fetch.contains("BODY["));
    }

    #[test]
    fn html_strips_scripts_styles_head_and_remote_images() {
        let h = "<html><head><title>Secret</title><style>body{display:none}</style></head><body><!-- hidden --><script>alert(1)</script><p>Hello &amp; <b>world</b><img src=\"https://spy.example/pixel.gif\"></p><p>Next</p></body></html>";
        assert_eq!(html_text(h, 200), "Hello & world Next");
    }

    #[test]
    fn harmless_blocks_bidi_and_spoofed_names() {
        let bidi = "Alice\u{202E}exe.txt\u{202C}\r\n\u{200B}Bob";
        assert_eq!(harmless(bidi, 80), "Aliceexe.txt Bob");
        let (name, addr) = safe_sender("security@bank.com", "evil@spam.test");
        assert_eq!(name, "evil@spam.test");
        assert_eq!(addr, "evil@spam.test");
        let (ok_name, ok_addr) = safe_sender("Alice Martin", "alice@example.org");
        assert_eq!(ok_name, "Alice Martin");
        assert_eq!(ok_addr, "alice@example.org");
    }

    #[test]
    fn fullwidth_and_small_at_and_dot_count_as_another_address() {
        let real = "evil@spam.test";
        for name in ["security\u{FF20}bank\u{FF0E}com", "security\u{FE6B}bank\u{FE52}com", "security\u{FF20}bank\u{3002}com", "PayPal \u{FF20} security\u{FE6B}accounts\u{FF0E}example"] {
            let (shown, addr) = safe_sender(name, real);
            assert_eq!(shown, real, "{name}");
            assert_eq!(addr, real);
        }
        let (kept, addr) = safe_sender("Alice Martin", real);
        assert_eq!(kept, "Alice Martin");
        assert_eq!(addr, real);
    }

    #[test]
    fn the_address_stays_and_only_the_name_is_cut() {
        let addr = "alice@example.org";
        let name = "Alice Martin with a very long display name";
        let width = |s: &str| s.chars().count() as f32;
        let full = sender_line(name, addr, 10_000.0, width);
        assert_eq!(full, format!("{name} <{addr}>"));
        let cut = sender_line(name, addr, 28.0, width);
        assert!(cut.ends_with(&format!("<{addr}>")), "{cut}");
        assert!(cut.contains('…'), "{cut}");
        assert!(!cut.contains("very long"), "{cut}");
        assert!(width(&cut) <= 28.05, "{cut}");
        assert_eq!(sender_line(addr, addr, 4.0, width), addr);
    }

    #[test]
    fn a_broken_script_tag_is_only_preview_text() {
        let preview = html_text("<<script>alert(1)</script>", 200);
        assert_eq!(preview, "alert(1)");
        assert!(!preview.contains("http") && !preview.contains("src="));
    }

    #[test]
    fn spaced_and_tight_copies_are_the_entered_password() {
        let spaced = "abcd efgh ijkl mnop";
        let tight = "abcdefghijklmnop";
        assert!(holds_password(spaced, tight));
        assert!(holds_password(tight, spaced));
        assert!(holds_password(&format!("note {tight} end"), spaced));
        assert!(!holds_password("a normal note", spaced));
        assert!(holds_password("secret1", "secret1"));
        assert!(!holds_password("xxsecret1yy", "secret1"));
        assert!(holds_password("se cret1", "secret1"));
    }

    #[test]
    fn rfc2047_and_malformed_encodings() {
        let s = "=?UTF-8?B?Q2Fmw6k=?= =?UTF-8?Q?au_lait?= =?UTF-8?B?===?= =?bad";
        let d = decode_words(s, &noop_decode);
        assert!(d.contains("Café") && d.contains("au lait") && d.contains("=?bad"));
        // Verify custom charset hook is invoked for ISO-2022-JP / windows-1251.
        let seen = std::cell::RefCell::new(Vec::new());
        let _ = decode_words("=?windows-1251?B?0J/RgNC4?= =?iso-2022-jp?B?GyRC?=", &|cs, _| {
            seen.borrow_mut().push(cs.to_string());
            Some("ok".into())
        });
        assert_eq!(*seen.borrow(), vec!["windows-1251", "iso-2022-jp"]);
    }

    #[test]
    fn web_page_uses_fixed_https_and_encodes_gmail() {
        let g = preset(Kind::Gmail, "a+b@gmail.com");
        let m = Mail { uid: 1, thread: Some(0x1a2b), ..Default::default() };
        assert_eq!(web_page(&g, Some(&m)).as_deref(), Some("https://mail.google.com/mail/?authuser=a%2Bb%40gmail.com#all/1a2b"));
        let ic = preset(Kind::ICloud, "x@icloud.com");
        assert_eq!(web_page(&ic, None).as_deref(), Some("https://www.icloud.com/mail/"));
        let yh = preset(Kind::Yahoo, "x@yahoo.com");
        assert_eq!(web_page(&yh, None).as_deref(), Some("https://mail.yahoo.com/"));
        let mut o = preset(Kind::Other, "x@corp.test");
        o.open = Open::Web("http://insecure.test".into());
        assert_eq!(web_page(&o, None), None);
        o.open = Open::Web("https://webmail.corp.test".into());
        assert_eq!(web_page(&o, None).as_deref(), Some("https://webmail.corp.test"));
    }

    #[test]
    fn retry_schedule_and_kept_news() {
        let mut r = Retry::default();
        assert_eq!(r.after(Trouble::Refused, 0.5), None);
        assert_eq!(r.after(Trouble::Expired, 0.5), None);
        assert_eq!(r.after(Trouble::Certificate, 0.5), None);
        assert_eq!(r.after(Trouble::NoCode, 0.5), Some(Duration::from_secs(0)));
        assert_eq!(r.after(Trouble::NoCode, 0.5), Some(Duration::from_secs(15 * 60)));
        assert_eq!(r.after(Trouble::NoCode, 0.5), Some(Duration::from_secs(4 * 3600)));
        assert_eq!(r.after(Trouble::NoCode, 0.5), None);

        let mut r = Retry::default();
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(15)));
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(30)));
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(60)));
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(120)));
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(300)));
        assert_eq!(r.after(Trouble::Offline, 0.5), Some(Duration::from_secs(900)));

        let mut k = Kept::default();
        let m = |uid| Mail { uid, ..Default::default() };
        assert!(k.news(100, &[m(5), m(8)]).is_empty(), "first sync announces nothing");
        assert_eq!(k.news(100, &[m(8), m(9), m(10)]), vec![9, 10]);
        assert!(k.news(101, &[m(1), m(2)]).is_empty(), "UIDVALIDITY change resets quietly");
        assert_eq!(k.news(101, &[m(2), m(3)]), vec![3]);
    }
}
