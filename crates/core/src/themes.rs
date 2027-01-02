//! Ready-made looks, and a line of text to hand one's own look to somebody else. Only colours and shapes: never the font,
//! which the other one may not have, nor how things move.
use crate::color::Color;
use crate::config::{Border, Glass, Look, Theme};
use serde::{de::DeserializeOwned, Serialize};

/// The name, and the line that describes it.
pub const READY: [(&str, &str); 8] = [
    ("Midnight", "bar-look:1 theme=dark glass=live tint=0.82 shadows=100 corners=100 border=normal accent=#7aa2ff"),
    ("Graphite", "bar-look:1 theme=dark glass=solid tint=0.95 shadows=60 corners=45 border=off accent=#c8ccd2"),
    ("Mint", "bar-look:1 theme=dark glass=live tint=0.7 shadows=80 corners=100 border=clear accent=#5fe0b4"),
    ("Ember", "bar-look:1 theme=dark glass=live tint=0.85 shadows=100 corners=80 border=normal accent=#ff8a4c"),
    ("Orchid", "bar-look:1 theme=dark glass=live tint=0.75 shadows=90 corners=100 border=clear accent=#d58cff"),
    ("Glass", "bar-look:1 theme=auto glass=live tint=0.35 shadows=40 corners=100 border=clear accent=wallpaper"),
    ("Paper", "bar-look:1 theme=light glass=solid tint=0.95 shadows=45 corners=70 border=normal accent=#3a5bd9"),
    ("Sand", "bar-look:1 theme=light glass=live tint=0.8 shadows=60 corners=100 border=normal accent=#a8692a"),
];

const HEAD: &str = "bar-look:1";

fn word<T: Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(String::from)).unwrap_or_default()
}
fn read<T: DeserializeOwned>(s: &str) -> Option<T> {
    serde_json::from_value(serde_json::Value::String(s.into())).ok()
}

/// A look as a line of text.
pub fn write(l: &Look) -> String {
    let accent = if l.accent.is_empty() { "wallpaper" } else { &l.accent };
    let (theme, glass, border) = (word(&l.theme), word(&l.glass), word(&l.border));
    format!("{HEAD} theme={theme} glass={glass} tint={} shadows={} corners={} border={border} accent={accent}", (l.tint * 100.0).round() / 100.0, l.shadows, l.corners)
}
/// What such a line makes of a look. It comes from others, so it is taken only if all of it makes sense.
pub fn apply(line: &str, to: &Look) -> Option<Look> {
    let mut words = line.split_whitespace();
    if line.len() > 400 || words.next()? != HEAD {
        return None;
    }
    let mut l = to.clone();
    let number = |v: &str, from: f32, to: f32| v.parse::<f32>().ok().filter(|n| (from..=to).contains(n));
    let mut any = false;
    for w in words {
        let (key, v) = w.split_once('=')?;
        match key {
            "theme" => l.theme = read::<Theme>(v)?,
            "glass" => l.glass = read::<Glass>(v)?,
            "border" => l.border = read::<Border>(v)?,
            "tint" => l.tint = number(v, 0.3, 0.95)?,
            "shadows" => l.shadows = number(v, 0.0, 100.0)?.round(),
            "corners" => l.corners = number(v, 0.0, 100.0)?.round(),
            "accent" => {
                l.accent = match v {
                    "wallpaper" => String::new(),
                    "windows" => v.into(),
                    c => Color::parse(c).filter(|_| c.starts_with('#') && c.len() == 7)?.hex(),
                }
            }
            _ => return None,
        }
        any = true;
    }
    any.then_some(l)
}
/// Whether somebody has that look already.
pub fn worn(line: &str, now: &Look) -> bool {
    apply(line, now).is_some_and(|l| l == *now)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    #[test]
    fn ready_made_looks_are_whole_and_each_is_its_own() {
        let all: Vec<Look> = READY.iter().map(|(name, line)| apply(line, &Look::default()).unwrap_or_else(|| panic!("{name}"))).collect();
        for (i, l) in all.iter().enumerate() {
            assert!(!all[..i].contains(l) && *l != Look::default());
            // The settings would not put any of it right.
            let mut c = Config { look: l.clone(), ..Default::default() };
            c.repair();
            assert_eq!(c.look, *l, "{}", READY[i].0);
            assert!(worn(READY[i].1, l));
            let reread = Config::parse(&c.text().unwrap());
            assert!(worn(READY[i].1, &reread.look), "after config round-trip: {}", READY[i].0);
        }
    }
    #[test]
    fn a_look_survives_the_way_to_somebody_else() {
        let mine = Look { tint: 0.5, corners: 20.0, accent: String::new(), ..Default::default() };
        let theirs = Look { font: "Inter".into(), ..Default::default() };
        let got = apply(&format!("  {}\r\n", write(&mine)), &theirs).unwrap();
        assert_eq!(got, Look { font: "Inter".into(), ..mine });
    }
    #[test]
    fn nonsense_changes_nothing() {
        let bad = [
            "",
            "hello",
            HEAD,
            "bar-look:2 theme=dark",
            "bar-look:1 theme=pink",
            "bar-look:1 tint=NaN",
            "bar-look:1 tint=9",
            "bar-look:1 accent=red",
            "bar-look:1 accent=#12345é",
            "bar-look:1 font=x",
            "bar-look:1 theme",
        ];
        for line in bad {
            assert_eq!(apply(line, &Look::default()), None, "{line}");
        }
    }
}
