//! What agents are doing. Those of T3 Code and OpenCode are worked out from their own records here, those of GitHub Copilot in `copilot`, and
//! those of OpenBot by the one who reads its database.
use crate::config::Agents;
use serde_json::Value;

/// The program an agent works in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Maker {
    #[default]
    T3,
    Copilot,
    OpenCode,
    OpenBot,
}
impl Maker {
    pub const ALL: [Maker; 4] = [Maker::T3, Maker::Copilot, Maker::OpenCode, Maker::OpenBot];
    pub fn name(self) -> &'static str {
        self.apps()[0]
    }
    /// The apps that show its agents. OpenChamber lets OpenCode do the work.
    pub fn apps(self) -> &'static [&'static str] {
        match self {
            Maker::T3 => &["T3 Code"],
            Maker::Copilot => &["GitHub Copilot"],
            Maker::OpenCode => &["OpenCode", "OpenChamber"],
            Maker::OpenBot => &["OpenBot"],
        }
    }
}

/// One thread the way its program keeps it. What does not apply is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub project: String,
    /// The thread that started this one to do a part of its work.
    pub parent: String,
    /// The last run that has begun, and how it is going.
    pub run: String,
    pub status: String,
    /// Another message is waiting for its turn.
    pub queued: bool,
    /// What kind of answer it asks for.
    pub request: String,
    /// Work that goes on after the run, as JSON.
    pub background: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    /// Stopped by the user, or never started.
    #[default]
    Idle,
    Working,
    /// It has asked something.
    Question,
    /// It wants to do something it may not do by itself.
    Approval,
    Done,
    Failed,
}
impl Phase {
    /// Nothing happens until the user does something.
    pub fn waits(self) -> bool {
        matches!(self, Phase::Question | Phase::Approval)
    }
    pub fn wanted(self, by: Agents) -> bool {
        match by {
            Agents::Off => false,
            Agents::Needed => self.waits() || self == Phase::Failed,
            Agents::All => self.waits() || matches!(self, Phase::Failed | Phase::Done),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Agent {
    pub id: String,
    pub title: String,
    pub project: String,
    /// For an agent that has several conversations: the one it has worked in last, if that is not the main one.
    pub thread: String,
    pub run: String,
    pub phase: Phase,
    pub by: Maker,
    /// What it thinks with, as its program calls that, if it says so.
    pub model: String,
    /// When its run began, or ended if it is over, as Unix seconds; 0 if that is not known.
    pub since: i64,
    /// The colour its program gives it, in degrees.
    pub hue: Option<u16>,
    /// The process that runs it and those that started that one, the nearest first, if they are known.
    pub within: Vec<u32>,
}

/// Whether OpenBot still runs, by the file it writes to every minute.
pub fn beats(marker: &str, now: i64) -> bool {
    let Ok(v) = serde_json::from_str::<Value>(marker) else { return true };
    let seen = v["heartbeatAt"].as_f64().unwrap_or(0.0) / 1000.0;
    v["state"].as_str() == Some("running") && now as f64 - seen < 180.0
}

/// `claude-opus-5-6` the way people say it: `Claude Opus 5.6`.
pub fn model_name(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let number = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.');
    let mut out = String::new();
    let mut after_number = false;
    for part in id.split(['-', '_', ' ']).filter(|p| !p.is_empty()) {
        // A date is no version.
        let short = number(part) && part.len() < 6;
        if !out.is_empty() {
            out.push(if after_number && short { '.' } else { ' ' });
        }
        match part {
            "gpt" => out.push_str("GPT"),
            _ => out.push_str(&crate::i18n::capital(part)),
        }
        after_number = short;
    }
    out
}

/// The same rules T3 Code itself goes by.
fn phase(r: &Row) -> Phase {
    match r.request.as_str() {
        "user_input" => return Phase::Question,
        "" | "auth_refresh" => {}
        _ => return Phase::Approval,
    }
    let tasks = serde_json::from_str::<Value>(&r.background).ok();
    let tasks = tasks.as_ref().and_then(Value::as_array).map_or(&[][..], |a| a);
    let is = |t: &Value, k: &str| t[k].as_bool() == Some(true);
    if tasks.iter().any(|t| is(t, "needsUserAction")) {
        return Phase::Question;
    }
    // A command left running does not keep a thread from being done, a helper does.
    let more = r.queued || tasks.iter().any(|t| is(t, "awaited") || matches!(t["kind"].as_str(), Some("subagent" | "background_task")));
    match r.status.as_str() {
        "preparing" | "starting" | "running" | "waiting" => Phase::Working,
        "completed" if more => Phase::Working,
        "completed" => Phase::Done,
        "failed" => Phase::Failed,
        _ => Phase::Idle,
    }
}

/// The threads the user has started. When a helper of one of them waits, the thread does.
pub fn agents(rows: &[Row], by: Maker) -> Vec<Agent> {
    let agent = |r: &Row| Agent { id: r.id.clone(), title: r.title.trim().into(), project: r.project.clone(), run: r.run.clone(), phase: phase(r), by, ..Default::default() };
    let mut out: Vec<Agent> = rows.iter().filter(|r| r.parent.is_empty()).map(agent).collect();
    for r in rows.iter().filter(|r| !r.parent.is_empty()) {
        let asks = phase(r);
        if !asks.waits() {
            continue;
        }
        let mut top = r;
        // Helpers can have helpers. Not more often than there are rows, whatever is written there.
        for _ in 0..rows.len() {
            match rows.iter().find(|p| p.id == top.parent) {
                Some(p) => top = p,
                None => break,
            }
        }
        if let Some(a) = out.iter_mut().find(|a| a.id == top.id && a.phase == Phase::Working) {
            a.phase = asks;
        }
    }
    out
}

/// Where T3 Code works when that is not Windows itself, by its `desktop-settings.json`.
#[derive(Clone, Debug, PartialEq)]
pub struct Wsl {
    /// `None` is the one Windows takes when nobody says which.
    pub distro: Option<String>,
    /// Nothing runs on the side of Windows, what is there was left behind.
    pub only: bool,
}
pub fn wsl(settings: &str) -> Option<Wsl> {
    let v: Value = serde_json::from_str(settings).ok()?;
    let on = |k: &str| v.get(k).and_then(Value::as_bool) == Some(true);
    let distro = v.get("wslDistro").and_then(Value::as_str).filter(|d| !d.is_empty()).map(String::from);
    on("wslBackendEnabled").then(|| Wsl { distro, only: on("wslOnly") })
}

/// What the user may want to hear about since the last look. That a thread seen for the first time is over is no news:
/// it has only been renamed or opened again. That it waits for the user is.
pub fn news<'a>(was: &[Agent], now: &'a [Agent]) -> Vec<&'a Agent> {
    now.iter()
        .filter(|a| {
            let before = was.iter().find(|b| b.id == a.id);
            match a.phase {
                Phase::Idle | Phase::Working => false,
                Phase::Question | Phase::Approval => before.is_none_or(|b| b.phase != a.phase),
                Phase::Done | Phase::Failed => before.is_some_and(|b| b.run != a.run || b.phase != a.phase),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row(id: &str, status: &str) -> Row {
        Row { id: id.into(), title: format!("{id} "), run: "1".into(), status: status.into(), ..Default::default() }
    }
    fn one(r: Row) -> Phase {
        agents(&[r], Maker::T3)[0].phase
    }
    #[test]
    fn each_state_has_its_meaning() {
        for (s, p) in [("running", Phase::Working), ("waiting", Phase::Working), ("completed", Phase::Done), ("failed", Phase::Failed), ("interrupted", Phase::Idle), ("", Phase::Idle)] {
            assert_eq!(one(row("a", s)), p, "{s}");
        }
        assert_eq!(one(Row { request: "user_input".into(), ..row("a", "running") }), Phase::Question);
        assert_eq!(one(Row { request: "command".into(), ..row("a", "running") }), Phase::Approval);
        assert_eq!(one(Row { request: "auth_refresh".into(), ..row("a", "running") }), Phase::Working);
    }
    #[test]
    fn it_is_not_done_while_something_goes_on() {
        let with = |b: &str| one(Row { background: b.into(), ..row("a", "completed") });
        assert_eq!(one(Row { queued: true, ..row("a", "completed") }), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"subagent"}]"#), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"command","awaited":true}]"#), Phase::Working);
        assert_eq!(with(r#"[{"taskId":"x","kind":"command","needsUserAction":true}]"#), Phase::Question);
        for quiet in [r#"[{"taskId":"x","kind":"command"}]"#, "[]", "null", "", "{", r#"{"kind":"subagent"}"#] {
            assert_eq!(with(quiet), Phase::Done, "{quiet}");
        }
    }
    #[test]
    fn a_helper_speaks_through_its_thread() {
        let asks = Row { parent: "b".into(), request: "command".into(), ..row("c", "running") };
        let v = agents(&[row("a", "running"), Row { parent: "a".into(), ..row("b", "running") }, asks.clone()], Maker::T3);
        assert_eq!((v.len(), v[0].phase, v[0].title.as_str()), (1, Phase::Approval, "a"));
        // One that goes in circles.
        assert!(agents(&[Row { parent: "c".into(), ..row("b", "running") }, asks], Maker::T3).is_empty());
    }
    #[test]
    fn models_have_names() {
        for (id, name) in [
            ("claude-opus-5-6", "Claude Opus 5.6"),
            ("gpt-6-luna", "GPT 6 Luna"),
            ("gemini-4-neon", "Gemini 4 Neon"),
            ("grok-4.7-build-fast", "Grok 4.7 Build Fast"),
            ("xai/auto", "Auto"),
            ("m-4-20270101", "M 4 20270101"),
            ("", ""),
        ] {
            assert_eq!(model_name(id), name);
        }
    }
    #[test]
    fn a_program_that_was_closed_does_not_work() {
        let at = |state: &str, at: i64| beats(&format!(r#"{{"state":"{state}","heartbeatAt":{}}}"#, at * 1000), 1000);
        assert!(at("running", 900) && !at("running", 800) && !at("clean", 999));
        assert!(beats("not what it was", 1000), "without a sign the database is believed");
    }
    #[test]
    fn it_can_work_in_a_distribution() {
        let of = |distro: Option<&str>, only| Some(Wsl { distro: distro.map(String::from), only });
        assert_eq!(wsl(r#"{"wslBackendEnabled":true,"wslDistro":"Ubuntu","wslOnly":true}"#), of(Some("Ubuntu"), true));
        assert_eq!(wsl(r#"{"wslBackendEnabled":true,"wslDistro":null}"#), of(None, false));
        // T3 Code stays on Windows unless the first of the two is on as well.
        for off in [r#"{"wslBackendEnabled":false,"wslDistro":"Ubuntu","wslOnly":true}"#, r#"{"wslOnly":true}"#, "{}", "[]", "", r#"{"wslBackendEnabled":"true"}"#] {
            assert_eq!(wsl(off), None, "{off}");
        }
    }
    #[test]
    fn whoever_is_done_is_news_even_if_they_seemed_to_rest_before() {
        // OpenBot itself is a moment ahead of its database.
        let of = |phase| [Agent { id: "a".into(), run: "1".into(), phase, ..Default::default() }];
        assert_eq!(news(&of(Phase::Idle), &of(Phase::Done)).len(), 1);
        assert_eq!(news(&of(Phase::Done), &of(Phase::Done)).len(), 0);
    }
    #[test]
    fn only_changes_are_news() {
        let v = |s: &str, run: &str| agents(&[Row { run: run.into(), ..row("a", s) }], Maker::T3);
        let phases = |was: &[Agent], now: &[Agent]| news(was, now).iter().map(|a| a.phase).collect::<Vec<_>>();
        assert_eq!(phases(&v("running", "1"), &v("completed", "1")), [Phase::Done]);
        assert_eq!(phases(&v("completed", "1"), &v("completed", "2")), [Phase::Done], "it was over before the next look");
        assert_eq!(phases(&v("completed", "1"), &v("completed", "1")), []);
        assert_eq!(phases(&[], &v("completed", "1")), []);
        assert_eq!(phases(&v("running", "1"), &v("interrupted", "1")), []);
        let asks = agents(&[Row { request: "user_input".into(), ..row("a", "running") }], Maker::T3);
        assert_eq!(phases(&v("running", "1"), &asks), [Phase::Question]);
        assert_eq!(phases(&[], &asks), [Phase::Question], "it began and asked between two looks");
        assert_eq!(phases(&asks, &asks), []);
        assert!(!Phase::Done.wanted(Agents::Needed) && Phase::Done.wanted(Agents::All) && !Phase::Question.wanted(Agents::Off));
    }
}
