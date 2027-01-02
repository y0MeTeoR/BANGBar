//! The tools for every day at work: alarms that come, subscriptions that are due, the clocks of other places, and the looks.
use crate::acts::At;
use crate::app::{App, Tick};
use crate::state::*;
use crate::views::{self, topic};
use bar_core::config::Look;
use bar_core::daily::{alarm, bill, Alarm, Due, Repeat};
use bar_core::date::{self, minutes, Date};
use bar_core::edit::TextBox;
use bar_core::i18n::{pair, plural, tr};
use bar_core::{cities, themes};
use bar_platform::{audio, clipboard, util};
use std::time::{Duration, Instant};

/// How long an alarm rings if nobody stops it.
const RINGS: Duration = Duration::from_secs(60);

impl App {
    /// Once a minute, with the time this was asked before; nothing right after the start.
    pub fn daily(&mut self, last: Option<i64>) {
        let now = self.st.now;
        let c = self.st.cfg.daily.clone();
        if c.alarms {
            let due = match last {
                Some(t) => self.st.daily.due(t, now),
                None => self.st.daily.missed(now),
            };
            if !due.is_empty() {
                self.comes(due);
                self.daily_changed();
            }
        }
        if c.bills {
            // An alarm waits for an answer, or others watch the screen: then it is said as soon as that is over.
            let speak = !self.ringing && !self.shared();
            let (due, new) = self.st.daily.bills_due(now, speak);
            if new {
                self.daily_changed();
            }
            if !due.is_empty() {
                let when = |d: Date| views::daily::day_name(&self.st, d);
                let (title, body) = match &due[..] {
                    [(title, price, d)] => (title.clone(), format!("{} · {}", price.show(util::decimal_comma()), when(*d))),
                    all => (tr("Subscriptions").to_string(), all.iter().map(|b| format!("{} {}", b.0, when(b.2))).collect::<Vec<_>>().join(", ")),
                };
                self.say_long(&title, &body, To::Daily(Kit::Bills));
            }
        }
        if self.panel() == Some(&What::Daily) {
            self.clocks();
        }
    }
    fn comes(&mut self, due: Vec<Due>) {
        let Some(newest) = due.last() else { return };
        // Whoever watches the screen with the user need not know what it is about.
        let name = |d: &Due| if d.title.is_empty() || self.shared() { tr("Alarm").to_string() } else { d.title.clone() };
        let at = |d: &Due| {
            let (day, time) = (Date::of(d.at), self.st.clock(minutes(d.at)));
            if day == self.st.today() {
                time
            } else {
                format!("{} {time}", views::daily::day_name(&self.st, day))
            }
        };
        let others: Vec<String> = due[..due.len() - 1].iter().map(|d| format!("{} {}", at(d), name(d))).collect();
        let mut body = if newest.late { pair(tr("Missed"), at(newest)) } else { at(newest) };
        if !others.is_empty() {
            body = format!("{body} · {}", others.join(", "));
        }
        let (title, rings) = (name(newest), due.iter().any(|d| d.ring));
        let put_off = newest.title.clone();
        if rings {
            audio::ring_on();
        } else {
            util::beep();
        }
        self.say_long(&title, &body, To::Alarm(put_off));
        self.ringing = rings;
        if let Some(t) = self.st.toast.as_mut().filter(|_| rings) {
            t.until = Instant::now() + RINGS;
        }
    }
    /// It rings as long as the pill says why, whatever takes that away.
    pub fn stop_ringing(&mut self) {
        if self.ringing && !self.st.toast.as_ref().is_some_and(|t| matches!(t.to, To::Alarm(_))) {
            self.ringing = false;
            audio::ring(false);
        }
    }
    /// Once more in five minutes, whatever the alarm itself does next.
    pub fn put_off(&mut self, title: String) {
        let at = self.st.now + 5 * 60;
        self.st.daily.put_off(title, at);
        self.daily_changed();
    }
    pub fn daily_changed(&mut self) {
        self.unsaved.daily = true;
        self.after(Tick::Save, 500);
        self.dirty |= topic::LISTS;
    }
    /// How far the clocks elsewhere are ahead. Summer begins on another day there.
    pub fn clocks(&mut self) {
        self.st.now = util::local_now();
        self.st.ahead = self.st.daily.places.iter().filter_map(|p| Some((p.zone.clone(), util::ahead(cities::zones(p))?))).collect();
        self.dirty |= topic::CLOCK;
    }

    pub fn do_daily(&mut self, d: Do, at: At) {
        let now = self.st.now;
        let with = |a: &mut App, id: u32, f: &dyn Fn(&mut Alarm)| {
            if let Some(x) = a.st.daily.alarms.iter_mut().find(|x| x.id == id) {
                f(x);
            }
            a.st.daily.sort(now);
        };
        match d {
            Do::Show(k) => {
                self.forget_rewriting();
                self.set_field(None);
                self.st.kit = k;
                if self.panel() != Some(&What::Daily) {
                    self.open(What::Daily, Some(at.monitor), None);
                }
                self.clocks();
                self.dirty |= topic::VIEW;
                return;
            }
            Do::Alarm(id) => with(self, id, &|a| if a.on { a.on = false } else { a.wake(now) }),
            Do::Ring(id) => with(self, id, &|a| a.ring ^= true),
            Do::Repeat(id, r) => with(self, id, &|a| {
                a.repeat = r;
                a.wake(now);
            }),
            Do::Day(id, day) => with(self, id, &|a| {
                let mask = if let Repeat::Days(m) = a.repeat { m } else { 0 } ^ 1 << day;
                // One day is the least.
                if mask != 0 {
                    a.repeat = Repeat::Days(mask);
                    a.wake(now);
                }
            }),
            Do::Every(id, every) => {
                if let Some(b) = self.st.daily.bills.iter_mut().find(|b| b.id == id) {
                    b.every = every;
                }
            }
            Do::Before(id, days) => {
                if let Some(b) = self.st.daily.bills.iter_mut().find(|b| b.id == id) {
                    (b.before, b.told) = (days, None);
                }
            }
            Do::Habit(id, day) => self.st.daily.tick(id, day),
            Do::Place(p) => {
                self.st.daily.add_place(p);
                self.st.drafts.remove(&Field::Place);
                self.clocks();
                self.dirty |= topic::EDIT;
            }
            Do::Leave(name) => self.st.daily.places.retain(|p| p.name != name),
            Do::Edit(k, id) => {
                let Some(text) = views::daily::written(&self.st, k, id) else { return };
                self.st.kit = k;
                self.set_field(None);
                self.st.drafts.insert(k.field(), TextBox::new(&text));
                self.set_field(Some(k.field()));
                self.st.rewriting = Some((k, id));
                self.dirty |= topic::EDIT | topic::VIEW;
                return;
            }
            Do::Delete(k, id) => {
                let all = &mut self.st.daily;
                match k {
                    Kit::Alarms => all.alarms.retain(|a| a.id != id),
                    Kit::Bills => all.bills.retain(|b| b.id != id),
                    Kit::Habits => all.habits.retain(|h| h.id != id),
                    Kit::Convert | Kit::Cities => {}
                }
                if self.st.rewriting == Some((k, id)) {
                    self.forget_rewriting();
                }
            }
        }
        self.daily_changed();
    }
    /// What was put back into a field does not wait there for another day.
    pub fn forget_rewriting(&mut self) {
        if let Some((k, _)) = self.st.rewriting.take() {
            self.st.drafts.remove(&k.field());
            self.dirty |= topic::EDIT;
        }
    }
    /// Enter in one of the fields.
    pub fn submit_daily(&mut self, k: Kit, text: &str) {
        let (now, today) = (self.st.now, self.st.today());
        let old = self.st.rewriting.filter(|r| r.0 == k).map(|r| r.1);
        if text.is_empty() {
            return self.forget_rewriting();
        }
        match k {
            Kit::Alarms => {
                let Some(w) = alarm(text, now) else { return self.say(tr("When? For example: dentist tomorrow 15:00"), "") };
                match old {
                    Some(id) => self.st.daily.change_alarm(id, w, now),
                    None => drop(self.st.daily.add_alarm(w, now)),
                }
            }
            Kit::Bills => {
                let Some(b) = bill(text, today) else { return self.say(tr("A name and a price, for example: Netflix 13.99 €"), "") };
                match old {
                    Some(id) => self.st.daily.change_bill(id, b),
                    None => drop(self.st.daily.add_bill(b, today, 1)),
                }
            }
            Kit::Habits => match old.and_then(|id| self.st.daily.habits.iter_mut().find(|h| h.id == id)) {
                Some(h) => h.title = text.into(),
                None => self.st.daily.add_habit(text),
            },
            Kit::Cities => {
                if let Some(p) = cities::find(text).into_iter().next() {
                    self.st.daily.add_place(p);
                    self.clocks();
                } else {
                    return;
                }
            }
            // The list below is the answer already; Enter takes the first of it.
            Kit::Convert => {
                if let Some((u, v)) = views::daily::asked(text).and_then(|a| a.all().into_iter().next()) {
                    let n = bar_core::units::show(v, util::decimal_comma());
                    clipboard::write(self.link_host(), &clipboard::Clip::Text(n.clone()));
                    self.say(tr("Copied"), &format!("{n} {}", u.sign));
                }
                return;
            }
        }
        self.st.rewriting = None;
        self.st.drafts.insert(k.field(), TextBox::default());
        self.dirty |= topic::EDIT;
        self.daily_changed();
    }

    pub fn wear(&mut self, w: Wear) {
        let now = self.st.cfg.look.clone();
        let put = |a: &mut App, l: Look| {
            if l != now {
                a.st.look_before = Some(now.clone());
                a.set(|c| c.look = l);
            }
        };
        match w {
            Wear::Ready(i) => {
                if let Some(l) = themes::READY.get(i).and_then(|t| themes::apply(t.1, &now)) {
                    put(self, l);
                }
            }
            Wear::Copy => {
                clipboard::write(self.link_host(), &clipboard::Clip::Text(themes::write(&now)));
                self.say(tr("Copied"), tr("Whoever has Bar can paste this look there"));
            }
            Wear::Paste => match clipboard::read_text(self.link_host()).and_then(|t| themes::apply(&t, &now)) {
                Some(l) => put(self, l),
                None => self.say(tr("There is no look in the clipboard"), tr("It begins with bar-look:1")),
            },
            Wear::Back => {
                if let Some(l) = self.st.look_before.take() {
                    put(self, l);
                }
            }
        }
    }
}

/// In words, how far a clock elsewhere is from the one here: `+8h`, `−3h 30m`.
pub fn distance(minutes: i64) -> String {
    match minutes {
        0 => tr("Same time").into(),
        m => {
            let far = bar_core::i18n::exact(m.abs() * 60);
            // Mostly they are whole hours.
            let far = if m % 60 == 0 { far.split(' ').next().unwrap_or(&far) } else { &far };
            format!("{}{far}", if m > 0 { '+' } else { '−' })
        }
    }
}
/// How long until something comes.
pub fn until(st: &State, t: i64) -> String {
    let days = Date::of(t).days() - st.today().days();
    if days > 0 {
        plural(days as u64, "day", "days")
    } else {
        bar_core::i18n::span((t - st.now).max(60))
    }
}
/// As one would type it, whatever the clock of the bar looks like.
pub fn typed(minute: i64) -> String {
    date::clock(minute, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distances_are_short() {
        assert_eq!([0, 480, -210, 345].map(distance), ["Same time", "+8h", "−3h 30m", "+5h 45m"]);
    }
    #[test]
    fn this_windows_knows_the_zones_of_all_cities() {
        for z in cities::all_zones() {
            let ahead = util::ahead(z.split(';'));
            assert!(ahead.is_some_and(|s| (-12 * 3600..=14 * 3600).contains(&s)), "{z}: {ahead:?}");
        }
        assert_eq!(util::ahead(["No such zone", "Tokyo Standard Time"].into_iter()), Some(9 * 3600));
        assert_eq!(util::ahead(std::iter::empty()), None);
    }
}
