//! The logs of earlier runs: finding them, how each run went, and deleting old ones.

use crate::{book::Folders, trouble::Trouble, when};
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

/// What the log of a crash is called, in place of the PC's name.
pub const CRASH: &str = "Crash";

/// What's behind the PC's name in the name of a report about its parts. No PC has a space in its own.
pub const CHECKUP: &str = "troubleshooting";

/// The same for what a sync did.
pub const SYNC: &str = "sync";

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub file: PathBuf,
    /// The PC it's about.
    pub pc: String,
    /// `23-12-2026 2:05 PM`.
    pub when: String,
    /// The same with the year first and down to the second, to sort by.
    pub stamp: String,
    /// Days since 1970.
    pub day: i64,
    /// How it went, once the file has been read.
    pub count: Option<Count>,
}

impl Entry {
    /// `date` and `time` are as in the name of its file.
    pub fn new(file: PathBuf, pc: &str, date: &str, time: &str) -> Option<Entry> {
        Some(Entry { file, pc: pc.into(), when: when::both(date, time), stamp: format!("{date} {time}"), day: day(date)?, count: None })
    }

    pub fn crash(&self) -> bool {
        self.pc == CRASH
    }

    /// It's about apps or commands, and not a crash, a report about the PC or a sync.
    pub fn run(&self) -> bool {
        !self.crash() && ![CHECKUP, SYNC].iter().any(|what| self.pc.ends_with(&format!(" {what}")))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Count {
    pub ok: usize,
    pub failed: usize,
    pub unsure: usize,
}

/// All logs, newest first: those on the drive, and those on this PC from runs whose drive was
/// gone at the end. With `read`, it also says how each run went.
pub fn list(folders: &Folders, read: bool) -> Vec<Entry> {
    let mut all: Vec<Entry> = [folders.logs(), folders.logs_here()]
        .iter()
        .filter_map(|dir| fs::read_dir(dir).ok())
        .flatten()
        .flatten()
        .filter_map(|file| entry(&file.path()))
        .collect();
    all.sort_by_cached_key(|e| Reverse((e.stamp.clone(), e.file.clone())));
    if read {
        for e in &mut all {
            e.count = fs::read(&e.file).ok().map(|text| count(&String::from_utf8_lossy(&text)));
        }
    }
    all
}

/// Whether this file is one of them, going by its name.
pub fn is_log(file: &Path) -> bool {
    entry(file).is_some()
}

/// Files are called `PC 2026-12-23 14-05-09.txt`. Anything else in the folder isn't a log.
fn entry(file: &Path) -> Option<Entry> {
    let name = file.file_name()?.to_str()?.strip_suffix(".txt")?;
    if name == "crash" {
        // From before crashes had their time in the name.
        let since = fs::metadata(file).ok()?.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
        let day = (since.as_secs() / 86400) as i64;
        return Entry::new(file.to_owned(), CRASH, &date(day), "").map(|e| Entry { when: when::day_first(&date(day)), ..e });
    }
    let mut parts = name.rsplitn(3, ' ');
    let (time, date, pc) = (parts.next()?, parts.next()?, parts.next()?);
    let clock: Vec<&str> = time.split('-').collect();
    if clock.len() != 3 || !clock.iter().all(|p| p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    Entry::new(file.to_owned(), pc, date, time)
}

/// Counts the lines the queue writes, one for each app or command.
pub fn count(text: &str) -> Count {
    let mut n = Count::default();
    for result in text.lines().filter(|l| !l.starts_with(' ')).filter_map(|l| l.rsplit_once(": ")).map(|(_, r)| r) {
        match result {
            r if r.starts_with("ok, ") => n.ok += 1,
            r if r.starts_with("NOT CONFIRMED, ") => n.unsure += 1,
            "FAILED" => n.failed += 1,
            _ => {}
        }
    }
    n
}

/// Those from more than `days` days before `today`.
pub fn older(all: &[Entry], days: i64, today: i64) -> Vec<PathBuf> {
    all.iter().filter(|e| today - e.day > days).map(|e| e.file.clone()).collect()
}

/// Deletes these and returns how many went.
pub fn delete(folders: &Folders, which: &[PathBuf]) -> Result<usize, Trouble> {
    let mut gone = 0;
    let mut trouble = None;
    for file in which {
        match fs::remove_file(file) {
            Ok(()) => gone += 1,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => trouble = trouble.or(Some(Trouble::io("Couldn't delete every log", &e).path("File", file))),
        }
    }
    // Nothing of the app stays on a PC without a reason. Only empty folders can be removed this way.
    let _ = fs::remove_dir(folders.logs_here());
    trouble.map_or(Ok(gone), |t| Err(t.fact("Deleted", format!("{gone} of {}", which.len()))))
}

/// Days since 1970 of a date such as `2026-12-23`.
pub fn day(date: &str) -> Option<i64> {
    let parts: Vec<i64> = date.split('-').map(|p| p.parse().ok()).collect::<Option<_>>()?;
    let [y, m, d] = parts[..] else { return None };
    if date.len() != 10 || !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    // Years that start in March have their leap day at the end.
    let y = if m <= 2 { y - 1 } else { y };
    let of_year = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    Some(y * 365 + y / 4 - y / 100 + y / 400 + of_year - 719_468)
}

/// The other way round.
pub fn date(day: i64) -> String {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let of_era = z.rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let m = (5 * of_year + 2) / 153;
    let (d, m) = (of_year - (153 * m + 2) / 5 + 1, if m < 10 { m + 3 } else { m - 9 });
    format!("{:04}-{m:02}-{d:02}", year + era * 400 + (m <= 2) as i64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_go_both_ways() {
        assert_eq!((day("1970-01-01"), day("2000-03-01"), day("2024-02-29")), (Some(0), Some(11017), Some(19782)));
        for d in (0..60_000).step_by(7).chain([19782, 11016, 11017, 47540, 47541]) {
            assert_eq!(day(&date(d)), Some(d), "{}", date(d));
        }
        assert!(["", "2026-13-01", "2026-1-1", "today", "2026-12-23-1"].iter().all(|d| day(d).is_none()));
    }

    #[test]
    fn lists_reads_and_deletes_only_logs() {
        let base = std::env::temp_dir().join(format!("pm installer logs-{}", std::process::id()));
        let folders = Folders { root: base.join("drive"), work: base.join("pc\\work") };
        fs::create_dir_all(folders.logs()).unwrap();
        fs::create_dir_all(folders.logs_here()).unwrap();
        let text = "PC-1, 23-12-2026 2:05 PM\r\n\r\n7-Zip: ok, 0:07\r\nChrome: ok, 0:41, needs a restart\r\nDiscord: NOT CONFIRMED, 0:02\r\n    Why: it: ok, 1\r\nZoom: FAILED\r\n    The installer failed\r\nLast: cancelled before it started\r\nShop details: left on this PC\r\n";
        // Going by what's shown, the one from October would come first.
        for (dir, name) in [(folders.logs(), "PC-1 2026-12-23 14-05-09.txt"), (folders.logs(), "PC-2 2026-12-23 09-00-00.txt"), (folders.logs_here(), "PC-1 2026-10-31 10-00-00.txt"), (folders.logs(), "Crash 2026-09-01 10-00-00.txt"), (folders.logs(), "PC-2 troubleshooting 2026-08-01 10-00-00.txt")] {
            fs::write(dir.join(name), text).unwrap();
        }
        let others = ["apps.toml.bak", "apps.damaged.toml", "my notes.txt", "notes 2026-01-01 x.txt"];
        others.iter().for_each(|name| fs::write(folders.logs().join(name), "keep").unwrap());

        assert!(list(&folders, false).iter().all(|e| e.count.is_none()));
        let all = list(&folders, true);
        assert_eq!(all.iter().map(|e| (e.pc.as_str(), e.when.as_str())).collect::<Vec<_>>(), [("PC-1", "23-12-2026 2:05 PM"), ("PC-2", "23-12-2026 9:00 AM"), ("PC-1", "31-10-2026 10:00 AM"), ("Crash", "01-09-2026 10:00 AM"), ("PC-2 troubleshooting", "01-08-2026 10:00 AM")]);
        assert_eq!(all[0].count, Some(Count { ok: 2, failed: 1, unsure: 1 }));
        assert!(all[3].crash());
        assert_eq!(all.iter().filter(|e| e.run()).count(), 3);

        let today = day("2026-12-23").unwrap();
        assert_eq!([0, 52, 53, 54, 400].map(|days| older(&all, days, today).len()), [3, 3, 2, 2, 0]);
        assert_eq!(delete(&folders, &older(&all, 52, today)), Ok(3));
        assert_eq!(list(&folders, false).len(), 2);
        assert!(others.iter().all(|name| folders.logs().join(name).exists()) && !folders.logs_here().exists());
        // One that's in use says so, and the rest still go.
        let one = folders.logs().join("PC-1 2026-12-23 14-05-09.txt");
        let _open = crate::files::lock(&one).unwrap();
        assert!(delete(&folders, &[one]).unwrap_err().detail.contains("0 of 1"));
        drop(_open);
        fs::remove_dir_all(&base).unwrap();
    }
}
