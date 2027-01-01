//! The agents of OpenBot, from the database it keeps on this computer. Nothing is written there, and no message is read.
use crate::sqlite::Db;
use bar_core::agents::{Agent, Maker, Phase, Today};
use std::ffi::{CStr, CString};
use std::path::{Path, PathBuf};

/// Its folder, if OpenBot has been used on this computer.
pub fn root() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("OpenBot")).filter(|d| database(d).is_file())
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
        AND json_extract(q.payload_json, '$.requestId') = json_extract(p.payload_json, '$.requestId'))) END
FROM projection_agents a LEFT JOIN turns t ON t.agent = a.agent_id AND t.nth = 1 ORDER BY a.sort_order";
/// Since `?1`. The SQLite of Windows does not know local time.
const TODAY: &CStr = c"
WITH day AS (SELECT strftime('%Y-%m-%dT%H:%M:%fZ', ?1, 'unixepoch') AS began)
SELECT (SELECT COUNT(*) FROM projection_turns, day WHERE status = 'completed' AND completed_at >= began),
  (SELECT SUM(COALESCE(json_extract(tokens_json, '$.uncachedInput'), 0) + COALESCE(json_extract(tokens_json, '$.output'), 0))
    FROM agent_usage_records, day WHERE occurred_at >= began)";
const ROUTINE: &CStr = c"
SELECT strftime('%s', t.next_run_at), r.name FROM projection_routine_triggers t JOIN projection_agent_routines r ON r.routine_id = t.routine_id
WHERE r.active = 1 AND t.next_run_at IS NOT NULL ORDER BY t.next_run_at LIMIT 1";

/// `None` when there is no such database, or one of a version this does not understand.
pub fn read(root: &Path) -> Option<(Vec<Agent>, Today)> {
    let db = Db::open(&database(root))?;
    let marker = crate::util::read(root.join("openbot-run-marker-v1.json"));
    let agents = agents(&db, "", marker.is_none_or(|m| bar_core::agents::beats(&m, crate::util::now())))?;
    // These are extras: without them the agents are still worth showing.
    let now = crate::util::now();
    let midnight = now - crate::util::to_local(now).rem_euclid(86400);
    let sums = db.rows(TODAY, midnight).and_then(|r| r.into_iter().next()).unwrap_or_default();
    let sum = |i: usize| sums.get(i).and_then(|s| s.parse().ok()).unwrap_or(0);
    let next = db.rows(ROUTINE, 0).and_then(|r| r.into_iter().next()).and_then(|r| Some((r[0].parse().ok()?, r[1].clone())));
    Some((agents, Today { done: sum(0), tokens: sum(1), next }))
}
/// `tables`: takes the place of those in the database. `alive`: OpenBot runs, so a run that has not ended goes on.
fn agents(db: &Db, tables: &str, alive: bool) -> Option<Vec<Agent>> {
    let rows = db.rows(&CString::new(format!("WITH {tables}{AGENTS}")).ok()?, 0)?;
    let agent = |v: Vec<String>| {
        let [id, title, hue, model, run, status, at, project, asks] = <[String; 9]>::try_from(v).ok()?;
        let phase = match status.as_str() {
            "running" if !alive => Phase::Idle,
            "running" if asks == "1" => Phase::Question,
            "running" => Phase::Working,
            "completed" => Phase::Done,
            "failed" => Phase::Failed,
            _ => Phase::Idle,
        };
        Some(Agent { id, title, project, run, phase, by: Maker::OpenBot, model, since: at.parse().unwrap_or(0), hue: hue.parse().ok(), within: vec![] })
    };
    rows.into_iter().map(agent).collect()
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
        assert_eq!((v[0].hue, v[1].hue), (None, Some(30)));
        let v = agents(&db, TABLES, false).unwrap();
        assert!(v[0].phase == Phase::Idle && v[1].phase == Phase::Idle, "OpenBot was closed in the middle of it");
    }
    #[test]
    fn a_database_of_another_kind_is_none() {
        assert!(agents(&Db::open(Path::new(":memory:")).unwrap(), "", true).is_none());
    }
}
