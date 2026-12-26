//! What's inside this PC, in words. Windows answers through one PowerShell script that only
//! reads, and works without internet.

use crate::{drivers::Here, files::size_text, health, power::{self, Cell}, shell, trouble::Trouble, when, win};
use std::{
    collections::HashMap,
    io,
    path::Path,
    sync::{atomic::AtomicBool, mpsc},
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Processor,
    Memory,
    HardDisk,
    Ssd,
    /// A disk that doesn't say which of the two it is, or a drive on several.
    Storage,
    Wifi,
    Bluetooth,
    Update,
    Power,
    Keyboard,
    Touchpad,
    Mouse,
    Speaker,
    Microphone,
    Camera,
    Usb,
    Hdmi,
    Headphones,
    MemoryCard,
    /// A drive that's only plugged in for now, so it stands out from what belongs to the PC.
    Stick,
    Graphics,
    Screen,
    Windows,
    Pc,
    Battery,
    Network,
    /// What a run does besides installing.
    Shield,
    Bookmark,
    Card,
    Pin,
    /// What else a sync takes along.
    Page,
    Table,
    Sliders,
    Folder,
    Prompt,
    Globe,
    Clock,
    Picture,
}

/// How good something still is.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub enum Zone {
    Bad,
    Caution,
    Good,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Starts the next one of several, such as a second disk.
    Name(String),
    Fact(&'static str, String),
    /// How much of something is used. `tight` when that's a problem.
    Bar { left: String, right: String, share: f32, tight: bool },
    /// How worn it is. `at` goes from the bad end of its zone, 0, to the good end, 1.
    Health { zone: Zone, at: f32, said: String },
    /// Worth knowing without being wrong.
    Note(&'static str),
    /// Something that's wrong.
    Warning(String),
}

impl Row {
    /// Whether the simple view has it too.
    pub fn matters(&self) -> bool {
        matches!(self, Row::Health { .. } | Row::Note(_) | Row::Warning(_))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub glyph: Glyph,
    pub title: &'static str,
    /// The main thing about it.
    pub name: String,
    /// The few facts that matter, for the simple view. `tight` when they're a problem.
    pub brief: String,
    pub tight: bool,
    /// Everything, for the detailed one.
    pub rows: Vec<Row>,
}

/// Only the batteries, which are quick to ask and change all the time.
pub fn batteries(here: &Here) -> Vec<Block> {
    let mut all = blocks(&health::batteries(here));
    all.retain(|b| b.glyph == Glyph::Battery);
    all
}

/// How good each battery still is.
pub fn battery_health(here: &Here) -> Vec<(Zone, String)> {
    let all = batteries(here);
    all.iter().flat_map(|b| &b.rows).filter_map(|r| if let Row::Health { zone, said, .. } = r { Some((*zone, said.clone())) } else { None }).collect()
}

/// A disk, as far as Diagnostics needs to know it.
#[derive(Clone, Debug, PartialEq)]
pub struct Disk {
    pub number: u32,
    pub name: String,
    pub bytes: u64,
    /// One that spins.
    pub hard: bool,
    pub emmc: bool,
    pub usb: bool,
    /// Empty if it doesn't tell.
    pub health: String,
    /// Its files should be copied before anything else.
    pub failing: bool,
}

/// Only the disks, with their health.
pub fn disks(work: &Path, stop: &AtomicBool) -> io::Result<Vec<Disk>> {
    let all = include_str!("specs.ps1");
    let part = |name: &str| all.split_once(&format!("#region {name}")).and_then(|(_, rest)| rest.split_once("#endregion")).map_or("", |(part, _)| part);
    let out = shell::run(&[part("Asking"), part("Disks")].concat(), work, stop)?;
    let own: String = (0..16).map(health::disk).collect();
    Ok(told_disks(&(own + &out.text)))
}

fn told_disks(raw: &str) -> Vec<Disk> {
    let found = sections(raw);
    let nothing = Found(HashMap::new());
    let mut all: Vec<Disk> = found.iter().filter(|(s, _)| *s == "disk").map(|(_, disk)| {
        let own = found.iter().find(|(s, f)| *s == "smart" && f.0.get("id") == disk.0.get("id")).map_or(&nothing, |(_, f)| f);
        let rows = disk_health(disk, own);
        Disk {
            number: disk.number("id") as u32,
            name: disk.text("name"),
            bytes: disk.number("bytes"),
            hard: disk.number("media") == 3,
            emmc: [12, 13].contains(&disk.number("bus")),
            usb: disk.number("bus") == 7,
            health: rows.iter().find_map(|r| if let Row::Health { said, .. } = r { Some(said.clone()) } else { None }).unwrap_or_default(),
            failing: rows.iter().any(|r| matches!(r, Row::Warning(_))),
        }
    }).collect();
    all.sort_by_key(|d| d.number);
    all
}

/// Puts what the batteries say now where they are among the others.
pub fn put_batteries(all: &mut Vec<Block>, now: Vec<Block>) {
    let place = all.iter().position(|b| b.glyph == Glyph::Battery).or_else(|| all.iter().position(|b| b.glyph == Glyph::Network)).unwrap_or(all.len());
    all.retain(|b| b.glyph != Glyph::Battery);
    all.splice(place..place, now);
}

pub fn read(here: &Here, work: &Path) -> Result<Vec<Block>, Trouble> {
    // Each is asked on its own, so one that hangs costs neither the others nor much time.
    let (tell, told) = mpsc::channel();
    for n in 0..=16 {
        let (tell, here) = (tell.clone(), here.clone());
        thread::spawn(move || tell.send(if n < 16 { health::disk(n) } else { health::batteries(&here) }));
    }
    drop(tell);
    let out = shell::run_within(include_str!("specs.ps1"), work, Duration::from_secs(60)).map_err(|e| Trouble::io("PowerShell didn't start", &e))?;
    let (total, free) = win::memory();
    let native = format!("#ram\ntotal\t{total}\nfree\t{free}\n#tpm\nversion\t{}\n", win::tpm());
    let (mut own, until) = (String::new(), Instant::now() + Duration::from_secs(5));
    while let Ok(text) = told.recv_timeout(until.saturating_duration_since(Instant::now())) {
        own += &text;
    }
    let blocks = blocks(&format!("{native}{own}{}", out.text));
    if blocks.iter().any(|b| b.glyph == Glyph::Windows) {
        return Ok(blocks);
    }
    Err(if out.stopped {
        Trouble::new("Windows didn't answer", "Windows gave no reply in 60 seconds. That's common in the first minutes after Windows was set up or started.", "Wait a few minutes and try again.")
    } else {
        Trouble::new("This PC's specs can't be read", "The part of Windows that knows them, WMI, isn't working.", "Restart the PC and try again. If it still fails, Windows itself needs a repair.").fact("Windows says", out.text)
    })
}

/// All of it as text, for a job sheet or a message.
pub fn text(blocks: &[Block]) -> String {
    let mut out = String::new();
    for b in blocks {
        out += &if b.name.is_empty() { format!("{}\n", b.title) } else { format!("{}: {}\n", b.title, b.name) };
        // What belongs to the second disk or adapter goes under its name.
        let mut deep = "  ";
        for row in &b.rows {
            out += &match row {
                Row::Name(name) => format!("  {name}\n"),
                Row::Fact(what, value) => format!("{deep}{what}: {value}\n"),
                Row::Bar { left, right, .. } => format!("{deep}{}: {right}\n", left.trim_end_matches(':')),
                Row::Health { said, .. } => format!("{deep}Health: {said}\n"),
                Row::Note(text) => format!("{deep}{text}\n"),
                Row::Warning(text) => format!("{deep}{text}\n"),
            };
            if matches!(row, Row::Name(_)) {
                deep = "    ";
            }
        }
        out += "\n";
    }
    out.trim_end().replace('\n', "\r\n")
}

/// What a maker wrote in the BIOS, or nothing if it's only filler.
pub fn known(value: &str) -> &str {
    const FILLER: [&str; 13] = ["to be filled by o.e.m.", "default string", "system serial number", "system product name", "system manufacturer", "system version", "not specified", "not applicable", "none", "unknown", "n/a", "o.e.m.", "undefined"];
    let (value, lower) = (value.trim(), value.trim().to_lowercase());
    if FILLER.contains(&lower.as_str()) || lower.chars().all(|c| c == '0' || c == ' ') || lower == "123456789" { "" } else { value }
}

pub fn maker_and_model(maker: &str, model: &str) -> String {
    let short = maker.split(',').next().unwrap_or_default().to_owned();
    let short = [" Inc.", " Inc", " Corporation", " Corp.", " Co.", " International", " Technology"].iter().fold(short, |s, end| s.strip_suffix(end).map(str::to_owned).unwrap_or(s));
    // Many makers put their own name in the model as well.
    if model.to_lowercase().starts_with(&short.to_lowercase()) { model.to_owned() } else { format!("{short} {model}").trim().to_owned() }
}

/// One thing the script found.
struct Found<'a>(HashMap<&'a str, &'a str>);

impl Found<'_> {
    /// Empty when Windows doesn't know. Makers leave all kinds of filler in these.
    fn text(&self, name: &str) -> String {
        let value = self.0.get(name).copied().unwrap_or_default();
        known(value).to_owned()
    }

    /// 0 when Windows doesn't know.
    fn number(&self, name: &str) -> u64 {
        self.0.get(name).and_then(|v| v.parse().ok()).unwrap_or(0)
    }

    fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    fn date(&self, name: &str) -> String {
        date(&self.text(name))
    }
}

/// `2024-08-19` as `19-08-2024`, with the time behind it if there is one.
fn date(iso: &str) -> String {
    match iso.split_once(' ') {
        Some((day, time)) => when::both(day, time),
        None => when::day_first(iso),
    }
}

/// The size on the label of a disk, which counts in thousands.
fn label_size(bytes: u64) -> String {
    let gb = bytes as f64 / 1e9;
    if gb >= 995.0 {
        let tb = (gb / 100.0).round() / 10.0;
        if tb.fract() == 0.0 { format!("{tb:.0} TB") } else { format!("{tb:.1} TB") }
    } else {
        format!("{gb:.0} GB")
    }
}

fn whole_gb(bytes: u64) -> String {
    format!("{:.0} GB", bytes as f64 / (1u64 << 30) as f64)
}

pub fn link_speed(bits: u64) -> String {
    match bits {
        0 => String::new(),
        b if b >= 1_000_000_000 => format!("{} Gbit/s", (b as f64 / 1e8).round() / 10.0),
        b => format!("{} Mbit/s", b / 1_000_000),
    }
}

/// Joins what's there.
fn list(parts: impl IntoIterator<Item = String>) -> String {
    parts.into_iter().filter(|p| !p.is_empty()).collect::<Vec<_>>().join(", ")
}

fn plain(name: &str) -> String {
    let name = ["(R)", "(TM)", "(r)", "(tm)", "®", "™"].iter().fold(name.to_owned(), |n, mark| n.replace(mark, ""));
    name.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Intel Core i5-8250U`, without the speed and the number of cores behind it.
fn processor(name: &str) -> String {
    let name = plain(name.split(" @ ").next().unwrap_or_default());
    let short = name.strip_suffix(" Processor").unwrap_or(&name);
    let short = short.rsplit_once(' ').filter(|(_, last)| last.ends_with("-Core")).map_or(short, |(front, _)| front);
    short.strip_suffix(" CPU").unwrap_or(short).to_owned()
}

/// The number with what it counts, or nothing for 0.
fn some(n: u64, unit: &str) -> String {
    if n > 0 { format!("{n}{unit}") } else { String::new() }
}

/// `29140` milliwatt hours as `29.1 Wh`, and the same for watts and volts.
fn thousandths(n: u64, unit: &str) -> String {
    if n > 0 { format!("{} {unit}", (n as f64 / 100.0).round() / 10.0) } else { String::new() }
}

/// Which zone a percentage is in, and where in it.
fn zoned(percent: f32, caution: f32, good: f32) -> (Zone, f32) {
    let (zone, from, to) = if percent >= good {
        (Zone::Good, good, 100.0)
    } else if percent >= caution {
        (Zone::Caution, caution, good)
    } else {
        (Zone::Bad, 0.0, caution)
    };
    (zone, ((percent - from) / (to - from)).clamp(0.0, 1.0))
}

fn health(zone: Zone, at: f32, why: &str) -> Row {
    Row::Health { zone, at, said: list([format!("{zone:?}"), why.to_owned()]) }
}

/// How a disk is doing. An SSD counts its wear. A hard disk only counts sectors that went bad, are
/// waiting to be replaced or can't be read. Windows' own warning counts for more than either.
fn disk_health(disk: &Found, own: &Found) -> Vec<Row> {
    let (hard, bus, wear) = (disk.number("media") == 3, disk.number("bus"), disk.number("wear"));
    let left = if own.has("left") {
        Some(own.number("left").min(100))
    } else {
        // Windows says 0 for many SSDs that don't tell it.
        (!hard && disk.has("wear") && wear <= 100 && (wear > 0 || bus == 17)).then(|| 100 - wear)
    };
    let mut found = None;
    let mut others: Vec<(&str, u64)> = Vec::new();
    if let Some(left) = left {
        let (zone, at) = zoned(left as f32, 10.0, 30.0);
        found = Some((zone, at, format!("{left}%")));
    } else if hard && SECTORS.iter().any(|s| own.has(s.0)) {
        let (bad, stuck) = (own.number("bad"), own.number("waiting").max(own.number("unreadable")));
        others = SECTORS.into_iter().map(|(name, _)| (name, own.number(name))).filter(|(_, n)| *n > 0).collect();
        let worst = (bad as f32 / 100.0).max(stuck as f32 / 10.0);
        let (zone, at) = if worst == 0.0 {
            (Zone::Good, 1.0)
        } else if worst < 1.0 {
            (Zone::Caution, 1.0 - worst)
        } else {
            (Zone::Bad, 0.9 / worst)
        };
        // The first kind is said beside the bar, any others below it.
        let why = if others.is_empty() { "no bad sectors".into() } else { let (name, n) = others.remove(0); format!("{n} {name} {}", sectors(n)) };
        found = Some((zone, at, why));
    }
    let said = match disk.number("health") {
        _ if own.number("failing") == 1 => Some(Zone::Bad),
        1 => Some(Zone::Caution),
        2 => Some(Zone::Bad),
        _ => None,
    };
    if let Some(said) = said
        && found.as_ref().is_none_or(|f| f.0 > said)
    {
        found = Some((said, 0.5, String::new()));
    }
    let Some((zone, at, why)) = found else { return vec![Row::Note("Doesn't report its health")] };
    let mut rows = vec![health(zone, at, &why)];
    if said == Some(Zone::Bad) || hard && zone == Zone::Bad {
        rows.push(Row::Warning("This disk is failing. Copy its files now".into()));
    } else if said.is_some() {
        rows.push(Row::Warning("Windows warns that this disk may fail. Copy its files now".into()));
    }
    rows.extend(others.into_iter().filter_map(|(name, n)| Some(Row::Fact(SECTORS.into_iter().find(|s| s.0 == name)?.1, format!("{n} {}", sectors(n))))));
    rows
}

/// What a hard disk counts, and what it's called in a list.
const SECTORS: [(&str, &str); 3] = [("bad", "Bad"), ("waiting", "Waiting"), ("unreadable", "Unreadable")];

fn sectors(n: u64) -> &'static str {
    if n == 1 { "sector" } else { "sectors" }
}

/// What a battery is made of. Batteries shorten it in many ways.
fn chemistry(code: &str) -> String {
    let short: String = code.to_lowercase().chars().filter(char::is_ascii_alphabetic).collect();
    match short.as_str() {
        "lion" | "lii" | "liion" => "Lithium-ion",
        "lip" | "lipo" | "lipoly" | "lp" => "Lithium polymer",
        "nimh" => "Nickel metal hydride",
        "nicd" => "Nickel cadmium",
        "pbac" => "Lead acid",
        _ => code,
    }
    .to_owned()
}

/// Which drives BitLocker has locked.
fn locked(drives: &[&Found]) -> String {
    // One that someone else locked says it doesn't know, since only its key opens it.
    let how = |d: &Found| match (d.number("on"), d.number("state")) {
        (1, _) => "On",
        (2, _) => "Locked",
        (_, 0) => "Off",
        (_, 2) => "Encrypting",
        (_, 3) => "Decrypting",
        // Encrypted, with the key lying beside it.
        _ => "Paused",
    };
    let Some(first) = drives.first().map(|d| how(d)) else { return String::new() };
    if drives.iter().all(|d| how(d) == first) {
        return first.to_owned();
    }
    list(drives.iter().map(|d| format!("{} {}", d.text("letter"), how(d).to_lowercase())))
}

/// Always in this order, the same on every PC.
/// What the script printed, one thing after the other.
fn sections(raw: &str) -> Vec<(&str, Found<'_>)> {
    let mut found: Vec<(&str, Found)> = Vec::new();
    for line in raw.lines() {
        if let Some(section) = line.strip_prefix('#') {
            found.push((section.trim(), Found(HashMap::new())));
        } else if let (Some((name, value)), Some((_, last))) = (line.split_once('\t'), found.last_mut()) {
            last.0.insert(name, value.trim());
        }
    }
    found
}

fn blocks(raw: &str) -> Vec<Block> {
    let found = sections(raw);
    let all = |section: &str| found.iter().filter(|(s, _)| *s == section).map(|(_, f)| f).collect::<Vec<_>>();
    let nothing = Found(HashMap::new());
    let one = |section: &str| found.iter().find(|(s, _)| *s == section).map_or(&nothing, |(_, f)| f);
    let mut blocks = Vec::new();
    let mut add = |glyph, title, name: String, (brief, tight): (String, bool), rows: Vec<Row>| {
        // Facts Windows couldn't give are left out, and so is a block without any.
        let rows: Vec<Row> = rows.into_iter().filter(|r| !matches!(r, Row::Fact(_, v) if v.is_empty())).collect();
        if !name.is_empty() || !rows.is_empty() {
            blocks.push(Block { glyph, title, name, brief, tight, rows });
        }
    };

    for c in all("cpu") {
        let (cores, threads, mhz) = (c.number("cores"), c.number("threads"), c.number("mhz"));
        let speed = if mhz > 0 { format!("{:.1} GHz", mhz as f64 / 1000.0) } else { String::new() };
        add(Glyph::Processor, "Processor", processor(&c.text("name")), (list([some(cores, if cores == 1 { " core" } else { " cores" }), speed.clone()]), false), vec![
            Row::Fact("Cores", if cores > 0 { format!("{cores}, {threads} threads") } else { String::new() }),
            Row::Fact("Base speed", speed),
            Row::Fact("Socket", c.text("socket")),
        ]);
    }

    let (ram, sticks, slots) = (one("ram"), all("stick"), one("slots").number("count"));
    if ram.number("total") > 0 {
        let kind = |f: &Found| match f.number("type") {
            20 => "DDR",
            21 => "DDR2",
            24 => "DDR3",
            26 => "DDR4",
            27 | 28 => "LPDDR",
            29 => "LPDDR3",
            30 => "LPDDR4",
            34 => "DDR5",
            35 => "LPDDR5",
            _ => "",
        };
        // Some makers write down the clock, which is half the number memory is sold by.
        let speed = |f: &Found| {
            let least = match f.number("type") {
                24 | 29 => 1000,
                26 | 30 => 1601,
                34 | 35 => 3200,
                _ => 0,
            };
            match f.number("speed") {
                0 => String::new(),
                s if s < least => format!("{} MT/s", s * 2),
                s => format!("{s} MT/s"),
            }
        };
        let (total, free) = (ram.number("total"), ram.number("free"));
        let fitted: u64 = sticks.iter().map(|s| s.number("bytes")).sum();
        let used = total.saturating_sub(free);
        let share = used as f32 / total as f32;
        let mut rows = vec![Row::Bar { left: "In use".into(), right: format!("{} of {}", size_text(used), size_text(total)), share, tight: share > 0.9 }];
        let filled = if slots > 0 && sticks.len() as u64 <= slots { format!("{} of {slots}", sticks.len()) } else { String::new() };
        let brief = if filled.is_empty() { sticks.first().map(|s| speed(s)).unwrap_or_default() } else { format!("{filled} slots filled") };
        rows.push(Row::Fact("Slots", if filled.is_empty() { filled } else { filled + " filled" }));
        // Modules of the same kind share a line.
        let mut modules: Vec<(String, usize)> = Vec::new();
        for s in &sticks {
            let text = list([whole_gb(s.number("bytes")), speed(s), format!("{} {}", s.text("maker"), s.text("part")).trim().to_owned()]);
            match modules.iter_mut().find(|(t, _)| *t == text) {
                Some((_, n)) => *n += 1,
                None => modules.push((text, 1)),
            }
        }
        for (text, n) in modules {
            rows.push(if n > 1 { Row::Fact("Modules", format!("{n} × {text}")) } else { Row::Fact("Module", text) });
        }
        let name = format!("{} {}", whole_gb(if fitted >= total { fitted } else { total }), sticks.first().map_or("", |s| kind(s)));
        add(Glyph::Memory, "Memory", name.trim().to_owned(), (brief, false), rows);
    }

    let (mut disks, drives, smart) = (all("disk"), all("drive"), all("smart"));
    let id = |d: &Found| d.0.get("id").copied().unwrap_or("?").to_owned();
    let on = |disk: &Found| drives.iter().filter(|d| d.0.get("disk") == Some(&id(disk).as_str())).copied().collect::<Vec<_>>();
    let room = |free: u64, size: u64| format!("{} free of {}", size_text(free), size_text(size));
    let used = |d: &Found| 1.0 - d.number("free") as f32 / d.number("bytes").max(1) as f32;
    let full = |d: &Found| used(d) > 0.9 || (d.text("letter") == "C:" && d.number("free") < 10 << 30);
    let bar = |d: &Found| Row::Bar { left: format!("{} {}", d.text("letter"), d.text("name")).trim().to_owned(), right: room(d.number("free"), d.number("bytes")), share: used(d), tight: full(d) };
    // The one with Windows, then other SSDs, then hard disks, then what's only plugged in.
    disks.sort_by_key(|d| {
        let rank = match (d.number("media"), d.number("bus")) {
            _ if on(d).iter().any(|v| v.text("letter") == "C:") => 0,
            (_, 7) => 3,
            (4, _) | (_, 12 | 13 | 17) => 1,
            _ => 2,
        };
        (rank, d.number("id"))
    });
    for disk in &disks {
        let (glyph, kind) = match (disk.number("media"), disk.number("bus")) {
            (_, 17) => (Glyph::Ssd, "NVMe SSD"),
            (_, 7) => (Glyph::Stick, "USB drive"),
            (_, 12 | 13) => (Glyph::Ssd, "eMMC"),
            (4, _) => (Glyph::Ssd, "SSD"),
            (3, _) => (Glyph::HardDisk, "hard disk"),
            _ => (Glyph::Storage, "disk"),
        };
        let own = smart.iter().find(|s| id(s) == id(disk)).copied().unwrap_or(&nothing);
        // What the disk says itself, or else what Windows knows.
        let either = |name: &str| if own.has(name) { own.number(name) } else { disk.number(name) };
        let mut rows = vec![Row::Fact("Model", disk.text("name"))];
        rows.extend(disk_health(disk, own));
        rows.push(Row::Fact("Hours of use", some(either("hours"), "")));
        rows.push(Row::Fact("Written", if own.number("written") > 0 { label_size(own.number("written")) } else { String::new() }));
        rows.push(Row::Fact("Temperature", some(either("celsius"), " °C")));
        let volumes = on(disk);
        rows.extend(volumes.iter().map(|d| bar(d)));
        let tight = volumes.iter().find(|d| full(d));
        let brief = match tight {
            // The one that's nearly full matters more than the sum.
            Some(d) if volumes.len() > 1 => format!("{} {}", d.text("letter"), room(d.number("free"), d.number("bytes"))),
            _ if volumes.is_empty() => disk.text("name"),
            _ => {
                let sum = |name: &str| volumes.iter().map(|d| d.number(name)).sum::<u64>();
                room(sum("free"), sum("bytes"))
            }
        };
        add(glyph, "Disk", format!("{} {kind}", label_size(disk.number("bytes"))), (brief, tight.is_some()), rows);
    }
    // Drives whose disk isn't known, such as ones spread over several.
    for d in drives.iter().filter(|d| !disks.iter().any(|k| d.0.get("disk") == Some(&id(k).as_str()))) {
        add(Glyph::Storage, "Drive", format!("{} {}", d.text("letter"), d.text("name")).trim().to_owned(), (room(d.number("free"), d.number("bytes")), full(d)), vec![Row::Bar { left: "Space".into(), right: room(d.number("free"), d.number("bytes")), share: used(d), tight: full(d) }]);
    }

    let cards = all("gpu");
    for g in &cards {
        let bytes = g.number("bytes");
        let mut rows = Vec::new();
        match g.number("error") {
            0 if g.text("name").contains("Basic Display") => rows.push(Row::Warning("Its own driver isn't installed".into())),
            0 => {}
            22 => rows.push(Row::Warning("Turned off in Device Manager".into())),
            28 => rows.push(Row::Warning("Its driver isn't installed".into())),
            code => rows.push(Row::Warning(format!("Not working, Device Manager code {code}"))),
        }
        let memory = if bytes >= 1 << 28 { size_text(bytes).replace(".0 GB", " GB") } else { String::new() };
        rows.push(Row::Fact("Memory", memory.clone()));
        rows.push(Row::Fact("Driver", list([g.text("driver"), g.date("date")])));
        add(Glyph::Graphics, "Graphics", plain(&g.text("name")), (if memory.is_empty() { memory } else { memory + " of memory" }, false), rows);
    }

    let shown: Vec<String> = cards.iter().filter(|g| g.number("wide") > 0).map(|g| list([format!("{} × {}", g.number("wide"), g.number("tall")), if g.number("hz") > 1 { format!("{} Hz", g.number("hz")) } else { String::new() }])).collect();
    let screens = all("screen");
    let brief = shown.first().cloned().unwrap_or_default();
    let mut rows: Vec<Row> = shown.into_iter().map(|s| Row::Fact("Showing", s)).collect();
    let name = |s: &Found| {
        let (w, h) = (s.number("wide") as f32, s.number("tall") as f32);
        let inches = (w * w + h * h).sqrt() / 2.54;
        let model = s.text("name");
        list([if model.is_empty() { "Built-in".into() } else { model }, if inches > 5.0 { format!("about {inches:.0} inch") } else { String::new() }])
    };
    rows.extend(screens.iter().skip(1).map(|s| Row::Fact("Also", name(s))));
    add(Glyph::Screen, "Screen", screens.first().map(|s| name(s)).unwrap_or_default(), (brief, false), rows);

    let (w, license, tpm) = (one("windows"), one("license"), one("tpm"));
    if w.has("name") {
        let on = |known: bool, on: bool| if known { if on { "On" } else { "Off" } } else { "" }.to_owned();
        let active = license.number("status") == 1;
        let mut rows = Vec::new();
        if license.has("status") && !active {
            rows.push(Row::Warning("Not activated".into()));
        }
        rows.extend([
            Row::Fact("Version", list([w.text("version"), format!("build {}", w.text("build")), w.text("bits")])),
            Row::Fact("Activated", if active { "Yes".into() } else { String::new() }),
            Row::Fact("Set up on", w.date("installed")),
            Row::Fact("Started", w.date("started")),
            Row::Fact("Secure Boot", on(w.has("secure"), w.number("secure") == 1)),
            Row::Fact("TPM", if tpm.has("version") { tpm.0["version"].to_owned() } else { String::new() }),
            Row::Fact("BitLocker", locked(&all("lock"))),
            Row::Fact("Windows key", if one("key").has("key") { one("key").0["key"].to_owned() } else if one("key").has("asked") { "None in the BIOS".into() } else { String::new() }),
        ]);
        add(Glyph::Windows, "System", w.text("name").replace("Microsoft ", ""), (list([w.text("version"), if active { "activated".into() } else { String::new() }]), false), rows);
    }

    let (pc, bios, board) = (one("pc"), one("bios"), one("board"));
    let maker = |f: &Found| maker_and_model(&f.text("maker"), &f.text("model"));
    let (serial, main) = (bios.text("serial"), maker(board));
    add(Glyph::Pc, "PC", maker(pc), (if serial.is_empty() { main.clone() } else { format!("Serial number {serial}") }, false), vec![
        Row::Fact("Name", pc.0.get("name").copied().unwrap_or_default().to_owned()),
        Row::Fact("Serial number", serial),
        Row::Fact("Motherboard", main),
        Row::Fact("BIOS", list([bios.text("version"), bios.date("date")])),
    ]);

    let mut batteries = all("battery");
    if batteries.is_empty() {
        batteries = all("cell");
    }
    for b in batteries {
        let (new, now) = (b.number("new"), b.number("full"));
        let mut rows = Vec::new();
        if new > 0 && now > 0 {
            let holds = (now as f32 / new as f32 * 100.0).min(100.0).round();
            let (zone, at) = zoned(holds, 50.0, 80.0);
            rows.push(health(zone, at, &format!("{holds}%")));
        } else {
            rows.push(Row::Note("Doesn't report its health"));
        }
        // Some only count in shares of themselves.
        let sized = b.number("relative") == 0;
        rows.push(Row::Fact("Capacity", if sized && new > 0 && now > 0 { format!("{}, {} when new", thousandths(now, "Wh"), thousandths(new, "Wh")) } else { String::new() }));
        rows.push(Row::Fact("Charge cycles", some(b.number("cycles"), "")));
        let small = |name: &str| b.number(name).min(u32::MAX.into()) as u32;
        let is = |name: &str| b.number(name) == 1;
        let cell = Cell { plugged: b.number("state") != 1, charging: is("charging"), draining: is("draining"), relative: !sized, full: small("full"), holds: if b.has("holds") { small("holds") } else { (b.number("charge") * b.number("full") / 100) as u32 }, rate: small("rate"), weak: is("weak"), ..Cell::default() };
        let plugged = cell.plugged;
        let power = power::now(std::slice::from_ref(&cell)).unwrap();
        // What Windows' own list says about one that doesn't answer is only whether it's plugged in.
        let (said, wrong) = if b.has("charge") && now == 0 { (if plugged { "Plugged in" } else { "On battery" }.to_owned(), false) } else { (power.text(), power.bad()) };
        rows.push(Row::Fact("Power", said.clone()));
        if !power.note().is_empty() && now > 0 {
            rows.push(Row::Note(power.note()));
        }
        rows.push(Row::Fact("Voltage", thousandths(b.number("millivolts"), "V")));
        let left = match b.number("minutes") {
            1..=5999 if !plugged => match (b.number("minutes") / 60, b.number("minutes") % 60) {
                (0, m) => format!("{m} min"),
                (h, m) => format!("{h} h {m} min"),
            },
            _ => String::new(),
        };
        rows.push(Row::Fact("Time left", left.clone()));
        rows.push(Row::Fact("Maker", b.text("maker")));
        rows.push(Row::Fact("Type", chemistry(&b.text("chemistry"))));
        rows.push(Row::Fact("Made on", b.date("made")));
        let brief = if left.is_empty() { said } else { left + " left" };
        add(Glyph::Battery, "Battery", format!("{}% charged", b.number("charge").min(100)), (brief, wrong), rows);
    }

    let mut adapters = all("network");
    adapters.retain(|n| n.number("medium") != 10);
    adapters.sort_by_key(|n| std::cmp::Reverse((n.number("online"), n.number("connected"))));
    let kind = |n: &Found| match n.number("medium") {
        1 | 9 => "Wi-Fi",
        14 => "Cable",
        _ => "Connection",
    };
    let mut rows = Vec::new();
    for n in &adapters {
        rows.push(Row::Name(plain(&n.text("name"))));
        rows.push(Row::Fact(kind(n), if n.number("connected") == 1 { list(["Connected".into(), link_speed(n.number("speed"))]) } else { "Not connected".into() }));
        rows.push(Row::Fact("IP address", n.text("address")));
        let mac = n.text("mac");
        let mac = if mac.len() == 12 && mac.is_ascii() { (0..6).map(|i| &mac[i * 2..i * 2 + 2]).collect::<Vec<_>>().join("-") } else { mac };
        rows.push(Row::Fact("MAC address", mac));
    }
    let brief = match adapters.first() {
        Some(n) if n.number("connected") == 1 => list([kind(n).to_owned(), link_speed(n.number("speed"))]),
        // What could be connected. One that's missing here has no driver.
        _ => list(["Wi-Fi", "Cable"].into_iter().filter(|k| adapters.iter().any(|n| kind(n) == *k)).map(str::to_owned)),
    };
    let online = adapters.iter().any(|n| n.number("online") == 1);
    let name = if rows.is_empty() { "" } else if online { "Online" } else { "Not online" };
    if rows.is_empty() {
        rows.push(Row::Warning("No network adapter found. Its driver may be missing".into()));
    }
    add(Glyph::Network, "Network", name.into(), (brief, false), rows);
    blocks
}

/// A made-up laptop, for tests and pictures.
#[cfg(feature = "dev")]
pub fn sample() -> Vec<Block> {
    blocks(SAMPLE)
}

#[cfg(feature = "dev")]
const SAMPLE: &str = "#ram\ntotal\t8421453824\nfree\t3521453824\n#tpm\nversion\t2.0\n\
#cpu\nname\tIntel(R) Core(TM) i5-8250U CPU @ 1.60GHz\ncores\t4\nthreads\t8\nmhz\t1800\nsocket\tU3E1\n\
#slots\ncount\t2\n#stick\nbytes\t8589934592\ntype\t26\nspeed\t2400\nmaker\tSamsung\npart\tM471A1K43CB1-CRC\n\
#gpu\nname\tIntel(R) UHD Graphics 620\nbytes\t1073741824\ndriver\t31.0.101.2111\ndate\t2022-07-18\nwide\t1920\ntall\t1080\nhz\t60\nerror\t0\n\
#gpu\nname\tNVIDIA GeForce MX150\nbytes\t2147483648\nerror\t28\n\
#screen\nwide\t34\ntall\t19\n\
#disk\nid\t0\nname\tST1000LM035-1RK172\nbytes\t1000204886016\nmedia\t3\nbus\t11\nhealth\t0\n\
#disk\nid\t1\nname\tSAMSUNG MZVLW256HEHP\nbytes\t256060514304\nmedia\t4\nbus\t17\nhealth\t0\nwear\t11\nhours\t9312\ncelsius\t41\n\
#disk\nid\t2\nname\tKingston DataTraveler 3.0\nbytes\t30953963520\nmedia\t0\nbus\t7\nhealth\t0\n\
#smart\nid\t0\nbad\t24\nwaiting\t3\nunreadable\t0\nhours\t21844\ncelsius\t36\n\
#smart\nid\t1\nleft\t89\nwritten\t14230000000000\n\
#drive\nletter\tC:\nname\tWindows\nbytes\t255401988096\nfree\t18776065024\ndisk\t1\n\
#drive\nletter\tD:\nname\tData\nbytes\t1000202043392\nfree\t612406419456\ndisk\t0\n\
#drive\nletter\tE:\nname\tInstaller\nbytes\t30937186304\nfree\t20937186304\ndisk\t2\n\
#windows\nname\tMicrosoft Windows 11 Home\nversion\t24H2\nbuild\t26100.2605\nbits\t64-bit\ninstalled\t2026-12-20\nstarted\t2026-12-22 21:23\nsecure\t1\n\
#license\nstatus\t5\n#key\nasked\t1\nkey\tEXAMP-LEKEY-12345-67890-ABCDE\n#lock\nletter\tC:\non\t1\nstate\t1\n#lock\nletter\tD:\non\t0\nstate\t0\n\
#pc\nmaker\tHP\nmodel\tHP Pavilion Laptop 15-cs0xxx\nname\tDESKTOP-EXAMPLE\n#bios\nserial\t5CD0000XYZ\nversion\tF.34\ndate\t2023-10-02\n\
#board\nmaker\tHP\nmodel\t8485\n\
#battery\ncharge\t84\nstate\t2\nnew\t41040\nfull\t29140\ncycles\t412\nrate\t23400\ncharging\t1\nmillivolts\t12380\nmaker\tSMP\nchemistry\tLION\nmade\t2019-03-14\n\
#network\nname\tRealtek PCIe GbE Family Controller\nmedium\t14\nconnected\t0\nmac\t000000000000\n\
#network\nname\tIntel(R) Dual Band Wireless-AC 7265\nmedium\t9\nconnected\t1\nonline\t1\nspeed\t433000000\naddress\t192.168.0.12\nmac\t0A1B2C3D4E5F\n";

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;

    fn find<'a>(blocks: &'a [Block], title: &str) -> &'a Block {
        blocks.iter().find(|b| b.title == title).unwrap_or_else(|| panic!("no {title} in {blocks:#?}"))
    }

    fn fact(block: &Block, name: &str) -> Option<String> {
        block.rows.iter().find_map(|r| if let Row::Fact(n, v) = r { (*n == name).then(|| v.clone()) } else { None })
    }

    fn worn(block: &Block) -> Option<(Zone, &str)> {
        block.rows.iter().find_map(|r| if let Row::Health { zone, said, .. } = r { Some((*zone, said.as_str())) } else { None })
    }

    #[test]
    fn puts_it_in_words() {
        let b = sample();
        let titles: Vec<&str> = b.iter().map(|b| b.title).collect();
        assert_eq!(titles, ["Processor", "Memory", "Disk", "Disk", "Disk", "Graphics", "Graphics", "Screen", "System", "PC", "Battery", "Network"]);
        assert_eq!((find(&b, "Processor").name.as_str(), find(&b, "Processor").brief.as_str()), ("Intel Core i5-8250U", "4 cores, 1.8 GHz"));
        assert_eq!((find(&b, "Memory").name.as_str(), find(&b, "Memory").brief.as_str()), ("8 GB DDR4", "1 of 2 slots filled"));
        assert_eq!(fact(find(&b, "Memory"), "Slots").unwrap(), "1 of 2 filled");

        // The one with Windows first, though it has the higher number, and the flash drive last.
        let [ssd, hard, stick] = &b[2..5] else { panic!() };
        assert_eq!([ssd, hard, stick].map(|d| (d.glyph, d.name.as_str(), d.brief.as_str(), d.tight)), [
            (Glyph::Ssd, "256 GB NVMe SSD", "17.5 GB free of 237.9 GB", true),
            (Glyph::HardDisk, "1 TB hard disk", "570.3 GB free of 931.5 GB", false),
            (Glyph::Stick, "31 GB USB drive", "19.5 GB free of 28.8 GB", false),
        ]);
        assert_eq!((worn(ssd), worn(hard), worn(stick)), (Some((Zone::Good, "Good, 89%")), Some((Zone::Caution, "Caution, 24 bad sectors")), None));
        assert!(stick.rows.contains(&Row::Note("Doesn't report its health")));
        assert_eq!((fact(ssd, "Written").unwrap(), fact(ssd, "Hours of use").unwrap(), fact(ssd, "Temperature").unwrap()), ("14.2 TB".into(), "9312".into(), "41 °C".into()));
        assert_eq!((fact(hard, "Bad"), fact(hard, "Waiting"), fact(hard, "Unreadable")), (None, Some("3 sectors".into()), None), "what the bar says isn't said again");
        assert!(matches!(ssd.rows.last(), Some(Row::Bar { left, right, tight: true, .. }) if left == "C: Windows" && right == "17.5 GB free of 237.9 GB"));

        assert_eq!(b.iter().filter(|b| b.title == "Graphics").nth(1).unwrap().rows[0], Row::Warning("Its driver isn't installed".into()));
        assert_eq!(find(&b, "Screen").brief, "1920 × 1080, 60 Hz");
        assert_eq!((find(&b, "System").brief.as_str(), &find(&b, "System").rows[0]), ("24H2", &Row::Warning("Not activated".into())));
        assert_eq!((fact(find(&b, "System"), "BitLocker").unwrap(), fact(find(&b, "System"), "Windows key").unwrap()), ("C: on, D: off".into(), "EXAMP-LEKEY-12345-67890-ABCDE".into()));
        assert_eq!((find(&b, "PC").name.as_str(), find(&b, "PC").brief.as_str()), ("HP Pavilion Laptop 15-cs0xxx", "Serial number 5CD0000XYZ"));
        let battery = find(&b, "Battery");
        assert_eq!((battery.name.as_str(), battery.brief.as_str(), worn(battery)), ("84% charged", "Charging with 23.4 W", Some((Zone::Caution, "Caution, 71%"))));
        let facts: Vec<String> = battery.rows.iter().filter_map(|r| if let Row::Fact(n, v) = r { Some(format!("{n}: {v}")) } else { None }).collect();
        assert_eq!(facts, ["Capacity: 29.1 Wh, 41 Wh when new", "Charge cycles: 412", "Power: Charging with 23.4 W", "Voltage: 12.4 V", "Maker: SMP", "Type: Lithium-ion", "Made on: 14-03-2019"]);
        let network = find(&b, "Network");
        assert_eq!((network.name.as_str(), network.brief.as_str(), &network.rows[0]), ("Online", "Wi-Fi, 433 Mbit/s", &Row::Name("Intel Dual Band Wireless-AC 7265".into())));
        assert!(network.rows.contains(&Row::Fact("MAC address", "0A-1B-2C-3D-4E-5F".into())));
        let text = text(&b);
        assert!(text.starts_with("Processor: Intel Core i5-8250U\r\n  Cores: 4, 8 threads\r\n"), "{text}");
        assert!(text.contains("\r\n\r\nDisk: 256 GB NVMe SSD\r\n  Model: SAMSUNG MZVLW256HEHP\r\n  Health: Good, 89%\r\n") && text.contains("\r\n  C: Windows: 17.5 GB free of 237.9 GB\r\n"), "{text}");
    }

    #[test]
    fn says_what_is_locked() {
        let of = |more: &str| fact(find(&blocks(&format!("#windows\nname\tMicrosoft Windows 11 Home\n{more}")), "System"), "BitLocker");
        let drive = |on: u32, state: u32| format!("#lock\nletter\tC:\non\t{on}\nstate\t{state}\n");
        assert_eq!([(0, 0), (1, 1), (0, 1), (0, 2), (2, 5)].map(|(on, state)| of(&drive(on, state)).unwrap()), ["Off", "On", "Paused", "Encrypting", "Locked"]);
        assert_eq!((of(""), of(&(drive(0, 0) + &drive(0, 0)))), (None, Some("Off".into())));
        let key = |more: &str| fact(find(&blocks(&format!("#windows\nname\tX\n{more}")), "System"), "Windows key");
        assert_eq!((key(""), key("#key\nasked\t1\n")), (None, Some("None in the BIOS".into())));
    }

    #[test]
    fn leaves_out_what_isnt_known() {
        let b = blocks("#pc\nmaker\tTo Be Filled By O.E.M.\nmodel\tSystem Product Name\n#bios\nserial\tDefault string\n#board\nmaker\tMicro-Star International Co., Ltd.\nmodel\tB450M\n#ram\ntotal\t17100000000\nfree\t9000000000\n#stick\nbytes\t8589934592\ntype\t26\nspeed\t1600\nmaker\tUnknown\n#stick\nbytes\t8589934592\ntype\t26\nspeed\t1600\npart\tABC\n");
        assert_eq!((find(&b, "PC").name.as_str(), find(&b, "PC").brief.as_str(), &find(&b, "PC").rows[..]), ("", "Micro-Star B450M", &[Row::Fact("Motherboard", "Micro-Star B450M".into())][..]));
        let memory = find(&b, "Memory");
        assert_eq!((memory.name.as_str(), memory.brief.as_str()), ("16 GB DDR4", "3200 MT/s"));
        assert_eq!(memory.rows[1..], [Row::Fact("Module", "8 GB, 3200 MT/s".into()), Row::Fact("Module", "8 GB, 3200 MT/s, ABC".into())]);
        assert_eq!(["AMD Ryzen 5 3600 6-Core Processor", "Intel(R) Core(TM) i7-4770 CPU @ 3.40GHz", "Intel(R) N100"].map(processor), ["AMD Ryzen 5 3600", "Intel Core i7-4770", "Intel N100"]);
        assert!(matches!(find(&b, "Network").rows[0], Row::Warning(_)));
        assert!(b.iter().all(|b| !["Battery", "System", "Disk", "Drive", "Processor", "Screen"].contains(&b.title)));
        assert_eq!((date("2024-08-19"), date("2026-12-22 21:23"), date("?")), ("19-08-2024".into(), "22-12-2026 9:23 PM".into(), "?".into()));
        assert_eq!([256_060_514_304, 1_000_204_886_016, 960_197_124_096, 2_500_000_000_000].map(label_size), ["256 GB", "1 TB", "960 GB", "2.5 TB"]);
        assert_eq!([100_000_000, 2_500_000_000, 1_000_000_000].map(link_speed), ["100 Mbit/s", "2.5 Gbit/s", "1 Gbit/s"]);
    }

    #[test]
    fn the_health_of_a_disk_has_three_zones() {
        /// What the bar says and whether there's a warning, for a disk Windows and the disk itself say this about.
        fn of(windows: &str, own: &str) -> (Option<(Zone, String)>, bool) {
            let b = blocks(&format!("#disk\nid\t0\nname\tX\nbytes\t1000204886016\n{windows}#smart\nid\t0\n{own}"));
            let disk = find(&b, "Disk");
            (worn(disk).map(|(z, s)| (z, s.to_owned())), disk.rows.iter().any(|r| matches!(r, Row::Warning(_))))
        }
        let said = |zone, text: &str, warned| (Some((zone, text.to_owned())), warned);
        let (hard, ssd) = ("media\t3\nbus\t11\nhealth\t0\n", "media\t4\nbus\t11\nhealth\t0\n");
        assert_eq!(of(hard, "bad\t0\nwaiting\t0\nunreadable\t0\n"), said(Zone::Good, "Good, no bad sectors", false));
        assert_eq!(of(hard, "bad\t1\n"), said(Zone::Caution, "Caution, 1 bad sector", false));
        assert_eq!(of(hard, "bad\t0\nwaiting\t9\n"), said(Zone::Caution, "Caution, 9 waiting sectors", false));
        assert_eq!(of(hard, "bad\t99\n"), said(Zone::Caution, "Caution, 99 bad sectors", false));
        assert_eq!(of(hard, "bad\t100\n"), said(Zone::Bad, "Bad, 100 bad sectors", true));
        assert_eq!(of(hard, "bad\t0\nunreadable\t10\n"), said(Zone::Bad, "Bad, 10 unreadable sectors", true));
        assert_eq!(of(hard, ""), (None, false), "that Windows sees nothing wrong isn't health");
        assert_eq!([30, 29, 10, 9].map(|n| of(ssd, &format!("left\t{n}\n"))), [said(Zone::Good, "Good, 30%", false), said(Zone::Caution, "Caution, 29%", false), said(Zone::Caution, "Caution, 10%", false), said(Zone::Bad, "Bad, 9%", false)]);

        // Without its own answer Windows' count is used, but not a 0 that only means it doesn't know.
        assert_eq!(of("media\t4\nbus\t11\nhealth\t0\nwear\t25\n", ""), said(Zone::Good, "Good, 75%", false));
        assert_eq!(of("media\t4\nbus\t11\nhealth\t0\nwear\t0\n", ""), (None, false));
        assert_eq!(of("media\t4\nbus\t17\nhealth\t0\nwear\t0\n", ""), said(Zone::Good, "Good, 100%", false));

        // A warning counts for more than good numbers, but never makes bad ones better.
        assert_eq!(of("media\t4\nbus\t17\nhealth\t1\n", "left\t95\n"), said(Zone::Caution, "Caution", true));
        assert_eq!(of("media\t4\nbus\t17\nhealth\t0\n", "left\t95\nfailing\t1\n"), said(Zone::Bad, "Bad", true));
        assert_eq!(of("media\t3\nbus\t11\nhealth\t1\n", "bad\t400\n"), said(Zone::Bad, "Bad, 400 bad sectors", true));
        assert_eq!(of("media\t3\nbus\t11\nhealth\t2\n", ""), said(Zone::Bad, "Bad", true));
    }

    #[test]
    fn the_marker_stays_in_its_zone() {
        assert_eq!([100.0, 80.0, 79.0, 50.0, 49.0, 0.0].map(|p| zoned(p, 50.0, 80.0).0), [Zone::Good, Zone::Good, Zone::Caution, Zone::Caution, Zone::Bad, Zone::Bad]);
        let at = [100.0, 90.0, 80.0, 65.0, 50.0, 25.0, 0.0].map(|p| zoned(p, 50.0, 80.0).1);
        assert_eq!(at, [1.0, 0.5, 0.0, 0.5, 0.0, 0.5, 0.0]);
    }

    #[test]
    fn a_battery_says_what_it_knows() {
        let one = |raw: &str| find(&blocks(raw), "Battery").clone();
        let away = one("#battery\ncharge\t50\nstate\t1\ndraining\t1\nnew\t50000\nfull\t24000\nrate\t8200\nminutes\t107\nchemistry\tLiP\n#cell\ncharge\t51\nstate\t1\n");
        assert_eq!((away.name.as_str(), away.brief.as_str(), worn(&away)), ("50% charged", "1 h 47 min left", Some((Zone::Bad, "Bad, 48%"))));
        assert_eq!((fact(&away, "Power").unwrap(), fact(&away, "Time left").unwrap(), fact(&away, "Type").unwrap()), ("On battery, using 8.2 W".into(), "1 h 47 min".into(), "Lithium polymer".into()));
        // One that only counts in shares of itself, and one Windows knows little about.
        let shares = one("#battery\ncharge\t40\nstate\t2\ncharging\t1\nrelative\t1\nnew\t100\nfull\t90\nrate\t12\n");
        assert_eq!((worn(&shares), fact(&shares, "Capacity"), fact(&shares, "Power").unwrap()), (Some((Zone::Good, "Good, 90%")), None, "Charging".into()));
        let plain = one("#cell\ncharge\t51\nstate\t1\nminutes\t71582788\n");
        assert_eq!((plain.brief.as_str(), &plain.rows[..]), ("On battery", &[Row::Note("Doesn't report its health"), Row::Fact("Power", "On battery".into())][..]));
        let stuck = one("#battery\ncharge\t40\nstate\t2\nnew\t41000\nfull\t40000\nholds\t16000\n");
        assert_eq!((stuck.brief.as_str(), stuck.tight, away.tight), ("Plugged in, not charging", true, false));
        let limited = one("#battery\ncharge\t80\nstate\t2\nnew\t41000\nfull\t40000\nholds\t32000\n");
        assert!(!limited.tight && limited.rows.iter().any(|r| matches!(r, Row::Note(n) if n.contains("maker"))));
        // The newest answer goes where the last one was.
        let mut all = sample();
        put_batteries(&mut all, vec![stuck.clone(), limited]);
        let titles: Vec<&str> = all.iter().map(|b| b.title).collect();
        assert_eq!(titles[titles.len() - 4..], ["PC", "Battery", "Battery", "Network"]);
        put_batteries(&mut all, Vec::new());
        put_batteries(&mut all, vec![stuck]);
        assert_eq!(all[all.len() - 2].title, "Battery");
        assert_eq!(["LION", "Li-I", "LiP", "NiMH", "Zn"].map(chemistry), ["Lithium-ion", "Lithium-ion", "Lithium polymer", "Nickel metal hydride", "Zn"]);
    }

    #[test]
    fn disks_have_a_card_each() {
        let b = blocks("#disk\nid\t1\nname\tKingston DataTraveler\nbytes\t31000000000\nbus\t7\nhealth\t0\n#disk\nid\t0\nname\tBig\nbytes\t2000398934016\nmedia\t3\nbus\t11\nhealth\t0\n#disk\nid\t3\nname\tFast\nbytes\t500107862016\nmedia\t4\nbus\t17\nhealth\t0\n#disk\nid\t2\nname\tCT240\nbytes\t240057409536\nmedia\t4\nbus\t11\nhealth\t0\n#drive\nletter\tC:\nbytes\t99000000000\nfree\t20000000000\ndisk\t2\n#drive\nletter\tD:\nbytes\t139000000000\nfree\t1000000000\ndisk\t2\n#drive\nletter\tX:\nname\tPool\nbytes\t100000000000\nfree\t50000000000\n");
        let names: Vec<(Glyph, &str, &str)> = b.iter().filter(|b| ["Disk", "Drive"].contains(&b.title)).map(|b| (b.glyph, b.title, b.name.as_str())).collect();
        use Glyph::*;
        assert_eq!(names, [(Ssd, "Disk", "240 GB SSD"), (Ssd, "Disk", "500 GB NVMe SSD"), (HardDisk, "Disk", "2 TB hard disk"), (Stick, "Disk", "31 GB USB drive"), (Storage, "Drive", "X: Pool")]);
        assert_eq!(find(&blocks("#disk\nid\t0\nbytes\t2000398934016\nmedia\t0\nbus\t8\n"), "Disk").glyph, Storage, "behind some controllers nobody knows");
        let first = find(&b, "Disk");
        assert_eq!((first.brief.as_str(), first.tight), ("D: 954 MB free of 129.5 GB", true), "the full one matters more than the sum");
        assert_eq!(first.rows.iter().filter(|r| matches!(r, Row::Bar { .. })).count(), 2);
        assert_eq!(b.iter().find(|b| b.name.starts_with("31")).unwrap().brief, "Kingston DataTraveler", "without a volume there's nothing to say about space");
    }

    #[test]
    fn one_odd_answer_does_not_cost_the_others() {
        let script = include_str!("specs.ps1").replacen("    Say 'cpu'", "    $nothing = $null; $nothing.Boom()\n    Say 'cpu'", 1).replacen("$slots =", "$none = $null; @{}[$none]\n$slots =", 1);
        assert!(script.contains("Boom") && script.contains("$none"));
        let out = shell::run_within(&script, &std::env::temp_dir().join("pm installer specs-odd"), Duration::from_secs(60)).unwrap();
        for section in ["#slots", "#drive", "#windows", "#pc"] {
            assert!(out.text.contains(section), "no {section} in {}", out.text);
        }
    }

    #[test]
    fn reads_this_pc() {
        let blocks = read(&Here(None), &std::env::temp_dir().join("pm installer specs-test")).unwrap();
        println!("{}", text(&blocks));
        for title in ["Processor", "Memory", "Disk", "System"] {
            assert!(!find(&blocks, title).name.is_empty(), "{title}");
        }
    }
}
