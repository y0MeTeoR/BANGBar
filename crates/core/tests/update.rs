//! An update keeps what its user has chosen: a settings file of an earlier version, in which nothing is as it was at first.
use bar_core::config::Config;
use toml::{Table, Value};

/// Everything in `was` that `now` does not have like that.
fn lost(at: &str, was: &Table, now: &Table, out: &mut Vec<String>) {
    for (k, v) in was {
        let at = format!("{at}{k}");
        match (v, now.get(k)) {
            (Value::Table(a), Some(Value::Table(b))) => lost(&format!("{at}."), a, b, out),
            // A size is kept with fewer digits than it is written with.
            (Value::Float(a), Some(Value::Float(b))) if (a - b).abs() < 1e-4 => {}
            (a, b) if Some(a) == b => {}
            (a, b) => out.push(format!("{at} = {a}, now {b:?}")),
        }
    }
}

#[test]
fn nothing_of_0_8_3_gets_lost() {
    let text = include_str!("settings-0.8.3.toml");
    let was: Table = text.parse().unwrap();
    let now = Config::parse(text);
    let mut out = vec![];
    lost("", &was, &now.text().unwrap().parse().unwrap(), &mut out);
    assert!(out.is_empty(), "{out:#?}");
    // Neither does it with the next start.
    assert_eq!(Config::parse(&now.text().unwrap()), now);
    // Each of them has really been changed, or this would say nothing.
    let first: Table = Config::default().text().unwrap().parse().unwrap();
    for (section, keys) in &was {
        for (k, v) in keys.as_table().unwrap() {
            assert_ne!(first.get(section).and_then(|s| s.get(k)), Some(v), "{section}.{k}");
        }
    }
}
