//! What a battery is doing right now: charging and how fast, full, held back, or draining.

use crate::{drivers::Here, win};
use serde::{Deserialize, Serialize};

/// A battery at one moment. What it doesn't tell is 0, or empty.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cell {
    /// The PC has power from outside.
    pub plugged: bool,
    pub charging: bool,
    pub draining: bool,
    /// It only counts in shares of itself, not in milliwatt hours.
    pub relative: bool,
    /// What it held when it was new, what it can hold now, and what's in it.
    pub new: u32,
    pub full: u32,
    pub holds: u32,
    /// Milliwatts into it or out of it.
    pub rate: u32,
    pub cycles: u32,
    pub millivolts: u32,
    /// How long it still lasts.
    pub minutes: u32,
    pub maker: String,
    pub chemistry: String,
    /// The day, with the year first.
    pub made: String,
    /// Windows itself calls the charger too weak.
    pub weak: bool,
}

/// How fast it charges.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Speed {
    Normal,
    Slow,
    VerySlow,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    /// The speed is only known while there's room for a fair amount: every battery slows down
    /// towards the end.
    Charging(Option<Speed>),
    Full,
    /// Plugged in, and nothing goes in or out.
    Held,
    /// Plugged in, and it drains all the same.
    Losing,
    Away,
}

/// All batteries of a PC together.
#[derive(Clone, Debug, PartialEq)]
pub struct Now {
    pub state: State,
    pub percent: u32,
    /// Milliwatts, or 0 if they don't tell.
    pub rate: u32,
    /// Milliwatt hours in them, and how many there's room for. 0 if they only count in shares.
    pub holds: u32,
    pub full: u32,
    pub weak: bool,
}

/// Above this it's too full to say how fast it charges.
const JUDGED: u32 = 80;

/// How fast that is for a battery of this size. For one with 40 Wh, 10 W and more is normal, less
/// than that is slow, and under 4 W it's very slow, since filling it would take over ten hours.
pub fn speed(rate: u32, full: u32) -> Speed {
    let (rate, full) = (f64::from(rate), f64::from(full));
    if rate < 0.1 * full {
        Speed::VerySlow
    } else if rate < 0.25 * full {
        Speed::Slow
    } else {
        Speed::Normal
    }
}

/// None without a battery.
pub fn now(cells: &[Cell]) -> Option<Now> {
    let first = cells.first()?;
    let sum = |of: fn(&Cell) -> u32| cells.iter().map(|c| u64::from(of(c))).sum::<u64>();
    let (holds, room) = (sum(|c| c.holds), sum(|c| c.full));
    let percent = if room == 0 { 0 } else { (holds * 100 / room).min(100) as u32 };
    let sized = cells.iter().all(|c| !c.relative);
    // With two of them, one can fill the other.
    let flow: i64 = if sized { cells.iter().map(|c| if c.draining { -i64::from(c.rate) } else if c.charging { c.rate.into() } else { 0 }).sum() } else { 0 };
    let (charging, draining) = (cells.iter().any(|c| c.charging), cells.iter().any(|c| c.draining));
    let full = if sized { room as u32 } else { 0 };
    let state = if !first.plugged {
        State::Away
    } else if charging && flow >= 0 {
        State::Charging((percent < JUDGED && flow > 0 && full > 0).then(|| speed(flow as u32, full)))
    } else if draining {
        State::Losing
    } else if percent >= 95 {
        State::Full
    } else {
        State::Held
    };
    Some(Now { state, percent, rate: flow.unsigned_abs() as u32, holds: if sized { holds as u32 } else { 0 }, full, weak: cells.iter().any(|c| c.weak) })
}

/// `23400` milliwatts as `23.4 W`.
pub fn watts(rate: u32) -> String {
    format!("{} W", (f64::from(rate) / 100.0).round() / 10.0)
}

impl Now {
    pub fn text(&self) -> String {
        let with = |start: &str| if self.rate > 0 { format!("{start} with {}", watts(self.rate)) } else { start.to_owned() };
        match self.state {
            State::Charging(Some(Speed::Slow)) => with("Charging slowly"),
            State::Charging(Some(Speed::VerySlow)) => with("Charging very slowly"),
            State::Charging(_) => with("Charging"),
            State::Full => "Full, running on the charger".into(),
            State::Held => "Plugged in, not charging".into(),
            State::Losing => "Plugged in, but the battery still drains".into(),
            State::Away if self.rate > 0 => format!("On battery, using {}", watts(self.rate)),
            State::Away => "On battery".into(),
        }
    }

    /// Many makers stop here on purpose, so the battery lasts longer.
    pub fn limited(&self) -> bool {
        self.state == State::Held && matches!(self.percent, 55..=63 | 77..=86)
    }

    /// What's behind that, if it's not obvious.
    pub fn note(&self) -> &'static str {
        match self.state {
            State::Held if self.limited() => "The maker's own app may stop it here to spare the battery",
            State::Losing => "The charger is too weak",
            State::Charging(_) if self.weak => "Windows calls the charger too weak",
            _ => "",
        }
    }

    /// Whether something's wrong with that.
    pub fn bad(&self) -> bool {
        match self.state {
            State::Charging(speed) => self.weak || matches!(speed, Some(Speed::Slow | Speed::VerySlow)),
            State::Held => !self.limited(),
            State::Losing => true,
            State::Full | State::Away => false,
        }
    }
}

/// Milliwatts that went in, by how much more is in it after `seconds`. For batteries that don't tell
/// themselves.
pub fn risen(before: u32, after: u32, seconds: f32) -> u32 {
    if seconds <= 0.0 { 0 } else { (after.saturating_sub(before) as f32 * 3600.0 / seconds) as u32 }
}

pub fn cells(here: &Here) -> Vec<Cell> {
    #[cfg(feature = "dev")]
    if let Some(pc) = here.pretend() {
        return pc.power.map(lived).into_iter().collect();
    }
    let _ = here;
    let mut all: Vec<Cell> = win::batteries().iter().map(Cell::from).collect();
    if all.iter().any(|c| c.charging) {
        let weak = win::weak_charger() == Some(true);
        all.iter_mut().for_each(|c| c.weak = weak);
    }
    all
}

/// Whether there's power from outside, and how full the battery is if there's one.
pub fn line(here: &Here) -> (bool, Option<u32>) {
    #[cfg(feature = "dev")]
    if let Some(pc) = here.pretend() {
        return pc.power.map(lived).and_then(|c| now(&[c])).map_or((true, None), |n| (n.state != State::Away, Some(n.percent)));
    }
    let _ = here;
    win::power()
}

/// The pretend one goes on charging for as long as the app is open.
#[cfg(feature = "dev")]
fn lived(mut cell: Cell) -> Cell {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    let moved = (START.elapsed().as_secs_f32() * cell.rate as f32 / 3600.0) as u32;
    if cell.charging {
        cell.holds = (cell.holds + moved).min(cell.full);
    } else if cell.draining {
        cell.holds = cell.holds.saturating_sub(moved);
    }
    cell
}

impl From<&win::Cell> for Cell {
    fn from(cell: &win::Cell) -> Cell {
        use windows_sys::Win32::System::Power::*;
        let (about, now) = (&cell.about, &cell.now);
        let known = |n: u32| if n == u32::MAX { 0 } else { n };
        let is = |flag: u32| now.PowerState & flag != 0;
        Cell {
            plugged: is(BATTERY_POWER_ON_LINE),
            charging: is(BATTERY_CHARGING),
            draining: is(BATTERY_DISCHARGING),
            relative: about.Capabilities & BATTERY_CAPACITY_RELATIVE != 0,
            new: known(about.DesignedCapacity),
            full: known(about.FullChargedCapacity),
            holds: known(now.Capacity),
            rate: if now.Rate as u32 == BATTERY_UNKNOWN_RATE { 0 } else { now.Rate.unsigned_abs() },
            cycles: known(about.CycleCount),
            millivolts: known(now.Voltage),
            minutes: known(cell.seconds) / 60,
            maker: cell.maker.trim().to_owned(),
            chemistry: about.Chemistry.iter().take_while(|b| b.is_ascii_graphic()).map(|b| *b as char).collect(),
            // One that was never filled in says 1980 or less.
            made: cell.made.as_ref().filter(|m| (2000..2100).contains(&m.Year) && (1..=12).contains(&m.Month) && (1..=31).contains(&m.Day)).map(|m| format!("{}-{:02}-{:02}", m.Year, m.Month, m.Day)).unwrap_or_default(),
            weak: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One of 40 Wh that's plugged in, with so much of it full and so many milliwatts going in or out.
    fn cell(percent: u32, rate: i32) -> Cell {
        Cell { plugged: true, charging: rate > 0, draining: rate < 0, new: 41_000, full: 40_000, holds: percent * 400, rate: rate.unsigned_abs(), ..Cell::default() }
    }

    fn one(cell: Cell) -> Now {
        now(&[cell]).unwrap()
    }

    #[test]
    fn says_how_it_charges() {
        let said = |percent: u32, rate: i32| one(cell(percent, rate)).text();
        assert_eq!([said(40, 20_000), said(40, 9_900), said(40, 3_900)], ["Charging with 20 W", "Charging slowly with 9.9 W", "Charging very slowly with 3.9 W"]);
        assert_eq!(said(80, 3_900), "Charging with 3.9 W", "it always slows down towards the end");
        assert_eq!([said(100, 0), said(96, 0), said(40, 0), said(40, -6_000)], ["Full, running on the charger", "Full, running on the charger", "Plugged in, not charging", "Plugged in, but the battery still drains"]);
        let away = Cell { plugged: false, ..cell(40, -8_230) };
        assert_eq!((one(away.clone()).text(), one(Cell { rate: 0, ..away }).text()), ("On battery, using 8.2 W".into(), "On battery".into()));
        assert_eq!(now(&[]), None);
    }

    #[test]
    fn knows_what_is_wrong() {
        let bad = |percent: u32, rate: i32| (one(cell(percent, rate)).bad(), one(cell(percent, rate)).note());
        assert_eq!([bad(40, 10_000), bad(40, 9_000), bad(100, 0), bad(40, 0)], [(false, ""), (true, ""), (false, ""), (true, "")]);
        assert!([60, 80].iter().all(|p| !bad(*p, 0).0 && bad(*p, 0).1.contains("maker")) && bad(70, 0).0);
        assert_eq!(bad(40, -5_000), (true, "The charger is too weak"));
        let weak = one(Cell { weak: true, ..cell(40, 20_000) });
        assert!(weak.bad() && weak.note().starts_with("Windows"));
        // Nobody can tell from shares how many watts that is.
        let shares = one(Cell { relative: true, new: 100, full: 90, holds: 36, ..cell(40, 12) });
        assert_eq!((shares.state, shares.percent, shares.text(), shares.full), (State::Charging(None), 40, "Charging".into(), 0));
    }

    #[test]
    fn two_batteries_count_as_one() {
        let both = now(&[cell(50, 12_000), cell(100, 0)]).unwrap();
        assert_eq!((both.percent, both.full, both.state), (75, 80_000, State::Charging(Some(Speed::Slow))), "12 W for 80 Wh");
        let swapped = now(&[cell(50, 5_000), cell(90, -15_000)]).unwrap();
        assert_eq!((swapped.state, swapped.rate), (State::Losing, 10_000));
    }

    #[test]
    fn a_rise_tells_the_watts() {
        assert_eq!((risen(20_000, 20_500, 120.0), risen(20_000, 19_900, 120.0), risen(1, 2, 0.0)), (15_000, 0, 0));
    }

    /// Only asks. A desktop has no battery, and its power supply is never too weak.
    #[test]
    fn asks_this_pc() {
        let (plugged, percent) = win::power();
        println!("plugged in: {plugged}, battery: {percent:?}, weak charger: {:?}, {:?}", win::weak_charger(), cells(&Here(None)));
        assert!(percent.is_some() || plugged);
    }
}
