//! What comes back day after day: alarms and reminders, subscriptions, habits, and the clocks of other places. Nothing here
//! asks for the time by itself, so all of it can be tested.
use crate::date::{minutes, Date, DAY};
use crate::i18n::tr;
use crate::quickadd;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Later than this an alarm no longer rings, it only says that it is over: the computer was asleep or off.
const LATE: i64 = 10 * 60;
/// A start of Bar this short after the time of an alarm still counts as in time, such as one after an update.
pub const GRACE: i64 = 120;
/// When a reminder that has a day but no time comes, and the word about a subscription: nine in the morning.
const MORNING: i64 = 9 * 60;
/// So many days of a habit are kept. Nobody looks further back, and the file must not grow for ever.
const KEPT: i64 = 800;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Daily {
    pub alarms: Vec<Alarm>,
    pub bills: Vec<Bill>,
    pub habits: Vec<Habit>,
    pub places: Vec<Place>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Repeat {
    Once(Date),
    /// The days of the week, a bit for each from Monday on.
    Days(u8),
    /// That day of every month, or its last one if it is shorter.
    Month(u8),
    Year(u8, u8),
}
impl Repeat {
    pub const DAILY: Repeat = Repeat::Days(0b111_1111);
    pub const WORKDAYS: Repeat = Repeat::Days(0b001_1111);
    pub const WEEKEND: Repeat = Repeat::Days(0b110_0000);

    pub fn on(self, d: Date) -> bool {
        match self {
            Repeat::Once(x) => x == d,
            Repeat::Days(mask) => mask >> d.weekday() & 1 == 1,
            Repeat::Month(day) => d.d == day.min(d.month_len()),
            Repeat::Year(m, day) => d.m == m && d.d == day.min(d.month_len()),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Alarm {
    pub id: u32,
    pub title: String,
    /// After midnight.
    pub minute: i64,
    pub repeat: Repeat,
    #[serde(default)]
    pub on: bool,
    /// Ring, and not only say it.
    #[serde(default)]
    pub ring: bool,
    /// Up to here it has been dealt with, in local seconds.
    #[serde(default)]
    pub last: i64,
    /// Put off for a few minutes: it is gone once it has come.
    #[serde(default)]
    pub passing: bool,
}
impl Alarm {
    /// The first time after `t`.
    pub fn next(&self, t: i64) -> Option<i64> {
        if let Repeat::Once(d) = self.repeat {
            return Some(d.at(self.minute)).filter(|x| *x > t);
        }
        // February 29 may be eight years away, and a mask without any day never comes.
        let from = Date::of(t);
        (0..=366 * 8).map(|n| from.add(n)).filter(|d| self.repeat.on(*d)).map(|d| d.at(self.minute)).find(|x| *x > t)
    }
    /// When it should have come after `from` and until `now`, the last time if there were several.
    fn came(&self, from: i64, now: i64) -> Option<i64> {
        // A clock that was put back by more than an hour or two has nothing to do with what was dealt with.
        let from = if self.last > now + 2 * 3600 { from } else { from.max(self.last) };
        if let Repeat::Once(_) = self.repeat {
            return self.next(from).filter(|x| *x <= now);
        }
        let (first, last) = (Date::of(from), Date::of(now));
        // However long the computer slept: of what comes back only the last time matters.
        let days = (last.days() - first.days()).clamp(0, 366);
        (0..=days).map(|n| last.add(-n)).filter(|d| self.repeat.on(*d)).map(|d| d.at(self.minute)).find(|x| *x > from && *x <= now)
    }
    /// Switch it on again. One that is over comes at the next such time, and nothing that lies behind counts.
    pub fn wake(&mut self, now: i64) {
        (self.on, self.last) = (true, now);
        if let Repeat::Once(d) = &mut self.repeat {
            if d.at(self.minute) <= now {
                *d = coming(self.minute, now);
            }
        }
    }
}
/// The day on which that time comes next.
fn coming(minute: i64, now: i64) -> Date {
    let today = Date::of(now);
    today.add((minute <= minutes(now)) as i64)
}

/// An alarm whose time has come.
#[derive(Clone, Debug, PartialEq)]
pub struct Due {
    pub id: u32,
    pub title: String,
    pub at: i64,
    pub ring: bool,
    /// Nobody was there to hear it.
    pub late: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Every {
    Week,
    Month,
    Quarter,
    Year,
}
impl Every {
    pub const ALL: [Every; 4] = [Every::Week, Every::Month, Every::Quarter, Every::Year];
    fn months(self) -> i32 {
        match self {
            Every::Week => 0,
            Every::Month => 1,
            Every::Quarter => 3,
            Every::Year => 12,
        }
    }
}

/// An amount of money as it was typed: `13,99 €`, `$5`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Price {
    /// In hundredths, so that a sum stays exact.
    pub cents: i64,
    #[serde(default)]
    pub unit: String,
    /// The unit stands in front.
    #[serde(default)]
    pub front: bool,
}
impl Price {
    pub fn show(&self, comma: bool) -> String {
        let (whole, rest) = (self.cents / 100, self.cents % 100);
        let n = if rest == 0 { whole.to_string() } else { format!("{whole}{}{rest:02}", if comma { ',' } else { '.' }) };
        match (self.unit.is_empty(), self.front) {
            (true, _) => n,
            (_, true) => format!("{}{n}", self.unit),
            _ => format!("{n} {}", self.unit),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bill {
    pub id: u32,
    pub title: String,
    pub price: Price,
    pub every: Every,
    /// When it is paid next.
    pub next: Date,
    /// The day of the month it began with: after February one of the 31st is paid on the 31st again.
    pub day: u8,
    /// So many days before it Bar says so; 0 for never.
    #[serde(default)]
    pub before: i64,
    /// It was said for this payment.
    #[serde(default)]
    pub told: Option<Date>,
}
impl Bill {
    fn after(&self, d: Date) -> Date {
        if self.every == Every::Week {
            return d.add(7);
        }
        let mut n = Date { d: 1, ..d }.add_months(self.every.months());
        n.d = self.day.clamp(1, n.month_len());
        n
    }
    /// What is paid has its next date. `true` if that is another one.
    fn roll(&mut self, today: Date) -> bool {
        let was = self.next;
        while self.next < today {
            self.next = self.after(self.next);
        }
        was != self.next
    }
    /// What it comes to in a month, in hundredths of hundredths.
    fn monthly(&self) -> i64 {
        let c = self.price.cents * 100;
        match self.every {
            Every::Week => c * 52 / 12,
            Every::Month => c,
            Every::Quarter => c / 3,
            Every::Year => c / 12,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Habit {
    pub id: u32,
    pub title: String,
    /// The days it was done, as `Date::days`.
    #[serde(default)]
    pub days: BTreeSet<i64>,
}
impl Habit {
    pub fn done(&self, d: Date) -> bool {
        self.days.contains(&d.days())
    }
    /// So many days in a row until now. A day that is not over yet breaks nothing.
    pub fn streak(&self, today: Date) -> i64 {
        let t = today.days();
        let from = if self.days.contains(&t) { t } else { t - 1 };
        (0..).take_while(|n| self.days.contains(&(from - n))).count() as i64
    }
}

/// A place with a clock of its own, under the name somebody looked for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Place {
    pub name: String,
    /// As Windows calls its time zone.
    pub zone: String,
}

/// What was typed into the field of the alarms.
#[derive(Clone, Debug, PartialEq)]
pub struct Wish {
    pub title: String,
    pub minute: i64,
    pub repeat: Repeat,
}

/// Stands in for a title while the rest is read, since a time alone is an alarm too.
const MARK: &str = "\u{2063}";
/// No day was named.
const NONE: Date = Date { y: 1, m: 1, d: 1 };
fn entry(text: &str, today: Date) -> Option<(String, Option<Date>, Option<i64>)> {
    let e = quickadd::parse(&format!("{MARK} {text}"), today, NONE)?;
    let title = e.title.replace(MARK, "").trim().to_string();
    Some((title, (e.day != NONE).then_some(e.day), e.minutes))
}

/// How somebody says that it comes back, in their own language or in English.
fn said() -> [(&'static str, Repeat); 3] {
    [("Every day", Repeat::DAILY), ("Weekdays", Repeat::WORKDAYS), ("Weekends", Repeat::WEEKEND)]
}
/// Takes such words out of a text.
fn repeated(text: &str) -> (String, Option<Repeat>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|w| w.to_lowercase()).collect();
    for (en, repeat) in said() {
        for phrase in [tr(en), en] {
            let p: Vec<String> = phrase.to_lowercase().split_whitespace().map(String::from).collect();
            if let Some(at) = low.windows(p.len().max(1)).position(|w| w == p) {
                let rest: Vec<&str> = words[..at].iter().chain(&words[at + p.len()..]).copied().collect();
                return (rest.join(" "), Some(repeat));
            }
        }
    }
    (text.into(), None)
}

/// `7:30`, `Dentist tomorrow 15:00`, `Medicine every day 8am`. Nothing for what has no time and no day, or is over.
pub fn alarm(text: &str, now: i64) -> Option<Wish> {
    let (text, repeat) = repeated(text);
    let (title, day, minute) = entry(&text, Date::of(now))?;
    if day.is_none() && minute.is_none() {
        return None;
    }
    let minute = minute.unwrap_or(MORNING);
    let day = day.unwrap_or_else(|| coming(minute, now));
    let repeat = repeat.unwrap_or(Repeat::Once(day));
    (!matches!(repeat, Repeat::Once(d) if d.at(minute) <= now)).then_some(Wish { title, minute, repeat })
}

/// Signs and short names of money, as they stand next to a number.
const MONEY: &[&str] = &[
    "eur",
    "euro",
    "euros",
    "usd",
    "gbp",
    "chf",
    "cad",
    "aud",
    "nzd",
    "jpy",
    "cny",
    "krw",
    "inr",
    "pln",
    "zł",
    "zl",
    "czk",
    "kč",
    "huf",
    "ft",
    "ron",
    "lei",
    "bgn",
    "лв",
    "лв.",
    "sek",
    "nok",
    "dkk",
    "kr",
    "kr.",
    "rub",
    "руб",
    "руб.",
    "uah",
    "грн",
    "грн.",
    "kzt",
    "rsd",
    "дин",
    "try",
    "tl",
    "brl",
    "r$",
    "ca$",
    "a$",
    "us$",
    "mxn",
    "idr",
    "rp",
    "vnd",
    "đ",
    "thb",
    "irr",
    "تومان",
    "ریال",
    "円",
    "元",
    "원",
    "บาท",
    "টাকা",
];
fn money(word: &str) -> bool {
    let low = word.to_lowercase();
    MONEY.contains(&low.as_str()) || word.chars().count() == 1 && word.chars().all(|c| matches!(c, '$' | '£' | '¥' | '฿' | '৳' | '\u{20a0}'..='\u{20cf}'))
}
/// `13,99` → 1399. Only whole amounts and those with one or two decimals.
fn cents(n: &str) -> Option<i64> {
    let (whole, part) = n.split_once([',', '.']).unwrap_or((n, ""));
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if whole.is_empty() || whole.len() > 9 || part.len() > 2 || !digits(whole) || !digits(part) || n.ends_with([',', '.']) {
        return None;
    }
    Some(whole.parse::<i64>().ok()? * 100 + format!("{part:0<2}").parse::<i64>().ok()?)
}
/// The price in a text, and the text without it.
fn price(text: &str) -> Option<(Price, String)> {
    let text = quickadd::narrow(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    let without = |from: usize, n: usize| words[..from].iter().chain(&words[from + n..]).copied().collect::<Vec<_>>().join(" ");
    for (i, w) in words.iter().enumerate() {
        let first = w.find(|c: char| c.is_ascii_digit());
        let Some(a) = first else { continue };
        let b = w.rfind(|c: char| c.is_ascii_digit()).map_or(a, |b| b + 1);
        let Some(n) = cents(&w[a..b]) else { continue };
        let (before, after) = (&w[..a], w[b..].trim_end_matches([',', ';']));
        if !before.is_empty() && money(before) && after.is_empty() {
            return Some((Price { cents: n, unit: before.into(), front: true }, without(i, 1)));
        }
        if before.is_empty() && !after.is_empty() && money(after) {
            return Some((Price { cents: n, unit: after.into(), front: false }, without(i, 1)));
        }
        if before.is_empty() && after.is_empty() {
            if let Some(unit) = words.get(i + 1).filter(|u| money(u)) {
                return Some((Price { cents: n, unit: unit.to_string(), front: false }, without(i, 2)));
            }
            if let Some(unit) = i.checked_sub(1).and_then(|k| words.get(k)).filter(|u| money(u)) {
                return Some((Price { cents: n, unit: unit.to_string(), front: true }, without(i - 1, 2)));
            }
        }
    }
    // Without a currency the number that looks most like a price: one with cents, or else the first.
    let plain = |w: &&str| cents(w);
    let at = words.iter().position(|w| plain(w).is_some() && w.len() > 3 && w.as_bytes()[w.len() - 3].is_ascii_punctuation()).or_else(|| words.iter().position(|w| plain(w).is_some()))?;
    Some((Price { cents: cents(words[at])?, ..Default::default() }, without(at, 1)))
}
/// `Netflix 13,99 €`, `Gym $30 5 Feb`: a name, a price and maybe the day of the next payment.
pub fn bill(text: &str, today: Date) -> Option<(String, Price, Option<Date>)> {
    let (price, rest) = price(text)?;
    let (title, day, _) = entry(&rest, today)?;
    (!title.is_empty() && price.cents > 0).then_some((title, price, day.filter(|d| *d >= today)))
}

fn free<'a>(ids: impl Iterator<Item = &'a u32>) -> u32 {
    ids.max().map_or(1, |m| m.wrapping_add(1).max(1))
}
impl Daily {
    pub fn add_alarm(&mut self, w: Wish, now: i64) -> u32 {
        let id = free(self.alarms.iter().map(|a| &a.id));
        self.alarms.push(Alarm { id, title: w.title, minute: w.minute, repeat: w.repeat, on: true, ring: true, last: now, passing: false });
        self.sort(now);
        id
    }
    /// Once more at `at`, which is rounded up to a minute.
    pub fn put_off(&mut self, title: String, at: i64) {
        let at = (at + 59).div_euclid(60) * 60;
        let id = free(self.alarms.iter().map(|a| &a.id));
        self.alarms.push(Alarm { id, title, minute: minutes(at), repeat: Repeat::Once(Date::of(at)), on: true, ring: true, last: 0, passing: true });
        self.sort(at - 60);
    }
    /// Another time or title for one there is. One that comes back does so as before, unless the text says something else.
    pub fn change_alarm(&mut self, id: u32, w: Wish, now: i64) {
        if let Some(a) = self.alarms.iter_mut().find(|a| a.id == id) {
            (a.title, a.minute, a.on, a.last) = (w.title, w.minute, true, now);
            if matches!(a.repeat, Repeat::Once(_)) || !matches!(w.repeat, Repeat::Once(_)) {
                a.repeat = w.repeat;
            }
        }
        self.sort(now);
    }
    /// What comes first stands first, and what is switched off last.
    pub fn sort(&mut self, now: i64) {
        self.alarms.sort_by_key(|a| (!a.on, a.next(now).unwrap_or(i64::MAX)));
        self.bills.sort_by_key(|b| b.next);
    }
    /// The alarms whose time came after `from`. What happens only once is switched off with that.
    pub fn due(&mut self, from: i64, now: i64) -> Vec<Due> {
        let mut all = vec![];
        for a in self.alarms.iter_mut().filter(|a| a.on) {
            let Some(at) = a.came(from, now) else { continue };
            let late = now - at > LATE;
            all.push(Due { id: a.id, title: a.title.clone(), at, ring: a.ring && !late, late });
            a.last = at;
            a.on = !matches!(a.repeat, Repeat::Once(_));
        }
        all.sort_by_key(|d| d.at);
        if !all.is_empty() {
            self.alarms.retain(|a| a.on || !a.passing);
            self.sort(now);
        }
        all
    }
    /// The same at the start: something that happens once is told however late it is, what comes back only if it is now.
    pub fn missed(&mut self, now: i64) -> Vec<Due> {
        let mut all = vec![];
        for a in self.alarms.iter_mut().filter(|a| a.on) {
            let Repeat::Once(d) = a.repeat else { continue };
            let at = d.at(a.minute);
            if at <= now {
                let late = now - at > LATE;
                all.push(Due { id: a.id, title: a.title.clone(), at, ring: a.ring && !late, late });
                (a.on, a.last) = (false, at);
            }
        }
        all.extend(self.due(now - GRACE, now));
        all.sort_by_key(|d| d.at);
        self.alarms.retain(|a| a.on || !a.passing);
        self.sort(now);
        all
    }
    /// The next one of all.
    pub fn next(&self, now: i64) -> Option<i64> {
        self.alarms.iter().filter(|a| a.on).filter_map(|a| a.next(now)).min()
    }

    pub fn add_bill(&mut self, (title, price, next): (String, Price, Option<Date>), today: Date, before: i64) -> u32 {
        let id = free(self.bills.iter().map(|b| &b.id));
        let (next, day) = next.map_or((today.add_months(1), today.d), |d| (d, d.d));
        self.bills.push(Bill { id, title, price, every: Every::Month, next, day, before, told: None });
        self.bills.sort_by_key(|b| b.next);
        id
    }
    pub fn change_bill(&mut self, id: u32, (title, price, next): (String, Price, Option<Date>)) {
        if let Some(b) = self.bills.iter_mut().find(|b| b.id == id) {
            (b.title, b.price) = (title, price);
            if let Some(d) = next.filter(|d| *d != b.next) {
                (b.next, b.day, b.told) = (d, d.d, None);
            }
        }
        self.bills.sort_by_key(|b| b.next);
    }
    /// What is paid moves on. Gives the subscriptions to speak of now, and whether anything is different.
    /// While nothing may be said, they wait.
    pub fn bills_due(&mut self, now: i64, speak: bool) -> (Vec<(String, Price, Date)>, bool) {
        let today = Date::of(now);
        let (mut all, mut new) = (vec![], false);
        for b in &mut self.bills {
            new |= b.roll(today);
            if speak && b.before > 0 && b.told != Some(b.next) && now >= b.next.add(-b.before).at(MORNING) {
                b.told = Some(b.next);
                all.push((b.title.clone(), b.price.clone(), b.next));
            }
        }
        if new {
            self.bills.sort_by_key(|b| b.next);
        }
        let new = new || !all.is_empty();
        (all, new)
    }
    /// What all of them come to in a month, for each currency. The largest group first.
    pub fn monthly(&self) -> Vec<Price> {
        let mut sums: Vec<(usize, i64, Price)> = vec![];
        for b in &self.bills {
            match sums.iter_mut().find(|s| s.2.unit.to_lowercase() == b.price.unit.to_lowercase()) {
                Some(s) => (s.0, s.1) = (s.0 + 1, s.1 + b.monthly()),
                None => sums.push((1, b.monthly(), b.price.clone())),
            }
        }
        sums.sort_by_key(|s| std::cmp::Reverse(s.0));
        sums.into_iter().map(|(_, c, p)| Price { cents: (c + 50) / 100, ..p }).collect()
    }

    pub fn add_habit(&mut self, title: &str) {
        let id = free(self.habits.iter().map(|h| &h.id));
        self.habits.push(Habit { id, title: title.into(), days: BTreeSet::new() });
    }
    /// Done on that day, or not after all.
    pub fn tick(&mut self, id: u32, day: Date) {
        if let Some(h) = self.habits.iter_mut().find(|h| h.id == id) {
            let d = day.days();
            if !h.days.remove(&d) {
                h.days.insert(d);
            }
            let newest = h.days.last().copied().unwrap_or(d);
            h.days.retain(|x| *x > newest - KEPT);
        }
    }
    /// The same place twice is of no use.
    pub fn add_place(&mut self, p: Place) {
        if !self.places.iter().any(|o| o.name.to_lowercase() == p.name.to_lowercase()) {
            self.places.push(p);
        }
    }
}

/// How far a clock elsewhere is ahead of the one here, in minutes, and the day it shows compared to today: -1, 0, 1.
pub fn apart(here: i64, there: i64) -> (i64, i64) {
    ((there - here).div_euclid(60), there.div_euclid(DAY) - here.div_euclid(DAY))
}

#[cfg(test)]
mod tests {
    use super::*;
    // A Saturday.
    const TODAY: Date = Date { y: 2027, m: 1, d: 2 };
    fn at(h: i64, m: i64) -> i64 {
        TODAY.at(h * 60 + m)
    }
    fn with(repeat: Repeat, minute: i64) -> Daily {
        let mut d = Daily::default();
        d.add_alarm(Wish { title: "A".into(), minute, repeat }, at(0, 0));
        d
    }

    #[test]
    fn an_alarm_is_read_from_what_was_typed() {
        let now = at(12, 0);
        let w = |t: &str| alarm(t, now).map(|w| (w.title, w.minute, w.repeat));
        assert_eq!(w("13:30"), Some(("".into(), 810, Repeat::Once(TODAY))));
        assert_eq!(w("7:30"), Some(("".into(), 450, Repeat::Once(TODAY.add(1)))), "today that is over");
        assert_eq!(w("Dentist tomorrow 3pm"), Some(("Dentist".into(), 900, Repeat::Once(TODAY.add(1)))));
        assert_eq!(w("Medicine every day 8am"), Some(("Medicine".into(), 480, Repeat::DAILY)));
        assert_eq!(w("weekdays 6:45"), Some(("".into(), 405, Repeat::WORKDAYS)));
        assert_eq!(w("Passport Feb 5"), Some(("Passport".into(), MORNING, Repeat::Once(Date::new(2027, 2, 5)))));
        for nothing in ["", "Dentist", "today 9:00"] {
            assert_eq!(w(nothing), None, "{nothing}");
        }
    }
    #[test]
    fn it_comes_once_for_each_time() {
        let mut d = with(Repeat::DAILY, 420);
        assert_eq!(d.due(at(6, 58), at(6, 59)), []);
        let first = d.due(at(6, 59), at(7, 0));
        assert_eq!((first.len(), first[0].at, first[0].ring, first[0].late), (1, at(7, 0), true, false));
        assert_eq!(d.due(at(6, 59), at(7, 0)), [], "asked again");
        // The clocks go back an hour: 6:59 to 7:00 happens a second time.
        assert_eq!(d.due(at(6, 30), at(7, 1)), []);
        // And forward, over its time.
        assert_eq!(d.due(at(30, 59), at(32, 0)).len(), 1);
        assert_eq!(d.next(at(7, 0)), Some(at(31, 0)));
    }
    #[test]
    fn a_clock_that_was_wrong_silences_nothing() {
        let mut d = with(Repeat::DAILY, 420);
        assert_eq!(d.due(at(24 * 30, 0), at(24 * 30 + 7, 0)).len(), 1);
        assert_eq!(d.due(at(6, 59), at(7, 0)).len(), 1, "the clock was put right by a month");
    }
    #[test]
    fn what_happens_once_is_off_afterwards_and_can_be_had_again() {
        let mut d = with(Repeat::Once(TODAY), 420);
        assert_eq!(d.due(at(6, 59), at(7, 0)).len(), 1);
        assert!(!d.alarms[0].on && d.next(at(7, 0)).is_none());
        d.alarms[0].wake(at(8, 0));
        assert_eq!(d.next(at(8, 0)), Some(at(31, 0)));
    }
    #[test]
    fn what_was_put_off_comes_once_and_leaves_nothing_behind() {
        let mut d = with(Repeat::DAILY, 420);
        d.put_off("A".into(), at(7, 0) + 320);
        assert_eq!(d.next(at(7, 0)), Some(at(7, 6)));
        assert_eq!((d.due(at(7, 5), at(7, 6)).len(), d.alarms.len()), (1, 1));
        d.put_off("A".into(), at(8, 0));
        assert_eq!((d.missed(at(9, 0)).len(), d.alarms.len()), (1, 1));
    }
    #[test]
    fn after_a_long_sleep_it_says_so_without_ringing() {
        let mut d = with(Repeat::DAILY, 420);
        let all = d.due(at(1, 0), at(24 * 3 + 9, 0));
        assert_eq!((all.len(), all[0].at), (1, at(24 * 3 + 7, 0)), "three mornings are told once");
        assert!(all[0].late && !all[0].ring);
    }
    #[test]
    fn at_the_start_only_what_happens_once_is_made_up_for() {
        let mut d = with(Repeat::DAILY, 420);
        assert_eq!(d.missed(at(9, 0)), []);
        let mut d = with(Repeat::DAILY, 420);
        assert_eq!(d.missed(at(7, 1)).len(), 1, "an update at that very moment");
        assert_eq!(d.missed(at(7, 1)), []);
        let mut d = with(Repeat::Once(TODAY), 420);
        let all = d.missed(at(24 * 5, 0));
        assert!(all.len() == 1 && all[0].late && !d.alarms[0].on);
        assert_eq!(d.missed(at(24 * 5, 1)), []);
    }
    #[test]
    fn months_of_any_length_have_their_day() {
        let d = with(Repeat::Month(31), 600);
        assert_eq!(d.next(Date::new(2027, 2, 1).at(0)), Some(Date::new(2027, 2, 28).at(600)));
        let d = with(Repeat::Year(2, 29), 600);
        assert_eq!(d.next(Date::new(2027, 1, 1).at(0)), Some(Date::new(2027, 2, 28).at(600)));
        assert_eq!(with(Repeat::Days(0), 600).next(at(0, 0)), None);
        assert_eq!(with(Repeat::WORKDAYS, 600).next(at(0, 0)), Some(TODAY.add(2).at(600)));
    }
    #[test]
    fn an_alarm_that_comes_back_still_does_with_another_time() {
        let mut d = with(Repeat::WORKDAYS, 420);
        d.change_alarm(1, alarm("Work 6:30", at(0, 0)).unwrap(), at(0, 0));
        let a = &d.alarms[0];
        assert_eq!((a.title.as_str(), a.minute, a.repeat), ("Work", 390, Repeat::WORKDAYS));
    }
    #[test]
    fn a_price_is_found_in_every_way_it_is_written() {
        let b = |t: &str| bill(t, TODAY).map(|(title, p, d)| (title, p.cents, p.unit, d));
        let feb = Some(Date::new(2027, 2, 5));
        assert_eq!(b("Netflix 13,99 €"), Some(("Netflix".into(), 1399, "€".into(), None)));
        assert_eq!(b("Netflix 13.99€ Feb 5"), Some(("Netflix".into(), 1399, "€".into(), feb)));
        assert_eq!(b("Gym $30 Feb 5"), Some(("Gym".into(), 3000, "$".into(), feb)));
        assert_eq!(b("Spotify 23,99 zł"), Some(("Spotify".into(), 2399, "zł".into(), None)));
        assert_eq!(b("Phone 9.50"), Some(("Phone".into(), 950, "".into(), None)), "not half past nine");
        assert_eq!(b("Channel CHF 12"), Some(("Channel".into(), 1200, "CHF".into(), None)));
        assert_eq!(b("Netflix"), None);
        assert_eq!(b("13,99 €"), None);
    }
    #[test]
    fn prices_look_as_they_were_typed() {
        let p = |t: &str, comma| bill(t, TODAY).unwrap().1.show(comma);
        assert_eq!((p("A $5", false), p("A 13,99 €", true), p("A 13.50€", false)), ("$5".into(), "13,99 €".into(), "13.50 €".into()));
    }
    #[test]
    fn a_subscription_moves_on_and_keeps_its_day() {
        let mut d = Daily::default();
        let id = d.add_bill(bill("A 10 € Jan 31", TODAY).unwrap(), TODAY, 3);
        assert_eq!(d.bills_due(at(9, 0), true), (vec![], false));
        assert_eq!(d.bills_due(Date::new(2027, 1, 28).at(MORNING), false), (vec![], false), "it waits");
        let (told, new) = d.bills_due(Date::new(2027, 1, 28).at(MORNING), true);
        assert!(told.len() == 1 && new);
        assert_eq!(d.bills_due(Date::new(2027, 1, 31).at(1000), true), (vec![], false), "said once");
        d.bills_due(Date::new(2027, 2, 1).at(0), true);
        assert_eq!(d.bills[0].next, Date::new(2027, 2, 28));
        d.bills_due(Date::new(2027, 3, 1).at(0), true);
        assert_eq!(d.bills[0].next, Date::new(2027, 3, 31));
        d.change_bill(id, bill("B 5 €", TODAY).unwrap());
        assert_eq!((d.bills[0].title.as_str(), d.bills[0].next), ("B", Date::new(2027, 3, 31)));
    }
    #[test]
    fn a_subscription_of_today_is_paid_on_this_day_of_the_month() {
        let mut d = Daily::default();
        let jan = Date::new(2027, 1, 31);
        d.add_bill(bill("A 10 €", jan).unwrap(), jan, 0);
        assert_eq!((d.bills[0].next, d.bills[0].day), (Date::new(2027, 2, 28), 31));
    }
    #[test]
    fn the_sum_is_by_month_and_by_currency() {
        let mut d = Daily::default();
        for t in ["A 10 €", "B 120 €", "C 5,55 €", "D $3"] {
            d.add_bill(bill(t, TODAY).unwrap(), TODAY, 0);
        }
        d.bills.iter_mut().find(|b| b.title == "B").unwrap().every = Every::Year;
        let sums: Vec<String> = d.monthly().iter().map(|p| p.show(true)).collect();
        assert_eq!(sums, ["25,55 €", "$3"]);
    }
    #[test]
    fn a_streak_waits_for_the_end_of_the_day() {
        let mut d = Daily::default();
        d.add_habit("Read");
        for n in 1..=3 {
            d.tick(1, TODAY.add(-n));
        }
        assert_eq!(d.habits[0].streak(TODAY), 3);
        d.tick(1, TODAY);
        assert_eq!(d.habits[0].streak(TODAY), 4);
        d.tick(1, TODAY.add(-1));
        assert_eq!((d.habits[0].streak(TODAY), d.habits[0].done(TODAY.add(-1))), (1, false));
        d.tick(1, TODAY.add(KEPT + 5));
        assert_eq!(d.habits[0].days.len(), 1);
    }
    #[test]
    fn what_is_kept_can_be_read_again() {
        let mut d = with(Repeat::Year(2, 29), 600);
        d.add_bill(bill("A 10 €", TODAY).unwrap(), TODAY, 3);
        d.add_habit("Read");
        d.tick(1, TODAY);
        d.add_place(Place { name: "Tokyo".into(), zone: "Tokyo Standard Time".into() });
        d.add_place(Place { name: "tokyo".into(), zone: "Tokyo Standard Time".into() });
        assert_eq!(d.places.len(), 1);
        assert_eq!(serde_json::from_str::<Daily>(&serde_json::to_string(&d).unwrap()).unwrap(), d);
        assert_eq!(serde_json::from_str::<Daily>("{}").unwrap(), Daily::default());
    }
    #[test]
    fn another_clock_may_show_another_day() {
        assert_eq!(apart(at(20, 0), at(28, 0)), (480, 1));
        assert_eq!(apart(at(3, 0), at(-2, 0)), (-300, -1));
    }
}
