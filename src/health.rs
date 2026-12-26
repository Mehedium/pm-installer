//! What disks and batteries say about their own health. It only asks, and needs no rights for that.
//! Each answer is a section like those of `specs.ps1`.

use crate::win::{self, Cell, Smart};
use std::{collections::HashMap, fmt::Write};

/// What the disk with this number counts. Empty if it doesn't tell.
pub fn disk(number: u32) -> String {
    let Some(record) = win::smart(number) else { return String::new() };
    let mut out = format!("#smart\nid\t{number}\n");
    for (name, value) in match record {
        Smart::Nvme(log) => nvme(&log),
        Smart::Ata { model, spins, failing, table } => ata(&model, spins, failing, &table),
    } {
        let _ = writeln!(out, "{name}\t{value}");
    }
    out
}

pub fn batteries() -> String {
    win::batteries().iter().map(battery).collect()
}

type Facts = Vec<(&'static str, u64)>;

/// The health log every NVMe disk has.
fn nvme(log: &[u8; 512]) -> Facts {
    let long = |at: usize| u64::from_le_bytes(log[at..at + 8].try_into().unwrap());
    let kelvin = u16::from_le_bytes([log[1], log[2]]) as u64;
    // Some bridges answer with nothing in it.
    if log[..192].iter().all(|b| *b == 0) {
        return Vec::new();
    }
    // Every warning but the one for being hot, which passes.
    let mut out = vec![("left", 100 - u64::from(log[5]).min(100)), ("failing", (log[0] & 0b1101 != 0) as u64), ("hours", long(128)), ("written", long(48).saturating_mul(512_000))];
    if (274..=373).contains(&kelvin) {
        out.push(("celsius", kelvin - 273));
    }
    out
}

/// The table of a SATA disk: 30 places for a number, how it's doing, and its raw count.
fn ata(model: &str, spins: Option<bool>, failing: bool, table: &[u8; 512]) -> Facts {
    let all: HashMap<u8, (u8, u64)> = table[2..362].chunks_exact(12).filter(|a| a[0] != 0).map(|a| (a[0], (a[3], a[5..11].iter().rev().fold(0, |n, b| n << 8 | u64::from(*b))))).collect();
    let raw = |id: u8, bits: u32| all.get(&id).map(|a| a.1 & ((1 << bits) - 1));
    let mut out = vec![("failing", failing as u64)];
    match spins {
        // Makers use what's above these bits for something else.
        Some(true) => out.extend([("bad", raw(5, 16)), ("waiting", raw(197, 32)), ("unreadable", raw(198, 32))].into_iter().filter_map(|(name, n)| Some((name, n.filter(|n| *n < u32::MAX.into())?)))),
        Some(false) => out.extend(life(model, &all).map(|left| ("left", left))),
        None => {}
    }
    // A few count minutes instead.
    out.extend(raw(9, 24).filter(|h| (1..200_000).contains(h)).map(|h| ("hours", h)));
    out.extend(raw(194, 8).or(raw(190, 8)).filter(|c| (1..100).contains(c)).map(|c| ("celsius", c)));
    out
}

/// How much of a SATA SSD is left, in percent. Every maker has another place for it, and uses the
/// others for something else, so it's only taken from where it's known to be.
fn life(model: &str, all: &HashMap<u8, (u8, u64)>) -> Option<u64> {
    let name = model.trim().to_lowercase();
    let state = |id: u8| all.get(&id).map(|a| u64::from(a.0)).filter(|n| *n <= 100);
    let crucial = name.strip_prefix("ct").is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()));
    if name.contains("samsung") || name.starts_with("mz") {
        state(177)
    } else if crucial || ["crucial", "micron", "mtfd"].iter().any(|m| name.contains(m)) {
        state(202)
    } else if name.contains("intel") {
        state(233)
    } else if name.starts_with("atp") {
        None
    } else {
        // In 169 many count bad blocks. Where it's the life, both of its numbers say the same.
        state(231).filter(|n| *n > 0).or_else(|| state(169).filter(|n| *n > 0 && all[&169].1 & 0xff == *n))
    }
}

/// One battery, in the words Windows uses for them.
fn battery(cell: &Cell) -> String {
    use windows_sys::Win32::System::Power::*;
    let (about, now) = (&cell.about, &cell.now);
    let known = |n: u32| if n == u32::MAX { 0 } else { n };
    let (full, holds) = (known(about.FullChargedCapacity), known(now.Capacity));
    let is = |flag: u32| (now.PowerState & flag != 0) as u32;
    let mut out = String::from("#battery\n");
    let mut say = |name: &str, value: String| {
        if !value.is_empty() && value != "0" {
            let _ = writeln!(out, "{name}\t{}", value.replace(char::is_control, " "));
        }
    };
    if full > 0 {
        say("charge", (u64::from(holds) * 100 / u64::from(full)).min(100).to_string());
    }
    say("state", if is(BATTERY_POWER_ON_LINE) == 1 { "2" } else { "1" }.into());
    say("charging", is(BATTERY_CHARGING).to_string());
    say("relative", ((about.Capabilities & BATTERY_CAPACITY_RELATIVE != 0) as u32).to_string());
    say("new", known(about.DesignedCapacity).to_string());
    say("full", full.to_string());
    say("cycles", known(about.CycleCount).to_string());
    if now.Rate as u32 != BATTERY_UNKNOWN_RATE {
        say("rate", now.Rate.unsigned_abs().to_string());
    }
    say("millivolts", known(now.Voltage).to_string());
    say("minutes", (known(cell.seconds) / 60).to_string());
    say("maker", cell.maker.trim().to_owned());
    say("chemistry", about.Chemistry.iter().take_while(|b| b.is_ascii_graphic()).map(|b| *b as char).collect());
    // One that was never filled in says 1980 or less.
    if let Some(made) = &cell.made
        && (2000..2100).contains(&made.Year)
        && (1..=12).contains(&made.Month)
        && (1..=31).contains(&made.Day)
    {
        say("made", format!("{}-{:02}-{:02}", made.Year, made.Month, made.Day));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::System::Power::*;

    /// A table with these numbers in it: which one, how it's doing, and its raw count.
    fn table(all: &[(u8, u8, u64)]) -> [u8; 512] {
        let mut out = [0; 512];
        for (place, (id, state, raw)) in all.iter().enumerate() {
            let at = 2 + place * 12;
            (out[at], out[at + 3]) = (*id, *state);
            out[at + 5..at + 11].copy_from_slice(&raw.to_le_bytes()[..6]);
        }
        out
    }

    fn left(model: &str, all: &[(u8, u8, u64)]) -> Option<u64> {
        ata(model, Some(false), false, &table(all)).into_iter().find(|f| f.0 == "left").map(|f| f.1)
    }

    #[test]
    fn reads_the_log_of_an_nvme_disk() {
        let mut log = [0; 512];
        log[1..3].copy_from_slice(&315u16.to_le_bytes());
        log[5] = 12;
        log[48..56].copy_from_slice(&25_371_646u64.to_le_bytes());
        log[128..136].copy_from_slice(&14_884u64.to_le_bytes());
        assert_eq!(nvme(&log), [("left", 88), ("failing", 0), ("hours", 14_884), ("written", 12_990_282_752_000), ("celsius", 42)]);
        // Worn past what it was made for, and only to be read from now on.
        (log[5], log[0]) = (130, 0b1000);
        assert_eq!(nvme(&log)[..2], [("left", 0), ("failing", 1)]);
        log[0] = 0b0010;
        assert_eq!(nvme(&log)[1], ("failing", 0), "being hot passes");
        assert!(nvme(&[0; 512]).is_empty());
    }

    #[test]
    fn counts_the_sectors_of_a_hard_disk() {
        // The hours and the temperature have other numbers above them, as on real ones.
        let real = table(&[(5, 100, 24), (9, 65, 83_485_574_330_861), (194, 39, 77_309_411_367), (197, 100, 3), (198, 100, 0), (231, 50, 50)]);
        let hours = 83_485_574_330_861 & 0xff_ffff;
        assert_eq!(ata("ST1000DM010", Some(true), false, &real), [("failing", 0), ("bad", 24), ("waiting", 3), ("unreadable", 0), ("hours", hours), ("celsius", 39)]);
        assert_eq!(ata("?", Some(true), true, &table(&[(197, 100, u32::MAX.into()), (9, 1, 9_000_000)])), [("failing", 1)], "what can't be true is left out");
        assert_eq!(ata("?", None, false, &real)[1].0, "hours", "nothing is guessed about a disk of an unknown kind");
    }

    #[test]
    fn finds_the_life_of_an_ssd_where_its_maker_puts_it() {
        assert_eq!(left("Samsung SSD 860 EVO 500GB", &[(177, 94, 101), (231, 40, 40)]), Some(94));
        assert_eq!(left("CT240BX500SSD1", &[(202, 81, 19)]), Some(81));
        assert_eq!(left("INTEL SSDSC2KW256G8", &[(233, 97, 0)]), Some(97));
        assert_eq!(left("KINGSTON SA400S37240G", &[(169, 100, 12), (231, 88, 88), (233, 100, 9000)]), Some(88));
        assert_eq!(left("SPCC Solid State Disk", &[(169, 73, 73)]), Some(73));
        assert_eq!(left("WDC WDS240G2G0A", &[(169, 100, 38), (230, 1, 1)]), None, "those are bad blocks");
        assert_eq!(left("Some SSD", &[(231, 0, 0), (9, 100, 5)]), None);
        assert_eq!(left("ATP SATA III", &[(231, 41, 41)]), None, "that's its temperature");
    }

    #[test]
    fn puts_a_battery_in_words() {
        let mut cell = Cell {
            about: BATTERY_INFORMATION { Capabilities: BATTERY_SYSTEM_BATTERY, Chemistry: *b"LiP\0", DesignedCapacity: 41_040, FullChargedCapacity: 29_140, CycleCount: 412, ..Default::default() },
            now: BATTERY_STATUS { PowerState: BATTERY_DISCHARGING, Capacity: 14_570, Voltage: 11_400, Rate: -8_200 },
            seconds: 6_420,
            maker: "SMP".into(),
            made: Some(BATTERY_MANUFACTURE_DATE { Day: 14, Month: 3, Year: 2019 }),
        };
        assert_eq!(battery(&cell), "#battery\ncharge\t50\nstate\t1\nnew\t41040\nfull\t29140\ncycles\t412\nrate\t8200\nmillivolts\t11400\nminutes\t107\nmaker\tSMP\nchemistry\tLiP\nmade\t2019-03-14\n");
        // One that says next to nothing.
        cell.about = BATTERY_INFORMATION { Capabilities: BATTERY_CAPACITY_RELATIVE, DesignedCapacity: u32::MAX, FullChargedCapacity: 100, ..Default::default() };
        cell.now = BATTERY_STATUS { PowerState: BATTERY_POWER_ON_LINE | BATTERY_CHARGING, Capacity: 40, Voltage: u32::MAX, Rate: BATTERY_UNKNOWN_RATE as i32 };
        (cell.seconds, cell.maker, cell.made) = (u32::MAX, String::new(), Some(BATTERY_MANUFACTURE_DATE { Day: 0, Month: 0, Year: 1980 }));
        assert_eq!(battery(&cell), "#battery\ncharge\t40\nstate\t2\ncharging\t1\nrelative\t1\nfull\t100\n");
    }

    #[test]
    fn asks_the_disks_of_this_pc() {
        let all: Vec<String> = (0..16).map(disk).collect();
        println!("{}{}", all.concat(), batteries());
        assert!(all.iter().filter(|d| !d.is_empty()).all(|d| d.starts_with("#smart\nid\t")));
        assert!(disk(900).is_empty());
    }
}
