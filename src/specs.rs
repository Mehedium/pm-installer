//! What's inside this PC, in words. Windows answers through one PowerShell script that only
//! reads, and works without internet.

use crate::{files::size_text, shell, trouble::Trouble, win};
use std::{collections::HashMap, path::Path, time::Duration};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Glyph {
    Processor,
    Memory,
    Storage,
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
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    /// Starts the next one of several, such as a second disk.
    Name(String),
    Fact(&'static str, String),
    /// How much of something is used. `tight` when that's a problem.
    Bar { left: String, right: String, share: f32, tight: bool },
    /// Something that's wrong.
    Warning(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub glyph: Glyph,
    pub title: &'static str,
    /// The main thing about it.
    pub name: String,
    pub rows: Vec<Row>,
}

pub fn read(work: &Path) -> Result<Vec<Block>, Trouble> {
    let out = shell::run_within(include_str!("specs.ps1"), work, Duration::from_secs(60)).map_err(|e| Trouble::io("PowerShell didn't start", &e))?;
    let (total, free) = win::memory();
    let native = format!("#ram\ntotal\t{total}\nfree\t{free}\n#tpm\nversion\t{}\n", win::tpm());
    let blocks = blocks(&format!("{native}{}", out.text));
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

/// One thing the script found.
struct Found<'a>(HashMap<&'a str, &'a str>);

impl Found<'_> {
    /// Empty when Windows doesn't know. Makers leave all kinds of filler in these.
    fn text(&self, name: &str) -> String {
        let value = self.0.get(name).copied().unwrap_or_default();
        const FILLER: [&str; 13] = ["to be filled by o.e.m.", "default string", "system serial number", "system product name", "system manufacturer", "system version", "not specified", "not applicable", "none", "unknown", "n/a", "o.e.m.", "undefined"];
        let lower = value.to_lowercase();
        if FILLER.contains(&lower.as_str()) || lower.chars().all(|c| c == '0' || c == ' ') || lower == "123456789" { String::new() } else { value.to_owned() }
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

/// `2024-08-19` as `19 Aug 2024`, with the time behind it if there is one.
fn date(iso: &str) -> String {
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let (day, time) = iso.split_once(' ').unwrap_or((iso, ""));
    let mut parts = day.split('-').filter_map(|p| p.parse::<usize>().ok());
    let (Some(y), Some(m), Some(d)) = (parts.next(), parts.next(), parts.next()) else { return iso.to_owned() };
    let Some(month) = MONTHS.get(m.wrapping_sub(1)) else { return iso.to_owned() };
    format!("{d} {month} {y}{}{time}", if time.is_empty() { "" } else { ", " })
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

fn link_speed(bits: u64) -> String {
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

fn blocks(raw: &str) -> Vec<Block> {
    let mut found: Vec<(&str, Found)> = Vec::new();
    for line in raw.lines() {
        if let Some(section) = line.strip_prefix('#') {
            found.push((section.trim(), Found(HashMap::new())));
        } else if let (Some((name, value)), Some((_, last))) = (line.split_once('\t'), found.last_mut()) {
            last.0.insert(name, value.trim());
        }
    }
    let all = |section: &str| found.iter().filter(|(s, _)| *s == section).map(|(_, f)| f).collect::<Vec<_>>();
    let nothing = Found(HashMap::new());
    let one = |section: &str| found.iter().find(|(s, _)| *s == section).map_or(&nothing, |(_, f)| f);
    let mut blocks = Vec::new();
    let mut add = |glyph, title, name: String, rows: Vec<Row>| {
        // Facts Windows couldn't give are left out, and so is a block without any.
        let rows: Vec<Row> = rows.into_iter().filter(|r| !matches!(r, Row::Fact(_, v) if v.is_empty())).collect();
        if !name.is_empty() || !rows.is_empty() {
            blocks.push(Block { glyph, title, name, rows });
        }
    };

    for c in all("cpu") {
        let (cores, threads, mhz) = (c.number("cores"), c.number("threads"), c.number("mhz"));
        add(Glyph::Processor, "Processor", processor(&c.text("name")), vec![
            Row::Fact("Cores", if cores > 0 { format!("{cores}, {threads} threads") } else { String::new() }),
            Row::Fact("Base speed", if mhz > 0 { format!("{:.1} GHz", mhz as f64 / 1000.0) } else { String::new() }),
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
        rows.push(Row::Fact("Slots", if slots > 0 && sticks.len() as u64 <= slots { format!("{} of {slots} filled", sticks.len()) } else { String::new() }));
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
        add(Glyph::Memory, "Memory", name.trim().to_owned(), rows);
    }

    let (mut disks, drives) = (all("disk"), all("drive"));
    disks.sort_by_key(|d| (d.number("bus") == 7, d.number("id")));
    if !drives.is_empty() || !disks.is_empty() {
        let bar = |d: &&&Found| {
            let (size, free) = (d.number("bytes"), d.number("free"));
            let share = 1.0 - free as f32 / size.max(1) as f32;
            let full = share > 0.9 || (d.text("letter") == "C:" && free < 10 << 30);
            Row::Bar { left: format!("{} {}", d.text("letter"), d.text("name")).trim().to_owned(), right: format!("{} free of {}", size_text(free), size_text(size)), share, tight: full }
        };
        let id = |d: &Found| d.0.get("id").copied().unwrap_or("?").to_owned();
        let on = |disk: &Found| drives.iter().filter(|d| d.0.get("disk") == Some(&id(disk).as_str())).collect::<Vec<_>>();
        // Flash drives, like the one this app is on, aren't part of the PC.
        let built_in: Vec<&&Found> = disks.iter().filter(|d| d.number("bus") != 7).collect();
        let kind = |disk: &Found| {
            let media = match (disk.number("media"), disk.number("bus")) {
                (_, 17) => "NVMe SSD",
                (_, 7) => "USB drive",
                (_, 12 | 13) => "eMMC",
                (4, _) => "SSD",
                (3, _) => "hard disk",
                _ => "disk",
            };
            format!("{} {media}", label_size(disk.number("bytes")))
        };
        let name = match &built_in[..] {
            [] => String::new(),
            [one] => kind(one),
            several => {
                let sum = |name: &str| several.iter().flat_map(|d| on(d)).map(|d| d.number(name)).sum::<u64>();
                format!("{} free of {}", size_text(sum("free")), size_text(sum("bytes")))
            }
        };
        let mut rows = Vec::new();
        for disk in &disks {
            // A single one gives the whole block its name.
            if built_in.len() != 1 || disk.number("bus") == 7 {
                rows.push(Row::Name(kind(disk)));
            }
            rows.push(Row::Fact("Model", disk.text("name")));
            let (hours, wear) = (disk.number("hours"), disk.number("wear"));
            let worn = if disk.has("wear") && disk.number("media") != 3 && wear <= 100 { format!("{wear}% worn") } else { String::new() };
            match disk.number("health") {
                0 if disk.has("health") => rows.push(Row::Fact("Health", list(["Good".into(), worn, if hours > 0 { format!("{hours} hours of use") } else { String::new() }]))),
                1 => rows.push(Row::Warning("Windows warns that this disk may fail. Copy its files now".into())),
                2 => rows.push(Row::Warning("This disk is failing. Copy its files now".into())),
                _ => {}
            }
            rows.extend(on(disk).iter().map(bar));
        }
        // Drives whose disk isn't known, such as ones spread over several.
        rows.extend(drives.iter().filter(|d| !disks.iter().any(|k| d.0.get("disk") == Some(&id(k).as_str()))).map(|d| bar(&d)));
        add(Glyph::Storage, "Storage", name, rows);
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
        rows.push(Row::Fact("Memory", if bytes >= 1 << 28 { size_text(bytes).replace(".0 GB", " GB") } else { String::new() }));
        rows.push(Row::Fact("Driver", list([g.text("driver"), g.date("date")])));
        add(Glyph::Graphics, "Graphics", plain(&g.text("name")), rows);
    }

    let shown: Vec<String> = cards.iter().filter(|g| g.number("wide") > 0).map(|g| list([format!("{} × {}", g.number("wide"), g.number("tall")), if g.number("hz") > 1 { format!("{} Hz", g.number("hz")) } else { String::new() }])).collect();
    let screens = all("screen");
    let mut rows: Vec<Row> = shown.into_iter().map(|s| Row::Fact("Showing", s)).collect();
    let name = |s: &Found| {
        let (w, h) = (s.number("wide") as f32, s.number("tall") as f32);
        let inches = (w * w + h * h).sqrt() / 2.54;
        let model = s.text("name");
        list([if model.is_empty() { "Built-in".into() } else { model }, if inches > 5.0 { format!("about {inches:.0} inch") } else { String::new() }])
    };
    rows.extend(screens.iter().skip(1).map(|s| Row::Fact("Also", name(s))));
    add(Glyph::Screen, "Screen", screens.first().map(|s| name(s)).unwrap_or_default(), rows);

    let (w, license, tpm) = (one("windows"), one("license"), one("tpm"));
    if w.has("name") {
        let on = |known: bool, on: bool| if known { if on { "On" } else { "Off" } } else { "" }.to_owned();
        let mut rows = Vec::new();
        if license.has("status") && license.number("status") != 1 {
            rows.push(Row::Warning("Not activated".into()));
        }
        rows.extend([
            Row::Fact("Version", list([w.text("version"), format!("build {}", w.text("build")), w.text("bits")])),
            Row::Fact("Activated", if license.number("status") == 1 { "Yes".into() } else { String::new() }),
            Row::Fact("Set up on", w.date("installed")),
            Row::Fact("Started", w.date("started")),
            Row::Fact("Secure Boot", on(w.has("secure"), w.number("secure") == 1)),
            Row::Fact("TPM", if tpm.has("version") { tpm.0["version"].to_owned() } else { String::new() }),
        ]);
        add(Glyph::Windows, "System", w.text("name").replace("Microsoft ", ""), rows);
    }

    let (pc, bios, board) = (one("pc"), one("bios"), one("board"));
    let maker = |f: &Found| {
        let short = f.text("maker").split(',').next().unwrap_or_default().to_owned();
        let short = [" Inc.", " Inc", " Corporation", " Corp.", " Co.", " International", " Technology"].iter().fold(short, |s, end| s.strip_suffix(end).map(str::to_owned).unwrap_or(s));
        let model = f.text("model");
        // Many makers put their own name in the model as well.
        if model.to_lowercase().starts_with(&short.to_lowercase()) { model } else { format!("{short} {model}").trim().to_owned() }
    };
    add(Glyph::Pc, "PC", maker(pc), vec![
        Row::Fact("Name", pc.0.get("name").copied().unwrap_or_default().to_owned()),
        Row::Fact("Serial number", bios.text("serial")),
        Row::Fact("Motherboard", maker(board)),
        Row::Fact("BIOS", list([bios.text("version"), bios.date("date")])),
    ]);

    for b in all("battery") {
        let (new, full, charge) = (b.number("new"), b.number("full"), b.number("charge").min(100));
        let mut rows = vec![Row::Bar { left: "Charge".into(), right: format!("{charge}%"), share: charge as f32 / 100.0, tight: charge < 10 }];
        let holds = if new > 0 && full > 0 { (full as f32 / new as f32 * 100.0).min(100.0) } else { 0.0 };
        if holds > 0.0 && holds < 50.0 {
            rows.push(Row::Warning(format!("Worn out. It holds {holds:.0}% of what it did when new")));
        } else if holds > 0.0 {
            rows.push(Row::Fact("Health", format!("Holds {holds:.0}% of what it did when new")));
        }
        rows.push(Row::Fact("Charged", match b.number("cycles") {
            0 => String::new(),
            1 => "Once".into(),
            n => format!("{n} times"),
        }));
        let plugged = if b.number("state") == 1 { "On battery" } else { "Plugged in" };
        add(Glyph::Battery, "Battery", plugged.into(), rows);
    }

    let mut adapters = all("network");
    adapters.sort_by_key(|n| std::cmp::Reverse((n.number("online"), n.number("connected"))));
    let online = adapters.iter().any(|n| n.number("online") == 1);
    let mut rows = Vec::new();
    for n in adapters.iter().filter(|n| n.number("medium") != 10) {
        let kind = match n.number("medium") {
            1 | 9 => "Wi-Fi",
            14 => "Cable",
            _ => "Connection",
        };
        rows.push(Row::Name(plain(&n.text("name"))));
        rows.push(Row::Fact(kind, if n.number("connected") == 1 { list(["Connected".into(), link_speed(n.number("speed"))]) } else { "Not connected".into() }));
        rows.push(Row::Fact("IP address", n.text("address")));
        let mac = n.text("mac");
        let mac = if mac.len() == 12 && mac.is_ascii() { (0..6).map(|i| &mac[i * 2..i * 2 + 2]).collect::<Vec<_>>().join("-") } else { mac };
        rows.push(Row::Fact("MAC address", mac));
    }
    let name = if rows.is_empty() { String::new() } else if online { "Online".into() } else { "Not online".into() };
    if rows.is_empty() {
        rows.push(Row::Warning("No network adapter found. Its driver may be missing".into()));
    }
    add(Glyph::Network, "Network", name, rows);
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
#disk\nid\t0\nname\tSAMSUNG MZVLW256HEHP\nbytes\t256060514304\nmedia\t4\nbus\t17\nhealth\t0\nwear\t11\nhours\t9312\n\
#disk\nid\t1\nname\tST1000LM035-1RK172\nbytes\t1000204886016\nmedia\t3\nbus\t11\nhealth\t1\n\
#drive\nletter\tC:\nname\tWindows\nbytes\t255401988096\nfree\t18776065024\ndisk\t0\n\
#drive\nletter\tD:\nname\tData\nbytes\t1000202043392\nfree\t612406419456\ndisk\t1\n\
#windows\nname\tMicrosoft Windows 11 Home\nversion\t24H2\nbuild\t26100.2605\nbits\t64-bit\ninstalled\t2026-12-20\nstarted\t2026-12-22 21:23\nsecure\t1\n\
#license\nstatus\t5\n\
#pc\nmaker\tHP\nmodel\tHP Pavilion Laptop 15-cs0xxx\nname\tDESKTOP-EXAMPLE\n#bios\nserial\t5CD0000XYZ\nversion\tF.34\ndate\t2023-10-02\n\
#board\nmaker\tHP\nmodel\t8485\n\
#battery\ncharge\t84\nstate\t2\nnew\t41040\nfull\t29140\ncycles\t412\n\
#network\nname\tRealtek PCIe GbE Family Controller\nmedium\t14\nconnected\t0\nmac\t000000000000\n\
#network\nname\tIntel(R) Dual Band Wireless-AC 7265\nmedium\t9\nconnected\t1\nonline\t1\nspeed\t433000000\naddress\t192.168.0.12\nmac\t0A1B2C3D4E5F\n";

#[cfg(all(test, feature = "dev"))]
mod tests {
    use super::*;

    fn find<'a>(blocks: &'a [Block], title: &str) -> &'a Block {
        blocks.iter().find(|b| b.title == title).unwrap_or_else(|| panic!("no {title} in {blocks:#?}"))
    }

    #[test]
    fn puts_it_in_words() {
        let b = sample();
        assert_eq!(find(&b, "Processor").name, "Intel Core i5-8250U");
        assert_eq!(find(&b, "Memory").name, "8 GB DDR4");
        assert!(find(&b, "Memory").rows.contains(&Row::Fact("Slots", "1 of 2 filled".into())));
        let storage = &find(&b, "Storage").rows;
        assert_eq!(find(&b, "Storage").name, "587.8 GB free of 1.1 TB");
        assert_eq!(storage[..2], [Row::Name("256 GB NVMe SSD".into()), Row::Fact("Model", "SAMSUNG MZVLW256HEHP".into())]);
        assert_eq!(storage[2], Row::Fact("Health", "Good, 11% worn, 9312 hours of use".into()));
        assert!(matches!(&storage[3], Row::Bar { left, right, tight: true, .. } if left == "C: Windows" && right == "17.5 GB free of 237.9 GB"), "{storage:?}");
        assert!(matches!(&storage[6], Row::Warning(_)) && matches!(&storage[7], Row::Bar { tight: false, .. }));
        assert_eq!(b.iter().filter(|b| b.title == "Graphics").nth(1).unwrap().rows[0], Row::Warning("Its driver isn't installed".into()));
        assert_eq!(find(&b, "System").rows[0], Row::Warning("Not activated".into()));
        assert_eq!(find(&b, "PC").name, "HP Pavilion Laptop 15-cs0xxx");
        assert_eq!(find(&b, "Battery").rows[1], Row::Fact("Health", "Holds 71% of what it did when new".into()));
        let network = find(&b, "Network");
        assert_eq!((network.name.as_str(), &network.rows[0]), ("Online", &Row::Name("Intel Dual Band Wireless-AC 7265".into())));
        assert!(network.rows.contains(&Row::Fact("MAC address", "0A-1B-2C-3D-4E-5F".into())));
        let text = text(&b);
        assert!(text.starts_with("Processor: Intel Core i5-8250U\r\n  Cores: 4, 8 threads\r\n") && text.contains("\r\n  256 GB NVMe SSD\r\n    Model: SAMSUNG MZVLW256HEHP\r\n") && text.contains("    C: Windows: 17.5 GB free of 237.9 GB"));
    }

    #[test]
    fn leaves_out_what_isnt_known() {
        let b = blocks("#pc\nmaker\tTo Be Filled By O.E.M.\nmodel\tSystem Product Name\n#bios\nserial\tDefault string\n#board\nmaker\tMicro-Star International Co., Ltd.\nmodel\tB450M\n#ram\ntotal\t17100000000\nfree\t9000000000\n#stick\nbytes\t8589934592\ntype\t26\nspeed\t1600\nmaker\tUnknown\n#stick\nbytes\t8589934592\ntype\t26\nspeed\t1600\npart\tABC\n");
        assert_eq!((find(&b, "PC").name.as_str(), &find(&b, "PC").rows[..]), ("", &[Row::Fact("Motherboard", "Micro-Star B450M".into())][..]));
        let memory = find(&b, "Memory");
        assert_eq!(memory.name, "16 GB DDR4");
        assert_eq!(memory.rows[1..], [Row::Fact("Module", "8 GB, 3200 MT/s".into()), Row::Fact("Module", "8 GB, 3200 MT/s, ABC".into())]);
        assert_eq!(["AMD Ryzen 5 3600 6-Core Processor", "Intel(R) Core(TM) i7-4770 CPU @ 3.40GHz", "Intel(R) N100"].map(processor), ["AMD Ryzen 5 3600", "Intel Core i7-4770", "Intel N100"]);
        assert!(matches!(find(&b, "Network").rows[0], Row::Warning(_)));
        assert!(b.iter().all(|b| !["Battery", "System", "Storage", "Processor", "Screen"].contains(&b.title)));
        assert_eq!((date("2024-08-19"), date("2026-12-22 21:23"), date("?")), ("19 Aug 2024".into(), "22 Dec 2026, 21:23".into(), "?".into()));
        assert_eq!([256_060_514_304, 1_000_204_886_016, 960_197_124_096, 2_500_000_000_000].map(label_size), ["256 GB", "1 TB", "960 GB", "2.5 TB"]);
        assert_eq!([100_000_000, 2_500_000_000, 1_000_000_000].map(link_speed), ["100 Mbit/s", "2.5 Gbit/s", "1 Gbit/s"]);
    }

    #[test]
    fn names_a_single_disk() {
        let b = blocks("#disk\nid\t1\nname\tKingston DataTraveler\nbytes\t31000000000\nbus\t7\nhealth\t0\n#disk\nid\t0\nname\tCT240\nbytes\t240057409536\nmedia\t4\nbus\t11\nhealth\t0\n#drive\nletter\tE:\nname\tInstaller\nbytes\t30900000000\nfree\t20900000000\ndisk\t1\n#drive\nletter\tC:\nbytes\t239000000000\nfree\t120000000000\ndisk\t0\n");
        let storage = find(&b, "Storage");
        assert_eq!((storage.name.as_str(), &storage.rows[0], &storage.rows[3]), ("240 GB SSD", &Row::Fact("Model", "CT240".into()), &Row::Name("31 GB USB drive".into())));
        assert_eq!(storage.rows.iter().filter(|r| matches!(r, Row::Bar { .. })).count(), 2);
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
        let blocks = read(&std::env::temp_dir().join("pm installer specs-test")).unwrap();
        println!("{}", text(&blocks));
        for title in ["Processor", "Memory", "Storage", "System"] {
            let block = find(&blocks, title);
            // Disks of a virtual PC can be nameless.
            assert!(!block.name.is_empty() || title == "Storage" && !block.rows.is_empty(), "{title}");
        }
    }
}
