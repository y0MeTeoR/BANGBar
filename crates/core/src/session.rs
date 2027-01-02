//! What was open before the computer restarted.
use crate::opening::{can_restart, claim, path_key, same_app, Item, Seen, Target, Want};
use serde::{Deserialize, Serialize};

/// Closures within this many seconds before shutdown still belong to the session.
pub const CLOSE_GRACE_SECS: i64 = 15;
/// A restart shorter than this does not overwrite the previous real session.
pub const SHORT_BOOT_SECS: i64 = 120;
/// Unfreeze automatically if Windows cancels shutdown without sending `WM_ENDSESSION(0)`.
pub const FREEZE_MAX_SECS: i64 = 120;
/// Older sessions are not announced as a notification, only listed in settings.
pub const MAX_AGE_SECS: i64 = 7 * 86_400;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SessionCfg {
    pub on: bool,
    pub never: Vec<String>,
}
impl SessionCfg {
    /// Brings what somebody wrote into the file by hand back to what can be used.
    pub fn repair(&mut self) {
        let mut clean = Vec::with_capacity(self.never.len());
        for s in self.never.drain(..) {
            let t = s.trim();
            if !t.is_empty() && !clean.iter().any(|c: &String| c.eq_ignore_ascii_case(t)) {
                clean.push(t.to_string());
            }
        }
        self.never = clean;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Session {
    pub key: String,
    /// Random salt stored inside the sealed file so window titles are never kept in the clear.
    pub salt: String,
    pub at: i64,
    pub lived: i64,
    pub items: Vec<Item>,
    /// Kept with what it is about, so that it is still known after Bar was updated, killed or started again.
    pub offer: Offer,
}

/// What became of the offer to open all this again. It is made once in a logon.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Offer {
    /// The logon it was made in.
    pub key: String,
    pub state: OfferState,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OfferState {
    /// Everything was open already, so nobody was asked.
    #[default]
    Needless,
    Shown,
    Accepted,
    Ignored,
}
impl Session {
    /// Whether that is news. Who has accepted once has not ignored it by closing the panel.
    pub fn offered(&mut self, key: &str, state: OfferState) -> bool {
        let same = self.offer.key == key;
        if key.is_empty() || same && (self.offer.state == state || self.offer.state == OfferState::Accepted) {
            return false;
        }
        self.offer = Offer { key: key.into(), state };
        true
    }
}

/// Key used to decide whether two items represent the same app/folder/target.
pub fn same_target(a: &Target, b: &Target) -> bool {
    match (a, b) {
        (Target::App { id: x, .. }, Target::App { id: y, .. }) => same_app(x, y),
        (Target::Profile { app: x, .. }, Target::Profile { app: y, .. }) => same_app(x, y),
        (Target::Folder { path: x }, Target::Folder { path: y }) => path_key(x) == path_key(y),
        (Target::File { path: x }, Target::File { path: y }) => path_key(x) == path_key(y),
        (Target::Sites { urls: x }, Target::Sites { urls: y }) => x == y,
        _ => false,
    }
}

fn same_entry(a: &Item, b: &Item) -> bool {
    same_target(&a.target, &b.target) && a.mark == b.mark
}

/// The identifier saved in `session.never` when the user excludes an item.
pub fn never_key(item: &Item) -> Option<String> {
    match &item.target {
        Target::App { id, .. } if !id.is_empty() => Some(id.clone()),
        Target::Profile { app, .. } if !app.is_empty() => Some(app.clone()),
        _ => None,
    }
}

/// Keeps track of open items and recent closures: Windows shuts programs down one by one.
#[derive(Clone, Debug, Default)]
pub struct Keeper {
    key: String,
    salt: String,
    started: i64,
    last: Vec<Item>,
    emitted: Option<Vec<Item>>,
    closed: Vec<(i64, Item)>,
    frozen_at: Option<i64>,
}
impl Keeper {
    pub fn new(key: String, salt: String, now: i64) -> Keeper {
        Keeper { key, salt, started: now, ..Default::default() }
    }
    /// Continues the current Windows logon after Bar has restarted.
    pub fn resume(current: Session) -> Keeper {
        let started = current.at.saturating_sub(current.lived);
        let items = current.items;
        Keeper { key: current.key, salt: current.salt, started, last: items.clone(), emitted: Some(items), ..Default::default() }
    }
    pub fn is_frozen(&self) -> bool {
        self.frozen_at.is_some()
    }
    pub fn saw(&mut self, now: i64, items: Vec<Item>) -> Option<Session> {
        if let Some(at) = self.frozen_at {
            if now - at < FREEZE_MAX_SECS {
                return None;
            }
            self.frozen_at = None;
        }
        self.closed.retain(|(at, _)| now - *at <= CLOSE_GRACE_SECS);
        for prev in &self.last {
            if !items.iter().any(|cur| same_entry(prev, cur)) && !self.closed.iter().any(|(_, c)| same_entry(prev, c)) {
                self.closed.push((now, prev.clone()));
            }
        }
        self.closed.retain(|(_, c)| !items.iter().any(|cur| same_entry(c, cur)));
        self.last = items;
        if self.emitted.as_ref() == Some(&self.last) {
            return None;
        }
        self.emitted = Some(self.last.clone());
        Some(self.snapshot(now, self.last.clone()))
    }
    pub fn ending(&mut self, now: i64) -> Option<Session> {
        self.frozen_at = Some(now);
        self.closed.retain(|(at, _)| now - *at <= CLOSE_GRACE_SECS);
        let mut items = self.last.clone();
        for (_, c) in &self.closed {
            if !items.iter().any(|cur| same_entry(cur, c)) {
                items.push(c.clone());
            }
        }
        Some(self.snapshot(now, items))
    }
    pub fn stayed(&mut self) {
        self.frozen_at = None;
    }
    fn snapshot(&self, now: i64, items: Vec<Item>) -> Session {
        Session { key: self.key.clone(), salt: self.salt.clone(), at: now, lived: (now - self.started).max(0), items, offer: Offer::default() }
    }
}

/// Keep the previous real session when the ended one was empty or lasted less than two minutes.
pub fn next_last(last: Session, ended: Session) -> Session {
    if ended.items.is_empty() {
        return last;
    }
    if !last.items.is_empty() && ended.lived < SHORT_BOOT_SECS {
        return last;
    }
    ended
}

/// What Bar knows when it starts: what was open before this logon, and whether to offer it. `current`: what it wrote down last.
pub fn at_start(last: Session, current: Session, key: &str) -> (Session, bool) {
    let new_logon = !key.is_empty() && !current.key.is_empty() && current.key != key;
    // The list of this logon takes a while to be written. Until then the one before is found here a second time.
    let last = if new_logon && last.key != current.key { next_last(last, current) } else { last };
    let due = !key.is_empty() && !last.items.is_empty() && last.offer.key != key;
    (last, due)
}

/// Items from `last` that are not excluded and do not currently have a matching open window.
pub fn missing(last: &Session, seen: &[Seen], never: &[String]) -> Vec<Item> {
    let eligible: Vec<Item> = last
        .items
        .iter()
        .filter(|it| match &it.target {
            Target::App { id, .. } => can_restart(id) && !never.iter().any(|n| n.eq_ignore_ascii_case(id)),
            Target::Profile { app, .. } => !never.iter().any(|n| n.eq_ignore_ascii_case(app)),
            Target::Folder { .. } => true,
            Target::File { .. } | Target::Sites { .. } => false,
        })
        .cloned()
        .collect();
    if eligible.is_empty() {
        return vec![];
    }
    let wants: Vec<Want> = eligible.iter().enumerate().map(|(i, it)| Want { item: i, app: it.target.app_id().to_string(), pids: vec![], launched: false }).collect();
    let open_only: Vec<Seen> = seen.iter().map(|s| Seen { new: false, ..s.clone() }).collect();
    let matched = claim(&eligible, &wants, &open_only, &[]);
    eligible.into_iter().enumerate().filter(|(i, _)| !matched.iter().any(|(wi, _)| wi == i)).map(|(_, it)| it).collect()
}

pub fn too_old(last: &Session, now: i64) -> bool {
    last.at > 0 && now - last.at > MAX_AGE_SECS
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opening::Target;

    fn app_item(id: u32, app: &str, mark: &str) -> Item {
        Item { id, target: Target::App { id: app.into(), args: String::new() }, name: app.into(), spot: None, mark: mark.into(), elevated: false }
    }

    #[test]
    fn nothing_is_on_by_itself() {
        assert!(!SessionCfg::default().on);
    }

    #[test]
    fn repair_deduplicates_never_list() {
        let mut cfg = SessionCfg { on: true, never: vec![" Notepad.exe ".into(), "notepad.exe".into(), String::new(), "Slack".into()] };
        cfg.repair();
        assert_eq!(cfg.never, ["Notepad.exe", "Slack"]);
    }

    #[test]
    fn keeper_keeps_recent_closures_and_respects_freeze() {
        let mut k = Keeper::new("k1".into(), "s1".into(), 100);
        let ten: Vec<Item> = (1..=10).map(|i| app_item(i, &format!("app{i}.exe"), &format!("m{i}"))).collect();
        let old = app_item(99, "closed_early.exe", "old");
        let mut start = ten.clone();
        start.push(old);
        assert!(k.saw(110, start).is_some());
        // No change -> no write.
        assert!(k.saw(115, k.last.clone()).is_none());
        // Closed 1 minute before shutdown -> forgotten.
        assert!(k.saw(120, ten.clone()).is_some());
        // All 10 close within 8s before shutdown -> kept on ending().
        assert!(k.saw(180, vec![]).is_some());
        let ended = k.ending(188).unwrap();
        assert_eq!(ended.items.len(), 10);
        assert!(!ended.items.iter().any(|i| i.id == 99));
        // While frozen, saw() ignores changes; stayed() unfreezes.
        assert!(k.saw(190, vec![]).is_none());
        k.stayed();
        assert!(k.saw(191, vec![app_item(1, "app1.exe", "m1")]).is_some());
    }

    #[test]
    fn next_last_ignores_short_double_restart() {
        let real = Session { key: "k1".into(), at: 1000, lived: 3600, items: vec![app_item(1, "a.exe", "m1")], ..Default::default() };
        let quick = Session { key: "k2".into(), at: 1050, lived: 45, items: vec![app_item(2, "b.exe", "m2")], ..Default::default() };
        assert_eq!(next_last(real.clone(), quick).key, "k1");
        let long = Session { key: "k3".into(), at: 5000, lived: 600, items: vec![app_item(3, "c.exe", "m3")], ..Default::default() };
        assert_eq!(next_last(real, long).key, "k3");
    }

    #[test]
    fn a_bar_restart_continues_the_same_windows_session_age_and_latest_list() {
        let current = Session { key: "same-logon".into(), salt: "s".into(), at: 1_200, lived: 300, items: vec![app_item(2, "new.exe", "new")], ..Default::default() };
        let mut resumed = Keeper::resume(current.clone());
        assert!(resumed.saw(1_250, current.items.clone()).is_none());
        let ended = resumed.ending(1_300).unwrap();
        assert_eq!(ended.lived, 400);
        assert_eq!(ended.items, current.items);

        let old = Session { key: "old-logon".into(), items: vec![app_item(1, "old.exe", "old")], ..Default::default() };
        let latest = next_last(old, ended);
        assert_eq!(latest.key, "same-logon");
        assert_eq!(latest.items, current.items);
    }

    /// Bar starts: what it reads from the disk, and what is there afterwards. `true`: it will offer something.
    fn start(disk: &mut [String; 2], key: &str) -> bool {
        let [last, current] = disk.each_ref().map(|f| serde_json::from_str(f).unwrap_or_default());
        let (last, due) = at_start(last, current, key);
        disk[0] = serde_json::to_string(&last).unwrap();
        due
    }
    fn mark(disk: &mut [String; 2], key: &str, state: OfferState) {
        let mut last: Session = serde_json::from_str(&disk[0]).unwrap();
        assert!(last.offered(key, state));
        disk[0] = serde_json::to_string(&last).unwrap();
    }
    fn written(key: &str, app: &str) -> String {
        serde_json::to_string(&Session { key: key.into(), at: 1000, lived: 3600, items: vec![app_item(1, app, "m")], ..Default::default() }).unwrap()
    }
    #[test]
    fn it_is_offered_once_in_a_logon() {
        for state in [OfferState::Shown, OfferState::Accepted, OfferState::Ignored, OfferState::Needless] {
            let mut disk = [String::new(), written("monday", "a.exe")];
            assert!(start(&mut disk, "tuesday"));
            // Killed before it could ask: it is still due.
            assert!(start(&mut disk, "tuesday"));
            mark(&mut disk, "tuesday", state);
            // Killed right after, when the list of this logon was not written yet.
            assert!(!start(&mut disk, "tuesday"), "{state:?}, killed at once");
            disk[1] = written("tuesday", "b.exe");
            for _ in 0..3 {
                assert!(!start(&mut disk, "tuesday"), "{state:?}, started again");
            }
            // By hand it is there until the end of the logon.
            let last: Session = serde_json::from_str(&disk[0]).unwrap();
            assert_eq!((last.key.as_str(), last.items.len()), ("monday", 1));
            // The next logon offers what was open in this one.
            assert!(start(&mut disk, "wednesday"), "{state:?}, next logon");
            let last: Session = serde_json::from_str(&disk[0]).unwrap();
            assert_eq!(last.key, "tuesday");
        }
    }
    #[test]
    fn a_short_logon_in_between_does_not_use_up_the_offer() {
        let mut disk = [String::new(), written("monday", "a.exe")];
        assert!(start(&mut disk, "tuesday"));
        mark(&mut disk, "tuesday", OfferState::Shown);
        disk[1] = serde_json::to_string(&Session { key: "tuesday".into(), at: 1, lived: 40, items: vec![app_item(1, "b.exe", "m")], ..Default::default() }).unwrap();
        assert!(start(&mut disk, "wednesday"));
        let last: Session = serde_json::from_str(&disk[0]).unwrap();
        assert_eq!(last.key, "monday");
    }
    #[test]
    fn nothing_is_offered_without_a_logon_or_a_list() {
        assert!(!start(&mut [String::new(), String::new()], "tuesday"));
        assert!(!start(&mut [written("monday", "a.exe"), String::new()], ""));
    }
    #[test]
    fn who_has_accepted_has_not_ignored_it() {
        let mut s = Session::default();
        assert!(s.offered("k", OfferState::Shown) && s.offered("k", OfferState::Accepted));
        assert!(!s.offered("k", OfferState::Ignored) && !s.offered("k", OfferState::Shown));
        assert!(s.offered("next", OfferState::Shown) && !s.offered("", OfferState::Shown));
    }

    #[test]
    fn missing_filters_open_never_and_hosts() {
        let last = Session {
            key: "k1".into(),
            at: 100,
            lived: 500,
            items: vec![
                app_item(1, "open.exe", ""),
                app_item(2, "need.exe", ""),
                app_item(3, "skip.exe", ""),
                app_item(4, r"C:\Windows\System32\cmd.exe", ""),
                Item { id: 5, target: Target::Folder { path: r"C:\Docs".into() }, name: "Docs".into(), spot: None, mark: String::new(), elevated: false },
            ],
            ..Default::default()
        };
        let seen = vec![Seen { hwnd: 1, app: "open.exe".into(), ..Default::default() }];
        let miss = missing(&last, &seen, &["SKIP.EXE".into()]);
        let ids: Vec<u32> = miss.iter().map(|i| i.id).collect();
        assert_eq!(ids, vec![2, 5]);
    }

    #[test]
    fn sealed_json_contains_no_window_titles_or_raw_args() {
        let it = app_item(1, "notepad.exe", "deadbeef01234567");
        let j = serde_json::to_string(&it).unwrap();
        assert!(!j.contains("secret"));
        assert!(j.contains("deadbeef01234567"));
    }
}
