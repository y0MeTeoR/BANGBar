//! What OpenBot tells the programs on this PC about its agents, and how it wants to be answered: the JSON of its local access.
use crate::agents::{Agent, Maker, Phase};
use crate::date::Date;
use serde_json::{json, Value};

/// An agent that may be seen from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mate {
    pub id: String,
    pub name: String,
    /// It can be written to and answered as well.
    pub full: bool,
    /// Another one means another picture.
    pub version: String,
    pub phase: Phase,
    /// When its run began, as Unix seconds; 0 if it is at rest.
    pub since: i64,
    /// When its last run ended, if that was seen; otherwise 0. Only what stands between this PC and another one tells that.
    pub ended: i64,
}

/// Something an agent waits for.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub agent: String,
    pub id: String,
    pub ask: Ask,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    Questions(Vec<Question>),
    Approval(Wish),
    /// A secret, or a page to sign in to: only OpenBot itself takes that.
    Elsewhere,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Question {
    pub id: String,
    pub text: String,
    pub detail: String,
    pub options: Vec<Choice>,
    /// More than one of them may be chosen.
    pub many: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Choice {
    pub label: String,
    pub about: String,
}
/// What it may not do by itself.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wish {
    pub kind: Kind,
    pub reason: String,
    pub command: String,
    pub folder: String,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    Command,
    Files,
    #[default]
    Other,
}

/// What has become of a message.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Reply {
    #[default]
    Waits,
    Came(String),
    Failed(String),
}

/// The last things that were said between the user and an agent.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    pub agent: String,
    /// Which of the conversations with it this is. Empty: the main one.
    pub thread: String,
    /// All of them, the main one first, and then the latest.
    pub threads: Vec<Thread>,
    pub lines: Vec<Line>,
    /// What the agent says it is doing, while it works on an answer.
    pub now: String,
}
/// One of the conversations with an agent. The main one has neither a name nor a title.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Thread {
    pub id: String,
    pub title: String,
    /// When something last began there, as Unix seconds.
    pub at: i64,
    pub works: bool,
}
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub id: String,
    /// The user has written it.
    pub mine: bool,
    pub text: String,
    /// As Unix seconds.
    pub at: i64,
}
/// A folder/section in OpenBot's sidebar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub id: String,
    pub name: String,
}
/// A channel in OpenBot.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    pub title: String,
}
/// Sidebar folders, agent-to-folder assignments, and channels from OpenBot (read-only metadata).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Meta {
    pub sections: Vec<Section>,
    pub order: Vec<String>,
    pub assignments: Vec<(String, String)>,
    pub channels: Vec<Channel>,
}
impl Meta {
    pub fn section_of(&self, agent: &str) -> Option<&str> {
        self.assignments.iter().find(|(a, _)| a == agent).map(|(_, s)| s.as_str())
    }
    pub fn section_name(&self, id: &str) -> Option<&str> {
        self.sections.iter().find(|s| s.id == id).map(|s| s.name.as_str())
    }
    pub fn ordered_sections(&self) -> Vec<&Section> {
        let mut out: Vec<&Section> = Vec::with_capacity(self.sections.len());
        for id in &self.order {
            if let Some(s) = self.sections.iter().find(|s| s.id == *id) {
                out.push(s);
            }
        }
        for s in &self.sections {
            if !out.iter().any(|x| x.id == s.id) {
                out.push(s);
            }
        }
        out
    }
}
pub fn meta(json: &str) -> Option<Meta> {
    let v: Value = serde_json::from_str(json).ok()?;
    let sections = list(&v, "sections")
        .iter()
        .filter_map(|s| {
            let (id, name) = (text(s, "id"), text(s, "name"));
            (!id.is_empty() && !name.is_empty()).then_some(Section { id, name })
        })
        .collect();
    let order = list(&v, "order").iter().filter_map(|x| x.as_str().filter(|s| !s.is_empty()).map(String::from)).collect();
    let assignments = v["assignments"]
        .as_object()
        .map(|m| m.iter().filter_map(|(k, val)| val.as_str().filter(|s| !s.is_empty()).map(|s| (k.clone(), s.to_string()))).collect())
        .unwrap_or_default();
    let channels = list(&v, "channels")
        .iter()
        .filter_map(|c| {
            let (id, name) = (text(c, "id"), text(c, "name"));
            (!id.is_empty() && !name.is_empty()).then_some(Channel { id, name, title: text(c, "title") })
        })
        .collect();
    Some(Meta { sections, order, assignments, channels })
}

/// The address that shows a conversation with an agent in OpenBot. `server`: whose agent it is, and `LOCAL` is the OpenBot of this PC.
pub fn link(server: &str, agent: &str, thread: &str) -> String {
    let of = |t: &str| if t.is_empty() { String::new() } else { format!("?thread={}", segment(t)) };
    format!("openbot://chat/{}/{}{}", segment(server), segment(agent), of(thread))
}
pub const LOCAL: &str = "local";

/// An OpenBot on another computer, whose agents are shown instead of those on this PC. It is reached through `ssh`, which the user has
/// set up already: nothing about how to sign in is kept here.
#[derive(Clone, Debug, PartialEq)]
pub struct Far {
    /// As `ssh` knows it.
    pub host: String,
    /// The folder there with `barre.sock` and the key for it.
    pub folder: String,
    /// The id OpenBot on this PC has for that server.
    pub server: String,
    /// Agents that are heard of whenever they are done, even if the others are not.
    pub tell: Vec<String>,
}
/// `None` if something is missing or could be taken for anything but a name and a folder: both become a part of a command.
pub fn far(json: &str) -> Option<Far> {
    let v: Value = serde_json::from_str(json).ok()?;
    let far = Far { host: text(&v, "host"), folder: text(&v, "folder"), server: text(&v, "server"), tell: list(&v, "tell").iter().filter_map(|t| Some(t.as_str()?.to_string())).collect() };
    let plain = |s: &str, more: &str| !s.is_empty() && s.len() < 200 && s.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c));
    let fine = plain(&far.host, "-_.@") && !far.host.starts_with('-') && plain(&far.folder, "-_./") && far.folder.starts_with('/') && !far.folder.contains("..") && plain(&far.server, "-_");
    fine.then_some(far)
}
/// Who is there, when only they themselves say so and there is no database.
pub fn crew(mates: &[Mate]) -> Vec<Agent> {
    let one = |m: &Mate| {
        // One that has ended something is done until it begins the next. Each run has another beginning or end.
        let (phase, since) = if m.phase == Phase::Idle && m.ended > 0 { (Phase::Done, m.ended) } else { (m.phase, m.since) };
        Agent { id: m.id.clone(), title: m.name.clone(), by: Maker::OpenBot, phase, since, run: since.to_string(), ..Default::default() }
    };
    mates.iter().map(one).collect()
}

fn text(v: &Value, k: &str) -> String {
    match &v[k] {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
fn list<'a>(v: &'a Value, k: &str) -> &'a [Value] {
    v[k].as_array().map_or(&[], |a| a)
}

/// `2027-01-01T10:00:00.000Z` as Unix seconds.
fn moment(s: &str) -> Option<i64> {
    let n = |a: usize, b: usize| s.get(a..b)?.parse::<i64>().ok();
    let day = Date::new(n(0, 4)? as i32, n(5, 7)? as u8, n(8, 10)? as u8);
    Some(day.days() * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?)
}

/// `None` when this is no such list.
pub fn mates(json: &str) -> Option<Vec<Mate>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let mate = |v: &Value| {
        let phase = match v["status"].as_str() {
            Some("working" | "queued") => Phase::Working,
            Some("needs-person") => Phase::Question,
            _ => Phase::Idle,
        };
        let m = Mate { id: text(v, "id"), name: text(v, "name"), full: v["access"] == "full", version: text(v, "avatarVersion"), phase, since: moment(&text(v, "turnStartedAt")).unwrap_or(0), ended: v["endedAt"].as_i64().unwrap_or(0) };
        (!m.id.is_empty()).then_some(m)
    };
    Some(v.as_array()?.iter().filter_map(mate).collect())
}

/// What its database says about the agents, set right by what OpenBot says itself.
pub fn join(mut all: Vec<Agent>, mates: &[Mate]) -> Vec<Agent> {
    for m in mates {
        let i = all.iter().position(|a| a.id == m.id).unwrap_or_else(|| {
            all.push(Agent { id: m.id.clone(), by: Maker::OpenBot, ..Default::default() });
            all.len() - 1
        });
        let a = &mut all[i];
        a.title.clone_from(&m.name);
        if m.phase != Phase::Idle {
            a.phase = m.phase;
        } else if a.phase == Phase::Working || a.phase.waits() {
            a.phase = Phase::Idle;
        }
        if m.since > 0 {
            a.since = m.since;
        }
    }
    all
}
pub fn requests(agent: &str, json: &str) -> Vec<Request> {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return vec![] };
    let of = |v: &Value, ask| Request { agent: agent.into(), id: text(v, "requestId"), ask };
    let choice = |v: &Value| Choice { label: text(v, "label"), about: text(v, "description") };
    let question = |v: &Value| {
        let (head, body) = (text(v, "header"), text(v, "question"));
        Question {
            id: text(v, "id"),
            text: if body.is_empty() { head } else { body },
            detail: text(v, "detail"),
            options: list(v, "options").iter().map(choice).filter(|c| !c.label.is_empty()).collect(),
            many: v["multiSelect"] == true,
        }
    };
    let prompt = |v: &Value| {
        let all: Vec<_> = list(v, "questions").iter().map(question).collect();
        of(v, if all.is_empty() || v["requiresOpenBot"] == true { Ask::Elsewhere } else { Ask::Questions(all) })
    };
    let wish = |v: &Value| {
        let kind = match v["kind"].as_str() {
            Some("command") => Kind::Command,
            Some("file-change") => Kind::Files,
            _ => Kind::Other,
        };
        of(v, Ask::Approval(Wish { kind, reason: text(v, "reason"), command: text(v, "command"), folder: text(v, "cwd") }))
    };
    let prompts = list(&v, "prompts").iter().map(prompt);
    let approvals = list(&v, "approvals").iter().map(wish);
    prompts.chain(approvals).chain(list(&v, "browserTakeovers").iter().map(|v| of(v, Ask::Elsewhere))).filter(|r| !r.id.is_empty()).collect()
}

/// The answers to the questions of one request, by the id of each.
pub fn answers(given: &[(String, Vec<String>)]) -> String {
    let all: serde_json::Map<_, _> = given.iter().map(|(id, a)| (id.clone(), json!(a))).collect();
    json!({ "answers": all }).to_string()
}
pub fn decision(accept: bool) -> String {
    json!({ "decision": if accept { "accept" } else { "decline" } }).to_string()
}
pub fn message(text: &str, id: &str) -> String {
    json!({ "text": text, "clientMessageId": id }).to_string()
}
/// By which to ask for the reply to a message that was just sent.
pub fn delivery(json: &str) -> Option<String> {
    let v: Value = serde_json::from_str(json).ok()?;
    Some(text(v["deliveries"].get(0)?, "id")).filter(|s| !s.is_empty())
}
/// How it is going with it.
pub fn reply(json: &str) -> Reply {
    let Ok(v) = serde_json::from_str::<Value>(json) else { return Reply::Waits };
    match v["status"].as_str() {
        Some("completed") => Reply::Came(text(&v, "answer")),
        Some("failed" | "cancelled" | "interrupted") => Reply::Failed(text(&v, "error")),
        _ => Reply::Waits,
    }
}
/// What went wrong, in the words of OpenBot.
pub fn trouble(json: &str) -> String {
    serde_json::from_str::<Value>(json).map_or(String::new(), |v| text(&v, "error"))
}
/// A conversation as the relay sends it, when the agents live on another computer.
pub fn talk(json: &str) -> Option<Talk> {
    let v: Value = serde_json::from_str(json).ok()?;
    let agent = text(&v, "agent");
    if agent.is_empty() {
        return None;
    }
    let thread = text(&v, "thread");
    let threads = list(&v, "threads")
        .iter()
        .map(|t| Thread {
            id: text(t, "id"),
            title: text(t, "title"),
            at: t["at"].as_i64().unwrap_or(0),
            works: t["works"] == true,
        })
        .collect();
    let lines = list(&v, "lines")
        .iter()
        .filter_map(|l| {
            let body = plain(&text(l, "text").chars().take(6000).collect::<String>());
            (!body.is_empty()).then(|| Line {
                id: text(l, "id"),
                mine: l["mine"] == true,
                text: body,
                at: l["at"].as_i64().unwrap_or(0),
            })
        })
        .collect();
    let now = plain(&text(&v, "now").chars().take(6000).collect::<String>());
    Some(Talk { agent, thread, threads, lines, now })
}

/// The address OpenBot has written down, if it is one on this PC and nothing else: a key goes there.
pub fn port(url: &str) -> Option<u16> {
    let n = url.trim().strip_prefix("http://127.0.0.1:")?;
    let n = n.strip_suffix('/').unwrap_or(n);
    n.chars().all(|c| c.is_ascii_digit()).then(|| n.parse().ok()).flatten().filter(|p| *p > 0)
}
/// An id as a part of an address.
pub fn segment(id: &str) -> String {
    let keep = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
    id.bytes().map(|b| if keep(b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// Markdown as plain text: without the signs, and with a dot before each item.
pub fn plain(s: &str) -> String {
    let mut out: Vec<String> = vec![];
    let mut code = false;
    for line in s.lines() {
        let bare = line.trim_start();
        if bare.starts_with("```") {
            code = !code;
            continue;
        }
        if code {
            out.push(line.to_string());
            continue;
        }
        let depth = (line.len() - bare.len()).min(8);
        // `#1` is no heading, `#` with a space is.
        let heading = bare.trim_start_matches('#');
        let bare = if heading.len() < bare.len() && heading.starts_with(' ') { heading.trim_start() } else { bare };
        let bare = bare.strip_prefix("> ").unwrap_or(bare);
        let item = ["- ", "* ", "+ "].iter().find_map(|m| bare.strip_prefix(m));
        let inner = spans(item.unwrap_or(bare));
        let line = format!("{}{}{inner}", " ".repeat(depth), if item.is_some() { "• " } else { "" });
        // One empty line is enough.
        if !line.trim().is_empty() || out.last().is_some_and(|l| !l.is_empty()) {
            out.push(line.trim_end().to_string());
        }
    }
    out.join("\n").trim().to_string()
}
/// `**bold**` and `` `code` `` without their signs, and a link as its words.
fn spans(s: &str) -> String {
    let s = s.replace("**", "").replace('`', "");
    let mut out = String::new();
    let mut rest = s.as_str();
    while let Some(a) = rest.find('[') {
        let link = rest[a..].find("](").and_then(|m| Some((m, rest[a + m..].find(')')?)));
        let Some((m, e)) = link.filter(|(m, _)| !rest[a + 1..a + m].contains('[')) else {
            out += &rest[..=a];
            rest = &rest[a + 1..];
            continue;
        };
        out += &rest[..a];
        out += &rest[a + 1..a + m];
        rest = &rest[a + m + e + 1..];
    }
    out + rest
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_reads_who_is_there() {
        let v = mates(
            r#"[{"id":"a","name":"Ada","access":"full","avatarVersion":"v1","status":"working","turnStartedAt":"2027-01-01T10:00:05.000Z","queuedMessages":0,"routines":[]},
                {"id":"b","name":"Bob","access":"view","avatarVersion":7,"status":"needs-person","turnStartedAt":null},{"id":"c","name":"Cy","status":"ready"},{"name":"nobody"}]"#,
        )
        .unwrap();
        assert_eq!(v[0], Mate { id: "a".into(), name: "Ada".into(), full: true, version: "v1".into(), phase: Phase::Working, since: 1798797605, ended: 0 });
        assert_eq!((v[1].full, v[1].version.as_str(), v[1].phase, v[1].since), (false, "7", Phase::Question, 0));
        assert_eq!((v.len(), v[2].phase), (3, Phase::Idle));
        assert!(mates(r#"{"error":"no"}"#).is_none() && mates("").is_none());
    }
    #[test]
    fn openbot_knows_better_than_its_database() {
        let a = |id: &str, phase| Agent { id: id.into(), title: "Old".into(), phase, since: 5, by: Maker::OpenBot, ..Default::default() };
        let m = |id: &str, phase, since| Mate { id: id.into(), name: "New".into(), phase, since, ..Default::default() };
        let all = join(
            vec![a("1", Phase::Working), a("2", Phase::Done), a("3", Phase::Idle), a("4", Phase::Working)],
            &[m("1", Phase::Idle, 0), m("2", Phase::Idle, 0), m("3", Phase::Question, 9), m("5", Phase::Working, 9)],
        );
        let told: Vec<_> = all.iter().map(|a| (a.title.as_str(), a.phase, a.since)).collect();
        assert_eq!(told, [("New", Phase::Idle, 5), ("New", Phase::Done, 5), ("New", Phase::Question, 9), ("Old", Phase::Working, 5), ("New", Phase::Working, 9)]);
    }
    #[test]
    fn a_link_names_the_server() {
        assert_eq!(link(LOCAL, "a", ""), "openbot://chat/local/a");
        assert_eq!(link("c15b-1", "a/b", "t 1"), "openbot://chat/c15b-1/a%2Fb?thread=t%201");
    }
    #[test]
    fn another_computer_is_named_plainly() {
        let of = |host: &str, folder: &str, server: &str| far(&json!({ "host": host, "folder": folder, "server": server, "tell": ["v"] }).to_string());
        let good = of("me@box-1", "/var/tmp/bang-barre", "c15b-1").unwrap();
        assert_eq!((good.host.as_str(), good.folder.as_str(), good.tell), ("me@box-1", "/var/tmp/bang-barre", vec!["v".to_string()]));
        for (host, folder, server) in [
            ("-oProxyCommand=calc", "/a", "s"),
            ("a b", "/a", "s"),
            ("", "/a", "s"),
            ("a", "a", "s"),
            ("a", "/a; rm", "s"),
            ("a", "/a/../b", "s"),
            ("a", "/$(id)", "s"),
            ("a", "/a", ""),
            ("a", "/a", "s/x"),
        ] {
            assert_eq!(of(host, folder, server), None, "{host} {folder} {server}");
        }
        assert!(far("").is_none() && far("{}").is_none());
    }
    #[test]
    fn those_far_away_are_done_once_for_each_run() {
        let of = |status: &str, began: &str, ended: i64| crew(&mates(&json!([{ "id": "a", "name": "Ada", "status": status, "turnStartedAt": began, "endedAt": ended }]).to_string()).unwrap());
        let (rests, works) = (of("ready", "", 0), of("working", "2027-01-01T10:00:05.000Z", 0));
        assert_eq!((rests[0].phase, works[0].phase, works[0].since), (Phase::Idle, Phase::Working, 1798797605));
        let (done, again, asks) = (of("ready", "", 50), of("ready", "", 90), of("needs-person", "2027-01-01T10:00:05.000Z", 50));
        let told = |was: &[Agent], now: &[Agent]| crate::agents::news(was, now).iter().map(|a| a.phase).collect::<Vec<_>>();
        assert_eq!(told(&works, &done), [Phase::Done]);
        assert_eq!(told(&done, &done), []);
        assert_eq!(told(&done, &again), [Phase::Done], "it began and ended between two looks");
        assert_eq!(told(&works, &asks), [Phase::Question]);
    }
    #[test]
    fn it_reads_what_they_wait_for() {
        let v = requests(
            "a",
            r#"{"prompts":[{"requestId":"p1","requiresOpenBot":false,"questions":[{"id":"q","header":"Port","question":"Which one?","options":[{"label":"One","description":"the first"},{"label":"Two"}],"multiSelect":true},{"id":"r","header":"Why?","question":"","options":null}]},
                {"requestId":"p2","requiresOpenBot":true,"questions":[]}],
                "approvals":[{"requestId":"x","kind":"command","command":"git push","cwd":"C:\\a","reason":null}],"browserTakeovers":[{"requestId":"t","requiresOpenBot":true}]}"#,
        );
        assert_eq!(v.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["p1", "p2", "x", "t"]);
        let Ask::Questions(q) = &v[0].ask else { panic!() };
        assert_eq!((q[0].text.as_str(), q[0].options.len(), q[0].options[0].about.as_str(), q[0].many), ("Which one?", 2, "the first", true));
        assert_eq!((q[1].text.as_str(), q[1].options.len(), q[1].many), ("Why?", 0, false));
        assert_eq!((&v[1].ask, &v[3].ask), (&Ask::Elsewhere, &Ask::Elsewhere));
        assert_eq!(v[2].ask, Ask::Approval(Wish { kind: Kind::Command, command: "git push".into(), folder: "C:\\a".into(), ..Default::default() }));
        assert!(requests("a", "nonsense").is_empty());
    }
    #[test]
    fn it_answers_the_way_openbot_reads_it() {
        assert_eq!(answers(&[("q".into(), vec!["One".into(), "Two".into()])]), r#"{"answers":{"q":["One","Two"]}}"#);
        assert_eq!([decision(true), decision(false)], [r#"{"decision":"accept"}"#, r#"{"decision":"decline"}"#]);
        assert_eq!(serde_json::from_str::<Value>(&message("a \"b\"\n", "1")).unwrap()["text"], "a \"b\"\n");
        assert_eq!(delivery(r#"{"messageId":"m","deliveries":[{"id":"d","status":"queued"}]}"#).as_deref(), Some("d"));
        assert_eq!(delivery(r#"{"deliveries":[]}"#), None);
        assert_eq!(reply(r#"{"status":"running","answer":null}"#), Reply::Waits);
        assert_eq!(reply(r#"{"status":"completed","answer":"Yes"}"#), Reply::Came("Yes".into()));
        assert_eq!(reply(r#"{"status":"failed","error":"Out of quota"}"#), Reply::Failed("Out of quota".into()));
    }
    #[test]
    fn the_key_only_goes_to_this_pc() {
        assert_eq!([port("http://127.0.0.1:5123\n"), port("http://127.0.0.1:5123/")], [Some(5123); 2]);
        for bad in
            ["http://127.0.0.1:80@evil.com", "http://127.0.0.1.evil.com:80", "https://127.0.0.1:80", "http://localhost:80", "http://127.0.0.1:", "http://127.0.0.1:0", "http://127.0.0.1:99999", ""]
        {
            assert_eq!(port(bad), None, "{bad}");
        }
        assert_eq!(segment("agent-1a/../b c"), "agent-1a%2F%2E%2E%2Fb%20c");
    }
    #[test]
    fn an_answer_reads_like_plain_text() {
        assert_eq!(plain("## Done\n\n\n**Two** things:\n- a `b`\n  - see [the page](https://x.y/z)\n"), "Done\n\nTwo things:\n• a b\n  • see the page");
        assert_eq!(plain("#1 is [x] and [y\n```rust\nlet a = **b;\n```"), "#1 is [x] and [y\nlet a = **b;");
    }
    #[test]
    fn meta_parses_sections_order_assignments_and_channels() {
        let m = meta(
            r#"{"sections":[{"id":"s2","name":"Deux"},{"id":"s1","name":"Un"}],
                "order":["s1","s2"],
                "assignments":{"a":"s1"},
                "channels":[{"id":"c1","name":"BANG Studio","title":"SaaS"}]}"#,
        )
        .unwrap();
        assert_eq!(m.ordered_sections().iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Un", "Deux"]);
        assert_eq!(m.section_of("a"), Some("s1"));
        assert_eq!(m.section_name("s1"), Some("Un"));
        assert_eq!(m.channels.len(), 1);
        assert_eq!(m.channels[0].name, "BANG Studio");
    }
    #[test]
    fn it_reads_a_remote_conversation() {
        let raw = r#"{"agent":"a","thread":"t2","threads":[{"id":"","title":"","at":10,"works":false},{"id":"t2","title":"Side job","at":20,"works":true}],
            "lines":[{"id":"1","mine":true,"text":"Hi","at":10},{"id":"2","mine":false,"text":"**Hello**","at":12},{"id":"3","mine":false,"text":"   ","at":13}],
            "now":"Checking `code`"}"#;
        let t = talk(raw).unwrap();
        assert_eq!((t.agent.as_str(), t.thread.as_str(), t.threads.len(), t.lines.len()), ("a", "t2", 2, 2));
        assert_eq!((t.threads[1].title.as_str(), t.threads[1].works), ("Side job", true));
        assert_eq!((t.lines[0].mine, t.lines[1].text.as_str(), t.now.as_str()), (true, "Hello", "Checking code"));
        assert!(talk(r#"{"agent":""}"#).is_none() && talk("bad").is_none());
    }
}
