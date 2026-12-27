//! Diagnostics: the parts of a PC, how each is tested, what came of it, what that means and what to
//! do about it.
//!
//! Every test runs by itself. None needs someone to look, listen or press, which the user decided on
//! 27-12-2026. Nothing of this runs or loads before someone opens it. The tests here only look. What
//! changes something is in `fix`.

pub mod fix;
pub mod plug;
#[cfg(feature = "dev")]
pub mod pretend;
pub mod radio;
pub mod slow;
pub mod strain;

use crate::{
    devices::{Device, Fault},
    drivers::{self, Here},
    logs, power, shell, specs,
    specs::Glyph,
    win,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io,
    path::Path,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Part {
    Drivers,
    Disk,
    Memory,
    Battery,
    Wifi,
    Cable,
    Internet,
    Bluetooth,
    Windows,
    Update,
    Shutdown,
    Speed,
}

use Part::*;

/// The order they run in. The load test comes last, since it has to have the PC for itself.
pub const ORDER: [Part; 12] = [Drivers, Cable, Wifi, Bluetooth, Internet, Windows, Update, Shutdown, Disk, Memory, Battery, Speed];
/// The way they're listed.
pub const ALL: [Part; 12] = [Drivers, Internet, Wifi, Cable, Bluetooth, Battery, Disk, Memory, Speed, Windows, Update, Shutdown];

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Drivers => "Drivers",
            Disk => "Disk",
            Memory => "Memory",
            Battery => "Battery and charging",
            Wifi => "Wi-Fi",
            Cable => "Network cable",
            Internet => "Internet",
            Bluetooth => "Bluetooth",
            Windows => "Windows",
            Update => "Windows Update",
            Shutdown => "Shutting down",
            Speed => "Slow PC",
        }
    }

    pub fn glyph(self) -> Glyph {
        match self {
            Drivers => Glyph::Processor,
            Disk => Glyph::Storage,
            Memory => Glyph::Memory,
            Battery => Glyph::Battery,
            Wifi => Glyph::Wifi,
            Cable => Glyph::Network,
            Internet => Glyph::Globe,
            Bluetooth => Glyph::Bluetooth,
            Windows => Glyph::Windows,
            Update => Glyph::Update,
            Shutdown => Glyph::Power,
            Speed => Glyph::Clock,
        }
    }

    /// Whether this device is what the part is about.
    pub fn owns(self, device: &Device) -> bool {
        let id = device.id.to_uppercase();
        let class = |names: &[&str]| names.iter().any(|n| device.class.eq_ignore_ascii_case(n));
        // Without a driver it has no class, but it can still be told what it is.
        let named = |names: &[&str]| device.class.is_empty() && names.contains(&device.name().as_str());
        let has = |part: &str| device.ids.iter().any(|i| i.contains(part));
        let real = !["SWD\\", "ROOT\\", "HTREE\\", "BTH\\", "BTHENUM\\", "BTHLE\\", "BTHLEDEVICE\\", "SW\\", "{"].iter().any(|bus| id.starts_with(bus));
        let radio = || has("CC_0280") || ["wi-fi", "wifi", "wireless", "wlan", "802.11"].iter().any(|w| device.said.to_lowercase().contains(w));
        real && match self {
            Drivers => device.fault().is_some(),
            Disk => class(&["DiskDrive"]) && !id.starts_with("USBSTOR\\"),
            Battery => class(&["Battery"]) && has("PNP0C0A"),
            Wifi => class(&["Net"]) && radio() || named(&["Wi-Fi adapter"]),
            Cable => class(&["Net"]) && !radio() || named(&["Ethernet adapter"]),
            Internet => Wifi.owns(device) || Cable.owns(device),
            Bluetooth => class(&["Bluetooth"]) || named(&["Bluetooth"]),
            Memory | Windows | Update | Shutdown | Speed => false,
        }
    }
}

/// How good a part is, in the same words as the health of a disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    /// It's broken, or it will be.
    Bad,
    /// It works, but something about it isn't as it should be.
    Caution,
    Good,
    #[default]
    Untested,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Bad => "Bad",
            Verdict::Caution => "Caution",
            Verdict::Good => "Good",
            Verdict::Untested => "Not tested",
        }
    }

    /// Something can be done about it.
    pub fn wrong(self) -> bool {
        matches!(self, Verdict::Bad | Verdict::Caution)
    }
}

/// What a test found. None of its texts ends with a full stop.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub verdict: Verdict,
    /// What it found, short enough for a list.
    pub said: String,
    /// What that means for whoever uses the PC, with something to compare a number to.
    pub means: String,
    /// What to do about it.
    pub todo: String,
    /// Everything it found, line by line.
    pub more: Vec<String>,
    /// The step that helped.
    pub fixed: Option<&'static str>,
    /// Windows keeps the networks to itself until Location is on.
    pub hidden: bool,
}

impl Outcome {
    fn new(verdict: Verdict, said: impl Into<String>) -> Outcome {
        Outcome { verdict, said: said.into(), ..Outcome::default() }
    }

    pub fn good(said: impl Into<String>) -> Outcome {
        Outcome::new(Verdict::Good, said)
    }

    pub fn caution(said: impl Into<String>) -> Outcome {
        Outcome::new(Verdict::Caution, said)
    }

    pub fn bad(said: impl Into<String>) -> Outcome {
        Outcome::new(Verdict::Bad, said)
    }

    pub fn untested(said: impl Into<String>) -> Outcome {
        Outcome::new(Verdict::Untested, said)
    }

    /// What it means, and what to do.
    pub fn so(self, means: impl Into<String>, todo: impl Into<String>) -> Outcome {
        Outcome { means: means.into(), todo: todo.into(), ..self }
    }

    pub fn with(self, more: Vec<String>) -> Outcome {
        Outcome { more, ..self }
    }

    /// For a list: what was found, or what fixed it.
    pub fn short(&self) -> String {
        match self.fixed {
            Some(step) => format!("Fixed: {}", step.to_lowercase()),
            None if self.said.is_empty() => self.verdict.name().to_owned(),
            None => self.said.clone(),
        }
    }

    /// How good it is and what was found, such as `Caution. Reads 92 MB/s`.
    pub fn headline(&self) -> String {
        let name = if self.verdict == Verdict::Untested && !self.said.is_empty() { "" } else { self.verdict.name() };
        let fixed = self.fixed.map(|step| format!("Fixed: {}", step.to_lowercase())).unwrap_or_default();
        [name, &fixed, &self.said].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ")
    }

    /// What it means and what to do, in sentences. Empty when there's nothing to add.
    pub fn advice(&self) -> String {
        [&self.means, &self.todo].into_iter().filter(|t| !t.is_empty()).map(|t| format!("{t}.")).collect::<Vec<_>>().join(" ")
    }
}

// ───────────────────────────────────────────────────────────── whether a part is there

const NONE: &str = "This PC has none";
pub const NO_DRIVER: &str = "No driver";

/// Why a part can't be tested, if it can't: this PC has none, or there's no driver for it yet.
pub fn absent(part: Part, here: &Here) -> Option<Outcome> {
    if matches!(part, Drivers | Disk | Memory | Internet | Windows | Update | Shutdown | Speed) {
        return None;
    }
    if part == Battery {
        return power::cells(here).is_empty().then(|| Outcome::untested(NONE));
    }
    let own = |gone: bool| here.devices(gone).into_iter().filter(|d| part.owns(d)).collect::<Vec<_>>();
    let there = own(false);
    let works = |d: &Device| !matches!(d.fault(), Some(Fault::NoDriver | Fault::Driver));
    if there.iter().any(works) {
        return None;
    }
    if !there.is_empty() {
        return Some(Outcome::untested(NO_DRIVER).so("Windows has no driver for it, so it can't be used", "Get one under Drivers"));
    }
    Some(match part {
        // It leaves the PC while it's turned off.
        Bluetooth if !own(true).is_empty() => bluetooth(None),
        // An adapter without a driver often only says that it's on USB.
        Bluetooth if here.devices(false).iter().any(|d| d.fault() == Some(Fault::NoDriver) && d.name() == crate::devices::UNKNOWN) => Outcome::untested("None found").so("A device here has no driver, and that may be it", "Get its driver under Drivers"),
        _ => Outcome::untested(NONE),
    })
}

// ───────────────────────────────────────────────────────────── the scripts

#[derive(Deserialize)]
struct Scripts {
    script: Vec<Script>,
}

#[derive(Deserialize)]
pub struct Script {
    name: String,
    #[serde(default)]
    runs: String,
    script: String,
}

impl Script {
    /// The one with this name, which has to be there.
    pub fn named(name: &str) -> &'static Script {
        static ALL: LazyLock<Scripts> = LazyLock::new(|| toml::from_str(include_str!("../../starter/diagnostics.toml")).expect("the list inside the app can be read"));
        ALL.script.iter().find(|s| s.name == name).expect("one with this name")
    }

    fn cmd(&self) -> bool {
        self.runs == "cmd"
    }
}

/// Runs a few of them in one go, and hands back what each printed.
fn ask(names: &[&str], work: &Path, stop: &AtomicBool) -> io::Result<Vec<Vec<String>>> {
    const NEXT: &str = "#next";
    // One that fails doesn't cost the others.
    let all: Vec<String> = names.iter().map(|n| format!("try {{ & {{\n{}\n}} | Out-String -Width 300 }} catch {{ \"$_\" }}\n'{NEXT}'\n", Script::named(n).script)).collect();
    let out = shell::run(&all.concat(), work, stop)?;
    let mut parts: Vec<Vec<String>> = out.text.split(NEXT).map(|p| p.trim_matches(['\n', '\r']).lines().map(|l| l.trim_end().to_owned()).collect()).collect();
    parts.resize(names.len(), Vec::new());
    Ok(parts)
}

/// The day a line is about, if it names one such as `23-12-2026`.
fn day(line: &str) -> Option<i64> {
    let bytes = line.as_bytes();
    (0..bytes.len().saturating_sub(9)).find_map(|i| {
        let part = line.get(i..i + 10)?;
        let mut split = part.split('-');
        let (d, m, y) = (split.next()?, split.next()?, split.next()?);
        if (d.len(), m.len(), y.len()) != (2, 2, 4) {
            return None;
        }
        logs::day(&format!("{y}-{m}-{d}"))
    })
}

/// Those of the last 30 days.
fn lately(lines: &[String], today: i64) -> Vec<&String> {
    lines.iter().filter(|l| day(l).is_some_and(|d| (0..=30).contains(&(today - d)))).collect()
}

fn count(n: usize, one: &str) -> String {
    format!("{n} {one}{}", if n == 1 { "" } else { "s" })
}

// ───────────────────────────────────────────────────────────── running a test

/// Tests a part. Tells what it's doing, and how far it is where that's known.
pub fn run(part: Part, here: &Here, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Outcome {
    tell("Testing", None);
    #[cfg(feature = "dev")]
    if let Some(outcome) = pretend::run(part, here, stop) {
        return outcome;
    }
    if let Some(why) = absent(part, here) {
        return why;
    }
    let outcome = match part {
        Drivers => Ok(missing(&drivers::look(here))),
        Disk => disks(work, stop, tell),
        Memory => Ok(memory(stop, tell)),
        Battery => Ok(battery(here, stop, tell)),
        Wifi => radio::wifi(stop).map(wifi),
        Cable => radio::cables().map(|c| cable(&c)),
        Internet => ask(&["Internet check"], work, stop).map(|all| internet(&all[0])),
        Bluetooth => radio::bluetooth().map(bluetooth),
        Windows => ask(&["Recent blue screens", "Recent app crashes"], work, stop).map(|all| windows(&all[0], &all[1], today())),
        Update => ask(&["Recent updates", "Look for updates"], work, stop).map(|all| update(&all[0], &all[1], today())),
        Shutdown => ask(&["Sudden shutdowns"], work, stop).map(|all| shutdown(&all[0], today())),
        Speed => slow::test(work, stop, tell),
    };
    match outcome {
        _ if stop.load(Ordering::Relaxed) => Outcome::untested("Cancelled"),
        Ok(outcome) => outcome,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Outcome::untested("Not available on this Windows"),
        Err(e) => Outcome::untested(format!("Windows didn't answer. {e}")),
    }
}

fn today() -> i64 {
    logs::day(&win::now().0).unwrap_or_default()
}

pub fn missing(found: &drivers::Found) -> Outcome {
    let bad: Vec<String> = found.missing.iter().map(|m| m.device.name()).collect();
    match bad.len() {
        0 => Outcome::good("Every device has a working driver"),
        n => Outcome::bad(format!("{} work", if n == 1 { "1 device doesn't".to_owned() } else { format!("{n} devices don't") })).so(bad.join(", "), "").with(bad),
    }
}

/// How fast a disk should be at least, in megabytes a second. Everything that was ever sold for a PC
/// manages that while it's healthy.
fn least(disk: &specs::Disk) -> f32 {
    match () {
        _ if disk.hard => 30.0,
        _ if disk.emmc => 40.0,
        _ => 100.0,
    }
}

/// The disk Windows itself is on.
pub fn system_disk() -> Option<u32> {
    std::env::var("SystemDrive").ok().and_then(|d| plug::number(Path::new(&(d + "\\"))))
}

fn disks(work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> io::Result<Outcome> {
    let all: Vec<specs::Disk> = specs::disks(work, stop)?.into_iter().filter(|d| !d.usb).collect();
    let system = system_disk();
    let mut found = Vec::new();
    for (i, one) in all.iter().enumerate() {
        tell("Reading the disk", Some(i as f32 / all.len() as f32));
        let reads = strain::disk(one.number, one.bytes, system == Some(one.number), stop, &mut |share| tell("Reading the disk", Some((i as f32 + share) / all.len() as f32)));
        found.push((one, reads.ok(), system == Some(one.number)));
    }
    let errors = ask(&["Disk errors"], work, stop).map(|e| e.into_iter().flatten().collect::<Vec<_>>()).unwrap_or_default();
    Ok(judged(&found, &errors, today()))
}

/// The worst that can be said about any of them, and a line for each.
fn judged(all: &[(&specs::Disk, Option<strain::Reads>, bool)], errors: &[String], today: i64) -> Outcome {
    let mut more: Vec<String> = all.iter().map(|(disk, reads, _)| {
        // Of a single one, that's what the summary is about.
        let speed = reads.filter(|r| r.speed > 0.0 && all.len() > 1).map(|r| format!("reads {:.0} MB/s", r.speed / 1e6));
        format!("{}: {}", disk.name, [Some(disk.health.clone()).filter(|h| !h.is_empty()), speed].into_iter().flatten().collect::<Vec<_>>().join(", "))
    }).collect();
    let errors: Vec<String> = errors.iter().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()).collect();
    // Older ones, and those of a drive that was only plugged in, say nothing about how it is now.
    let recent = lately(&errors, today).into_iter().find(|l| !l.contains("plugged in later") && ["bad sector", "expects to fail"].iter().any(|e| l.contains(e)));
    let worst = all.iter().map(|(disk, reads, windows)| (one_disk(disk, reads.as_ref(), *windows), disk)).min_by_key(|(o, _)| o.verdict);
    let Some((mut worst, disk)) = worst else { return Outcome::untested("Windows doesn't tell about any") };
    if worst.verdict == Verdict::Good && recent.is_some() {
        worst = Outcome::caution("Windows noted errors on it lately").so("It reads well right now, but it had trouble in the last 30 days", "Keep copies of its files, and test it again in a few weeks");
    } else if all.len() > 1 {
        worst.said = if worst.verdict == Verdict::Good { format!("All {} are fine", all.len()) } else { format!("{}: {}", disk.name, worst.said) };
        worst.means = if worst.verdict == Verdict::Good { String::new() } else { worst.means };
    }
    more.extend(errors);
    worst.with(more)
}

/// How good a disk is. `windows` is whether Windows itself is on it.
fn one_disk(disk: &specs::Disk, reads: Option<&strain::Reads>, windows: bool) -> Outcome {
    const REPLACE: &str = "Copy its files now, then replace it";
    let speed = reads.map_or(0.0, |r| r.speed / 1e6);
    let reading = format!("Reads {speed:.0} MB/s");
    match reads {
        _ if disk.failing => Outcome::bad("Failing").so("The disk itself reports that it may stop working any day", REPLACE),
        Some(r) if r.failed > 0 => Outcome::bad(format!("{} can't be read", count(r.failed as usize, "place"))).so("What was stored there is lost, and more places usually follow", REPLACE),
        _ if disk.zone == Some(specs::Zone::Bad) => Outcome::bad("Worn out").so("It has little life left", REPLACE),
        Some(_) if speed > 0.0 && speed < least(disk) => Outcome::bad(format!("Reads only {speed:.0} MB/s")).so(format!("Every healthy disk of this kind reads {:.0} MB/s or more", least(disk)), "Test it again while nothing else is open. If it stays this slow, replace it"),
        _ if disk.zone == Some(specs::Zone::Caution) => Outcome::caution("Wearing out").so("It still works, but it has aged a lot", "Keep copies of its files, and plan to replace it"),
        // A hard disk that has to start turning first takes that long once.
        Some(r) if r.longest > Duration::from_secs(3) => Outcome::caution(format!("Stopped for {} seconds while reading", r.longest.as_secs())).so("A disk does that when it wakes up, or when it has to read a place again and again", "Test it again. If it happens every time, replace it"),
        None => Outcome::good(if disk.health.is_empty() { "No errors" } else { "Healthy" }),
        _ if speed == 0.0 => Outcome::good("No errors"),
        _ if disk.hard && windows => Outcome::caution(reading).so("That's normal for a hard disk, but slow for Windows", "An SSD would help most"),
        _ if disk.hard => Outcome::good(reading).so("That's normal for a hard disk", ""),
        _ if disk.emmc => Outcome::good(reading).so("That's normal for the built-in storage of a small PC. An SSD is faster", ""),
        _ if speed < 200.0 => Outcome::caution(reading).so("That's slow for an SSD, which usually reads 400 MB/s or more", "Test it again while nothing else is open. If it stays this slow, it may be nearly full or on a slow port"),
        _ => Outcome::good(reading).so("That's fast, as an SSD should be", ""),
    }
}

fn memory(stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Outcome {
    let found = strain::memory(Duration::from_secs(40), stop, &mut |share| tell("Testing the memory", Some(share)));
    remembered(found.bytes, found.wrong)
}

fn remembered(bytes: u64, wrong: u64) -> Outcome {
    let size = crate::files::size_text(bytes);
    match wrong {
        _ if bytes == 0 => Outcome::untested("Too little of it is free").so("", "Close other programs and test it again"),
        0 => Outcome::good(format!("No errors in {size}")).so("That's what is free right now", "If the PC still crashes, let Fix test all of it at the next start"),
        n => Outcome::bad(format!("{} in {size}", count(n as usize, "error"))).so("Memory that forgets makes Windows crash and damages files", "Take out one module, test again, and replace the one that has them"),
    }
}

fn wifi(found: radio::Wifi) -> Outcome {
    match found {
        radio::Wifi::None => Outcome::untested(NONE),
        radio::Wifi::Off { by_hand: true } => Outcome::bad("Turned off by a key or a switch").so("Windows can't turn it on again by itself", "Look for a key with an antenna or a plane on it, or a switch at the side"),
        radio::Wifi::Off { by_hand: false } => Outcome::bad("Turned off").so("", "Fix turns it on"),
        radio::Wifi::Hidden => Outcome { hidden: true, ..Outcome::untested("Networks stay hidden until Location is on").so("", "Turn it on in Windows' setting, then test again") },
        radio::Wifi::Networks(mut all) => {
            all.sort_by_key(|n| std::cmp::Reverse(n.signal));
            let more = all.iter().map(|n| format!("{:>3}%  {}{}", n.signal, if n.name.is_empty() { "Hidden network" } else { &n.name }, if n.joined { ", connected" } else { "" })).collect();
            let found = format!("{}, up to {}%", count(all.len(), "network"), all.first().map_or(0, |n| n.signal));
            match all.first().map(|n| n.signal) {
                None => Outcome::bad("Finds no networks").so("Either there are none here, or its antenna is loose", "Look with a phone whether there's a network here"),
                Some(best) if best < 25 => Outcome::caution(found).so("That's too weak to rely on", "If a phone shows a strong network here, the antenna is loose"),
                Some(best) if best < 50 => Outcome::caution(found).so("That's enough for websites, but it can be slow or drop out", "Move it closer to the router, or use a cable"),
                Some(_) => Outcome::good(found).so("That's a strong signal", ""),
            }
            .with(more)
        }
    }
}

fn cable(all: &[radio::Cable]) -> Outcome {
    const FULL: u64 = 1_000_000_000;
    const FAST: u64 = 100_000_000;
    let mut plugged: Vec<&radio::Cable> = all.iter().filter(|c| c.speed > 0).collect();
    plugged.sort_by_key(|c| std::cmp::Reverse(c.speed));
    let Some(best) = plugged.first() else {
        return if all.is_empty() { Outcome::untested(NONE) } else { Outcome::untested("Nothing is plugged in").so("", "Plug in a network cable to test it") };
    };
    // Some adapters can't do more than that.
    let small = ["fast ethernet", "pcie fe ", "10/100 "].iter().any(|n| best.name.to_lowercase().contains(n));
    let said = specs::link_speed(best.speed);
    match best.speed {
        FULL.. => Outcome::good(said).so("That's full speed", ""),
        FAST.. if small => Outcome::good(said).so("That's all this adapter can do", ""),
        FAST.. => Outcome::caution(said).so("That's enough for the internet, but most adapters manage 1 Gbit/s", "Try another cable and another port on the router"),
        _ => Outcome::bad(said).so("That's far too slow, so a wire in the cable or the socket is probably broken", "Try another cable and another port on the router"),
    }
    .with(plugged.iter().map(|c| format!("{}: {}", c.name, specs::link_speed(c.speed))).collect())
}

fn bluetooth(found: Option<Vec<String>>) -> Outcome {
    match found {
        None => Outcome::bad("Turned off").so("", "Fix turns it on"),
        Some(all) if all.is_empty() => Outcome::good("On, with nothing nearby").so("It only finds devices that wait to be paired", ""),
        Some(all) => Outcome::good(format!("Finds {}", count(all.len(), "device"))).with(all),
    }
}

/// The script ends with one word for how it went.
fn internet(lines: &[String]) -> Outcome {
    let word = lines.last().map(|l| l.trim()).unwrap_or_default();
    let more: Vec<String> = lines[..lines.len().saturating_sub(1)].iter().filter(|l| !l.is_empty()).cloned().collect();
    let takes = |who: &str| -> Option<u32> { more.iter().find(|l| l.starts_with(who))?.split("answers in ").nth(1)?.split(' ').next()?.parse().ok() };
    let (router, out) = (takes("Router"), takes("Internet"));
    match word {
        "works" if out.is_some_and(|ms| ms > 250) => {
            let near = router.is_some_and(|ms| ms > 60);
            Outcome::caution(format!("Answers slowly, in {} ms", out.unwrap_or_default())).so("Pages take long to open, and calls break up", if near { "The way to the router is slow already: move closer to it, or use a cable" } else { "The router answers fast, so it's the line behind it" })
        }
        "works" => Outcome::good("The internet works"),
        "offline" => Outcome::bad("Not connected").so("There's no cable or Wi-Fi, or the router gave this PC no address", "Connect it first. If it is connected, Fix gets a new address"),
        "page" => Outcome::caution("Another page comes up instead").so("This network wants a sign-in first", "Open the browser and sign in"),
        "proxy" => Outcome::bad("Websites don't open").so("A proxy is on, and that's probably why", "Fix turns it off"),
        "line" if router.is_some() => Outcome::bad("The internet can't be reached").so("The router answers, but nothing behind it does", "Restart the router, and look at its line"),
        "line" => Outcome::bad("The internet can't be reached").so("The router doesn't answer either", "Try another cable or another network, and restart the router"),
        "names" => Outcome::bad("Websites aren't found").so("There's a connection, but the DNS server knows no names", "If Fix doesn't help, set 1.1.1.1 as the DNS server"),
        "blocked" => Outcome::bad("Websites don't open").so("There's a connection, so a firewall or an antivirus probably blocks them", "Fix can reset the firewall. Look at the antivirus as well"),
        _ => Outcome::untested("Windows didn't answer"),
    }
    .with(more)
}

fn windows(blue: &[String], crashes: &[String], today: i64) -> Outcome {
    let recent = lately(blue, today);
    let more = blue.iter().chain(crashes).map(|l| l.trim_start().to_owned()).collect();
    // One app that crashes over and over is a problem of that app.
    let often = lately(crashes, today).into_iter().filter_map(|l| {
        let (n, what) = l.trim_start().split_once(" x  ")?;
        Some((n.parse::<usize>().ok()?, what.split(" crashed").next().unwrap_or(what).split(" stopped answering").next().unwrap_or(what)))
    }).max_by_key(|(n, _)| *n).filter(|(n, _)| *n >= 5);
    match (recent.first(), often) {
        (Some(last), _) => {
            let (means, todo) = cause(last);
            let said = format!("{} lately", count(recent.len(), "blue screen"));
            if recent.len() == 1 { Outcome::caution(said).so(format!("In the last 30 days. {means}, but a single one can be chance"), todo) } else { Outcome::bad(said).so(format!("In the last 30 days. {means}"), todo) }
        }
        (None, Some((n, app))) => Outcome::caution(format!("{app} failed {n} times lately")).so("Only this app is affected, not Windows", "Update it, or install it again"),
        _ => Outcome::good("No blue screens lately"),
    }
    .with(more)
}

/// What a blue screen usually comes from, by the name in its line.
fn cause(line: &str) -> (&'static str, &'static str) {
    let has = |names: &[&str]| names.iter().any(|n| line.contains(n));
    match () {
        _ if has(&["MEMORY_MANAGEMENT", "BAD_POOL_CALLER", "PAGE_FAULT_IN_NONPAGED_AREA"]) => ("The last one usually comes from faulty memory", "Test the memory"),
        _ if has(&["NTFS_FILE_SYSTEM", "INPAGE", "STORE_EXCEPTION", "BOOT_DEVICE", "CRITICAL_OBJECT"]) => ("The last one usually comes from the disk", "Test the disk"),
        _ if has(&["VIDEO_"]) => ("The last one usually comes from the graphics or their driver", "Install a newer graphics driver"),
        _ if has(&["WHEA", "CLOCK_WATCHDOG"]) => ("The last one usually comes from the hardware itself, or from heat", "Look at the fan, and test Slow PC"),
        _ if has(&["DRIVER_", "DPC_WATCHDOG", "IRQL_"]) => ("The last one usually comes from a driver", "Look for newer drivers"),
        _ => ("A driver, the memory or the disk is the usual reason", "Test the memory and the disk"),
    }
}

fn shutdown(all: &[String], today: i64) -> Outcome {
    // A blue screen ends a PC too, but that's listed with Windows.
    let all: Vec<String> = all.iter().filter(|l| !l.ends_with("blue screen")).cloned().collect();
    let recent = lately(&all, today);
    let said = |n: usize| format!("Went off {} lately", match n { 1 => "once".to_owned(), 2 => "twice".to_owned(), n => format!("{n} times") });
    match recent.len() {
        0 => Outcome::good("Always shut down properly lately"),
        n if recent.iter().all(|l| l.ends_with("held down")) => Outcome::caution(said(n)).so("In the last 30 days. Someone held the power button each time", "Ask whether it froze. If it did, test the disk and the memory"),
        n if n < 3 => Outcome::caution(said(n)).so("In the last 30 days. The power went away, or it froze", "Ask whether there was a power cut"),
        n => Outcome::bad(said(n)).so("In the last 30 days. That often, it's usually heat, the power supply or a loose battery", "Look at the fan and the charger, and test Slow PC"),
    }
    .with(if all.iter().any(|l| day(l).is_some()) { all } else { Vec::new() })
}

fn update(history: &[String], now: &[String], today: i64) -> Outcome {
    // One that went through later is fine.
    let failed = lately(history, today).into_iter().filter(|l| l.starts_with("Failed") && !history.iter().any(|ok| ok.starts_with("OK") && name_of(ok) == name_of(l))).count();
    let said = now.iter().find(|l| !l.is_empty()).map_or("", String::as_str);
    match said.split_once(' ') {
        Some(("error", code)) => Outcome::bad(format!("Doesn't answer, code {code}")).so("Windows gets no security updates like this", "Fix restarts and resets it"),
        _ if failed == 1 => Outcome::caution("1 update failed").so("Windows tries it again by itself", "If it's still there in a few days, Fix resets Windows Update"),
        _ if failed > 1 => Outcome::bad(format!("{failed} updates failed")).so("Windows misses security updates like this", "Fix resets Windows Update, which usually helps"),
        Some(("left", "0")) => Outcome::good("Up to date"),
        Some(("left", n)) => Outcome::good(format!("{} to install", count(n.parse().unwrap_or(0), "update"))).so("Windows installs them by itself", ""),
        _ => Outcome::untested("This PC isn't online").so("", "Connect it to the internet to test it"),
    }
    .with(history.to_vec())
}

/// The update a line is about, without its state, date and code.
fn name_of(line: &str) -> &str {
    let end = line.find(", code 0x").unwrap_or(line.len());
    let line = &line[..end];
    let bytes = line.as_bytes();
    (0..bytes.len().saturating_sub(9)).find(|i| line.get(*i..i + 10).is_some_and(|d| day(d).is_some())).map_or(line, |i| line[i + 10..].trim())
}

// ───────────────────────────────────────────────────────────── the battery

/// Its health, and for two minutes how much really goes in.
fn battery(here: &Here, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Outcome {
    let long = if cfg!(test) { Duration::from_millis(100) } else { Duration::from_secs(120) };
    let first = power::cells(here);
    let since = Instant::now();
    let mut last = first.clone();
    let mut now = power::now(&last);
    while now.as_ref().is_some_and(|n| matches!(n.state, power::State::Charging(_))) && since.elapsed() < long && !stop.load(Ordering::Relaxed) {
        let text = now.as_ref().map(power::Now::text).unwrap_or_default();
        tell(&text, Some(since.elapsed().as_secs_f32() / long.as_secs_f32()));
        thread::sleep(Duration::from_millis(if cfg!(test) { 20 } else { 1000 }));
        last = power::cells(here);
        now = power::now(&last);
    }
    charged(&first, &last, since.elapsed().as_secs_f32(), &specs::battery_health(here))
}

/// How it went between the two.
fn charged(first: &[power::Cell], last: &[power::Cell], seconds: f32, health: &[(specs::Zone, String)]) -> Outcome {
    use power::{Speed as Pace, State, watts};
    const OTHER: &str = "Try another charger. If it stays like this, the socket or the battery is worn";
    let (Some(before), Some(now)) = (power::now(first), power::now(last)) else { return Outcome::untested(NONE) };
    let mut more: Vec<String> = health.iter().map(|h| format!("Health: {}", h.1)).collect();
    let (charging, watched) = (matches!(now.state, State::Charging(_)) && matches!(before.state, State::Charging(_)), seconds >= 100.0 || cfg!(test));
    let went = power::risen(before.holds, now.holds, seconds);
    let counted = charging && watched && now.full > 0;
    if counted {
        more.push(format!("Went in: {} mWh in {seconds:.0} seconds, which is {}", now.holds.saturating_sub(before.holds), watts(went)));
    }
    // One that doesn't tell its watts shows them by how much more it holds.
    let (pace, said) = match now.state {
        State::Charging(None) if counted && now.rate == 0 && now.percent < 80 => match power::speed(went, now.full) {
            Pace::Normal => (Some(Pace::Normal), format!("Charging with about {}", watts(went))),
            slow => (Some(slow), format!("Charging slowly, with about {}", watts(went))),
        },
        State::Charging(pace) => (pace, now.text()),
        _ => (None, now.text()),
    };
    let normal = format!("A battery of this size normally charges with {} or more", watts(now.full / 4));
    let charge = match now.state {
        // The numbers of a battery that's nearly full hardly move.
        State::Charging(_) if counted && now.holds <= before.holds && now.percent < 95 => Outcome::bad("Nothing goes in").so("Windows says it's charging, but it holds no more than before", OTHER),
        State::Charging(_) if now.weak => Outcome::caution(said).so("Windows calls the charger too weak", "Use the one that came with the PC, or one with as many watts"),
        State::Charging(_) => match pace {
            Some(Pace::VerySlow) => Outcome::bad(said).so(normal, OTHER),
            Some(Pace::Slow) => Outcome::caution(said).so(normal, OTHER),
            Some(Pace::Normal) => Outcome::good(said).so("That's a normal speed for a battery of this size", ""),
            None => Outcome::good(said).so(if now.percent >= 80 { "It slows down now that it's nearly full" } else { "" }, ""),
        },
        State::Losing => Outcome::bad(said).so("The charger gives less than the PC uses", "Use a charger with more watts"),
        State::Held if now.limited() => Outcome::good(said).so(format!("It's at {}%. Many makers stop there on purpose, so the battery lasts longer", now.percent), ""),
        State::Held if now.percent > 86 => Outcome::good(said).so(format!("It's at {}%, and many PCs only start again once it's emptier", now.percent), ""),
        State::Held => Outcome::bad(said).so(format!("It stays at {}%", now.percent), OTHER),
        State::Full => Outcome::good(said),
        // Nobody knows yet whether it charges.
        State::Away => Outcome::untested("On battery").so("", "Plug in the charger to test it"),
    };
    let worn = health.iter().min_by(|a, b| a.0.partial_cmp(&b.0).unwrap()).and_then(|(zone, said)| {
        let holds = said.split(", ").nth(1).map_or_else(|| "Worn".to_owned(), |share| format!("Holds {share} of what it did when new"));
        match zone {
            specs::Zone::Bad => Some(Outcome::bad(holds).so("It's worn out, so the PC doesn't run long without the charger", "Replace the battery")),
            specs::Zone::Caution => Some(Outcome::caution(holds).so("It has aged, so the PC runs shorter without the charger", "A new battery helps if that matters")),
            specs::Zone::Good => None,
        }
    });
    match worn {
        Some(worn) if worn.verdict < charge.verdict => worn,
        _ => charge,
    }
    .with(more)
}

/// What a tired laptop would say, for the pictures.
#[cfg(feature = "dev")]
pub fn sample() -> BTreeMap<Part, Outcome> {
    let lines = |text: &str| text.lines().map(str::to_owned).collect::<Vec<_>>();
    let disk = specs::Disk { number: 0, name: "Seagate ST1000LM035".into(), bytes: 1_000_204_886_016, hard: true, emmc: false, usb: false, health: "Good, 91%".into(), zone: Some(specs::Zone::Good), failing: false };
    let reads = strain::Reads { speed: 92e6, longest: Duration::from_millis(40), failed: 0 };
    let cell = |holds: u32| power::Cell { plugged: true, charging: true, new: 41_000, full: 33_400, holds, rate: 6_400, ..power::Cell::default() };
    let slow = slow::Found { heat: Some(strain::Kept::Speed(98)), disk: Some((disk.clone(), 92.0)), memory: (4 << 30, 1 << 30), space: (930 << 30, 412 << 30), startup: 11 };
    let network = |name: &str, signal: u32, joined: bool| radio::Network { name: name.into(), signal, joined };
    [
        (Internet, internet(&lines("Connection  Wi-Fi, Intel Wi-Fi 6 AX201\nRouter      192.168.0.1 answers in 2 ms\nInternet    1.1.1.1 answers in 31 ms\nDNS         192.168.0.1 finds websites\nworks"))),
        (Wifi, wifi(radio::Wifi::Networks(vec![network("Shop", 41, true), network("Upstairs", 22, false)]))),
        (Cable, Outcome::untested(NO_DRIVER).so("Windows has no driver for it, so it can't be used", "Get one under Drivers")),
        (Bluetooth, bluetooth(None)),
        (Battery, charged(&[cell(14_100)], &[cell(14_310)], 120.0, &[(specs::Zone::Good, "Good, 81%".into())])),
        (Disk, judged(&[(&disk, Some(reads), true)], &[], today())),
        (Memory, remembered(2_600 << 20, 0)),
        (Windows, windows(&lines("20-12-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT\n18-12-2026 9:12 AM  0x0000001a  MEMORY_MANAGEMENT"), &[], logs::day("2026-12-26").unwrap_or_default())),
        (Speed, slow::judge(&slow)),
    ]
    .into()
}

// ───────────────────────────────────────────────────────────── the report

/// Everything that's known about a PC, for a message or the drive.
pub fn report(pc: &str, when: &str, all: &BTreeMap<Part, Outcome>) -> String {
    let mut out = format!("{pc}, {when}\n");
    for verdict in [Verdict::Bad, Verdict::Caution, Verdict::Good, Verdict::Untested] {
        let mut lines = Vec::new();
        for part in ALL {
            let none = Outcome::default();
            let one = all.get(&part).unwrap_or(&none);
            if one.verdict != verdict {
                continue;
            }
            let fixed = one.fixed.map(|step| format!("fixed by \"{step}\"")).unwrap_or_default();
            let said = [fixed, one.said.clone(), one.advice().trim_end_matches('.').to_owned()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
            lines.push(if said.is_empty() { part.name().to_owned() } else { format!("{}: {said}", part.name()) });
        }
        if !lines.is_empty() {
            out += &format!("\n{}\n{}\n", verdict.name(), lines.iter().map(|l| format!("  {l}")).collect::<Vec<_>>().join("\n"));
        }
    }
    out.replace('\n', "\r\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::power::Cell;

    fn lines(text: &str) -> Vec<String> {
        text.lines().map(str::to_owned).collect()
    }

    const TODAY: &str = "2026-12-26";

    #[test]
    fn every_part_is_listed_once() {
        let mut all = ORDER.to_vec();
        let mut listed = ALL.to_vec();
        all.sort();
        listed.sort();
        assert_eq!(all, listed);
        all.dedup();
        assert_eq!(all.len(), 12);
    }

    #[test]
    fn finds_the_day_in_a_line() {
        let today = logs::day(TODAY).unwrap();
        assert_eq!(day("  3 x  bad sector, KINGSTON, last on 20-12-2026 4:05 PM"), logs::day("2026-12-20"));
        assert_eq!((day("No blue screens on record"), day("12-2026-12-x")), (None, None));
        let all = lines("20-12-2026 4:05 PM  0x0000001a\n20-10-2026 4:05 PM  0x0000001a\n27-12-2026 4:05 PM  later");
        assert_eq!(lately(&all, today).len(), 1);
    }

    /// Each of them says how bad it is, what that means and what to do, and none of it twice.
    fn explains(one: &Outcome) {
        for text in [&one.said, &one.means, &one.todo] {
            assert!(!text.ends_with('.') && text.trim() == text, "{one:?}");
        }
        assert!(!one.verdict.wrong() || !one.advice().is_empty(), "{one:?}");
        assert!(one.verdict != Verdict::Bad || !one.todo.is_empty(), "{one:?}");
        assert!(one.said.chars().count() <= 48, "too long for a list: {}", one.said);
    }

    #[test]
    fn reads_the_history() {
        let today = logs::day(TODAY).unwrap();
        let blue = lines("20-12-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT\n20-10-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT");
        let one = windows(&blue, &lines("   3 x  chrome.exe crashed, last on 22-12-2026 1:00 PM"), today);
        assert_eq!((one.verdict, one.said.as_str(), one.more.len(), one.todo.as_str()), (Verdict::Caution, "1 blue screen lately", 3, "Test the memory"));
        let two = lines("22-12-2026 4:05 PM  0x00000133  DPC_WATCHDOG_VIOLATION\n20-12-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT");
        let two = windows(&two, &[], today);
        assert!(two.verdict == Verdict::Bad && two.means.contains("a driver"));
        assert_eq!(windows(&lines("No blue screens on record"), &[], today).verdict, Verdict::Good);
        let app = windows(&[], &lines("  12 x  chrome.exe crashed, last on 22-12-2026 1:00 PM"), today);
        assert_eq!((app.verdict, app.said.as_str()), (Verdict::Caution, "chrome.exe failed 12 times lately"));

        let off = lines("When it was started again after that:\n24-12-2026 9:00 AM  power lost, or it froze\n23-12-2026 9:00 AM  blue screen\n22-12-2026 9:00 AM  power button held down");
        let off = shutdown(&off, today);
        assert_eq!((off.verdict, off.said.as_str(), off.more.len()), (Verdict::Caution, "Went off twice lately", 3));
        assert!(shutdown(&lines("No sudden shutdowns on record"), today).more.is_empty());

        let history = lines("OK      24-12-2026  Update A (KB1)\nFailed  23-12-2026  Update A (KB1), code 0x80240016\nFailed  22-12-2026  Update B (KB2), code 0x80070643");
        let failed = update(&history, &lines("left 0"), today);
        assert_eq!((failed.verdict, failed.said.as_str()), (Verdict::Caution, "1 update failed"), "the other one went through later");
        assert_eq!(update(&history[..2], &lines("left 0"), today).said, "Up to date");
        let silent = update(&[], &lines("error 0x80070422"), today);
        assert_eq!((update(&[], &lines("left 3"), today).said, silent.verdict, update(&[], &[], today).verdict), ("3 updates to install".into(), Verdict::Bad, Verdict::Untested));
        [one, two, app, off, failed, silent].iter().for_each(explains);
    }

    #[test]
    fn reads_the_answers_about_the_network() {
        let good = internet(&lines("Connection  Ethernet\nRouter      192.168.0.1 answers in 1 ms\nInternet    1.1.1.1 answers in 12 ms\n\nworks"));
        assert_eq!((good.verdict, good.more.len(), good.short().as_str()), (Verdict::Good, 3, "The internet works"));
        let slow = internet(&lines("Router      192.168.0.1 answers in 1 ms\nInternet    1.1.1.1 answers in 640 ms\nworks"));
        assert!(slow.verdict == Verdict::Caution && slow.said == "Answers slowly, in 640 ms" && slow.todo.contains("line behind it"));
        let line = internet(&lines("Router      192.168.0.1 answers in 1 ms\nInternet    no answer\nline"));
        assert!(line.verdict == Verdict::Bad && line.means.starts_with("The router answers"));
        for word in ["offline", "page", "proxy", "line", "names", "blocked"] {
            let one = internet(&lines(word));
            assert!(one.verdict.wrong(), "{word}");
            explains(&one);
        }
        assert_eq!(internet(&[]).verdict, Verdict::Untested);
        let network = |name: &str, signal: u32| radio::Network { name: name.into(), signal, joined: false };
        let strength = |signal: u32| wifi(radio::Wifi::Networks(vec![network("Shop", signal), network("", 5)]));
        assert_eq!([80, 40, 14].map(|s| strength(s).verdict), [Verdict::Good, Verdict::Caution, Verdict::Caution]);
        assert_eq!((strength(80).said.as_str(), wifi(radio::Wifi::Networks(Vec::new())).verdict), ("2 networks, up to 80%", Verdict::Bad));
        let hidden = wifi(radio::Wifi::Hidden);
        assert!(hidden.hidden && hidden.verdict == Verdict::Untested);
        assert_eq!([wifi(radio::Wifi::None).said, wifi(radio::Wifi::Off { by_hand: false }).said], ["This PC has none", "Turned off"]);
        let speed = |name: &str, speed: u64| cable(&[radio::Cable { name: name.into(), speed }]);
        assert_eq!((speed("Intel I219", 1_000_000_000).verdict, speed("Intel I219", 100_000_000).verdict, speed("Realtek PCIe FE Family", 100_000_000).verdict, speed("Intel I219", 10_000_000).verdict), (Verdict::Good, Verdict::Caution, Verdict::Good, Verdict::Bad));
        assert_eq!((cable(&[]).said, speed("Intel I219", 0).verdict), ("This PC has none".into(), Verdict::Untested));
        [slow, line, strength(40), strength(14), speed("Intel I219", 100_000_000)].iter().for_each(explains);
    }

    #[test]
    fn judges_a_disk() {
        let today = logs::day(TODAY).unwrap();
        let disk = |hard: bool, failing: bool| specs::Disk { number: 0, name: "WDC".into(), bytes: 1 << 39, hard, emmc: false, usb: false, health: "Good, 97%".into(), zone: Some(specs::Zone::Good), failing };
        let reads = |speed: f32, failed: u32| strain::Reads { speed: speed * 1e6, longest: Duration::from_millis(20), failed };
        let one = |hard: bool, failing: bool, speed: f32, failed: u32| judged(&[(&disk(hard, failing), Some(reads(speed, failed)), true)], &[], today);
        let fast = one(false, false, 512.0, 0);
        assert_eq!((fast.headline().as_str(), fast.more), ("Good. Reads 512 MB/s", vec!["WDC: Good, 97%".to_owned()]));
        let hard = one(true, false, 92.0, 0);
        assert_eq!((hard.headline().as_str(), hard.advice().as_str()), ("Caution. Reads 92 MB/s", "That's normal for a hard disk, but slow for Windows. An SSD would help most."));
        let slow = one(false, false, 45.0, 0);
        assert_eq!((slow.verdict, slow.means.as_str()), (Verdict::Bad, "Every healthy disk of this kind reads 100 MB/s or more"));
        let holes = one(true, false, 90.0, 3);
        assert_eq!((holes.verdict, holes.said.as_str(), holes.todo.as_str()), (Verdict::Bad, "3 places can't be read", "Copy its files now, then replace it"));
        assert_eq!(one(true, true, 90.0, 0).said, "Failing");
        // One without Windows may be a hard disk.
        let store = disk(true, false);
        assert_eq!(judged(&[(&store, Some(reads(150.0, 0)), false)], &[], today).verdict, Verdict::Good);
        // Of several, the worst is named.
        let (first, second) = (disk(false, false), specs::Disk { name: "Seagate".into(), ..disk(true, true) });
        let both = judged(&[(&first, Some(reads(512.0, 0)), true), (&second, None, false)], &[], today);
        assert_eq!((both.verdict, both.said.as_str(), both.more.len()), (Verdict::Bad, "Seagate: Failing", 2));
        // Windows' own log counts, but not what it says about a flash drive.
        let noted = |line: &str| judged(&[(&first, Some(reads(512.0, 0)), true)], &lines(line), today).verdict;
        assert_eq!((noted("  3 x  bad sector, WDC, last on 20-12-2026 4:05 PM"), noted("  3 x  bad sector, WDC, last on 20-10-2026 4:05 PM"), noted("No disk errors on record")), (Verdict::Caution, Verdict::Good, Verdict::Good));
        [hard, slow, holes, both].iter().for_each(explains);
    }

    #[test]
    fn judges_the_memory() {
        assert_eq!((remembered(3 << 30, 0).verdict, remembered(3 << 30, 7).said.as_str(), remembered(0, 0).verdict), (Verdict::Good, "7 errors in 3.0 GB", Verdict::Untested));
        explains(&remembered(3 << 30, 7));
    }

    #[test]
    fn watches_what_goes_into_a_battery() {
        let cell = |holds: u32, rate: u32| vec![Cell { plugged: true, charging: true, new: 41_000, full: 40_000, holds, rate, ..Cell::default() }];
        let said = |a: Vec<Cell>, b: Vec<Cell>| charged(&a, &b, 120.0, &[(specs::Zone::Good, "Good, 97%".into())]);
        let good = said(cell(20_000, 20_000), cell(20_660, 20_000));
        assert_eq!((good.verdict, good.said.as_str(), good.more[1].as_str()), (Verdict::Good, "Charging with 20 W", "Went in: 660 mWh in 120 seconds, which is 19.8 W"));
        let nothing = said(cell(20_000, 20_000), cell(20_000, 20_000));
        assert_eq!((nothing.verdict, nothing.said.as_str()), (Verdict::Bad, "Nothing goes in"));
        let slow = said(cell(20_000, 0), cell(20_100, 0));
        assert_eq!((slow.said.as_str(), slow.verdict.wrong()), ("Charging slowly, with about 3 W", true), "one that doesn't tell its watts");
        assert!(slow.means.contains("10 W or more"), "{slow:?}");
        assert_eq!(said(cell(20_000, 0), cell(20_500, 0)).verdict, Verdict::Good);
        assert_eq!(said(cell(39_000, 900), cell(39_000, 900)).verdict, Verdict::Good, "nearly full");
        let away = vec![Cell { plugged: false, charging: false, draining: true, ..cell(20_000, 8_000).remove(0) }];
        assert_eq!(charged(&away, &away, 0.0, &[]).verdict, Verdict::Untested);
        let worn = charged(&away, &away, 0.0, &[(specs::Zone::Bad, "Bad, 31%".into())]);
        assert_eq!((worn.verdict, worn.said.as_str(), worn.todo.as_str()), (Verdict::Bad, "Holds 31% of what it did when new", "Replace the battery"));
        [nothing, slow, worn].iter().for_each(explains);
    }

    #[test]
    fn knows_which_device_is_what() {
        let device = |id: &str, class: &str, said: &str| Device { id: id.into(), class: class.into(), said: said.into(), inf: "x.inf".into(), ..Device::default() };
        let wifi = device("PCI\\VEN_8086&DEV_A0F0\\3", "Net", "Intel(R) Wi-Fi 6 AX201");
        let cable = device("PCI\\VEN_10EC&DEV_8168\\3", "Net", "Realtek PCIe GbE Family Controller");
        assert!(Wifi.owns(&wifi) && !Cable.owns(&wifi) && Cable.owns(&cable) && !Wifi.owns(&cable) && Internet.owns(&wifi) && Internet.owns(&cable));
        assert!(!Cable.owns(&device("ROOT\\VMWARE\\0", "Net", "VMware")) && !Bluetooth.owns(&device("BTHENUM\\DEV_1\\7", "Bluetooth", "Headset")));
        let bare = crate::devices::tests::bare("PCI\\VEN_8086&DEV_A0F0", &["PCI\\VEN_8086&DEV_A0F0&CC_0280"], "Network Controller");
        assert!(Wifi.owns(&bare) && Drivers.owns(&bare) && !Cable.owns(&bare));
    }

    #[test]
    fn every_script_it_asks_for_is_there() {
        for name in ["Internet check", "Recent blue screens", "Recent app crashes", "Recent updates", "Look for updates", "Sudden shutdowns", "Disk errors", "Startup options"] {
            assert!(!Script::named(name).script.trim().is_empty());
        }
    }

    #[test]
    fn reports_by_how_it_went() {
        let all = BTreeMap::from([
            (Bluetooth, Outcome { fixed: Some("Turn on Bluetooth"), ..Outcome::good("Finds 2 devices") }),
            (Internet, Outcome::bad("Not connected").so("There's no cable or Wi-Fi", "Connect it first")),
            (Battery, Outcome::untested(NONE)),
            (Disk, Outcome::good("Healthy")),
        ]);
        let text = report("PC-1", "26-12-2026 2:05 PM", &all).replace("\r\n", "\n");
        assert!(text.starts_with("PC-1, 26-12-2026 2:05 PM\n\nBad\n  Internet: Not connected. There's no cable or Wi-Fi. Connect it first\n\nGood\n  Bluetooth: fixed by \"Turn on Bluetooth\". Finds 2 devices\n  Disk: Healthy\n\nNot tested\n  Drivers\n"), "{text}");
        assert!(text.contains("\n  Battery and charging: This PC has none\n") && all[&Bluetooth].short() == "Fixed: turn on bluetooth");
        assert_eq!(crate::logs::count(&text), crate::logs::Count::default(), "it isn't about installs");
    }

    #[cfg(feature = "dev")]
    #[test]
    fn the_samples_explain_themselves() {
        sample().values().for_each(explains);
    }
}
