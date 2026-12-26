//! A pretend PC for Diagnostics, so nothing real is touched while the app is made or shown.

use super::{Outcome, Part, Part::*, cable, charged, fix::Did, internet, radio, shutdown, update, wifi, windows};
use crate::{
    drivers::{Here, Pretend},
    logs, power, specs,
    trouble::Trouble,
};
use std::{
    path::Path,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Waits as long as things take on that PC, unless it's cancelled.
fn wait(pc: &Path, stop: &AtomicBool) {
    let until = Instant::now() + Duration::from_millis(Pretend::read(pc).slow);
    while Instant::now() < until && !stop.load(Ordering::Relaxed) {
        thread::sleep(Duration::from_millis(20));
    }
}

/// None for what's tested for real on this PC, since it only looks.
pub fn run(part: Part, here: &Here, stop: &AtomicBool) -> Option<Outcome> {
    let pc = here.0.as_ref()?;
    wait(pc, stop);
    if let Some(ill) = Pretend::read(pc).ills.into_iter().find(|i| i.part == part.name()) {
        return Some(Outcome::problem(ill.said));
    }
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let (today, day) = (super::today(), |ago: i64| crate::when::day_first(&logs::date(super::today() - ago)));
    if let Some(why) = super::absent(part, here) {
        return Some(why);
    }
    Some(match part {
        Wifi => wifi(radio::Wifi::Networks([("Shop", 88, true), ("Shop 5G", 71, false), ("", 40, false), ("Upstairs", 34, false)].map(|(name, signal, joined)| radio::Network { name: name.into(), signal, joined }).into())),
        Cable => cable(&[radio::Cable { name: "Intel Ethernet Connection I219-LM".into(), speed: 0 }]),
        Bluetooth => super::bluetooth(Some(vec!["Galaxy A15".into(), "JBL Tune 510BT".into()])),
        Internet => internet(&lines("Connection  Wi-Fi, Intel Wi-Fi 6 AX201\nRouter      192.168.0.1 answers in 2 ms\nInternet    1.1.1.1 answers in 31 ms\nDNS         192.168.0.1 finds websites\n\nThe internet works")),
        Windows => windows(&lines(&format!("{} 4:12 PM  0x0000009f  DRIVER_POWER_STATE_FAILURE", day(74))), &lines(&format!("   3 x  chrome.exe crashed in ntdll.dll, last on {} 11:20 AM", day(4))), today),
        Update => update(&lines(&format!("OK      {}  2026-12 Cumulative Update for Windows 11 (KB5048667)\nOK      {}  Intel - Net - 22.250.1.2", day(9), day(41))), &lines("left 2"), today),
        Shutdown => shutdown(&lines("No sudden shutdowns on record"), today),
        Battery => {
            // The real one takes two minutes.
            let cells = power::cells(here);
            let later: Vec<_> = cells.iter().cloned().map(|c| power::Cell { holds: (c.holds + c.rate / 30).min(c.full), ..c }).collect();
            charged(&cells, &later, 120.0, &specs::battery_health(here))
        }
        _ => return None,
    })
}

/// A step that would change something. It puts right what it's the cure for, and only in the folder
/// that stands in for a PC.
pub fn fix(here: &Here, part: Part, name: &str, stop: &AtomicBool) -> Result<Did, Trouble> {
    let Some(pc) = &here.0 else {
        return Err(Trouble::new(format!("{name} didn't run"), "This is a development build.", ""));
    };
    wait(pc, stop);
    if stop.load(Ordering::Relaxed) {
        return Err(Trouble::new("Cancelled", "", ""));
    }
    let mut now = Pretend::read(pc);
    now.ills.retain(|i| i.part != part.name() || i.cure != name);
    now.write(pc).map_err(|e| Trouble::io("The pretend PC can't be saved", &e))?;
    let (said, restart) = match name {
        "Turn on the sound" => ("Speakers: was muted, now on", false),
        "Pick the right output" => ("It's on Speakers already", false),
        "Restart the sound" => ("Realtek Audio: works", false),
        "Turn on Wi-Fi" => ("Wi-Fi is on now", false),
        "Turn on Bluetooth" => ("Bluetooth is on now", false),
        "Get a new address" => ("IPv4 Address: 192.168.0.24\nDefault Gateway: 192.168.0.1", false),
        "Clear the DNS cache" => ("Successfully flushed the DNS Resolver Cache.", false),
        "Turn off the proxy" => ("It was on: 127.0.0.1:8080", false),
        "Repair Windows files" => ("Windows Resource Protection found corrupt files and successfully repaired them.", false),
        "Quick virus scan" => ("Getting the newest definitions\nScanning\nNothing found", false),
        "Check the disk" => ("Windows has scanned the file system and found no problems.", false),
        "Busiest programs" => ("Processor\n    38.4 %   chrome\n    12.0 %   MsMpEng\n     2.1 %   explorer\n\nMemory, 5.9 of 7.8 GB in use\n   1,904 MB  chrome\n     412 MB  Teams\n     260 MB  explorer", false),
        "Reset the network" => ("Successfully reset the Winsock Catalog.", true),
        "Test the memory" => ("Windows tests the memory at the next start", true),
        "Restart the taskbar" => ("The taskbar is back", false),
        "Turn off fast startup" => ("From now on, shutting down ends Windows completely", false),
        _ => ("", false),
    };
    Ok(Did { said: said.into(), restart, idle: said.contains(" already") })
}

/// Someone who wiggles a bad plug: the power goes away for a moment every now and then.
pub fn plugged() -> bool {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_millis() % 4100 > 260
}
