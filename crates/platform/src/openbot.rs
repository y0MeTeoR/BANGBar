//! The agents of OpenBot, from the database it keeps on this computer. Nothing is written there.
use crate::image::{self, Pixels};
use crate::sqlite::Db;
use bar_core::agents::{Agent, Maker, Phase};
use bar_core::office::{self, Channel, Far, Line, Mate, Meta, Reply, Request, Section, Talk, Thread};
use std::ffi::CString;
use std::path::{Path, PathBuf};

/// Its folder, if OpenBot has been used on this computer.
pub fn root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("OpenBot")).filter(|d| database(d).is_file())
}
/// Whose agents are shown.
pub enum Home {
    Here(PathBuf),
    /// On another computer. It has no database for this PC, and says only what it lets programs know.
    Far(Far),
}
pub fn home() -> Option<Home> {
    crate::far::wanted().map(Home::Far).or_else(|| root().map(Home::Here))
}
/// What its addresses call it.
pub fn server() -> String {
    crate::far::wanted().map_or(office::LOCAL.into(), |f| f.server)
}
pub fn database(root: &Path) -> PathBuf {
    root.join("openbot.db")
}

/// Each agent with its last run, one that still goes on before all others. A question belongs to the run that asked it.
const AGENTS: &str = "
turns AS (
  SELECT h.agent_id AS agent, t.thread_id AS thread, t.turn_id AS turn, t.status AS status, COALESCE(t.completed_at, t.started_at) AS at,
    ROW_NUMBER() OVER (PARTITION BY h.agent_id ORDER BY t.status = 'running' DESC, COALESCE(t.started_at, t.completed_at) DESC) AS nth
  FROM projection_turns t JOIN projection_threads h ON h.thread_id = t.thread_id)
SELECT a.agent_id, json_extract(a.agent_json, '$.name'), json_extract(a.agent_json, '$.avatarHue'), a.model, t.turn, t.status, strftime('%s', t.at),
  CASE WHEN t.thread <> a.thread_id THEN (SELECT s.title FROM projection_agent_threads s WHERE s.thread_id = t.thread) END,
  CASE WHEN t.status = 'running' THEN EXISTS (
    SELECT 1 FROM projection_thread_activities p
    WHERE p.thread_id = t.thread AND p.activity_type = 'prompt.requested' AND json_extract(p.payload_json, '$.turnId') = t.turn
      AND NOT EXISTS (SELECT 1 FROM projection_thread_activities q WHERE q.thread_id = t.thread AND q.activity_type = 'prompt.resolved'
        AND json_extract(q.payload_json, '$.requestId') = json_extract(p.payload_json, '$.requestId'))) END,
  CASE WHEN t.thread <> a.thread_id THEN t.thread END
FROM projection_agents a LEFT JOIN turns t ON t.agent = a.agent_id AND t.nth = 1 ORDER BY a.sort_order";
/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<Vec<Agent>> {
    agents(&Db::open(&database(root))?, "", runs(root))
}
/// Whether OpenBot is open at the moment.
pub fn runs(root: &Path) -> bool {
    let marker = crate::util::read(root.join("openbot-run-marker-v1.json"));
    marker.is_none_or(|m| bar_core::agents::beats(&m, crate::util::now()))
}
/// `tables`: takes the place of those in the database. `alive`: OpenBot runs, so a run that has not ended goes on.
fn agents(db: &Db, tables: &str, alive: bool) -> Option<Vec<Agent>> {
    let rows = db.rows(&CString::new(format!("WITH {tables}{AGENTS}")).ok()?, 0)?;
    let agent = |v: Vec<String>| {
        let [id, title, hue, model, run, status, at, project, asks, thread] = <[String; 10]>::try_from(v).ok()?;
        let phase = match status.as_str() {
            "running" if !alive => Phase::Idle,
            "running" if asks == "1" => Phase::Question,
            "running" => Phase::Working,
            "completed" => Phase::Done,
            "failed" => Phase::Failed,
            _ => Phase::Idle,
        };
        Some(Agent { id, title, project, thread, run, phase, by: Maker::OpenBot, model, since: at.parse().unwrap_or(0), hue: hue.parse().ok(), within: vec![] })
    };
    rows.into_iter().map(agent).collect()
}

/// What the user and the agent have said to each other, the oldest first. What the agent says to itself on the way is left out.
const TALK: &str = "
thread AS (SELECT * FROM projection_thread_messages WHERE thread_id = {}),
said AS (SELECT * FROM thread WHERE author = 'user' AND item_type IS NULL
  OR author = 'assistant' AND COALESCE(item_type, 'final_answer') IN ('final_answer', 'agentMessage', 'question_prompt') ORDER BY ordinal DESC LIMIT 24),
now AS (SELECT * FROM thread WHERE item_type = 'commentary' AND ordinal > COALESCE((SELECT MAX(ordinal) FROM said), -1) ORDER BY ordinal DESC LIMIT 1)
SELECT ordinal, message_id, author, strftime('%s', created_at), json_extract(message_json, '$.text') FROM said
UNION ALL SELECT ordinal, message_id, 'now', strftime('%s', created_at), json_extract(message_json, '$.text') FROM now ORDER BY 1";

/// The conversations with an agent. Those a routine or a workflow has with it are left out, as nobody talks there.
const THREADS: &str = "
own AS (SELECT thread_id AS thread, '' AS id, '' AS title FROM projection_agents WHERE agent_id = '{}'
  UNION ALL SELECT thread_id, thread_id, title FROM projection_agent_threads
  WHERE agent_id = '{}' AND archived_at IS NULL AND routine_id IS NULL AND workflow_id IS NULL AND thread_id NOT IN (SELECT thread_id FROM projection_agents)),
seen AS (SELECT o.id, o.title, (SELECT strftime('%s', MAX(COALESCE(t.started_at, t.completed_at))) FROM projection_turns t WHERE t.thread_id = o.thread) AS at,
  EXISTS (SELECT 1 FROM projection_turns t WHERE t.thread_id = o.thread AND t.status = 'running') AS works FROM own o)
SELECT id, title, at, works FROM seen ORDER BY id <> '', works DESC, CAST(at AS INTEGER) DESC LIMIT 30";

/// One of the conversations with an agent, the main one if there is no such `thread`; only when somebody wants to see it.
pub fn talk(root: &Path, agent: &str, thread: &str) -> Option<Talk> {
    talk_in(&Db::open(&database(root))?, "", agent, thread)
}
fn talk_in(db: &Db, tables: &str, agent: &str, thread: &str) -> Option<Talk> {
    // They become a part of the question to the database.
    if !agent.bytes().chain(thread.bytes()).all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) {
        return None;
    }
    let ask = |q: &str, of: &str| db.rows(&CString::new(format!("WITH {tables}{}", q.replace("{}", of))).ok()?, 0);
    let known = |v: Vec<String>| {
        let [id, title, at, works] = <[String; 4]>::try_from(v).ok()?;
        Some(Thread { id, title: title.trim().into(), at: at.parse().unwrap_or(0), works: works == "1" })
    };
    // An OpenBot that does not know of any has the main one.
    let threads: Vec<Thread> = ask(THREADS, agent).unwrap_or_default().into_iter().filter_map(known).collect();
    let thread = if threads.iter().any(|t| t.id == thread) { thread } else { "" };
    let of = match thread {
        "" => format!("(SELECT thread_id FROM projection_agents WHERE agent_id = '{agent}')"),
        t => format!("'{t}'"),
    };
    let rows = ask(TALK, &of)?;
    let mut talk = Talk { agent: agent.into(), thread: thread.into(), threads, ..Default::default() };
    for v in rows {
        let [_, id, author, at, text] = <[String; 5]>::try_from(v).ok()?;
        // Nobody reads more than that in a small panel.
        let text = office::plain(&text.chars().take(6000).collect::<String>());
        match author.as_str() {
            _ if text.is_empty() => {}
            "now" => talk.now = text,
            _ => talk.lines.push(Line { id, mine: author == "user", text, at: at.parse().unwrap_or(0) }),
        }
    }
    Some(talk)
}

/// Read folders, agent assignments, and channels locally (read-only).
pub fn meta(root: &Path) -> Option<Meta> {
    let mut out = Meta::default();
    if let Some(raw) = crate::util::read(root.join("openbot-sidebar-layout-v1.json")) {
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(&raw) {
            if let Some(secs) = v["sections"].as_array() {
                out.sections = secs
                    .iter()
                    .filter_map(|s| {
                        let id = s["id"].as_str()?.trim().to_string();
                        let name = s["name"].as_str()?.trim().to_string();
                        (!id.is_empty() && !name.is_empty()).then_some(Section { id, name })
                    })
                    .collect();
            }
            if let Some(ord) = v["order"].as_array() {
                out.order = ord.iter().filter_map(|x| x.as_str().filter(|s| !s.is_empty()).map(String::from)).collect();
            }
            if let Some(aa) = v["agentAssignments"].as_object() {
                out.assignments = aa.iter().filter_map(|(k, val)| val.as_str().filter(|s| !s.is_empty()).map(|s| (k.clone(), s.to_string()))).collect();
            }
        }
    }
    if let Some(db) = Db::open(&database(root)) {
        if let Ok(q) = CString::new(
            "SELECT channel_id, json_extract(channel_json, '$.name'), json_extract(channel_json, '$.title') FROM projection_channels WHERE json_extract(channel_json, '$.archivedAt') IS NULL LIMIT 50",
        ) {
            if let Some(rows) = db.rows(&q, 0) {
                out.channels = rows
                    .into_iter()
                    .filter_map(|v| {
                        let [id, name, title] = <[String; 3]>::try_from(v).ok()?;
                        (!id.is_empty() && !name.trim().is_empty()).then_some(Channel { id, name: name.trim().into(), title: title.trim().into() })
                    })
                    .collect();
            }
        }
    }
    (!out.sections.is_empty() || !out.channels.is_empty()).then_some(out)
}

/// The local access of OpenBot, which a person has to open for each agent (`Local scripts` in its settings). Its key is made anew
/// each time OpenBot starts, so this is read before each use and never kept.
pub struct Door {
    port: u16,
    key: String,
}
/// The pictures of one agent in one state, which follow each other.
pub struct Faces {
    pub frames: Vec<Pixels>,
}
/// How a picture is asked for: as many steps as look alive, at twice the size they are shown in.
pub const STEPS: usize = 12;
const SIZE: u32 = 96;
impl Door {
    /// `None` while no agent is open to this PC, or OpenBot does not run.
    pub fn open(root: &Path) -> Option<Door> {
        let read = |name: &str| crate::util::read(root.join("automation").join(name));
        Some(Door { port: office::port(&read("url")?)?, key: read("token")?.trim().to_string() })
    }
    /// The one of whoever is shown.
    pub fn of(home: &Home) -> Option<Door> {
        match home {
            Home::Here(root) => Door::open(root),
            Home::Far(far) => crate::far::door(far).map(|(port, key)| Door { port, key }),
        }
    }
    fn ask(&self, path: &str, body: Option<&str>) -> Result<String, String> {
        let (code, answer) = crate::web::ask_local(self.port, path, &self.key, body, 8 << 20).map_err(|e| e.message())?;
        let answer = String::from_utf8_lossy(&answer).into_owned();
        match code {
            200..=299 => Ok(answer),
            _ => Err(Some(office::trouble(&answer)).filter(|t| !t.is_empty()).unwrap_or(format!("HTTP {code}"))),
        }
    }
    pub fn mates(&self) -> Option<Vec<Mate>> {
        office::mates(&self.ask("/v1/agents", None).ok()?)
    }
    /// What an agent waits for. It has to be open all the way.
    pub fn requests(&self, agent: &str) -> Option<Vec<Request>> {
        Some(office::requests(agent, &self.ask(&format!("/v1/agents/{}/pending", office::segment(agent)), None).ok()?))
    }
    /// The threads and last messages of an agent, when the relay exposes them in read-only mode.
    pub fn talk(&self, agent: &str, thread: &str) -> Option<Talk> {
        let valid = |s: &str| s.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
        if agent.is_empty() || !valid(agent) || !valid(thread) {
            return None;
        }
        let path = if thread.is_empty() { format!("/v1/agents/{agent}/talk") } else { format!("/v1/agents/{agent}/talk?thread={thread}") };
        office::talk(&self.ask(&path, None).ok()?)
    }
    /// Sidebar folders, assignments, and channels (read-only metadata).
    pub fn meta(&self) -> Option<Meta> {
        office::meta(&self.ask("/v1/agents/meta", None).ok()?)
    }
    /// `state`: as OpenBot calls it.
    pub fn faces(&self, agent: &str, state: &str) -> Option<Faces> {
        let path = format!("/v1/agents/{}/avatar?size={SIZE}&state={state}&frames={STEPS}", office::segment(agent));
        let (code, png) = crate::web::ask_local(self.port, &path, &self.key, None, 8 << 20).ok()?;
        (code == 200).then(|| strip(image::decode(&png, 0).ok()?)).flatten()
    }
    /// Sends a message. `id` is ours, so that it is not taken twice. Returns by what to ask for the reply.
    pub fn say(&self, agent: &str, text: &str, id: &str) -> Result<String, String> {
        let answer = self.ask(&format!("/v1/agents/{}/messages", office::segment(agent)), Some(&office::message(text, id)))?;
        office::delivery(&answer).ok_or_else(String::new)
    }
    pub fn reply(&self, agent: &str, delivery: &str) -> Result<Reply, String> {
        self.ask(&format!("/v1/agents/{}/deliveries/{}", office::segment(agent), office::segment(delivery)), None).map(|r| office::reply(&r))
    }
    pub fn answer(&self, r: &str, agent: &str, given: &[(String, Vec<String>)]) -> Result<(), String> {
        self.ask(&format!("/v1/agents/{}/prompts/{}/answer", office::segment(agent), office::segment(r)), Some(&office::answers(given))).map(drop)
    }
    pub fn decide(&self, r: &str, agent: &str, accept: bool) -> Result<(), String> {
        self.ask(&format!("/v1/agents/{}/approvals/{}/respond", office::segment(agent), office::segment(r)), Some(&office::decision(accept))).map(drop)
    }
}
/// Squares side by side in one picture, each on its own.
fn strip(p: Pixels) -> Option<Faces> {
    let (side, row) = (p.h as usize, p.w as usize * 4);
    if side == 0 || !p.w.is_multiple_of(p.h) || p.bgra.len() != row * side {
        return None;
    }
    let one = |i: usize| {
        let part = |y: usize| &p.bgra[y * row + i * side * 4..][..side * 4];
        Pixels { w: p.h, h: p.h, bgra: (0..side).flat_map(part).copied().collect() }
    };
    Some(Faces { frames: (0..(p.w / p.h) as usize).map(one).collect() })
}

#[cfg(test)]
mod tests {
    use super::*;
    const TABLES: &str = r#"
projection_agents(agent_id, thread_id, model, sort_order, agent_json) AS (VALUES
  ('a', 'ta', 'm', 2, '{"name":"Ada","avatarHue":30}'), ('b', 'tb', 'm', 1, '{"name":"Bob","avatarHue":null}'), ('c', 'tc', 'm', 3, '{"name":"Cy"}'), ('d', 'td', 'm', 4, '{"name":"Di"}')),
projection_threads(thread_id, agent_id) AS (VALUES ('ta', 'a'), ('ta2', 'a'), ('tb', 'b'), ('td', 'd')),
projection_agent_threads(thread_id, title) AS (VALUES ('ta2', 'Side job')),
projection_turns(turn_id, thread_id, status, started_at, completed_at) AS (VALUES
  ('1', 'ta2', 'running', '2027-01-01T10:00:00.000Z', NULL), ('2', 'ta', 'completed', '2027-01-01T11:00:00.000Z', '2027-01-01T11:05:00.000Z'),
  ('3', 'tb', 'running', '2027-01-01T10:00:00.000Z', NULL), ('4', 'td', 'completed', NULL, '2027-01-01T11:00:00.000Z'), ('5', 'td', 'failed', '2027-01-01T12:00:00.000Z', '2027-01-01T12:00:01.000Z')),
projection_thread_activities(thread_id, activity_type, payload_json) AS (VALUES
  ('ta2', 'prompt.requested', '{"turnId":"1","requestId":"x"}'), ('ta2', 'prompt.resolved', '{"turnId":"1","requestId":"x"}'), ('tb', 'prompt.requested', '{"turnId":"3","requestId":"y"}')),"#;

    #[test]
    fn each_agent_tells_what_it_does() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let v = agents(&db, TABLES, true).unwrap();
        let told: Vec<_> = v.iter().map(|a| (a.title.as_str(), a.phase, a.project.as_str(), a.since)).collect();
        // What still goes on counts more than what ended later. Somebody who has never worked is there, too.
        assert_eq!(told, [("Bob", Phase::Question, "", 1798797600), ("Ada", Phase::Working, "Side job", 1798797600), ("Cy", Phase::Idle, "", 0), ("Di", Phase::Failed, "", 1798804801)]);
        assert_eq!([v[0].thread.as_str(), v[1].thread.as_str()], ["", "ta2"]);
        assert_eq!((v[0].hue, v[1].hue), (None, Some(30)));
        let v = agents(&db, TABLES, false).unwrap();
        assert!(v[0].phase == Phase::Idle && v[1].phase == Phase::Idle, "OpenBot was closed in the middle of it");
    }
    #[test]
    fn a_conversation_is_what_was_said_to_each_other() {
        let db = Db::open(Path::new(":memory:")).unwrap();
        let tables = r#"
projection_agents(agent_id, thread_id) AS (VALUES ('a', 'ta'), ('b', 'tb')),
projection_agent_threads(thread_id, agent_id, title, archived_at, routine_id, workflow_id) AS (VALUES ('ta2', 'a', 'Side job', NULL, NULL, NULL), ('ta3', 'a', 'Later one', NULL, NULL, NULL),
  ('ta4', 'a', 'Put away', '2027-01-01T10:00:00.000Z', NULL, NULL), ('ta5', 'a', 'Every morning', NULL, 'r', NULL), ('tb2', 'b', 'Of Bob', NULL, NULL, NULL)),
projection_turns(thread_id, status, started_at, completed_at) AS (VALUES ('ta', 'completed', '2027-01-01T10:00:00.000Z', NULL), ('ta2', 'running', '2027-01-01T09:00:00.000Z', NULL),
  ('ta3', 'completed', '2027-01-01T10:00:00.000Z', NULL)),
projection_thread_messages(thread_id, message_id, ordinal, author, item_type, created_at, message_json) AS (VALUES
  ('ta', '1', 1, 'user', 'agent_welcome', '2027-01-01T10:00:00.000Z', '{"text":"You are new"}'),
  ('ta', '2', 2, 'user', NULL, '2027-01-01T10:00:00.000Z', '{"text":"Hi"}'),
  ('ta', '3', 3, 'assistant', 'commentary', '2027-01-01T10:00:01.000Z', '{"text":"Thinking"}'),
  ('ta', '4', 4, 'assistant', 'final_answer', '2027-01-01T10:00:02.000Z', '{"text":"**Hello**"}'),
  ('ta', '5', 5, 'system', 'memory-changes', '2027-01-01T10:00:02.000Z', '{"text":"kept"}'),
  ('tb', '6', 6, 'user', NULL, '2027-01-01T10:00:03.000Z', '{"text":"Not for you"}'),
  ('ta2', '8', 8, 'user', NULL, '2027-01-01T10:00:03.000Z', '{"text":"Besides"}'),
  ('ta', '7', 7, 'assistant', 'commentary', '2027-01-01T10:00:04.000Z', '{"text":"Looking further"}')),"#;
        let t = talk_in(&db, tables, "a", "").unwrap();
        assert_eq!(t.lines.iter().map(|l| (l.mine, l.text.as_str(), l.at)).collect::<Vec<_>>(), [(true, "Hi", 1798797600), (false, "Hello", 1798797602)]);
        assert_eq!(t.now, "Looking further");
        let all: Vec<_> = t.threads.iter().map(|t| (t.id.as_str(), t.title.as_str(), t.at, t.works)).collect();
        assert_eq!(all, [("", "", 1798797600, false), ("ta2", "Side job", 1798794000, true), ("ta3", "Later one", 1798797600, false)]);
        let of = |agent, thread| talk_in(&db, tables, agent, thread).map(|t| (t.thread, t.lines.into_iter().map(|l| l.text).collect::<Vec<_>>().join(" / ")));
        assert_eq!(of("a", "ta2"), Some(("ta2".into(), "Besides".into())));
        assert_eq!(of("a", "ta3"), Some(("ta3".into(), "".into())));
        for other in ["tb2", "tb", "ta4", "gone"] {
            assert_eq!(of("a", other), Some(("".into(), "Hi / Hello".into())), "{other} is not one of them");
        }
        assert_eq!(of("nobody", ""), Some(Default::default()));
        assert!(of("a' OR 1=1 --", "").is_none() && of("a", "ta' OR 1=1 --").is_none());
        // One that keeps no such list still has the main conversation.
        let old = tables.replace("projection_agent_threads", "something_else");
        assert_eq!(talk_in(&db, &old, "a", "ta2").map(|t| (t.threads.len(), t.lines.len())), Some((0, 2)));
    }
    #[test]
    fn a_database_of_another_kind_is_none() {
        assert!(agents(&Db::open(Path::new(":memory:")).unwrap(), "", true).is_none());
    }

    /// Answers each request in turn with what belongs to its path, and gives back what was asked.
    fn stand_in(answers: Vec<(&'static str, &'static str)>) -> (Door, std::thread::JoinHandle<Vec<String>>) {
        use std::io::{Read, Write};
        let at = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = at.local_addr().unwrap().port();
        let serves = std::thread::spawn(move || {
            let mut asked = vec![];
            for (status, body) in answers {
                let (mut s, _) = at.accept().unwrap();
                let (mut all, mut b) = (vec![], [0u8; 4096]);
                loop {
                    let n = s.read(&mut b).unwrap();
                    all.extend_from_slice(&b[..n]);
                    let text = String::from_utf8_lossy(&all).into_owned();
                    let Some((head, rest)) = text.split_once("\r\n\r\n") else { continue };
                    let size = head.lines().find_map(|l| l.to_lowercase().strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0);
                    if n == 0 || rest.len() >= size {
                        asked.push(text);
                        break;
                    }
                }
                write!(s, "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
            }
            asked
        });
        (Door { port, key: "secret".into() }, serves)
    }
    #[test]
    fn it_speaks_with_openbot() {
        let (door, serves) = stand_in(vec![
            ("200 OK", r#"[{"id":"a","name":"Ada","access":"full","avatarVersion":"1","status":"ready"}]"#),
            ("202 Accepted", r#"{"messageId":"m","deliveries":[{"id":"d 1","status":"queued"}]}"#),
            ("200 OK", r#"{"status":"completed","answer":"Hi"}"#),
            ("200 OK", r#"{"ok":true}"#),
            ("429 Too Many Requests", r#"{"error":"Try later."}"#),
            ("302 Found\r\nLocation: http://127.0.0.1:1/", ""),
            (
                "200 OK",
                r#"{"agent":"a","thread":"t2","threads":[{"id":"","title":"","at":1,"works":false},{"id":"t2","title":"Side","at":2,"works":true}],"lines":[{"id":"1","mine":true,"text":"Hi","at":1}],"now":"Thinking"}"#,
            ),
        ]);
        assert_eq!(door.mates().unwrap()[0].name, "Ada");
        assert_eq!(door.say("a", "hé", "1").as_deref(), Ok("d 1"));
        assert_eq!(door.reply("a", "d 1"), Ok(Reply::Came("Hi".into())));
        assert_eq!(door.answer("r", "a", &[("q".into(), vec!["One".into()])]), Ok(()));
        assert_eq!(door.decide("r", "a", true), Err("Try later.".into()));
        assert_eq!(door.reply("a", "d"), Err("HTTP 302".into()), "the key goes nowhere else");
        let t = door.talk("a", "t2").unwrap();
        assert_eq!((t.thread.as_str(), t.lines.len(), t.now.as_str()), ("t2", 1, "Thinking"));
        assert!(door.talk("a/../x", "").is_none() && door.talk("a", "t&x=1").is_none());
        let asked = serves.join().unwrap();
        let first: Vec<_> = asked.iter().map(|a| a.lines().next().unwrap()).collect();
        assert_eq!(
            first[..5],
            [
                "GET /v1/agents HTTP/1.1",
                "POST /v1/agents/a/messages HTTP/1.1",
                "GET /v1/agents/a/deliveries/d%201 HTTP/1.1",
                "POST /v1/agents/a/prompts/r/answer HTTP/1.1",
                "POST /v1/agents/a/approvals/r/respond HTTP/1.1"
            ]
        );
        assert_eq!(first[6], "GET /v1/agents/a/talk?thread=t2 HTTP/1.1");
        // OpenBot refuses whatever comes from a web page or for another host.
        for a in &asked {
            assert!(a.contains("Authorization: Bearer secret\r\n") && a.contains(&format!("Host: 127.0.0.1:{}\r\n", door.port)) && !a.contains("Origin:"), "{a}");
        }
        assert!(asked[1].contains("Content-Type: application/json") && asked[1].ends_with(r#"{"text":"hé","clientMessageId":"1"}"#), "{}", asked[1]);
    }
    #[test]
    fn a_strip_is_cut_into_squares() {
        let px = |n: u8| [n; 4];
        let p = Pixels { w: 4, h: 2, bgra: [1, 1, 2, 2, 1, 1, 2, 2].into_iter().flat_map(px).collect() };
        let f = strip(p).unwrap().frames;
        assert_eq!((f.len(), f[0].bgra.clone(), f[1].bgra.clone()), (2, vec![1; 16], vec![2; 16]));
        assert!(strip(Pixels { w: 3, h: 2, bgra: vec![0; 24] }).is_none());
    }
}
