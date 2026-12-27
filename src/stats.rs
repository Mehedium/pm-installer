//! A record of every install, kept on the drive to learn from later: on what kind of PC, where it
//! went, how long it took and how that compares with the estimate. It only leaves the drive for the
//! shop's own PC, with Sync.
//!
//! One line each in `stats\installs.csv`, which Excel can open. PCs are only known by their make
//! and parts. Names of people and computers, serial numbers and addresses are left out.

use crate::{
    book::Folders,
    pc::Pc,
    queue::{Item, Job, Run, State},
    update::VERSION,
};
use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    time::Duration,
};

/// What an install leaves behind besides its result.
#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// How long copying and checking took.
    pub copied: Duration,
    /// Installed without a copy on the PC.
    pub straight: bool,
    /// What the estimate said, in seconds.
    pub expected: f32,
    pub ran: Duration,
    /// When a command opened a window of its own. `ran` ends there too.
    pub opened: Option<Duration>,
    /// How long PowerShell took to start for it, and whether it had been started ahead.
    pub start: Option<Duration>,
    pub ahead: bool,
    /// Another install ran at the same time.
    pub beside: bool,
    pub code: Option<u32>,
    pub folder: String,
    pub version: String,
    /// It ran silently and nothing came of it, so its own window may help.
    pub try_window: bool,
}

const COLUMNS: &str = "Date,PM Installer,PC,Processor,Threads,Memory GB,Windows disk,Windows,Slowness,Name,Type,Asks questions,Straight from drive,Size MB,Copy s,Estimate s,Install s,Beside others,Result,Exit code,Reason,Installed to,Version,Whole run estimate s,Whole run s";

pub fn file(folders: &Folders) -> PathBuf {
    folders.root.join("stats\\installs.csv")
}

/// How many installs are on record.
pub fn count(folders: &Folders) -> usize {
    fs::read(file(folders)).map_or(0, |all| all.iter().filter(|b| **b == b'\n').count().saturating_sub(1))
}

/// A folder without the name of the person it belongs to.
fn nameless(folder: &str) -> String {
    let lower = folder.to_lowercase();
    // Lowercase letters can take more bytes, so the place only counts if both agree on it.
    let Some(at) = lower.find("\\users\\").map(|i| i + 7).filter(|i| folder.is_char_boundary(*i) && lower.len() == folder.len()) else {
        return if lower.contains("\\users\\") { "A user's folder".into() } else { folder.to_owned() };
    };
    let rest = folder[at..].find('\\').map_or("", |i| &folder[at + i..]);
    if lower[at..].starts_with("public") { folder.to_owned() } else { format!("{}%USERNAME%{rest}", &folder[..at]) }
}

fn cell(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.contains([',', '"', ';']) { format!("\"{}\"", text.replace('"', "\"\"")) } else { text }
}

fn row(item: &Item, pc: &Pc, run: &Run, date: &str) -> Option<String> {
    let f = &item.facts;
    let yes = |b: bool| if b { "yes" } else { "no" }.to_owned();
    let result = match &item.state {
        State::Done { sure: true, restart: true, .. } => "installed, needs a restart",
        State::Done { sure: true, .. } => "installed",
        State::Done { .. } => "not confirmed",
        State::Failed if item.cancelling() => "cancelled",
        State::Failed => "failed",
        _ => return None,
    };
    let (kind, asks, size) = match &item.job {
        Job::App(a) => (a.type_text(), yes(!a.quiet()), format!("{:.1}", a.size() as f64 / 1_048_576.0)),
        Job::Command(_) => ("Command".to_owned(), String::new(), String::new()),
    };
    let app = matches!(item.job, Job::App(_));
    let secs = |s: f32| format!("{s:.1}");
    let cells = [
        date.to_owned(),
        VERSION.to_owned(),
        pc.model.clone(),
        pc.cpu.clone(),
        pc.threads.to_string(),
        format!("{:.0}", pc.memory_gb),
        pc.disk.label().to_owned(),
        // Without the memory, which has its own column.
        pc.windows.split(',').next().unwrap_or_default().to_owned(),
        format!("{:.2}", pc.slowness()),
        item.job.name().to_owned(),
        kind,
        asks,
        if app { yes(f.straight) } else { String::new() },
        size,
        if app { secs(f.copied.as_secs_f32()) } else { String::new() },
        secs(f.expected),
        secs(f.ran.as_secs_f32()),
        yes(f.beside),
        result.to_owned(),
        f.code.map(|c| c.to_string()).unwrap_or_default(),
        item.trouble.as_ref().map(|t| t.what.clone()).unwrap_or_default(),
        nameless(&f.folder),
        f.version.clone(),
        secs(run.expected),
        secs(run.took.as_secs_f32()),
    ];
    Some(cells.map(|c| cell(&c)).join(",") + "\r\n")
}

/// The lines for a finished run.
pub fn rows(run: &Run, pc: &Pc, date: &str) -> String {
    run.items.iter().filter_map(|i| row(i, pc, run, date)).collect()
}

/// Adds lines to the record. Fails when the drive is gone or the file is open in Excel.
pub fn add(folders: &Folders, rows: &str) -> io::Result<()> {
    let file = file(folders);
    // Without this, a drive that's gone could come back as a new folder on another one.
    if !folders.root.is_dir() {
        return Err(io::ErrorKind::NotFound.into());
    }
    fs::create_dir_all(file.parent().unwrap())?;
    let mut out = fs::OpenOptions::new().create(true).append(true).open(file)?;
    // The mark in front tells Excel it's UTF-8.
    let head = if out.metadata()?.len() == 0 { format!("\u{feff}{COLUMNS}\r\n") } else { String::new() };
    out.write_all((head + rows).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        book::{App, Command},
        installer::Kind,
        pc::{Disk, tests::pc},
        trouble::Trouble,
    };

    #[test]
    fn leaves_out_names_of_people() {
        assert_eq!(nameless("C:\\Users\\Rahim Uddin\\AppData\\Local\\Zoom"), "C:\\Users\\%USERNAME%\\AppData\\Local\\Zoom");
        assert_eq!(nameless("c:\\users\\রহিম"), "c:\\users\\%USERNAME%");
        assert_eq!(nameless("C:\\Users\\Public\\App"), "C:\\Users\\Public\\App");
        assert_eq!(nameless("C:\\Program Files\\7-Zip"), "C:\\Program Files\\7-Zip");
        assert_eq!(nameless(""), "");
    }

    #[test]
    fn adds_a_line_for_each_install() {
        let base = std::env::temp_dir().join(format!("pm installer stats-{}", std::process::id()));
        let folders = Folders { root: base.clone(), work: base.join("work") };
        let app = App { id: "x".into(), name: "Say \"hi\", app".into(), file: "x.exe".into(), kind: Kind::Nsis, args: "/S".into(), silent: true, ..App::default() };
        let command = Command { id: "c".into(), name: "Tidy".into(), script: String::new(), sha256: String::new(), ..Command::default() };
        let facts = Facts { copied: Duration::from_millis(1500), expected: 12.0, ran: Duration::from_secs(9), beside: true, code: Some(0), folder: "C:\\Users\\Rahim\\App".into(), version: "2.1".into(), ..Facts::default() };
        let done = State::Done { took: Duration::from_secs(9), sure: true, restart: false };
        let failed = Trouble::new("The command failed", "It\nbroke", "");
        let run = Run {
            items: vec![Item { state: done, facts, ..Item::new(Job::App(app.clone())) }, Item { state: State::Skipped, ..Item::new(Job::App(app)) }, Item { state: State::Failed, trouble: Some(failed), ..Item::new(Job::Command(command)) }],
            expected: 14.0,
            took: Duration::from_secs(11),
            ..Run::default()
        };
        let rows = rows(&run, &pc("AMD Ryzen 5", 12, 3600, 16.0, Disk::Ssd), "2026-12-23 10:00");
        assert!(add(&folders, &rows).is_err(), "a drive that's gone isn't made up");
        fs::create_dir_all(&base).unwrap();
        assert_eq!(count(&folders), 0);
        add(&folders, &rows).unwrap();
        add(&folders, &rows).unwrap();
        assert_eq!(count(&folders), 4, "the one that never started isn't an install");
        let text = fs::read_to_string(file(&folders)).unwrap();
        let _ = fs::remove_dir_all(&base);
        assert!(text.contains("\"Say \"\"hi\"\", app\",NSIS,no,no,0.0,1.5,12.0,9.0,yes,installed,0,,C:\\Users\\%USERNAME%\\App,2.1,14.0,11.0\r\n"), "{text}");
        assert!(!text.contains("Rahim") && text.matches("Date,PM Installer").count() == 1);
        // Every line has every column.
        let commas = |l: &str| l.split('"').step_by(2).map(|part| part.matches(',').count()).sum::<usize>();
        assert!(text.lines().all(|l| commas(l) == COLUMNS.matches(',').count()), "{text}");
    }
}
