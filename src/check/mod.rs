//! Diagnostics: the parts of a PC, how each is tested, and what became of it.
//!
//! Nothing of this runs or loads before someone opens it. The tests here only look. What changes
//! something is in `fix`.

pub mod camera;
pub mod fix;
pub mod pad;
pub mod plug;
#[cfg(feature = "dev")]
pub mod pretend;
pub mod radio;
pub mod sound;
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
    Keyboard,
    Touchpad,
    Mouse,
    Screen,
    Sound,
    Microphone,
    Camera,
    Usb,
    Hdmi,
    Jack,
    Card,
}

use Part::*;

/// Those that run by themselves, in the order they do. The load test has to have the PC for itself.
pub const ALONE: [Part; 12] = [Drivers, Cable, Wifi, Bluetooth, Internet, Windows, Update, Shutdown, Disk, Memory, Battery, Speed];
/// Those that need someone to look, listen or press.
pub const TOGETHER: [Part; 11] = [Keyboard, Touchpad, Mouse, Screen, Sound, Microphone, Camera, Usb, Hdmi, Jack, Card];
/// All of them, the way they're listed.
pub const ALL: [Part; 23] = [Drivers, Internet, Wifi, Cable, Bluetooth, Sound, Microphone, Camera, Screen, Hdmi, Keyboard, Touchpad, Mouse, Usb, Jack, Card, Battery, Disk, Memory, Windows, Update, Speed, Shutdown];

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
            Keyboard => "Keyboard",
            Touchpad => "Touchpad",
            Mouse => "Mouse",
            Screen => "Screen",
            Sound => "Sound",
            Microphone => "Microphone",
            Camera => "Camera",
            Usb => "USB",
            Hdmi => "HDMI",
            Jack => "Headphone jack",
            Card => "Card reader",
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
            Keyboard => Glyph::Keyboard,
            Touchpad => Glyph::Touchpad,
            Mouse => Glyph::Mouse,
            Screen => Glyph::Screen,
            Sound => Glyph::Speaker,
            Microphone => Glyph::Microphone,
            Camera => Glyph::Camera,
            Usb => Glyph::Usb,
            Hdmi => Glyph::Hdmi,
            Jack => Glyph::Headphones,
            Card => Glyph::MemoryCard,
        }
    }

    /// Runs without anyone's help.
    pub fn alone(self) -> bool {
        ALONE.contains(&self)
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
            Keyboard => class(&["Keyboard"]),
            Touchpad => has("PNP0C50") || class(&["Mouse"]) && id.starts_with("ACPI\\") || named(&["Touchpad or touch screen"]),
            Mouse => class(&["Mouse"]) && !id.starts_with("ACPI\\"),
            Screen | Hdmi => class(&["Display"]) || named(&["Graphics"]),
            Sound | Microphone | Jack => class(&["MEDIA"]) || named(&["Sound", "Multimedia device"]),
            Camera => class(&["Camera", "Image"]) || named(&["Camera"]),
            Usb => class(&["USB"]) && id.starts_with("PCI\\") || named(&["USB controller"]),
            Card => class(&["SDHost", "MTD"]) || named(&["Card reader"]),
            Memory | Windows | Update | Shutdown | Speed => false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Problem,
    Works,
    #[default]
    Untested,
}

impl Verdict {
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Problem => "Problem",
            Verdict::Works => "Works",
            Verdict::Untested => "Not tested",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub verdict: Verdict,
    /// In one line. Empty when there's nothing to add.
    pub said: String,
    /// Everything it found, line by line.
    pub more: Vec<String>,
    /// The step that helped.
    pub fixed: Option<&'static str>,
    /// Windows keeps the networks to itself until Location is on.
    pub hidden: bool,
}

impl Outcome {
    pub fn works(said: impl Into<String>) -> Outcome {
        Outcome { verdict: Verdict::Works, said: said.into(), ..Outcome::default() }
    }

    pub fn problem(said: impl Into<String>) -> Outcome {
        Outcome { verdict: Verdict::Problem, said: said.into(), ..Outcome::default() }
    }

    pub fn untested(said: impl Into<String>) -> Outcome {
        Outcome { said: said.into(), ..Outcome::default() }
    }

    fn with(self, more: Vec<String>) -> Outcome {
        Outcome { more, ..self }
    }

    /// For a list: the first sentence of what was found, or what fixed it.
    pub fn short(&self) -> String {
        match self.fixed {
            Some(step) => format!("Fixed: {}", step.to_lowercase()),
            None if self.said.is_empty() => self.verdict.name().to_owned(),
            None => self.said.split(". ").next().unwrap_or_default().trim_end_matches('.').to_owned(),
        }
    }
}

// ───────────────────────────────────────────────────────────── whether a part is there

const NONE: &str = "This PC has none";
pub const NO_DRIVER: &str = "No driver";

/// Why a part can't be tested, if it can't: this PC has none, or there's no driver for it yet.
pub fn absent(part: Part, here: &Here) -> Option<Outcome> {
    if matches!(part, Drivers | Disk | Memory | Internet | Windows | Update | Shutdown | Speed | Keyboard | Mouse | Hdmi | Usb) {
        return None;
    }
    if part == Battery {
        return power::cells(here).is_empty().then(|| Outcome::untested(NONE));
    }
    let own = |gone: bool| here.devices(gone).into_iter().filter(|d| part.owns(d)).collect::<Vec<_>>();
    let there = own(false);
    // Only one with a battery can have a touchpad. A desktop can have a socket for an old mouse that
    // looks the same.
    let there = if part == Touchpad && power::cells(here).is_empty() { there.into_iter().filter(|d| !d.class.eq_ignore_ascii_case("Mouse")).collect() } else { there };
    let works = |d: &Device| !matches!(d.fault(), Some(Fault::NoDriver | Fault::Driver));
    if there.iter().any(works) {
        return None;
    }
    if !there.is_empty() {
        // The screen itself still shows something then.
        return (part != Screen).then(|| Outcome::untested(NO_DRIVER));
    }
    Some(match part {
        Screen => return None,
        // They leave the PC while they're turned off.
        Bluetooth | Camera if !own(true).is_empty() => Outcome::problem("Turned off"),
        // A camera or a reader without a driver often only says that it's on USB.
        Camera | Card | Touchpad | Bluetooth if here.devices(false).iter().any(|d| d.fault() == Some(Fault::NoDriver) && d.name() == crate::devices::UNKNOWN) => Outcome::untested("None found, but a device without a driver may be it"),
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

/// Tests a part that needs nobody. Tells what it's doing, and how far it is where that's known.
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
        Speed => Ok(speed(stop, tell)),
        _ => Ok(Outcome::default()),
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
        0 => Outcome::works("Every device has a working driver"),
        n => Outcome::problem(format!("{} work", if n == 1 { "1 device doesn't".to_owned() } else { format!("{n} devices don't") })).with(bad),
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

fn disks(work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> io::Result<Outcome> {
    let all: Vec<specs::Disk> = specs::disks(work, stop)?.into_iter().filter(|d| !d.usb).collect();
    let system = std::env::var("SystemDrive").ok().and_then(|d| plug::number(Path::new(&(d + "\\"))));
    let (mut more, mut wrong) = (Vec::new(), Vec::new());
    for (i, one) in all.iter().enumerate() {
        tell("Reading the disk", Some(i as f32 / all.len() as f32));
        let reads = strain::disk(one.number, one.bytes, system == Some(one.number), stop, &mut |share| tell("Reading the disk", Some((i as f32 + share) / all.len() as f32)));
        let (line, bad) = judged(one, reads.as_ref().ok());
        more.push(line);
        wrong.extend(bad);
    }
    // Errors in Windows' own records can be old, or about a drive that was only plugged in.
    if let Ok(errors) = ask(&["Disk errors"], work, stop) {
        more.extend(errors.into_iter().flatten().map(|l| l.trim().to_owned()).filter(|l| !l.is_empty()));
    }
    Ok(match (wrong.first(), all.len()) {
        (Some(bad), _) => Outcome::problem(bad),
        (_, 0) => Outcome::untested("Windows doesn't tell about any"),
        (_, 1) => Outcome::works(more.first().map(|l| l.split(": ").nth(1).unwrap_or(l).to_owned()).unwrap_or_default()),
        (_, n) => Outcome::works(format!("All {n} are fine")),
    }
    .with(more))
}

/// What to say about a disk, and what's wrong with it.
fn judged(disk: &specs::Disk, reads: Option<&strain::Reads>) -> (String, Option<String>) {
    let megabytes = |r: &strain::Reads| r.speed / 1e6;
    let speed = reads.filter(|r| r.speed > 0.0).map(|r| format!("reads {:.0} MB/s", megabytes(r)));
    let line = format!("{}: {}", disk.name, [Some(disk.health.clone()).filter(|h| !h.is_empty()), speed].into_iter().flatten().collect::<Vec<_>>().join(", "));
    let bad = match reads {
        _ if disk.failing => Some("Failing. Copy its files now".to_owned()),
        Some(r) if r.failed > 0 => Some(format!("{} can't be read. Copy its files now", count(r.failed as usize, "place"))),
        Some(r) if r.speed > 0.0 && megabytes(r) < least(disk) => Some(format!("Reads only {:.0} MB/s", megabytes(r))),
        Some(r) if r.longest > Duration::from_secs(3) => Some(format!("Stops for {} seconds while reading", r.longest.as_secs())),
        _ => None,
    };
    (line, bad)
}

fn memory(stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Outcome {
    let found = strain::memory(Duration::from_secs(40), stop, &mut |share| tell("Testing the memory", Some(share)));
    let size = crate::files::size_text(found.bytes);
    match found.wrong {
        _ if found.bytes == 0 => Outcome::untested("Too little of it is free"),
        0 => Outcome::works(format!("No errors in {size}")).with(vec!["This only tests what's free right now. The test at the next start takes all of it.".into()]),
        n => Outcome::problem(format!("{} in {size}. A module is probably faulty", count(n as usize, "error"))),
    }
}

fn wifi(found: radio::Wifi) -> Outcome {
    match found {
        radio::Wifi::None => Outcome::untested(NONE),
        radio::Wifi::Off { by_hand: true } => Outcome::problem("Turned off by a key or a switch on this PC"),
        radio::Wifi::Off { by_hand: false } => Outcome::problem("Turned off"),
        radio::Wifi::Hidden => Outcome { hidden: true, ..Outcome::untested("Networks stay hidden until Location is on") },
        radio::Wifi::Networks(mut all) => {
            all.sort_by_key(|n| std::cmp::Reverse(n.signal));
            let more = all.iter().map(|n| format!("{:>3}%  {}{}", n.signal, if n.name.is_empty() { "Hidden network" } else { &n.name }, if n.joined { ", connected" } else { "" })).collect();
            match all.first().map(|n| n.signal) {
                None => Outcome::problem("Finds no networks"),
                Some(best) if best < 25 => Outcome::problem(format!("Only weak signals, up to {best}%. The antenna may be loose")),
                Some(best) => Outcome::works(format!("{}, up to {best}%", count(all.len(), "network"))),
            }
            .with(more)
        }
    }
}

fn cable(all: &[radio::Cable]) -> Outcome {
    let plugged: Vec<&radio::Cable> = all.iter().filter(|c| c.speed > 0).collect();
    match plugged.first() {
        None if all.is_empty() => Outcome::untested(NONE),
        None => Outcome::untested("Nothing is plugged in"),
        Some(best) => Outcome::works(specs::link_speed(best.speed)).with(plugged.iter().map(|c| format!("{}: {}", c.name, specs::link_speed(c.speed))).collect()),
    }
}

fn bluetooth(found: Option<Vec<String>>) -> Outcome {
    match found {
        None => Outcome::problem("Turned off"),
        Some(all) if all.is_empty() => Outcome::works("On, with nothing nearby"),
        Some(all) => Outcome::works(format!("Finds {}", count(all.len(), "device"))).with(all),
    }
}

fn internet(lines: &[String]) -> Outcome {
    let said = lines.last().cloned().unwrap_or_default();
    let more = lines[..lines.len().saturating_sub(1)].iter().filter(|l| !l.is_empty()).cloned().collect();
    if said == "The internet works" { Outcome::works("").with(more) } else { Outcome::problem(said).with(more) }
}

fn windows(blue: &[String], crashes: &[String], today: i64) -> Outcome {
    let recent = lately(blue, today).len();
    let more = blue.iter().chain(crashes).map(|l| l.trim_start().to_owned()).collect();
    if recent > 0 { Outcome::problem(format!("{} in the last 30 days", count(recent, "blue screen"))) } else { Outcome::works("No blue screens lately") }.with(more)
}

fn shutdown(all: &[String], today: i64) -> Outcome {
    // A blue screen ends a PC too, but that's listed with Windows.
    let all: Vec<String> = all.iter().filter(|l| !l.ends_with("blue screen")).cloned().collect();
    match lately(&all, today).len() {
        0 => Outcome::works("Always shut down properly lately"),
        n => Outcome::problem(format!("Went off {} in the last 30 days", if n == 1 { "once".to_owned() } else { format!("{n} times") })),
    }
    .with(if all.iter().any(|l| day(l).is_some()) { all } else { Vec::new() })
}

fn update(history: &[String], now: &[String], today: i64) -> Outcome {
    // One that went through later is fine.
    let failed = lately(history, today).into_iter().filter(|l| l.starts_with("Failed") && !history.iter().any(|ok| ok.starts_with("OK") && name_of(ok) == name_of(l))).count();
    let said = now.iter().find(|l| !l.is_empty()).map_or("", String::as_str);
    let more = history.to_vec();
    match said.split_once(' ') {
        Some(("error", code)) => Outcome::problem(format!("Doesn't answer, code {code}")),
        _ if failed > 0 => Outcome::problem(format!("{} failed", count(failed, "update"))),
        Some(("left", "0")) => Outcome::works("Up to date"),
        Some(("left", n)) => Outcome::works(format!("{} to install", count(n.parse().unwrap_or(0), "update"))),
        _ => Outcome::untested("This PC isn't online"),
    }
    .with(more)
}

/// The update a line is about, without its state, date and code.
fn name_of(line: &str) -> &str {
    let end = line.find(", code 0x").unwrap_or(line.len());
    let line = &line[..end];
    let bytes = line.as_bytes();
    (0..bytes.len().saturating_sub(9)).find(|i| line.get(*i..i + 10).is_some_and(|d| day(d).is_some())).map_or(line, |i| line[i + 10..].trim())
}

fn speed(stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Outcome {
    const SECONDS: usize = 120;
    let all = strain::load(SECONDS, stop, &mut |second, speed| {
        let now = speed.map_or(String::new(), |s| format!(", at {s:.0}% of its speed"));
        tell(&format!("Every core is busy{now}"), Some(second as f32 / SECONDS as f32));
    });
    match strain::judge(&all) {
        None => Outcome::untested("Cancelled"),
        Some(strain::Kept::Speed(_)) => Outcome::works("Keeps its speed for 2 minutes"),
        Some(strain::Kept::Slowed(to, after)) => Outcome::problem(format!("Slows down to {to}% after {after} seconds. It probably gets too hot: look at the fan, the dust and the paste")),
    }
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
    use power::State;
    let (Some(before), Some(now)) = (power::now(first), power::now(last)) else { return Outcome::untested(NONE) };
    let worn = health.iter().find(|h| h.0 == specs::Zone::Bad);
    let mut more: Vec<String> = health.iter().map(|h| format!("Health: {}", h.1)).collect();
    let (charging, watched) = (matches!(now.state, State::Charging(_)) && matches!(before.state, State::Charging(_)), seconds >= 100.0 || cfg!(test));
    let went = power::risen(before.holds, now.holds, seconds);
    if charging && watched && now.full > 0 {
        more.push(format!("Went in: {} mWh in {seconds:.0} seconds, which is {}", now.holds.saturating_sub(before.holds), power::watts(went)));
    }
    let said = [now.text(), now.note().to_owned()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
    match now.state {
        // The numbers of a battery that's nearly full hardly move.
        State::Charging(_) if charging && watched && now.full > 0 && now.holds <= before.holds && now.percent < 95 => Outcome::problem("Windows says it's charging, but nothing goes in"),
        // One that doesn't tell its watts shows them by how much more it holds.
        State::Charging(None) if charging && watched && now.full > 0 && now.rate == 0 && now.percent < 80 => match power::speed(went, now.full) {
            power::Speed::Normal => Outcome::works(format!("Charging with about {}", power::watts(went))),
            _ => Outcome::problem(format!("Charging slowly, with about {}", power::watts(went))),
        },
        _ if now.bad() => Outcome::problem(said),
        _ if worn.is_some() => Outcome::problem(format!("Worn out: {}", worn.map(|w| w.1.as_str()).unwrap_or_default())),
        // Nobody knows yet whether it charges.
        State::Away => Outcome::untested("Plug in the charger to test it"),
        _ => Outcome::works(said),
    }
    .with(more)
}

/// Whether there's power right now, for someone who wiggles the plug.
pub fn plugged(here: &Here) -> bool {
    #[cfg(feature = "dev")]
    if here.0.is_some() {
        return pretend::plugged();
    }
    power::line(here).0
}

/// Makes the screen darker and brighter for a moment. False if Windows can't.
#[cfg(not(feature = "dev"))]
pub fn bright(work: &Path, stop: &AtomicBool) -> io::Result<bool> {
    shell::run(&Script::named("Change the brightness").script, work, stop).map(|out| out.code == 0)
}

// ───────────────────────────────────────────────────────────── the report

/// Everything that's known about a PC, for a message or the drive.
pub fn report(pc: &str, when: &str, all: &BTreeMap<Part, Outcome>) -> String {
    let mut out = format!("{pc}, {when}\n");
    for verdict in [Verdict::Problem, Verdict::Works, Verdict::Untested] {
        let mut lines = Vec::new();
        for part in ALL {
            let none = Outcome::default();
            let one = all.get(&part).unwrap_or(&none);
            if one.verdict != verdict {
                continue;
            }
            let fixed = one.fixed.map(|step| format!("fixed by \"{step}\"")).unwrap_or_default();
            let said = [fixed, one.said.clone()].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(". ");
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
        let mut all: Vec<Part> = ALONE.iter().chain(&TOGETHER).copied().collect();
        let mut listed = ALL.to_vec();
        all.sort();
        listed.sort();
        assert_eq!(all, listed);
        all.dedup();
        assert_eq!(all.len(), 23);
    }

    #[test]
    fn finds_the_day_in_a_line() {
        let today = logs::day(TODAY).unwrap();
        assert_eq!(day("  3 x  bad sector, KINGSTON, last on 20-12-2026 4:05 PM"), logs::day("2026-12-20"));
        assert_eq!((day("No blue screens on record"), day("12-2026-12-x")), (None, None));
        let all = lines("20-12-2026 4:05 PM  0x0000001a\n20-10-2026 4:05 PM  0x0000001a\n27-12-2026 4:05 PM  later");
        assert_eq!(lately(&all, today).len(), 1);
    }

    #[test]
    fn reads_the_history() {
        let today = logs::day(TODAY).unwrap();
        let blue = lines("20-12-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT\n20-10-2026 4:05 PM  0x0000001a  MEMORY_MANAGEMENT");
        let bad = windows(&blue, &lines("   3 x  chrome.exe crashed, last on 22-12-2026 1:00 PM"), today);
        assert_eq!((bad.verdict, bad.said.as_str(), bad.more.len()), (Verdict::Problem, "1 blue screen in the last 30 days", 3));
        assert_eq!(windows(&lines("No blue screens on record"), &[], today).verdict, Verdict::Works);

        let off = lines("When it was started again after that:\n24-12-2026 9:00 AM  power lost, or it froze\n23-12-2026 9:00 AM  blue screen\n22-12-2026 9:00 AM  power button held down");
        let off = shutdown(&off, today);
        assert_eq!((off.said.as_str(), off.more.len()), ("Went off 2 times in the last 30 days", 3));
        assert!(shutdown(&lines("No sudden shutdowns on record"), today).more.is_empty());

        let history = lines("OK      24-12-2026  Update A (KB1)\nFailed  23-12-2026  Update A (KB1), code 0x80240016\nFailed  22-12-2026  Update B (KB2), code 0x80070643");
        assert_eq!(update(&history, &lines("left 0"), today).said, "1 update failed", "the other one went through later");
        assert_eq!(update(&history[..2], &lines("left 0"), today).said, "Up to date");
        assert_eq!((update(&[], &lines("left 3"), today).said, update(&[], &lines("error 0x80070422"), today).verdict, update(&[], &[], today).verdict), ("3 updates to install".into(), Verdict::Problem, Verdict::Untested));
    }

    #[test]
    fn reads_the_answers_about_the_network() {
        let good = internet(&lines("Connection  Ethernet\nRouter      192.168.0.1 answers in 1 ms\n\nThe internet works"));
        assert_eq!((good.verdict, good.more.len(), good.short().as_str()), (Verdict::Works, 2, "Works"));
        let bad = internet(&lines("The internet can't be reached. Look at the router and its line."));
        assert_eq!((bad.verdict, bad.short().as_str()), (Verdict::Problem, "The internet can't be reached"));
        let network = |name: &str, signal: u32| radio::Network { name: name.into(), signal, joined: false };
        assert_eq!(wifi(radio::Wifi::Networks(vec![network("Shop", 40), network("", 80)])).said, "2 networks, up to 80%");
        assert_eq!(wifi(radio::Wifi::Networks(vec![network("Shop", 14)])).verdict, Verdict::Problem);
        let hidden = wifi(radio::Wifi::Hidden);
        assert!(hidden.hidden && hidden.verdict == Verdict::Untested);
        assert_eq!([wifi(radio::Wifi::None).said, wifi(radio::Wifi::Off { by_hand: false }).said], ["This PC has none", "Turned off"]);
        assert_eq!(cable(&[radio::Cable { name: "Intel I219".into(), speed: 1_000_000_000 }]).said, "1 Gbit/s");
        assert_eq!((cable(&[]).said, cable(&[radio::Cable { name: "Intel I219".into(), speed: 0 }]).verdict), ("This PC has none".into(), Verdict::Untested));
    }

    #[test]
    fn judges_a_disk() {
        let disk = |hard: bool, failing: bool| specs::Disk { number: 0, name: "WDC".into(), bytes: 1 << 39, hard, emmc: false, usb: false, health: "Good, 97%".into(), failing };
        let reads = |speed: f32, failed: u32| strain::Reads { speed: speed * 1e6, longest: Duration::from_millis(20), failed };
        assert_eq!(judged(&disk(false, false), Some(&reads(512.0, 0))), ("WDC: Good, 97%, reads 512 MB/s".into(), None));
        assert!(judged(&disk(true, false), Some(&reads(45.0, 0))).1.is_none() && judged(&disk(false, false), Some(&reads(45.0, 0))).1.is_some());
        assert_eq!(judged(&disk(true, false), Some(&reads(90.0, 3))).1.unwrap(), "3 places can't be read. Copy its files now");
        assert!(judged(&disk(true, true), None).1.unwrap().starts_with("Failing"));
    }

    #[test]
    fn watches_what_goes_into_a_battery() {
        let cell = |holds: u32, rate: u32| vec![Cell { plugged: true, charging: true, new: 41_000, full: 40_000, holds, rate, ..Cell::default() }];
        let said = |a: Vec<Cell>, b: Vec<Cell>| charged(&a, &b, 120.0, &[(specs::Zone::Good, "Good, 97%".into())]);
        let good = said(cell(20_000, 20_000), cell(20_660, 20_000));
        assert_eq!((good.verdict, good.said.as_str(), good.more[1].as_str()), (Verdict::Works, "Charging with 20 W", "Went in: 660 mWh in 120 seconds, which is 19.8 W"));
        assert_eq!(said(cell(20_000, 20_000), cell(20_000, 20_000)).said, "Windows says it's charging, but nothing goes in");
        assert_eq!(said(cell(20_000, 0), cell(20_100, 0)).said, "Charging slowly, with about 3 W", "one that doesn't tell its watts");
        assert_eq!(said(cell(20_000, 0), cell(20_500, 0)).verdict, Verdict::Works);
        assert_eq!(said(cell(39_000, 900), cell(39_000, 900)).verdict, Verdict::Works, "nearly full");
        let away = vec![Cell { plugged: false, charging: false, draining: true, ..cell(20_000, 8_000).remove(0) }];
        assert_eq!(charged(&away, &away, 0.0, &[]).verdict, Verdict::Untested);
        assert_eq!(charged(&away, &away, 0.0, &[(specs::Zone::Bad, "Bad, 31%".into())]).said, "Worn out: Bad, 31%");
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
        assert!(Touchpad.owns(&device("ACPI\\ETD0108\\4", "Mouse", "ELAN Input Device")) && !Mouse.owns(&device("ACPI\\ETD0108\\4", "Mouse", "ELAN Input Device")) && Mouse.owns(&device("HID\\VID_046D\\7", "Mouse", "HID-compliant mouse")));
        assert!(Usb.owns(&device("PCI\\VEN_8086&DEV_A12F\\3", "USB", "USB 3.0 eXtensible Host Controller")) && !Usb.owns(&device("USB\\ROOT_HUB30\\4", "USB", "USB Root Hub")));
    }

    #[test]
    fn every_script_it_asks_for_is_there() {
        for name in ["Internet check", "Recent blue screens", "Recent app crashes", "Recent updates", "Look for updates", "Sudden shutdowns", "Disk errors", "Startup options", "Change the brightness"] {
            assert!(!Script::named(name).script.trim().is_empty());
        }
    }

    #[test]
    fn reports_by_how_it_went() {
        let all = BTreeMap::from([(Sound, Outcome { fixed: Some("Restart the sound"), ..Outcome::works("") }), (Camera, Outcome::problem("No picture")), (Touchpad, Outcome::untested(NONE)), (Disk, Outcome::works("Good, 97%"))]);
        let text = report("PC-1", "26-12-2026 2:05 PM", &all).replace("\r\n", "\n");
        assert!(text.starts_with("PC-1, 26-12-2026 2:05 PM\n\nProblem\n  Camera: No picture\n\nWorks\n  Sound: fixed by \"Restart the sound\"\n  Disk: Good, 97%\n\nNot tested\n  Drivers\n"), "{text}");
        assert!(text.contains("\n  Touchpad: This PC has none\n") && all[&Sound].short() == "Fixed: restart the sound");
        assert_eq!(crate::logs::count(&text), crate::logs::Count::default(), "it isn't about installs");
    }
}
