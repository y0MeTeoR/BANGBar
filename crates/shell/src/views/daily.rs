//! The panel of the tools for every day: alarms, subscriptions, habits, the converter and other clocks.
use crate::daily::{distance, typed, until};
use crate::state::*;
use crate::ui::*;
use bar_core::config::DailyCfg;
use bar_core::daily::{apart, Alarm, Bill, Every, Repeat};
use bar_core::date::{minutes, Date};
use bar_core::i18n::{capital, pair, plural, tr, weekday_alone, weekday_short};
use bar_core::units::{self, Ask};
use bar_core::{cities, rect, Rect};
use bar_platform::util;

const W: f32 = 456.0;
const PAD: f32 = 18.0;
const ROW: f32 = 48.0;
const UNIT: f32 = 34.0;
/// The list with little in it, and the most it takes.
const LIST: f32 = 240.0;
const LIST_MOST: f32 = 432.0;
/// The days of a habit that can be ticked.
const DAYS: i64 = 7;

pub fn kits(c: &DailyCfg) -> Vec<Kit> {
    Kit::ALL.into_iter().filter(|k| k.on(c)).collect()
}
/// The one on show. The chosen one may have been switched off.
pub fn kit(st: &State) -> Kit {
    let all = kits(&st.cfg.daily);
    all.iter().copied().find(|k| *k == st.kit).or(all.first().copied()).unwrap_or(st.kit)
}
pub fn name(k: Kit) -> &'static str {
    tr(english(k))
}
pub fn english(k: Kit) -> &'static str {
    match k {
        Kit::Alarms => "Alarms",
        Kit::Bills => "Subscriptions",
        Kit::Habits => "Habits",
        Kit::Convert => "Converter",
        Kit::Cities => "World clock",
    }
}
pub fn glyph(k: Kit) -> char {
    match k {
        Kit::Alarms => g::BELL,
        Kit::Bills => g::CALENDAR,
        Kit::Habits => g::TODO,
        Kit::Convert => g::CALC,
        Kit::Cities => g::GLOBE,
    }
}
/// `Today`, `Tomorrow`, or the date.
pub fn day_name(st: &State, d: Date) -> String {
    match d.days() - st.today().days() {
        0 => tr("Today").into(),
        1 => tr("Tomorrow").into(),
        _ => capital(&st.long_date(d)),
    }
}
/// When an alarm comes back.
fn repeats(st: &State, a: &Alarm) -> String {
    match a.repeat {
        Repeat::Once(d) => day_name(st, d),
        Repeat::DAILY => tr("Every day").into(),
        Repeat::WORKDAYS => tr("Weekdays").into(),
        Repeat::WEEKEND => tr("Weekends").into(),
        Repeat::Days(mask) => {
            let days = (0..7).map(|n| (st.first_day() + n) % 7).filter(|d| mask >> d & 1 == 1);
            days.map(|d| weekday_short(d).trim_end_matches('.')).collect::<Vec<_>>().join(", ")
        }
        Repeat::Month(d) => pair(tr("Every month"), d),
        Repeat::Year(m, d) => pair(tr("Every year"), st.long_date(a.next(st.now).map_or(Date::new(st.today().y, m, d.min(28)), Date::of))),
    }
}
pub fn every(e: Every) -> &'static str {
    match e {
        Every::Week => tr("Every week"),
        Every::Month => tr("Every month"),
        Every::Quarter => tr("Every three months"),
        Every::Year => tr("Every year"),
    }
}
pub fn asked(text: &str) -> Option<Ask> {
    units::read(text, util::decimal_comma(), util::thousand_points())
}
/// What stands in the field to write something anew.
pub fn written(st: &State, k: Kit, id: u32) -> Option<String> {
    let d = &st.daily;
    match k {
        Kit::Alarms => d.alarms.iter().find(|a| a.id == id).map(|a| {
            let day = if let Repeat::Once(d) = a.repeat { Some(d).filter(|d| *d > st.today()).map_or(String::new(), |d| d.key()) } else { String::new() };
            [a.title.as_str(), &day, &typed(a.minute)].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ")
        }),
        Kit::Bills => d.bills.iter().find(|b| b.id == id).map(|b: &Bill| format!("{} {} {}", b.title, b.price.show(util::decimal_comma()), b.next.key())),
        Kit::Habits => d.habits.iter().find(|h| h.id == id).map(|h| h.title.clone()),
        Kit::Convert | Kit::Cities => None,
    }
}

fn found(st: &State) -> Vec<bar_core::daily::Place> {
    let mut all = cities::find(st.draft(Field::Place));
    all.truncate(8);
    all
}
fn rows(st: &State, k: Kit) -> usize {
    match k {
        Kit::Alarms => st.daily.alarms.len(),
        Kit::Bills => st.daily.bills.len(),
        Kit::Habits => st.daily.habits.len(),
        Kit::Convert => asked(st.draft(Field::Convert)).map_or(0, |a| a.all().len()),
        Kit::Cities if !st.draft(Field::Place).trim().is_empty() => found(st).len(),
        Kit::Cities => st.daily.places.len(),
    }
}
pub fn size(st: &State, ctx: Ctx) -> (f32, f32) {
    let all = kits(&st.cfg.daily);
    let chrome = PAD * 2.0 + 36.0 + 10.0 + if all.len() > 1 { 46.0 } else { 0.0 } + 46.0;
    // The same for every tool, so that they stay where they are when another one is chosen.
    let d = &st.daily;
    let most = [(Kit::Alarms, d.alarms.len()), (Kit::Bills, d.bills.len()), (Kit::Habits, d.habits.len()), (Kit::Cities, d.places.len())];
    let need = most.iter().filter(|m| all.contains(&m.0)).map(|m| m.1).max().unwrap_or(0) as f32 * ROW + 24.0;
    let room = (crate::layout::room(st, ctx) - chrome).max(ROW * 2.0);
    (W, chrome + need.clamp(LIST, LIST_MOST).min(room))
}

pub fn draw(ui: &mut Ui) {
    super::widgets::fold(ui);
    let (st, c) = (ui.st, ui.c);
    let (all, on) = (kits(&st.cfg.daily), kit(st));
    let mut a = ui.p.area().inset(PAD, PAD);
    let mut head = a.cut_top(36.0);
    a.cut_top(10.0);
    ui.icon_button(head.cut_left(34.0).center(32.0, 32.0), g::BACK, tr("Home"), Act::Open(What::Home));
    head.cut_left(8.0);
    ui.icon_button(head.cut_right(34.0).center(32.0, 32.0), g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Home)));
    ui.text(if all.len() > 1 { tr("Every day") } else { name(on) }, head, 17.0, 600, c.text);
    if all.len() > 1 {
        let items: Vec<_> = all.iter().map(|k| (name(*k).to_string(), *k == on, Act::Daily(Do::Show(*k)))).collect();
        ui.segments(a.cut_top(36.0), &items);
        a.cut_top(10.0);
    }
    let (hint, sign) = match on {
        Kit::Alarms => (tr("Dentist tomorrow 15:00, or 7:30 every day"), g::ADD),
        Kit::Bills => (tr("Netflix 13.99 € and the day it is paid"), g::ADD),
        Kit::Habits => (tr("What you want to do every day"), g::ADD),
        Kit::Convert => (tr("10 km in miles, 30 °C, 2 cups in ml"), g::SEARCH),
        Kit::Cities => (tr("Add a city"), g::ADD),
    };
    ui.field(a.cut_bottom(36.0), on.field(), hint, Some(sign), 13.0);
    a.cut_bottom(10.0);
    if on == Kit::Bills && !st.daily.bills.is_empty() {
        let sums: Vec<String> = st.daily.monthly().iter().map(|p| p.show(util::decimal_comma())).collect();
        let mut line = a.cut_bottom(24.0).inset(6.0, 0.0);
        ui.text(tr("Each month"), line.cut_left(line.w * 0.4), 12.5, 400, c.dim);
        ui.right(&sums.join(" + "), line, 13.5, 600, c.text);
    }
    let n = rows(st, on);
    if n > 0 {
        let h = if on == Kit::Convert { UNIT } else { ROW };
        ui.out.body = Some((a, n as f32 * h));
        return;
    }
    let (title, sub) = match on {
        Kit::Alarms => (tr("No alarms"), tr("They ring while this PC is on and awake")),
        Kit::Bills => (tr("No subscriptions"), tr("Bar tells you before the next payment")),
        Kit::Habits => (tr("No habits"), tr("Tick them off and keep the streak")),
        Kit::Convert if st.draft(Field::Convert).trim().is_empty() => (tr("Converter"), tr("Length, weight, temperature, volume, speed, data and more")),
        Kit::Convert => (tr("Nothing matches"), tr("A number and a unit, for example 10 km")),
        Kit::Cities if st.draft(Field::Place).trim().is_empty() => (tr("No cities"), tr("Their clocks work without internet")),
        Kit::Cities => (tr("Nothing matches"), tr("Try the next large city")),
    };
    ui.empty(a, glyph(on), title, sub);
}

pub fn body(ui: &mut Ui) {
    match kit(ui.st) {
        Kit::Alarms => alarms(ui),
        Kit::Bills => bills(ui),
        Kit::Habits => habits(ui),
        Kit::Convert => convert(ui),
        Kit::Cities => places(ui),
    }
}
/// The place of a row, and the title and what is said below it.
fn two(ui: &Ui, r: Rect, title: &str, sub: &str, faint: bool) {
    let c = ui.c;
    ui.text(title, rect(r.x, r.y + 6.0, r.w, 19.0), 13.5, 600, if faint { c.faint } else { c.text });
    ui.text(sub, rect(r.x, r.y + 25.0, r.w, 16.0), 12.0, 400, if faint { c.faint } else { c.dim });
}
fn more(ui: &mut Ui, r: &mut Rect, m: Menu, about: &str) {
    ui.icon_button(r.cut_right(32.0).center(28.0, 28.0), g::MORE, tr("More"), Act::Open(What::Menu(m))).detail = about.into();
}
fn alarms(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    // The titles stay in line, also behind a long time.
    let wide = st.daily.alarms.iter().map(|x| ui.p.measure(&st.clock(x.minute), 19.0, 600) + 14.0).fold(66.0, f32::max);
    for x in &st.daily.alarms {
        let mut r = a.cut_top(ROW).inset(0.0, 2.0);
        let (time, when) = (st.clock(x.minute), repeats(st, x));
        ui.plate(r, 12.0, c.card);
        let title = if x.title.is_empty() { tr("Alarm") } else { &x.title };
        // The switch is the whole row, but for the button on its right.
        let menu = r.cut_right(36.0);
        more(ui, &mut menu.inset(2.0, 0.0), Menu::Alarm(x.id), title);
        ui.toggle(r, 6.0, 12.0, x.on, &format!("{time} {title}"), Act::Daily(Do::Alarm(x.id)));
        if let Some(s) = ui.out.spots.last_mut() {
            (s.detail, s.alt) = (when.clone(), Act::Open(What::Menu(Menu::Alarm(x.id))));
        }
        r.cut_right(56.0);
        r.cut_left(12.0);
        ui.text(&time, r.cut_left(wide), 19.0, 600, if x.on { c.text } else { c.faint });
        let sub = match x.next(st.now).filter(|_| x.on) {
            Some(t) => format!("{when} · {}", tr("in {}").replace("{}", &until(st, t))),
            None => when,
        };
        two(ui, rect(r.x, r.y - 2.0, r.w, r.h), title, &sub, !x.on);
    }
}
fn bills(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    for b in &st.daily.bills {
        let mut r = a.cut_top(ROW).inset(0.0, 2.0);
        ui.plate(r, 12.0, c.card);
        let price = b.price.show(util::decimal_comma());
        let sub = format!("{} · {}", day_name(st, b.next), every(b.every));
        let s = ui.spot(r, &format!("{} {price}", b.title), 12.0, Act::Daily(Do::Edit(Kit::Bills, b.id)));
        (s.detail, s.alt) = (sub.clone(), Act::Open(What::Menu(Menu::Bill(b.id))));
        more(ui, &mut r, Menu::Bill(b.id), &b.title);
        r.cut_left(12.0);
        let w = ui.p.measure(&price, 14.0, 600).min(140.0) + 12.0;
        // Nearly due stands out.
        let soon = b.next.days() - st.today().days() <= 1;
        ui.right(&price, r.cut_right(w), 14.0, 600, if soon { c.accent } else { c.text });
        two(ui, rect(r.x, r.y - 2.0, r.w, r.h), &b.title, &sub, false);
    }
}
fn habits(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let mut a = ui.p.area();
    for h in &st.daily.habits {
        let mut r = a.cut_top(ROW).inset(0.0, 2.0);
        ui.plate(r, 12.0, c.card);
        let (done, streak) = (h.done(today), h.streak(today));
        let sub = if streak > 0 { tr("{} in a row").replace("{}", &plural(streak as u64, "day", "days")) } else { tr("Start today").to_string() };
        let s = ui.spot(r, &h.title, 12.0, Act::Daily(Do::Habit(h.id, today)));
        (s.role, s.detail, s.alt) = (Role::Toggle(done), sub.clone(), Act::Open(What::Menu(Menu::Habit(h.id))));
        more(ui, &mut r, Menu::Habit(h.id), &h.title);
        for n in 0..DAYS {
            let (day, cell) = (today.add(-n), r.cut_right(22.0));
            let dot = rect(cell.x, r.y + 7.0, 22.0, 18.0).center(15.0, 15.0);
            if h.done(day) {
                ui.p.fill(dot, 5.0, c.accent);
                ui.p.icon(g::CHECK, dot, 9.0, c.on_accent);
            } else {
                ui.p.stroke(dot, 5.0, 1.4, c.faint);
            }
            let letter: String = weekday_short(day.weekday()).chars().take(1).flat_map(char::to_uppercase).collect();
            ui.center(&letter, rect(cell.x, r.y + 26.0, 22.0, 14.0), 9.5, if n == 0 { 600 } else { 400 }, if n == 0 { c.text } else { c.faint });
            let s = ui.spot(rect(cell.x, r.y + 3.0, 22.0, r.h - 6.0), &capital(&st.long_date(day)), 7.0, Act::Daily(Do::Habit(h.id, day)));
            (s.role, s.detail) = (Role::Toggle(h.done(day)), h.title.clone());
        }
        r.cut_left(12.0);
        r.cut_right(8.0);
        two(ui, rect(r.x, r.y - 2.0, r.w, r.h), &h.title, &sub, false);
    }
}
/// Long numbers in threes, to be read; what is copied stays in one piece.
fn grouped(n: &str) -> String {
    let start = n.find(|c: char| c.is_ascii_digit()).unwrap_or(0);
    let end = n[start..].find(|c: char| !c.is_ascii_digit()).map_or(n.len(), |i| start + i);
    // Four of them are read at a glance.
    if end - start < 5 {
        return n.into();
    }
    let digits: String = n[start..end].char_indices().flat_map(|(i, c)| [(i > 0 && (end - start - i) % 3 == 0).then_some('\u{202f}'), Some(c)]).flatten().collect();
    format!("{}{digits}{}", &n[..start], &n[end..])
}
fn convert(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let Some(ask) = asked(st.draft(Field::Convert)) else { return };
    let comma = util::decimal_comma();
    let mut a = ui.p.area();
    for (i, (u, v)) in ask.all().into_iter().enumerate() {
        let r = a.cut_top(UNIT).inset(0.0, 1.0);
        let n = units::show(v, comma);
        ui.spot(r, &pair(tr("Copy"), format!("{n} {}", u.sign)), 10.0, Act::Copy(n.clone()));
        let mut q = r.inset(12.0, 0.0);
        ui.text(u.sign, q.cut_left(80.0), 13.0, 400, c.dim);
        ui.right(&grouped(&n), q, if i == 0 { 17.0 } else { 13.5 }, 600, if i == 0 { c.accent } else { c.text });
    }
}
fn places(ui: &mut Ui) {
    let (st, c) = (ui.st, ui.c);
    let mut a = ui.p.area();
    if !st.draft(Field::Place).trim().is_empty() {
        for p in found(st) {
            let r = a.cut_top(ROW).inset(0.0, 2.0);
            ui.spot(r, &p.name, 12.0, Act::Daily(Do::Place(p.clone())));
            let mut q = r.inset(12.0, 0.0);
            ui.p.icon(g::ADD, q.cut_left(18.0), 13.0, c.dim);
            q.cut_left(8.0);
            ui.text(&p.name, q, 13.5, 600, c.text);
        }
        return;
    }
    let (utc, comma) = (super::bar::utc(st), bar_core::i18n::comma());
    for p in &st.daily.places {
        let mut r = a.cut_top(ROW).inset(0.0, 2.0);
        ui.plate(r, 12.0, c.card);
        ui.icon_button(r.cut_right(32.0).center(26.0, 26.0), g::CLOSE, tr("Delete"), Act::Daily(Do::Leave(p.name.clone()))).detail = p.name.clone();
        r.cut_left(12.0);
        let Some(there) = st.ahead.get(&p.zone).map(|s| utc + s) else {
            two(ui, rect(r.x, r.y - 2.0, r.w, r.h), &p.name, tr("Windows does not know this time zone"), true);
            continue;
        };
        // Both by the minute, or the one here could be a second behind.
        let (off, day) = apart(st.now - st.now.rem_euclid(60), there - there.rem_euclid(60));
        let time = st.clock(minutes(there));
        let w = ui.p.measure(&time, 19.0, 600) + 12.0;
        ui.right(&time, r.cut_right(w), 19.0, 600, c.text);
        let day = match day {
            0 => String::new(),
            _ => format!("{comma}{}", weekday_alone(Date::of(there).weekday())),
        };
        two(ui, rect(r.x, r.y - 2.0, r.w, r.h), &p.name, &format!("{}{day}", distance(off)), false);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::{screen, state, Easel};
    use bar_core::daily::{alarm, bill, Place};

    #[test]
    fn long_numbers_are_in_threes() {
        for (n, is) in [("1000", "1000"), ("10000", "10 000"), ("-1234567,89", "-1 234 567,89"), ("0.00001", "0.00001")] {
            assert_eq!(grouped(n).replace('\u{202f}', " "), is);
        }
    }
    fn full() -> State {
        let mut st = state();
        st.cfg.daily = DailyCfg { alarms: true, bills: true, habits: true, converter: true, cities: true };
        let (now, today) = (st.now, st.today());
        for t in ["Dentist tomorrow 15:00", "7:30"] {
            st.daily.add_alarm(alarm(t, now).unwrap(), now);
        }
        st.daily.add_bill(bill("Netflix 13.99 €", today).unwrap(), today, 1);
        st.daily.add_habit("Read");
        st.daily.add_place(Place { name: "Tokyo".into(), zone: "Tokyo Standard Time".into() });
        st.ahead.insert("Tokyo Standard Time".into(), 9 * 3600);
        st
    }
    #[test]
    fn every_tool_has_its_rows_and_its_field() {
        let (easel, ctx, mut st) = (Easel::new(), screen(1080.0), full());
        st.drafts.insert(Field::Convert, bar_core::edit::TextBox::new("10 km"));
        for k in Kit::ALL {
            st.kit = k;
            let out = easel.draw(&st, ctx, size(&st, ctx), draw);
            assert!(out.spots.iter().any(|s| matches!(s.act, Act::Field(f) if f == k.field())), "{k:?}");
            let (list, h) = out.body.unwrap_or_else(|| panic!("{k:?} is empty"));
            let rows = easel.draw(&st, ctx, (list.w, h), body);
            assert!(rows.spots.iter().all(|s| s.r.right() <= list.w + 0.5 && s.r.bottom() <= h + 0.5), "{k:?}");
            assert!(!rows.spots.is_empty(), "{k:?}");
        }
    }
    #[test]
    fn nothing_is_offered_until_it_is_switched_on() {
        let st = state();
        assert!(kits(&st.cfg.daily).is_empty());
    }
    #[test]
    fn a_tool_that_was_switched_off_gives_way() {
        let mut st = full();
        st.kit = Kit::Bills;
        st.cfg.daily.bills = false;
        assert_eq!(kit(&st), Kit::Alarms);
    }
    #[test]
    fn what_is_written_anew_says_the_same() {
        let st = full();
        let (now, today) = (st.now, st.today());
        for a in &st.daily.alarms {
            let w = alarm(&written(&st, Kit::Alarms, a.id).unwrap(), now).unwrap();
            assert_eq!((w.title, w.minute, w.repeat), (a.title.clone(), a.minute, a.repeat));
        }
        let b = &st.daily.bills[0];
        assert_eq!(bill(&written(&st, Kit::Bills, b.id).unwrap(), today), Some((b.title.clone(), b.price.clone(), Some(b.next))));
    }
    #[test]
    fn the_panel_fits_a_low_screen() {
        let mut st = full();
        for n in 0..30 {
            st.daily.add_habit(&n.to_string());
        }
        for h in [600.0, 768.0, 1080.0] {
            assert!(size(&st, screen(h)).1 <= h - 24.0, "{h}");
        }
    }
}
