//! Sync: makes the copy on the main PC and the one on the flash drive the same again.
//!
//! Both keep a record of how things were when they last were the same, `sync.toml`. Each side is
//! compared with that, which says who changed what without trusting a clock. Those of customers' PCs
//! are often wrong.
//!
//! `apps.toml` is compared by its text, without knowing what most of it means. So whatever a later
//! version keeps in there comes along by itself:
//! - A list whose entries have an `id` is compared entry by entry. The files of an entry are listed
//!   in its `files`, and are in a folder named after both, such as `apps\vlc` for `[[app]]`.
//! - Anything else is compared as a whole, with all files in the folder of its name, such as `shop`.
//! - Each setting counts by itself.
//!
//! Files are copied beside the old ones, checked and then swapped, and `apps.toml` follows right
//! after. What a pulled drive leaves halfway is put back by [`mend`]. The records come last, so a
//! sync that was cut short just goes on the next time.
//!
//! Either copy can do it. The one on the drive finds the main PC by what the record says, and only
//! if that has the same record. So it stays quiet at customers.

use crate::{
    book::{Book, Folders},
    bookmarks,
    files::{self, Record},
    logs, stats,
    steps::listed,
    tasks,
    trouble::Trouble,
    update, when, win,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use toml::{Table, Value};

/// The record, beside `apps.toml`.
const RECORD: &str = "sync.toml";
/// The same once more, in case that one gets damaged.
const SPARE: &str = "logs\\sync.toml.bak";
/// What a run finds out by itself. It never counts as a change.
const LEARNED: [&str; 2] = ["usual", "listed_as"];
/// Settings about the very place they're in.
const OWN: [&str; 2] = ["main_folder", "drive_speed"];
const SETTINGS: &str = "settings";
/// An app's picture. The list doesn't mention it.
const ICON: &str = "icon.ico";
/// What an item is called that isn't in `apps.toml`: the logs, if all of them are gone on one side,
/// and the order of a list.
const LOGS: &str = "logs";
const ORDER: &str = "order";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Pc,
    Drive,
}

impl Side {
    pub const BOTH: [Side; 2] = [Side::Pc, Side::Drive];

    pub fn other(self) -> Side {
        if self == Side::Pc { Side::Drive } else { Side::Pc }
    }

    pub fn name(self) -> &'static str {
        if self == Side::Pc { "this PC" } else { "the flash drive" }
    }
}

/// The name of a list and the id of an entry in it. The id is empty for anything that isn't a list.
type Key = (String, String);

/// How one thing is on one side.
#[derive(Clone, Debug, PartialEq)]
struct State {
    /// Without what was learned.
    value: Value,
    /// Its files that aren't in the value itself.
    beside: Vec<Record>,
}

impl State {
    fn files(&self) -> Vec<Record> {
        let own = self.value.get("files").cloned().and_then(|v| v.try_into::<Vec<Record>>().ok());
        own.unwrap_or_default().into_iter().chain(self.beside.iter().cloned()).collect()
    }
}

/// What someone would see as nothing at all, such as shop details nobody has filled in.
fn blank(value: &Value) -> bool {
    match value {
        Value::String(s) => s.is_empty(),
        Value::Boolean(b) => !b,
        Value::Integer(n) => *n == 0,
        Value::Array(a) => a.is_empty(),
        Value::Table(t) => t.values().all(blank),
        _ => false,
    }
}

fn id_of(entry: &Value) -> Option<&str> {
    entry.get("id")?.as_str().filter(|id| !id.is_empty())
}

/// The folder with the files of a thing.
fn folder((name, id): &Key) -> String {
    if id.is_empty() { name.clone() } else { format!("{name}s\\{id}") }
}

fn ending(path: &Path, with: &str) -> PathBuf {
    path.with_added_extension(with)
}

/// Everything in `apps.toml` that's compared by itself.
fn entries(book: &Table) -> Vec<(Key, Value)> {
    let mut all = Vec::new();
    for (name, value) in book {
        match value {
            Value::Table(t) if name == SETTINGS => all.extend(t.iter().filter(|(k, _)| !OWN.contains(&k.as_str())).map(|(k, v)| ((name.clone(), k.clone()), v.clone()))),
            Value::Array(list) if list.iter().all(|e| id_of(e).is_some()) => all.extend(list.iter().map(|e| {
                let mut entry = e.clone();
                if let Value::Table(t) = &mut entry {
                    t.retain(|k, _| !LEARNED.contains(&k));
                }
                ((name.clone(), id_of(e).unwrap_or_default().to_owned()), entry)
            })),
            _ => all.push(((name.clone(), String::new()), value.clone())),
        }
    }
    all
}

/// The same with the files that belong to each. `beside` has paths that start at the root.
fn states(book: &Table, beside: &[Record]) -> BTreeMap<Key, State> {
    let of = |key: &Key| {
        let start = folder(key) + "\\";
        let its = beside.iter().filter_map(|r| Some(Record { path: r.path.strip_prefix(&start)?.to_owned(), ..r.clone() }));
        if key.0 == SETTINGS { Vec::new() } else { its.collect() }
    };
    let all = entries(book).into_iter().map(|(key, value)| (key.clone(), State { value, beside: of(&key) }));
    all.filter(|(_, state)| !(blank(&state.value) && state.beside.is_empty())).collect()
}

/// The names of the lists whose entries have an id.
fn lists(book: &Table) -> impl Iterator<Item = &String> {
    book.iter().filter(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty() && a.iter().all(|e| id_of(e).is_some()))).map(|(name, _)| name)
}

/// The order of one of them.
fn ids(book: &Table, name: &str) -> Vec<String> {
    book.get(name).and_then(Value::as_array).into_iter().flatten().filter_map(|e| id_of(e).map(str::to_owned)).collect()
}

/// The order of `lead`, with what only `other` has behind what it's behind there.
fn woven(lead: &[String], other: &[String]) -> Vec<String> {
    let mut all = lead.to_vec();
    for (n, id) in other.iter().enumerate() {
        if !all.contains(id) {
            let before = other[..n].iter().rev().find_map(|b| all.iter().position(|a| a == b));
            all.insert(before.map_or(0, |at| at + 1), id.clone());
        }
    }
    all
}

fn find<'a>(book: &'a Table, (name, id): &Key) -> Option<&'a Value> {
    book.get(name)?.as_array()?.iter().find(|e| id_of(e) == Some(id))
}

/// Puts a value in its place, or takes it out.
fn set(book: &mut Table, (name, id): &Key, value: Option<Value>) {
    if id.is_empty() {
        match value {
            Some(value) => _ = book.insert(name.clone(), value),
            None => _ = book.remove(name),
        }
    } else if name == SETTINGS {
        let Value::Table(all) = book.entry(name.clone()).or_insert_with(|| Value::Table(Table::new())) else { return };
        match value {
            Some(value) => _ = all.insert(id.clone(), value),
            None => _ = all.remove(id),
        }
    } else {
        let Value::Array(list) = book.entry(name.clone()).or_insert_with(|| Value::Array(Vec::new())) else { return };
        let at = list.iter().position(|e| id_of(e) == Some(id));
        match (at, value) {
            (Some(at), Some(value)) => list[at] = value,
            (Some(at), None) => _ = list.remove(at),
            (None, Some(value)) => list.push(value),
            (None, None) => {}
        }
    }
}

/// What an entry has learned. Nothing blank.
fn learned(entry: Option<&Value>) -> [Option<Value>; 2] {
    LEARNED.map(|name| entry?.get(name).filter(|v| !blank(v)).cloned())
}

/// `entry` with what was learned.
fn teach(mut entry: Value, what: &[Option<Value>; 2]) -> Value {
    if let Value::Table(t) = &mut entry {
        for (name, value) in LEARNED.iter().zip(what) {
            match value {
                Some(value) => _ = t.insert((*name).to_owned(), value.clone()),
                None => _ = t.remove(*name),
            }
        }
    }
    entry
}

/// The way this version writes it, so one an older version wrote doesn't look changed. What this
/// version doesn't know stays.
fn normal(book: &Table) -> Result<Table, String> {
    let read = Book::parse(&toml::to_string(book).map_err(|e| e.to_string())?)?;
    let mut out = Table::try_from(read).map_err(|e| e.to_string())?;
    for (name, value) in book {
        if !out.contains_key(name) && !blank(value) {
            out.insert(name.clone(), value.clone());
        }
    }
    Ok(out)
}

/// How everything was when both sides were the same.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Past {
    /// The same on two copies that were synced with each other.
    id: String,
    turn: u32,
    /// Only to show it.
    date: String,
    /// Where the copy on the main PC is.
    pc: String,
    logs: Vec<String>,
    /// The ids of each list, since `book` has them in no order.
    order: BTreeMap<String, Vec<String>>,
    beside: Vec<Record>,
    book: Table,
}

impl Past {
    fn read(root: &Path) -> Option<Past> {
        let one = |path: &str| {
            let past: Past = toml::from_str(&fs::read_to_string(root.join(path)).ok()?).ok()?;
            let book = normal(&past.book).ok()?;
            (!past.id.is_empty()).then_some(Past { book, ..past })
        };
        one(RECORD).or_else(|| one(SPARE))
    }

    fn write(&self, root: &Path) -> io::Result<()> {
        let text = toml::to_string_pretty(self).map_err(io::Error::other)?;
        put_text(&root.join(RECORD), &text)?;
        // The first one is what counts.
        let _ = put_text(&root.join(SPARE), &text);
        Ok(())
    }

    /// What both sides have in common. With several drives, or after a backup was put back, the
    /// records aren't the same any more, and only the older one is true for both.
    fn of(roots: [&Path; 2]) -> (Option<Past>, u32) {
        let [ours, theirs] = roots.map(Past::read);
        let last = [&ours, &theirs].into_iter().flatten().map(|p| p.turn).max().unwrap_or(0);
        let past = match (ours, theirs) {
            // Two that are as old and not the same come from syncs with two other copies.
            (Some(a), Some(b)) if a.id == b.id && (a.turn != b.turn || a == b) => Some(if a.turn < b.turn { a } else { b }),
            _ => None,
        };
        (past, last)
    }
}

/// Writes a file beside the old one and swaps it in.
fn put_text(to: &Path, text: &str) -> io::Result<()> {
    use std::io::Write;
    let fresh = ending(to, "new");
    let mut file = fs::File::create(&fresh)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    files::rename(&fresh, to)
}

/// The list of the other copy, and what to say if it had to be put right. A damaged or missing one
/// comes from its backup. Nothing is written without `touch`.
fn list_of(f: &Folders, side: Side, touch: bool) -> Result<(Table, Option<String>), Trouble> {
    let (path, spare) = (f.root.join("apps.toml"), f.logs().join("apps.toml.bak"));
    let read = |path: &Path| -> io::Result<Table> {
        let text = fs::read_to_string(path)?;
        let odd = |e: String| io::Error::new(io::ErrorKind::InvalidData, e);
        // What's left of a file when a drive was pulled out.
        if text.trim().is_empty() {
            return Err(odd("It's empty".into()));
        }
        toml::from_str::<Table>(&text).map_err(|e| e.message().to_owned()).and_then(|t| normal(&t)).map_err(odd)
    };
    let how = match read(&path) {
        Ok(list) => return Ok((list, None)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => "missing",
        Err(e) if e.kind() == io::ErrorKind::InvalidData => "damaged",
        Err(e) => return Err(Trouble::io(format!("Couldn't read the app list on {}", side.name()), &e).path("File", &path)),
    };
    let list = read(&spare).ok();
    if list.is_none() && how == "missing" {
        // Only the program is on it so far.
        return Ok((Table::try_from(Book::default()).unwrap_or_default(), None));
    }
    if touch {
        let failed = |e: io::Error| Trouble::io(format!("Couldn't put the app list on {} right", side.name()), &e).path("File", &path);
        if how == "damaged" {
            files::rename(&path, &f.logs().join("apps.damaged.toml")).or_else(|_| fs::remove_file(&path)).map_err(failed)?;
        }
        if list.is_some() {
            fs::read_to_string(&spare).and_then(|text| put_text(&path, &text)).map_err(failed)?;
        }
    }
    let rest = if list.is_some() { "Its backup is back in place" } else { "Its backup was too, so it starts empty" };
    let list = list.unwrap_or_else(|| Table::try_from(Book::default()).unwrap_or_default());
    Ok((list, Some(format!("The app list on {} was {how}. {rest}", side.name()))))
}

/// The files of a thing that the list doesn't mention, with paths that start at the root.
fn unlisted(folders: &Folders, key: &Key) -> Result<Vec<Record>, Trouble> {
    let missing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
    let dir = folder(key);
    let failed = |path: &Path, e: &io::Error| Trouble::io(format!("Couldn't read {}", path.file_name().unwrap_or_default().display()), e).path("File", path);
    let list = match files::list(&folders.root.join(&dir)) {
        _ if !key.1.is_empty() => vec![PathBuf::from(ICON)],
        Err(e) if !missing(&e) => return Err(failed(&folders.root.join(&dir), &e)),
        list => list.unwrap_or_default(),
    };
    let mut all = Vec::new();
    for path in list {
        let name = path.file_name().unwrap_or_default().to_string_lossy().to_lowercase();
        if name == "desktop.ini" || name == "thumbs.db" || name.ends_with(".new") {
            continue;
        }
        let path = format!("{dir}\\{}", path.display());
        let file = folders.root.join(&path);
        match files::lock(&file).and_then(|f| files::hash(f, None, &mut |_| true)) {
            Ok((sha256, size)) => all.push(Record { path, size, sha256 }),
            Err(e) if missing(&e) => {}
            Err(e) => return Err(failed(&file, &e)),
        }
    }
    Ok(all)
}

/// One of the two copies.
#[derive(Clone)]
struct Copy {
    side: Side,
    folders: Folders,
    book: Table,
    items: BTreeMap<Key, State>,
    /// Their names and sizes.
    logs: BTreeMap<String, u64>,
    /// The lines of the install data, with the names of the columns first. None if something else
    /// has the file.
    installs: Option<Vec<String>>,
    /// What can't be compared, by its key, with its name and why.
    unread: BTreeMap<Key, (String, Trouble)>,
    /// The hash of `apps.toml` when it was read.
    seen: Option<String>,
    /// How large a file can be on this drive, if there's a limit.
    largest: Option<u64>,
}

/// Why something can't be taken from a side.
#[derive(Clone, Debug, PartialEq)]
struct Flaw {
    said: String,
    fix: String,
}

impl Copy {
    /// Only what's really not there counts as missing. A drive that stops answering for a moment must
    /// not look like one where everything was deleted.
    fn read(side: Side, folders: Folders, book: Table) -> Result<Copy, Trouble> {
        let missing = |e: &io::Error| e.kind() == io::ErrorKind::NotFound;
        let failed = |path: &Path, e: &io::Error| Trouble::io("Couldn't compare the two", e).path("Reading", path);
        let (mut beside, mut unread) = (Vec::new(), BTreeMap::new());
        for (key, value) in entries(&book).iter().filter(|(key, _)| key.0 != SETTINGS) {
            match unlisted(&folders, key) {
                Ok(files) => beside.extend(files),
                // One file that's in use doesn't hold up the others.
                Err(why) => _ = unread.insert(key.clone(), (name(key, value).unwrap_or_default(), why)),
            }
        }
        let mut logs = BTreeMap::new();
        let all = match fs::read_dir(folders.logs()) {
            Err(e) if missing(&e) => Ok(Vec::new()),
            dir => dir.and_then(|dir| dir.collect::<io::Result<Vec<_>>>()),
        };
        for entry in all.map_err(|e| failed(&folders.logs(), &e))?.into_iter().filter(|e| logs::is_log(&e.path())) {
            if let Ok(name) = entry.file_name().into_string() {
                logs.insert(name, entry.metadata().map_err(|e| failed(&entry.path(), &e))?.len());
            }
        }
        let installs = match fs::read(stats::file(&folders)) {
            Ok(data) => Some(String::from_utf8_lossy(&data).trim_start_matches('\u{feff}').lines().filter(|l| !l.trim().is_empty()).map(str::to_owned).collect()),
            Err(e) if missing(&e) => Some(Vec::new()),
            Err(e) => {
                let why = Trouble::io("Couldn't read the install data", &e).path("File", &stats::file(&folders));
                unread.insert(("installs".into(), String::new()), ("Install data".to_owned(), why));
                None
            }
        };
        let (seen, largest) = (Copy::stamp(&folders), win::largest_file(&folders.root));
        let copy = Copy { side, items: states(&book, &beside), folders, book, logs, installs, unread, seen, largest };
        // Everything seems missing on a drive that's gone.
        copy.there()?;
        Ok(copy)
    }

    fn stamp(folders: &Folders) -> Option<String> {
        fs::read_to_string(folders.root.join("apps.toml")).ok().map(|text| files::hash_text(&text))
    }

    fn has_apps(&self) -> bool {
        self.book.get("app").and_then(Value::as_array).is_some_and(|a| !a.is_empty())
    }

    /// What's wrong with a file of something here, going by its size. Reading all of them takes
    /// minutes, and the check in Maintenance does that.
    fn lacks(&self, key: &Key, file: &Record) -> Option<String> {
        match fs::metadata(self.folders.root.join(folder(key)).join(&file.path)) {
            Ok(m) if m.len() == file.size => None,
            Ok(_) => Some(format!("{} {}", file.path, tasks::ALTERED)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Some(format!("{} is missing", file.path)),
            Err(_) => Some(format!("{} can't be read", file.path)),
        }
    }

    /// Why something can't be copied from here to `to`, which has the files `held` already.
    fn flaw(&self, key: &Key, state: &State, to: &Copy, held: &[Record]) -> Option<Flaw> {
        if key.0 == "command" {
            let text = |name| state.value.get(name).and_then(Value::as_str).unwrap_or_default();
            return (files::hash_text(text("script")) != text("sha256")).then(|| Flaw {
                said: format!("its text was changed outside PM Installer on {}", self.side.name()),
                fix: "Edit the command there, read it through and save it again. Then sync again.".into(),
            });
        }
        let all = state.files();
        let wanted: Vec<&Record> = all.iter().filter(|r| !has(held, r)).collect();
        let lacks = wanted.iter().find_map(|r| self.lacks(key, r)).map(|said| Flaw { said: format!("{said} on {}", self.side.name()), fix: "Put that file back there, or edit it there and pick the file again. Then sync again.".into() });
        lacks.or_else(|| {
            let large = wanted.iter().find(|r| to.largest.is_some_and(|most| r.size > most))?;
            Some(Flaw {
                said: format!("{} is larger than 4 GB, and {} is formatted as FAT32", large.path, to.side.name()),
                fix: "FAT32 can't hold files that large. Copy what's on the drive somewhere else, format it as exFAT, copy everything back and sync again.".into(),
            })
        })
    }

    /// Without this, folders on a drive that's gone could come back on another one with its letter.
    fn there(&self) -> Result<(), Trouble> {
        let root = &self.folders.root;
        if root.is_dir() { Ok(()) } else { Err(Trouble::io("Couldn't reach the folder", &io::ErrorKind::NotFound.into()).path("Folder", root)) }
    }

    fn save(&self) -> Result<(), Trouble> {
        self.there()?;
        let failed = |e: io::Error| Trouble::io("Couldn't save the app list", &e).path("File", &self.folders.root.join("apps.toml"));
        Book::write(&toml::to_string_pretty(&self.book).map_err(|e| failed(io::Error::other(e)))?, &self.folders).map_err(failed)
    }

    /// Makes something here as it is in `from`, or deletes it.
    fn take(&mut self, key: &Key, new: Option<&State>, taught: &[Option<Value>; 2], from: &Path, step: &mut dyn FnMut(u64) -> bool) -> Result<(), Halt> {
        self.there()?;
        let dir = self.folders.root.join(folder(key));
        let had = self.items.get(key).map(State::files).unwrap_or_default();
        let wanted = new.map(State::files).unwrap_or_default();
        let whole = new.is_none() && !key.1.is_empty() && key.0 != SETTINGS && dir.is_dir();
        if whole {
            let aside = ending(&dir, "old");
            files::clear(&aside).and_then(|()| files::rename(&dir, &aside)).map_err(|e| Trouble::io("Couldn't delete its files", &e).path("Folder", &dir))?;
        } else if !(wanted.is_empty() && had.is_empty()) {
            swap_in(&from.join(folder(key)), &dir, &wanted, &had, step)?;
        }
        let was = self.book.clone();
        let entry = |state: &State| if key.1.is_empty() || key.0 == SETTINGS { state.value.clone() } else { teach(state.value.clone(), taught) };
        set(&mut self.book, key, new.map(entry));
        if let Err(why) = self.save() {
            self.book = was;
            let _ = mend(&dir, &had);
            return Err(why.into());
        }
        let _ = files::clear(&ending(&dir, "old"));
        match new {
            Some(state) => _ = self.items.insert(key.clone(), state.clone()),
            None => _ = self.items.remove(key),
        }
        if key.0 == "bookmark" {
            let book: Book = self.book.clone().try_into().unwrap_or_default();
            let _ = bookmarks::save_file(&self.folders, &book.bookmarks);
        }
        Ok(())
    }
}

fn has(files: &[Record], file: &Record) -> bool {
    files.iter().any(|f| f.path.eq_ignore_ascii_case(&file.path) && f.sha256 == file.sha256)
}

/// Why something wasn't finished.
enum Halt {
    /// Someone wanted that.
    Stopped,
    Failed(Trouble),
}

impl From<Trouble> for Halt {
    fn from(why: Trouble) -> Halt {
        Halt::Failed(why)
    }
}

/// Copies one file next to where it should be, and reads it back from the drive itself.
fn fetch(from: &Path, to: &Path, record: &Record, step: &mut dyn FnMut(u64) -> bool) -> Result<(), Halt> {
    let failed = |e: io::Error| match e.kind() {
        io::ErrorKind::Interrupted => Halt::Stopped,
        _ => Halt::Failed(Trouble::io(format!("Couldn't copy {}", record.path), &e).path("From", from).path("To", to)),
    };
    let mut arrived = String::new();
    // A second try costs little, and a loose plug is over by then.
    for _ in 0..2 {
        let (sha256, size) = files::copy(from, to, step).map_err(failed)?;
        if sha256 != record.sha256 {
            return Err(Trouble { what: format!("{} {}", record.path, tasks::ALTERED), ..tasks::changed(from, record, &sha256, size) }.into());
        }
        arrived = files::reread(to, step).map_err(failed)?;
        if arrived == record.sha256 {
            return Ok(());
        }
    }
    let drive = win::drive_of(to).map_or("The drive".to_owned(), |d| format!("Drive {d}"));
    let why = format!("What was read back isn't what was written. {drive} is probably wearing out.");
    Err(Trouble::new(format!("{} didn't arrive undamaged", record.path), why, "Sync again. If it keeps happening, use another drive.").path("File", to).fact("SHA-256", arrived).fact("Should be", &record.sha256).into())
}

/// Moves a file to a folder that may not be there yet.
fn shift(from: &Path, to: &Path) -> io::Result<()> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    files::rename(from, to)
}

/// Makes the files in `to` those of `from`. Only what's different is copied, beside the old ones,
/// and they swap places once all of it is there and has the right SHA-256. The old ones are left in
/// a folder ending in `.old` until the list is saved. Files nobody has on record stay.
fn swap_in(from: &Path, to: &Path, wanted: &[Record], had: &[Record], step: &mut dyn FnMut(u64) -> bool) -> Result<(), Halt> {
    let (fresh, aside) = (ending(to, "new"), ending(to, "old"));
    let failed = |e: io::Error| Trouble::io("Couldn't put its files in place", &e).path("Folder", to);
    if let Some(odd) = wanted.iter().chain(had).find(|r| !files::stays_inside(&r.path)) {
        return Err(Trouble::new("Its files can't be copied", format!("{} points outside its folder.", odd.path), "Edit it on the side it comes from and pick its files again.").into());
    }
    files::clear(&fresh).and_then(|()| files::clear(&aside)).map_err(failed)?;
    let here = |r: &&Record| has(had, r) && fs::metadata(to.join(&r.path)).is_ok_and(|m| m.len() == r.size);
    let new: Vec<&Record> = wanted.iter().filter(|r| !here(r)).collect();
    for record in &new {
        if let Err(why) = fetch(&from.join(&record.path), &fresh.join(&record.path), record, step) {
            let _ = files::clear(&fresh);
            return Err(why);
        }
    }
    let gone = had.iter().filter(|h| !wanted.iter().any(|w| w.path.eq_ignore_ascii_case(&h.path)));
    let moved = gone.chain(new.iter().copied()).filter(|r| to.join(&r.path).exists()).try_for_each(|r| shift(&to.join(&r.path), &aside.join(&r.path)));
    let moved = moved.and_then(|()| new.iter().try_for_each(|r| shift(&fresh.join(&r.path), &to.join(&r.path))));
    let _ = files::clear(&fresh);
    if let Err(e) = moved {
        let _ = mend(to, had);
        return Err(failed(e).into());
    }
    // Only an empty one goes this way.
    let _ = fs::remove_dir(to);
    Ok(())
}

/// Puts back what was moved aside, if the list still has the files from before. `files` are those on
/// the list. Otherwise the swap was complete, and what's left of the old ones goes.
fn mend(dir: &Path, files: &[Record]) -> io::Result<()> {
    let aside = ending(dir, "old");
    let is = |path: &Path, record: &Record| files::lock(path).and_then(|f| files::hash(f, None, &mut |_| true)).is_ok_and(|(sha256, _)| sha256 == record.sha256);
    let (mut back, mut unknown, mut listed) = (Vec::new(), Vec::new(), false);
    for path in files::list(&aside).unwrap_or_default() {
        match files.iter().find(|r| Path::new(&r.path) == path) {
            Some(record) => {
                listed = true;
                if is(&aside.join(&path), record) && !is(&dir.join(&path), record) {
                    back.push(path);
                }
            }
            None => unknown.push(path),
        }
    }
    // The list doesn't mention every file, such as an icon. Those go the way of the others.
    if !listed || !back.is_empty() {
        back.extend(unknown.into_iter().filter(|p| !dir.join(p).exists()));
    }
    for path in back {
        shift(&aside.join(&path), &dir.join(&path))?;
    }
    files::clear(&aside)
}

/// The same for everything on the list. This is what makes a drive usable that was pulled out in the
/// middle of a sync.
pub fn mend_all(root: &Path, book: &Book) {
    if let Ok(book) = Table::try_from(book) {
        mend_book(root, &book);
    }
}

fn mend_book(root: &Path, book: &Table) {
    let left = |dir: &Path| dir.extension().is_some_and(|e| e == "old") && dir.is_dir();
    for (name, value) in book {
        let whole = root.join(name);
        if left(&ending(&whole, "old")) {
            let _ = mend(&whole, &[]);
        }
        let Value::Array(list) = value else { continue };
        for aside in fs::read_dir(root.join(format!("{name}s"))).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| left(p)) {
            let dir = aside.with_extension("");
            let id = dir.file_name().unwrap_or_default().to_string_lossy();
            match list.iter().find(|e| id_of(e) == Some(&id)) {
                Some(entry) => _ = mend(&dir, &State { value: entry.clone(), beside: Vec::new() }.files()),
                // It was deleted from the list already.
                None if !list.is_empty() => _ = files::clear(&aside),
                None => {}
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Why {
    /// Only one side changed it.
    Clear,
    /// Both did.
    Both,
    /// They were never synced, and only the drive has it.
    Extra,
}

/// Something that isn't the same on both sides.
pub struct Item {
    key: Key,
    pub name: String,
    pub why: Why,
    /// The side it's taken from. None until someone picked one.
    pub from: Option<Side>,
    is: [Option<State>; 2],
    was: Option<State>,
    /// Why it can't be taken from this side.
    flaws: [Option<Flaw>; 2],
    /// Those of its files that are really there.
    held: [Vec<Record>; 2],
    /// What's wrong with its files on the other side, if nothing else about it is different.
    repair: Option<String>,
    /// How many days ago its installer was put there, if someone has to pick one.
    ages: [Option<u64>; 2],
}

/// What a part of an entry is called on the pages.
fn called(part: &str) -> String {
    match part {
        "file" | "files" | "inside" | "kind" | "portable" => "installer",
        "args" | "silent" => "switches",
        "from_drive" => "where it runs from",
        "pin" => "taskbar pin",
        "license" | "license_blocks" => "license number",
        "link" => "download link",
        "script" | "sha256" => "text",
        "runs" => "what runs it",
        "paused" => "on or off",
        other => return other.replace('_', " "),
    }
    .to_owned()
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

/// The settings of an entry that aren't the same in both.
fn unlike<'a>(x: &'a Table, y: &'a Table) -> Vec<&'a String> {
    let of = |t: &'a Table, name: &str| t.get(name).filter(|v| !blank(v));
    x.keys().chain(y.keys()).collect::<BTreeSet<_>>().into_iter().filter(|name| of(x, name) != of(y, name)).collect()
}

/// What only one setting is on each side, if that's all that's different and it can be read.
fn only_one(a: &State, b: &State) -> Option<[String; 2]> {
    let (Value::Table(x), Value::Table(y)) = (&a.value, &b.value) else { return None };
    let [name] = unlike(x, y)[..] else { return None };
    let text = |t: &Table| match t.get(name).filter(|v| !blank(v)) {
        None => Some("None".to_owned()),
        Some(Value::String(text)) => Some(text.clone()),
        Some(Value::Array(all)) => all.iter().map(Value::as_str).collect::<Option<Vec<_>>>().map(|all| all.join(", ")),
        _ => None,
    };
    let all = [text(x)?, text(y)?];
    (a.beside == b.beside && all.iter().all(|text| !text.contains('\n'))).then_some(all)
}

/// What's different between two states, in a few words. Empty when there's nothing to name.
fn differences(key: &Key, a: &State, b: &State) -> String {
    let mut parts: Vec<String> = Vec::new();
    if let (Value::Table(x), Value::Table(y)) = (&a.value, &b.value) {
        let names = unlike(x, y);
        // These come with an installer or a link.
        let with = |n: &&&String| !["version", "mark"].contains(&n.as_str());
        let called = |name: &str| match key.0.as_str() {
            "wallpaper" if name != "name" => "pictures".to_owned(),
            _ => called(name),
        };
        parts = if names.iter().any(|n| with(&n)) { names.iter().filter(with).map(|n| called(n)).collect() } else { names.iter().map(|_| "version".to_owned()).collect() };
    }
    if a.beside != b.beside {
        parts.push(if key.0 == "shop" { "logo" } else if key.1.is_empty() { "files" } else { "icon" }.to_owned());
    }
    let mut once: Vec<String> = Vec::new();
    for part in parts {
        if !once.contains(&part) {
            once.push(part);
        }
    }
    if once.len() > 3 {
        once.truncate(2);
        once.push("more".to_owned());
    }
    capital(&listed(&once))
}

impl Item {
    /// The app's id, if it's one.
    pub fn app(&self) -> Option<&str> {
        (self.key.0 == "app").then_some(&self.key.1)
    }

    /// The name of its list, such as `command`.
    pub fn kind(&self) -> &str {
        &self.key.0
    }

    fn at(&self, side: Side) -> Option<&State> {
        self.is[side as usize].as_ref()
    }

    pub fn on(&self, side: Side) -> bool {
        self.at(side).is_some()
    }

    /// What helps to pick between the two: what happened on this side since the last sync, or what's
    /// here if there was none.
    pub fn note(&self, side: Side) -> String {
        if self.key.0 == LOGS {
            return self.at(side).and_then(|s| s.value.as_array()).map_or("All deleted".to_owned(), |all| format!("{} there", all.len()));
        }
        if let ([Some(ours), Some(theirs)], None) = (&self.is, &self.was) {
            let version = |s: &State| s.value.get("version").and_then(Value::as_str).unwrap_or_default().to_owned();
            let size = |s: &State| s.files().iter().map(|r| r.size).sum::<u64>();
            let own = if side == Side::Pc { ours } else { theirs };
            if let Some(texts) = only_one(ours, theirs) {
                return texts[side as usize].clone();
            }
            let sizes = [ours, theirs].map(|s| files::size_text(size(s)));
            let what = if version(ours) != version(theirs) && !version(own).is_empty() {
                format!("Version {}", version(own))
            } else if sizes[0] != sizes[1] {
                sizes[side as usize].clone()
            } else {
                String::new()
            };
            let age = match self.ages[side as usize] {
                _ if self.ages[0] == self.ages[1] || ours.files() == theirs.files() => None,
                Some(0) => Some("from today".to_owned()),
                days => days.map(|n| format!("{n} day{} old", if n == 1 { "" } else { "s" })),
            };
            return capital(&[Some(what).filter(|t| !t.is_empty()), age].into_iter().flatten().collect::<Vec<_>>().join(", "));
        }
        match (self.at(side), &self.was) {
            (None, _) => "Deleted".to_owned(),
            (_, None) => "Added".to_owned(),
            (Some(is), Some(was)) => Some(differences(&self.key, was, is)).filter(|d| !d.is_empty()).unwrap_or_else(|| "Changed".to_owned()),
        }
    }

    /// What a sync does to it on the other side.
    pub fn said(&self) -> String {
        let Some(from) = self.from else { return String::new() };
        // Without a value it's only turned off.
        if [SETTINGS, ORDER].contains(&self.key.0.as_str()) {
            return "Changed".to_owned();
        }
        let size = match self.weight() {
            0 => String::new(),
            n => format!(", {}", files::size_text(n)),
        };
        if let Some(repair) = &self.repair {
            return format!("{repair}{size}");
        }
        match (self.at(from), self.at(from.other())) {
            (None, _) => "Will be deleted".to_owned(),
            (_, None) => format!("New{size}"),
            (Some(new), Some(old)) => Some(differences(&self.key, old, new)).filter(|d| !d.is_empty()).unwrap_or_else(|| "Changed".to_owned()) + &size,
        }
    }

    /// What isn't the same, while nobody has picked a side and there's nothing it was before.
    pub fn differs(&self) -> String {
        match (&self.is, &self.was) {
            ([Some(a), Some(b)], None) => differences(&self.key, a, b),
            _ => String::new(),
        }
    }

    /// Why it stays as it is on both sides.
    pub fn trouble(&self) -> Option<&str> {
        self.flaw().map(|f| f.said.as_str())
    }

    fn flaw(&self) -> Option<&Flaw> {
        self.flaws[self.from? as usize].as_ref()
    }

    /// Only a line in the plan. What it's about isn't in `apps.toml`.
    fn apart(&self) -> bool {
        [LOGS, ORDER].contains(&self.key.0.as_str())
    }

    /// It's deleted.
    fn goes(&self) -> bool {
        self.from.is_some_and(|from| self.at(from).is_none())
    }

    fn records(&self) -> Option<[Vec<Record>; 2]> {
        let from = self.from?;
        Some([from, from.other()].map(|side| self.at(side).map(State::files).unwrap_or_default()))
    }

    /// How many bytes are copied for it.
    fn weight(&self) -> u64 {
        let Some(from) = self.from else { return 0 };
        self.records().map_or(0, |[new, _]| new.iter().filter(|r| !has(&self.held[from.other() as usize], r)).map(|r| r.size).sum())
    }

    /// How many are freed by it.
    fn freed(&self) -> u64 {
        self.records().map_or(0, |[new, old]| old.iter().filter(|r| !has(&new, r)).map(|r| r.size).sum())
    }

    /// How large all of it is on the drive.
    pub fn size(&self) -> u64 {
        self.at(Side::Drive).map_or(0, |s| s.files().iter().map(|r| r.size).sum())
    }
}

/// Logs one side gets and loses.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Logs {
    pub new: Vec<String>,
    pub gone: Vec<String>,
}

/// PM Installer itself, for the side where it's older or missing.
pub struct Program {
    from: PathBuf,
    to: PathBuf,
    pub side: Side,
    /// The version that's there now, if any.
    pub was: Option<String>,
}

/// Everything a sync would do.
pub struct Plan {
    pub items: Vec<Item>,
    /// By the side that gets and loses them.
    pub logs: [Logs; 2],
    /// How many lines of install data that side gets.
    pub installs: [usize; 2],
    pub program: Option<Program>,
    /// Something was learned that the other side doesn't know.
    pub quiet: bool,
    /// What couldn't be compared, and why. It stays as it is.
    pub unread: Vec<(String, Trouble)>,
    /// What was put right on the other side before they were compared.
    pub told: Option<String>,
    /// The order each list gets, by ids. Some of them may be deleted by then.
    orders: BTreeMap<String, Vec<String>>,
    copies: [Copy; 2],
    learned: BTreeMap<Key, [Option<Value>; 2]>,
    past: Option<Past>,
    id: String,
    turn: u32,
}

pub enum Look {
    /// The other side has a newer PM Installer, whose list this one might not understand.
    Newer(String, PathBuf),
    Plan(Box<Plan>),
}

/// What a sync did.
pub struct Outcome {
    /// The list of each side now.
    pub books: [Option<Book>; 2],
    /// What isn't the same on both sides after all.
    pub left_out: Vec<(String, Trouble)>,
    /// How much of what there was to do is done, and all of it.
    pub done: [usize; 2],
    pub stopped: bool,
    /// Why it ended early.
    pub trouble: Option<Trouble>,
}

/// The PM Installer in a folder, and its version. The newest if there are several.
fn program(dir: &Path) -> Option<(PathBuf, String)> {
    let ours = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("exe")) && win::product_name(p).is_some_and(|n| n == "PM Installer");
    let all = fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| ours(p));
    let mut all: Vec<(PathBuf, String)> = all.filter_map(|p| win::about(&p, "ProductVersion").map(|v| (p, v))).collect();
    all.sort_by(|a, b| if update::newer(&a.1, &b.1) { std::cmp::Ordering::Greater } else if update::newer(&b.1, &a.1) { std::cmp::Ordering::Less } else { b.0.cmp(&a.0) });
    all.pop()
}

/// Compares this copy, whose list is `book`, with the one that was found. `exe` is this program.
/// With `touch`, what an earlier sync left halfway is put right first, and the records are written
/// if everything is the same. Otherwise nothing is changed on either side.
pub fn look(ours: &Folders, book: &Book, found: &Found, exe: Option<&Path>, touch: bool) -> Result<Look, Trouble> {
    let (here, there) = (found.here, found.here.other());
    let theirs = Folders { root: found.root.clone(), work: ours.work.clone() };
    let other = program(&found.root);
    if let Some((path, version)) = other.as_ref().filter(|(_, v)| update::newer(v, update::VERSION)) {
        return Ok(Look::Newer(version.clone(), path.clone()));
    }
    let program = exe.filter(|_| other.as_ref().is_none_or(|(_, v)| update::newer(update::VERSION, v))).map(|exe| {
        let to = other.as_ref().map_or_else(|| found.root.join(exe.file_name().unwrap_or_default()), |(path, _)| path.clone());
        Program { from: exe.to_owned(), to, side: there, was: other.map(|(_, v)| v) }
    });
    let (list, told) = list_of(&theirs, there, touch)?;
    let own = Table::try_from(book).map_err(|e| Trouble::new("Couldn't read the app list", e.to_string(), "Restart PM Installer and try again."))?;
    if touch {
        mend_book(&ours.root, &own);
        mend_book(&theirs.root, &list);
    }
    let (mine, other) = (Copy::read(here, ours.clone(), own)?, Copy::read(there, theirs, list)?);
    let mut plan = Plan::new(if here == Side::Pc { [mine, other] } else { [other, mine] }, program);
    plan.told = told;
    if touch && plan.empty() && !plan.quiet {
        // The next one has something to compare with, even if this one had nothing to do.
        let now = plan.record();
        if plan.past.as_ref().is_none_or(|p| Past { id: now.id.clone(), turn: now.turn, date: now.date.clone(), ..p.clone() } != now) {
            let _ = plan.write(&now);
        }
    }
    Ok(Look::Plan(Box::new(plan)))
}

/// All lines of both, with those only the second one has at the end. Two installs can have the same
/// line, so how often it's there counts.
fn merged(a: &[String], b: &[String]) -> Vec<String> {
    let mut all: Vec<String> = if a.is_empty() { b.first().into_iter().cloned().collect() } else { a.to_vec() };
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    for line in a.iter().skip(1) {
        *seen.entry(line).or_default() += 1;
    }
    for line in b.iter().skip(1) {
        match seen.get_mut(line.as_str()).filter(|n| **n > 0) {
            Some(n) => *n -= 1,
            None => all.push(line.clone()),
        }
    }
    all
}

impl Plan {
    fn new(copies: [Copy; 2], program: Option<Program>) -> Plan {
        let roots = [&copies[0].folders.root, &copies[1].folders.root].map(PathBuf::as_path);
        let (past, last) = Past::of(roots);
        // A list that was lost isn't one where someone deleted everything.
        let had_apps = past.as_ref().is_some_and(|p| p.book.get("app").and_then(Value::as_array).is_some_and(|a| !a.is_empty()));
        let empty = if had_apps { copies.each_ref().map(|c| !c.has_apps()) } else { [false; 2] };
        let past = past.filter(|_| !empty.contains(&true));
        // What such a side has left says nothing about what anyone wanted.
        let whole = if empty[0] == empty[1] { None } else { Some(if empty[0] { Side::Drive } else { Side::Pc }) };
        let before = past.as_ref().map(|p| states(&p.book, &p.beside)).unwrap_or_default();
        // Without a record both share, what each side was like at some earlier sync still helps.
        let alone = roots.map(|root| if past.is_none() && whole.is_none() { Past::read(root) } else { None });
        let hints = alone.each_ref().map(|p| p.as_ref().map(|p| states(&p.book, &p.beside)));

        let unread: BTreeMap<Key, (String, Trouble)> = copies.iter().flat_map(|c| c.unread.clone()).collect();
        let keys: BTreeSet<Key> = copies.iter().flat_map(|c| c.items.keys().cloned()).filter(|k| !unread.contains_key(k)).collect();
        let mut items = Vec::new();
        for key in &keys {
            let is = [0, 1].map(|i| copies[i].items.get(key).cloned());
            let files = is.each_ref().map(|s| s.as_ref().map(State::files).unwrap_or_default());
            let lacks = [0, 1].map(|i| files[i].iter().map(|r| copies[i].lacks(key, r)).collect::<Vec<_>>());
            let same = is[0] == is[1];
            if same && lacks.iter().flatten().all(Option::is_none) {
                continue;
            }
            let held = [0, 1].map(|i| files[i].iter().zip(&lacks[i]).filter(|(_, lacks)| lacks.is_none()).map(|(r, _)| r.clone()).collect::<Vec<_>>());
            let was = before.get(key).cloned();
            // What a side still has from an earlier sync of the other is the older one.
            let old = |i: usize| hints[1 - i].as_ref().is_some_and(|h| h.get(key) == is[i].as_ref());
            let gone = |i: usize| lacks[i].iter().flatten().next().cloned();
            let (why, from) = match (&past, &is) {
                // Its files are gone or damaged on one side, and the other still has them.
                _ if same => (Why::Clear, Some(if gone(0).is_some() && gone(1).is_none() { Side::Drive } else { Side::Pc })),
                (Some(_), _) if is[0] == was => (Why::Clear, Some(Side::Drive)),
                (Some(_), _) if is[1] == was => (Why::Clear, Some(Side::Pc)),
                (Some(_), _) => (Why::Both, None),
                (None, [None, Some(_)]) if key.0 != SETTINGS => (if whole == Some(Side::Drive) { Why::Clear } else { Why::Extra }, Some(Side::Drive)),
                (None, [Some(_), None]) if key.0 != SETTINGS => (Why::Clear, Some(Side::Pc)),
                _ if whole.is_some() => (Why::Clear, whole),
                _ if old(0) && !old(1) && is[1].is_some() => (Why::Clear, Some(Side::Drive)),
                _ if old(1) && !old(0) || is.contains(&None) => (Why::Clear, Some(Side::Pc)),
                _ => (Why::Both, None),
            };
            let flaws = [0, 1].map(|i| is[i].as_ref().and_then(|state| copies[i].flaw(key, state, &copies[1 - i], &held[1 - i])));
            let repair = from.filter(|_| same).and_then(|from| gone(from.other() as usize));
            let name = is.iter().chain([&was]).flatten().find_map(|s| name(key, &s.value)).unwrap_or_default();
            let ages = [0, 1].map(|i| {
                let file = is[i].as_ref().filter(|_| from.is_none() && key.0 == "app")?.value.get("file")?.as_str()?;
                let put = fs::metadata(copies[i].folders.app(&key.1).join(file)).and_then(|m| m.modified()).ok()?;
                Some(put.elapsed().unwrap_or_default().as_secs() / (24 * 3600))
            });
            items.push(Item { key: key.clone(), name, why, from, is, was, flaws, held, repair, ages });
        }
        let apart = |kind: &str, id: &str, name: String, is: [Option<Vec<String>>; 2], from: Option<Side>| {
            let state = |all: &Vec<String>| State { value: Value::Array(all.iter().cloned().map(Value::String).collect()), beside: Vec::new() };
            let why = if from.is_some() { Why::Clear } else { Why::Both };
            Item { key: (kind.to_owned(), id.to_owned()), name, why, from, is: is.each_ref().map(|s| s.as_ref().map(state)), was: None, flaws: [None, None], held: Default::default(), repair: None, ages: [None; 2] }
        };

        // Only what both have can be in another order. What only one has goes behind what it's behind
        // there.
        let mut orders = BTreeMap::new();
        for list in copies.iter().flat_map(|c| lists(&c.book)).collect::<BTreeSet<_>>() {
            let all = [0, 1].map(|i| ids(&copies[i].book, list));
            let [ours, theirs] = [0, 1].map(|i| all[i].iter().filter(|id| all[1 - i].contains(id)).cloned().collect::<Vec<_>>());
            if ours == theirs {
                orders.insert(list.clone(), woven(&all[0], &all[1]));
                continue;
            }
            let was: Vec<&String> = past.iter().filter_map(|p| p.order.get(list)).flatten().filter(|id| ours.contains(id)).collect();
            let now = ours.iter().filter(|id| was.contains(id));
            let from = if !was.is_empty() && now.eq(was.iter().copied()) { Side::Drive } else { Side::Pc };
            orders.insert(list.clone(), woven(&all[from as usize], &all[from.other() as usize]));
            items.push(apart(ORDER, list, format!("Order of the {list}s"), [Some(ours), Some(theirs)], Some(from)));
        }

        let (mut learned_all, mut quiet) = (BTreeMap::new(), false);
        for key in keys.iter().filter(|k| !k.1.is_empty() && k.0 != SETTINGS) {
            let [ours, theirs] = [0, 1].map(|i| find(&copies[i].book, key));
            let was = past.as_ref().and_then(|p| find(&p.book, key));
            let (a, b, c) = (learned(ours), learned(theirs), learned(was));
            // Runs happen from the drive, so it knows better.
            let best = [0, 1].map(|n| if theirs.is_some() && b[n] != c[n] || ours.is_none() { b[n].clone() } else { a[n].clone() });
            quiet |= ours.is_some() && theirs.is_some() && (a != best || b != best);
            learned_all.insert(key.clone(), best);
        }

        // Without a folder for them, nobody deleted any.
        let known = past.as_ref().filter(|_| copies.iter().all(|c| c.folders.logs().is_dir())).map(|p| &p.logs);
        // All of them at once can also be a folder someone emptied by mistake.
        let mut asked: Vec<String> = Vec::new();
        for i in [0, 1] {
            let [here, there] = [&copies[i].logs, &copies[1 - i].logs];
            let gone: Vec<&String> = known.into_iter().flatten().filter(|name| there.contains_key(*name)).collect();
            if gone.len() > 1 && !gone.iter().any(|name| here.contains_key(*name)) {
                asked = gone.into_iter().cloned().collect();
                let mut is = [Some(asked.clone()), Some(asked.clone())];
                is[i] = None;
                items.push(apart(LOGS, "", "Logs".to_owned(), is, None));
            }
        }
        let mut moves = [Logs::default(), Logs::default()];
        for name in copies.iter().flat_map(|c| c.logs.keys()).collect::<BTreeSet<_>>() {
            match [copies[0].logs.get(name), copies[1].logs.get(name)] {
                // It can get longer after the run, when something was tried again.
                [Some(a), Some(b)] if a != b => moves[(a > b) as usize].new.push(name.clone()),
                [Some(_), Some(_)] => {}
                _ if asked.contains(name) => {}
                [here, _] => {
                    let (has, lacks) = if here.is_some() { (0, 1) } else { (1, 0) };
                    if known.is_some_and(|k| k.contains(name)) { moves[has].gone.push(name.clone()) } else { moves[lacks].new.push(name.clone()) }
                }
            }
        }
        let installs = match [&copies[0].installs, &copies[1].installs] {
            [Some(a), Some(b)] => {
                let all = merged(a, b).len().saturating_sub(1);
                [a, b].map(|lines| all - lines.len().saturating_sub(1))
            }
            _ => [0, 0],
        };

        // Another flash drive keeps the id of this PC, or each of them would take the other's place.
        let own = if whole.is_some() { Past::read(roots[0]).or_else(|| Past::read(roots[1])) } else { None };
        let id = past.as_ref().or(alone[0].as_ref()).or(own.as_ref()).map(|p| p.id.clone()).unwrap_or_else(|| files::hash_text(&format!("{:?} {}", SystemTime::now(), std::process::id()))[..16].to_owned());
        Plan { items, logs: moves, installs, program, quiet, unread: unread.into_values().collect(), told: None, orders, copies, learned: learned_all, past, id, turn: last + 1 }
    }

    /// Both sides have the same already.
    pub fn empty(&self) -> bool {
        !self.useful() && self.stuck() == 0
    }

    /// How many things a sync can't do anything about right now.
    pub fn stuck(&self) -> usize {
        self.unread.len() + self.items.iter().filter(|i| i.trouble().is_some()).count()
    }

    /// There's something a sync can do.
    pub fn useful(&self) -> bool {
        self.waits() != (0, 0)
    }

    /// How many changes and logs wait for a sync.
    pub fn waits(&self) -> (usize, usize) {
        let logs = self.logs.iter().map(|l| l.new.len() + l.gone.len()).sum();
        let lines = logs == 0 && self.installs != [0, 0];
        let items = self.items.iter().filter(|i| i.trouble().is_none()).count();
        (items + self.program.is_some() as usize + lines as usize, logs)
    }

    /// The folders that get installers. An antivirus can take them away again.
    pub fn gets_apps(&self) -> Vec<PathBuf> {
        let to = |side: Side| self.items.iter().any(|i| i.app().is_some() && i.from == Some(side.other()) && i.trouble().is_none() && i.weight() > 0);
        Side::BOTH.into_iter().filter(|side| to(*side)).map(|side| self.copies[side as usize].folders.apps()).collect()
    }

    /// There's nothing both sides know to be the same before.
    pub fn first(&self) -> bool {
        self.past.is_none()
    }

    /// Everything that needs an answer has one.
    pub fn decided(&self) -> bool {
        self.items.iter().all(|i| i.from.is_some())
    }

    /// The bytes that are copied, and those that are deleted for good.
    pub fn weight(&self) -> (u64, u64) {
        let items = self.items.iter().filter(|i| i.trouble().is_none());
        let logs: u64 = [0, 1].iter().map(|i| self.logs_weight(*i)).sum();
        let program = self.program.as_ref().map_or(0, |p| fs::metadata(&p.from).map_or(0, |m| m.len()));
        items.fold((logs + program, 0), |(new, gone), i| (new + i.weight(), gone + if i.goes() { i.freed() } else { 0 }))
    }

    fn logs_weight(&self, to: usize) -> u64 {
        self.logs[to].new.iter().filter_map(|name| self.copies[1 - to].logs.get(name)).sum()
    }

    /// The picture of an app that may only be on the drive.
    pub fn icon(&self, item: &Item) -> Option<PathBuf> {
        let side = if item.at(Side::Pc).is_some() { Side::Pc } else { Side::Drive };
        let dir = self.copies[side as usize].folders.app(item.app()?);
        let own = dir.join(ICON);
        let file = item.at(side)?.value.get("file")?.as_str()?;
        Some(if own.is_file() { own } else { dir.join(file) })
    }

    /// Says so if a side hasn't got the room. What's deleted goes first.
    fn room(&self) -> Result<(), Trouble> {
        for side in Side::BOTH {
            let to = side as usize;
            let (mut used, mut most) = (self.logs_weight(to) as i64, 0i64);
            for item in self.items.iter().filter(|i| i.from == Some(side.other()) && i.trouble().is_none()) {
                used += item.weight() as i64;
                most = most.max(used);
                used -= item.freed() as i64;
            }
            // For the lists, the records and what Windows needs itself.
            const SPARE: i64 = 20 << 20;
            let free = win::free_space(&self.copies[to].folders.root);
            if free > 0 && most > 0 && most + SPARE > free as i64 {
                let which = if side == Side::Drive { "The flash drive" } else { "This PC's drive" };
                let short = files::size_text((most + SPARE) as u64 - free);
                return Err(Trouble::new(format!("{which} is too full"), format!("{short} more is needed to copy everything."), "Free up some space, or delete apps nobody needs any more, and sync again.").fact("Free", files::size_text(free)));
            }
        }
        Ok(())
    }

    /// What was picked for the logs, as logs that come and go.
    fn answer(&mut self) {
        let Some(at) = self.items.iter().position(|i| i.key.0 == LOGS) else { return };
        let item = self.items.remove(at);
        let names = item.is.iter().flatten().find_map(|s| s.value.as_array()).into_iter().flatten().filter_map(|v| v.as_str().map(str::to_owned));
        if let Some(from) = item.from {
            let logs = &mut self.logs[from.other() as usize];
            if item.on(from) { logs.new.extend(names) } else { logs.gone.extend(names) }
        }
    }

    /// What was compared has to be what's there now. Someone may have used the other copy since, or
    /// put another drive in.
    fn as_compared(&self) -> Result<(), Trouble> {
        self.copies.iter().try_for_each(|copy| {
            copy.there()?;
            if copy.seen == Copy::stamp(&copy.folders) {
                return Ok(());
            }
            Err(Trouble::new(format!("The app list on {} isn't the one that was compared", copy.side.name()), "Something changed it since then, so nothing was synced.", "Press Sync again."))
        })
    }

    /// Does all of it. `tell` gets what it's at and how much is done, and returns false to stop. What
    /// was finished until then stays.
    pub fn run(mut self, tell: &mut dyn FnMut(&str, f32) -> bool) -> Outcome {
        self.answer();
        let mut left_out = std::mem::take(&mut self.unread);
        // Every file costs a little, however small it is.
        const EACH: u64 = 100_000;
        let count = self.items.len() + self.logs.iter().map(|l| l.new.len() + l.gone.len()).sum::<usize>();
        // Every installer is read back.
        let twice: u64 = self.items.iter().filter(|i| i.trouble().is_none()).map(Item::weight).sum();
        let total = (self.weight().0 + twice + EACH * count as u64).max(1);
        let (mut copied, mut did) = (0, Vec::new());
        let all = self.items.len() + self.program.is_some() as usize + self.logs.iter().map(|l| l.new.len() + l.gone.len()).sum::<usize>();
        let end = self.as_compared().and_then(|()| self.room()).map_err(Halt::Failed).and_then(|()| {
            self.work(
                &mut |name, n| {
                    copied += if n == 0 { EACH } else { n };
                    tell(name, (copied as f32 / total as f32).min(1.0))
                },
                &mut left_out,
                &mut did,
            )
        });
        let (stopped, mut trouble) = match end {
            Ok(()) => (false, None),
            Err(Halt::Stopped) => (true, None),
            Err(Halt::Failed(why)) => (false, Some(why)),
        };
        let done = [did.len(), all.max(did.len())];
        if trouble.is_some() && self.pulled() {
            let detail = trouble.map(|t| t.text()).unwrap_or_default();
            let why = format!("It was unplugged or stopped answering after {} of {} changes. Both sides still work, and what was copied stays.", done[0], done[1]);
            trouble = Some(Trouble { detail, ..Trouble::new("The flash drive is gone", why, "Plug it in again and press Sync. It goes on from there.") });
            left_out.clear();
        }
        self.write_log(&did, &left_out, stopped, trouble.as_ref());
        if !stopped && trouble.is_none() {
            let now = self.record();
            trouble = self.write(&now).err().map(|e| Trouble::io("Couldn't write down the sync", &e));
        }
        if let Some(why) = &mut trouble {
            // Nothing that went wrong is kept from anyone.
            for (name, other) in left_out.drain(..) {
                why.detail += &format!("\n\n{name}: {}", other.text());
            }
        }
        Outcome { books: [0, 1].map(|i| self.copies[i].book.clone().try_into().ok()), left_out, done, stopped, trouble }
    }

    /// Writes what was done into a log on both sides, or on this PC if it isn't over yet.
    fn write_log(&mut self, did: &[(Side, String)], left_out: &[(String, Trouble)], stopped: bool, trouble: Option<&Trouble>) {
        if did.is_empty() && left_out.is_empty() && trouble.is_none() {
            return;
        }
        let pc = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into());
        let (date, time) = win::now();
        let drive = win::drive_of(&self.copies[1].folders.root).unwrap_or_default();
        let mut text = format!("{pc}, sync with flash drive {drive}, {}\r\n", when::both(&date, &time));
        for to in [Side::Drive, Side::Pc] {
            let lines: Vec<&String> = did.iter().filter(|(side, _)| *side == to).map(|(_, line)| line).collect();
            if !lines.is_empty() {
                text += &format!("\r\nTo {}\r\n", to.name());
                lines.iter().for_each(|line| text += &format!("  {line}\r\n"));
            }
        }
        if !left_out.is_empty() {
            text += "\r\nLeft out\r\n";
        }
        let indented = |t: &Trouble| t.text().lines().map(|l| format!("  {l}\r\n")).collect::<String>();
        left_out.iter().for_each(|(name, why)| text += &format!("{name}\r\n{}", indented(why)));
        if stopped {
            text += "\r\nCancelled\r\n";
        }
        _ = trouble.map(|why| text += &format!("\r\nEnded early\r\n{}", indented(why)));
        let name = format!("{pc} {} {date} {time}.txt", logs::SYNC);
        let sides = if stopped || trouble.is_some() { 1 } else { 2 };
        for copy in &mut self.copies[..sides] {
            if fs::create_dir_all(copy.folders.logs()).and_then(|()| fs::write(copy.folders.logs().join(&name), &text)).is_ok() {
                copy.logs.insert(name.clone(), text.len() as u64);
            }
        }
    }

    fn pulled(&self) -> bool {
        !self.copies[1].folders.root.is_dir()
    }

    /// Whether it makes sense to go on after this.
    fn hopeless(&self, why: &Trouble) -> bool {
        self.pulled() || !self.copies[0].folders.root.is_dir() || ["(os error 112)", "(os error 39)", "(os error 19)"].iter().any(|code| why.detail.contains(code))
    }

    fn work(&mut self, step: &mut dyn FnMut(&str, u64) -> bool, left_out: &mut Vec<(String, Trouble)>, did: &mut Vec<(Side, String)>) -> Result<(), Halt> {
        // The new program first, since an old one might not understand everything on the new list.
        if let Some(program) = self.program.take() {
            match program.put() {
                Ok(()) => did.push((program.side, format!("PM Installer {}", update::VERSION))),
                Err(why) if self.hopeless(&why) => return Err(why.into()),
                Err(why) => left_out.push(("PM Installer".to_owned(), why)),
            }
        }
        let mut items = std::mem::take(&mut self.items);
        // What goes makes room for what comes.
        items.sort_by_key(|i| !i.goes());
        let mut copied: Vec<(&Item, Side)> = Vec::new();
        for item in items.iter().filter(|i| !i.apart()) {
            let Some(from) = item.from else { continue };
            if let Some(flaw) = item.flaw() {
                left_out.push((item.name.clone(), Trouble::new(format!("{} wasn't synced", item.name), format!("{}.", capital(&flaw.said)), &flaw.fix)));
                continue;
            }
            if !step(&item.name, 0) {
                return Err(Halt::Stopped);
            }
            let source = self.copies[from as usize].folders.root.clone();
            let taught = self.learned.get(&item.key).cloned().unwrap_or_default();
            match self.copies[from.other() as usize].take(&item.key, item.at(from), &taught, &source, &mut |n| step(&item.name, n)) {
                Ok(()) => {
                    did.push((from.other(), format!("{}, {}", item.name, item.said())));
                    copied.push((item, from));
                }
                Err(Halt::Failed(why)) if !self.hopeless(&why) => left_out.push((item.name.clone(), why)),
                Err(end) => return Err(end),
            }
        }
        // An antivirus can take an installer away right after it was copied.
        for (item, from) in copied {
            let to = &self.copies[from.other() as usize];
            let files = item.at(from).map(State::files).unwrap_or_default();
            if let Some(said) = files.iter().find_map(|r| to.lacks(&item.key, r)) {
                to.there()?;
                let why = format!("{} on {}, right after it was copied there. An antivirus often removes installers without asking.", capital(&said), to.side.name());
                left_out.push((item.name.clone(), Trouble::new(format!("{} was taken away again", item.name), why, "Look at the antivirus's quarantine list, exclude the folder there and sync again.").path("Folder", &to.folders.root.join(folder(&item.key)))));
            }
        }
        for item in items.iter().filter(|i| i.key.0 == ORDER) {
            did.extend(item.from.map(|from| (from.other(), item.name.clone())));
        }
        self.move_logs(step, left_out, did)?;
        self.merge_installs(left_out)?;
        self.even_out()
    }

    fn move_logs(&mut self, step: &mut dyn FnMut(&str, u64) -> bool, left_out: &mut Vec<(String, Trouble)>, did: &mut Vec<(Side, String)>) -> Result<(), Halt> {
        for to in [0, 1] {
            let Logs { new, gone } = std::mem::take(&mut self.logs[to]);
            let (dir, source) = (self.copies[to].folders.logs(), self.copies[1 - to].folders.logs());
            let side = Side::BOTH[to];
            for name in gone {
                if !step("Logs", 0) {
                    return Err(Halt::Stopped);
                }
                match fs::remove_file(dir.join(&name)) {
                    Err(e) if e.kind() != io::ErrorKind::NotFound => left_out.push(("Logs".to_owned(), Trouble::io("Couldn't delete a log", &e).path("File", &dir.join(&name)))),
                    _ => {
                        did.push((side, format!("Log {name}, deleted")));
                        self.copies[to].logs.remove(&name);
                    }
                }
            }
            for name in new {
                if !step("Logs", 0) {
                    return Err(Halt::Stopped);
                }
                self.copies[to].there()?;
                let (from, place) = (source.join(&name), dir.join(&name));
                let fresh = ending(&place, "new");
                match files::copy(&from, &fresh, &mut |_| true).and_then(|(_, size)| files::rename(&fresh, &place).map(|()| size)) {
                    Ok(size) => {
                        did.push((side, format!("Log {name}")));
                        self.copies[to].logs.insert(name, size);
                    }
                    Err(e) => {
                        let _ = fs::remove_file(&fresh);
                        let why = Trouble::io("Couldn't copy a log", &e).path("From", &from).path("To", &place);
                        if self.hopeless(&why) {
                            return Err(why.into());
                        }
                        left_out.push(("Logs".to_owned(), why));
                    }
                }
            }
        }
        Ok(())
    }

    fn merge_installs(&mut self, left_out: &mut Vec<(String, Trouble)>) -> Result<(), Halt> {
        let [Some(ours), Some(theirs)] = [&self.copies[0].installs, &self.copies[1].installs] else { return Ok(()) };
        let all = merged(ours, theirs);
        for copy in self.copies.iter_mut().filter(|c| c.installs.as_ref().is_some_and(|lines| lines.len() != all.len())) {
            copy.there()?;
            let file = stats::file(&copy.folders);
            let text = format!("\u{feff}{}\r\n", all.join("\r\n"));
            match fs::create_dir_all(file.parent().unwrap_or(&file)).and_then(|()| put_text(&file, &text)) {
                Ok(()) => copy.installs = Some(all.clone()),
                Err(e) => left_out.push(("Install data".to_owned(), Trouble::io("Couldn't save the install data", &e).path("File", &file))),
            }
        }
        let failed = left_out.last().filter(|(name, why)| name == "Install data" && self.hopeless(why)).map(|(_, why)| why.clone());
        failed.map_or(Ok(()), |why| Err(why.into()))
    }

    /// Gives both sides what a run on either has learned, and the same order of everything.
    fn even_out(&mut self) -> Result<(), Halt> {
        for copy in &mut self.copies {
            let mut changed = false;
            for (key, what) in &self.learned {
                let Some(entry) = find(&copy.book, key).cloned() else { continue };
                if learned(Some(&entry)) != *what {
                    set(&mut copy.book, key, Some(teach(entry, what)));
                    changed = true;
                }
            }
            for (list, order) in &self.orders {
                let Some(Value::Array(entries)) = copy.book.get_mut(list) else { continue };
                let place = |e: &Value| id_of(e).and_then(|id| order.iter().position(|o| o == id));
                if !entries.is_sorted_by_key(place) {
                    entries.sort_by_key(place);
                    changed = true;
                }
            }
            if changed {
                copy.save()?;
            }
        }
        Ok(())
    }

    /// How things are now. What isn't the same on both sides counts as it was before.
    fn record(&self) -> Past {
        let [ours, theirs] = &self.copies;
        let before = self.past.as_ref().map(|p| states(&p.book, &p.beside)).unwrap_or_default();
        let (mut book, mut beside) = (Table::new(), Vec::new());
        for key in ours.items.keys().chain(theirs.items.keys()).collect::<BTreeSet<_>>() {
            let read = !ours.unread.contains_key(key) && !theirs.unread.contains_key(key);
            let now = ours.items.get(key).filter(|s| read && theirs.items.get(key) == Some(s));
            let (state, from) = match (now, before.get(key)) {
                (Some(state), _) => (state, Some(&ours.book)),
                (None, Some(state)) => (state, self.past.as_ref().map(|p| &p.book)),
                (None, None) => continue,
            };
            let listed = !key.1.is_empty() && key.0 != SETTINGS;
            let value = if listed { teach(state.value.clone(), &learned(from.and_then(|b| find(b, key)))) } else { state.value.clone() };
            set(&mut book, key, Some(value));
            beside.extend(state.beside.iter().map(|r| Record { path: format!("{}\\{}", folder(key), r.path), ..r.clone() }));
        }
        let logs = ours.logs.keys().filter(|name| theirs.logs.contains_key(*name)).cloned().collect();
        let order = lists(&ours.book).map(|list| (list.clone(), ids(&ours.book, list))).collect();
        Past { id: self.id.clone(), turn: self.turn, date: win::now().0, pc: ours.folders.root.display().to_string(), logs, order, beside, book: normal(&book).unwrap_or(book) }
    }

    fn write(&self, now: &Past) -> io::Result<()> {
        now.write(&self.copies[1].folders.root)?;
        now.write(&self.copies[0].folders.root)
    }
}

impl Program {
    fn put(&self) -> Result<(), Trouble> {
        update::take(&self.from, &self.to)?;
        if !self.to.exists() {
            return files::rename(&self.to.with_extension("update"), &self.to).map_err(|e| Trouble::io("Couldn't copy PM Installer itself", &e).path("To", &self.to));
        }
        update::swap(&self.to)?;
        let _ = fs::remove_file(self.to.with_extension("old"));
        Ok(())
    }
}

/// What it's called on the page.
fn name((list, id): &Key, value: &Value) -> Option<String> {
    Some(match (list.as_str(), id.as_str()) {
        ("shop", _) => "Shop details".to_owned(),
        ("bookmark", _) => "Bookmarks".to_owned(),
        (SETTINGS, "scan") => "Exclude during installs".to_owned(),
        (SETTINGS, "no_bookmarks") => "Bookmarks on or off".to_owned(),
        (SETTINGS, "no_auto_update") => "Look for updates".to_owned(),
        (SETTINGS, "ready_made") => "Ready-made commands".to_owned(),
        (SETTINGS, "wallpapers") => "Wallpapers on or off".to_owned(),
        (SETTINGS, other) => capital(&other.replace('_', " ")),
        (other, "") => capital(&other.replace('_', " ")),
        _ => value.get("name")?.as_str()?.to_owned(),
    })
}

/// Another copy of PM Installer this one can be synced with.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// Its folder.
    pub root: PathBuf,
    /// When they were last synced, such as `2026-12-26`.
    pub last: Option<String>,
    /// The side this copy is on. The other one is on the other side.
    pub here: Side,
}

impl Found {
    /// One on a flash drive, for the copy on the main PC.
    pub fn at(ours: &Path, root: PathBuf) -> Found {
        Found { last: Past::of([ours, &root]).0.map(|p| p.date), root, here: Side::Pc }
    }

    /// The one on the main PC, for the copy on a flash drive. At a customer's there's none with the
    /// same record.
    pub fn main_pc(ours: &Path) -> Option<Found> {
        let past = Past::read(ours)?;
        let root = PathBuf::from(&past.pc);
        let there = Past::read(&root).filter(|p| !past.pc.is_empty() && root != ours && p.id == past.id)?;
        Some(Found { root, last: Some(if there.turn < past.turn { there.date } else { past.date }), here: Side::Drive })
    }

    /// What the other side is called, such as `Flash drive E:`.
    pub fn name(&self) -> String {
        if self.here == Side::Drive { "Main PC".to_owned() } else { format!("Flash drive {}", self.letter()).trim_end().to_owned() }
    }

    pub fn letter(&self) -> String {
        win::drive_of(&self.root).unwrap_or_default()
    }
}

/// Whether PM Installer is in this folder. One with only the program in it counts too.
fn holds(dir: &Path) -> bool {
    let named = || fs::read_dir(dir).into_iter().flatten().flatten().any(|e| e.file_name().to_string_lossy().to_lowercase().starts_with("pm"));
    dir.join("apps.toml").is_file() && dir.join("apps").is_dir() || named() && program(dir).is_some()
}

/// The PM Installer folders on these drives: right on them, or one folder deep.
fn search(drives: &[PathBuf]) -> Vec<PathBuf> {
    let inside = |drive: &PathBuf| fs::read_dir(drive).into_iter().flatten().flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_dir())).map(|e| e.path()).collect::<Vec<_>>();
    drives.iter().flat_map(|d| [d.clone()].into_iter().chain(inside(d))).filter(|dir| holds(dir)).collect()
}

/// The drives that are plugged in, whatever their letters, or the main PC if this copy is on one
/// itself. Those that were synced with this copy before go first.
pub fn others(ours: &Folders) -> Vec<Found> {
    let drives: Vec<PathBuf> = if cfg!(feature = "dev") {
        // Tests and demos only ever get pretend ones.
        std::env::var_os("PM_INSTALLER_FLASH").iter().flat_map(std::env::split_paths).collect()
    } else if win::on_plugged(&ours.root) {
        return Found::main_pc(&ours.root).into_iter().collect();
    } else {
        win::plugged_drives()
    };
    let mut all: Vec<Found> = search(&drives).into_iter().filter(|root| *root != ours.root).map(|root| Found::at(&ours.root, root)).collect();
    if cfg!(feature = "dev") && all.is_empty() {
        all.extend(Found::main_pc(&ours.root));
    }
    all.sort_by_key(|f| f.last.is_none());
    all
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        book::{App, Command},
        bookmarks::Bookmark,
        shop::Shop,
    };
    use std::os::windows::fs::OpenOptionsExt;

    /// A main PC and a flash drive with a few small files.
    struct Pair {
        base: PathBuf,
        ours: Folders,
        theirs: Folders,
    }

    impl Pair {
        fn new(name: &str) -> Pair {
            let base = std::env::temp_dir().join(format!("pm installer sync {name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&base);
            let at = |side: &str| Folders { root: base.join(side), work: base.join("work") };
            let pair = Pair { ours: at("pc"), theirs: at("drive"), base };
            for f in [&pair.ours, &pair.theirs] {
                fs::create_dir_all(f.apps()).unwrap();
                fs::create_dir_all(f.logs()).unwrap();
            }
            pair
        }

        fn look(&self) -> Plan {
            self.look_from(Side::Pc, true).unwrap()
        }

        /// The same for the copy on either side.
        fn look_from(&self, here: Side, touch: bool) -> Result<Plan, Trouble> {
            let found = Found { root: self.at(here.other()).root.clone(), last: None, here };
            match look(self.at(here), &self.book(here), &found, None, touch)? {
                Look::Plan(plan) => Ok(*plan),
                Look::Newer(..) => panic!("there's no program on it"),
            }
        }

        fn sync(&self) -> Outcome {
            let plan = self.look();
            assert!(plan.decided());
            whole(plan.run(&mut |_, _| true))
        }

        fn at(&self, side: Side) -> &Folders {
            if side == Side::Pc { &self.ours } else { &self.theirs }
        }

        fn book(&self, side: Side) -> Book {
            fs::read_to_string(self.at(side).root.join("apps.toml")).map(|t| Book::parse(&t).unwrap()).unwrap_or_default()
        }

        fn edit(&self, side: Side, change: impl FnOnce(&mut Book)) {
            let mut book = self.book(side);
            change(&mut book);
            book.save(self.at(side)).unwrap();
        }

        /// Puts an app there with these files, or changes the one that's there.
        fn put(&self, side: Side, id: &str, all: &[(&str, &str)]) {
            let dir = self.at(side).app(id);
            let _ = fs::remove_dir_all(&dir);
            let mut records = Vec::new();
            for (path, text) in all {
                fs::create_dir_all(dir.join(path).parent().unwrap()).unwrap();
                fs::write(dir.join(path), text).unwrap();
                if *path != ICON {
                    records.push(Record { path: (*path).into(), size: text.len() as u64, sha256: files::hash_text(text) });
                }
            }
            self.edit(side, |book| {
                let file = all[0].0.to_owned();
                match book.apps.iter_mut().find(|a| a.id == id) {
                    Some(app) => (app.file, app.files) = (file, records),
                    None => book.apps.push(App { id: id.into(), name: capital(id), file, files: records, ..App::default() }),
                }
            });
        }

        fn log(&self, side: Side, name: &str, text: &str) {
            fs::write(self.at(side).logs().join(format!("{name}.txt")), text).unwrap();
        }

        fn logs(&self, side: Side) -> Vec<String> {
            let mut all: Vec<String> = logs::list(self.at(side), false).iter().filter(|e| e.run()).map(|e| e.file.file_stem().unwrap().to_string_lossy().into_owned()).collect();
            all.sort();
            all
        }

        fn text(&self, side: Side, path: &str) -> Option<String> {
            fs::read_to_string(self.at(side).root.join(path)).ok()
        }

        /// Every file on the list is there and has its hash, and nothing is left halfway.
        fn sound(&self) {
            for side in Side::BOTH {
                let (book, f) = (self.book(side), self.at(side));
                assert_eq!(tasks::check(&book, f, &mut |_| {}), [], "{side:?}");
                let halfway: Vec<PathBuf> = files::list(&f.root).unwrap().into_iter().filter(|p| p.components().any(|c| [".new", ".old"].iter().any(|e| c.as_os_str().to_string_lossy().ends_with(e)))).collect();
                assert_eq!(halfway, [] as [PathBuf; 0], "{side:?}");
            }
        }

        fn same(&self) {
            self.sound();
            let plan = self.look();
            assert!(plan.empty() && !plan.quiet, "{:?}", said(&plan));
            let list = |side| {
                let mut book = self.book(side);
                (book.settings.main_folder, book.settings.drive_speed) = Default::default();
                book
            };
            assert_eq!(list(Side::Pc), list(Side::Drive));
            assert_eq!(self.logs(Side::Pc), self.logs(Side::Drive));
            assert_eq!(self.text(Side::Pc, "stats\\installs.csv"), self.text(Side::Drive, "stats\\installs.csv"));
        }
    }

    impl Drop for Pair {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.base);
        }
    }

    fn whole(out: Outcome) -> Outcome {
        assert!(!out.stopped && out.trouble.is_none(), "{:?}", out.trouble);
        assert_eq!(out.left_out, []);
        out
    }

    fn pc(out: Outcome) -> Book {
        let [ours, _] = out.books;
        ours.unwrap()
    }

    /// What the last sync wrote down.
    fn last_log(pair: &Pair, side: Side) -> String {
        let last = logs::list(pair.at(side), false).into_iter().find(|e| e.pc.ends_with(" sync")).expect("there's a log");
        fs::read_to_string(last.file).unwrap().replace("\r\n", "\n")
    }

    /// Each item, whose version counts, and what happens on the other side.
    fn said(plan: &Plan) -> Vec<String> {
        plan.items.iter().map(|i| format!("{} {:?} {:?} {}", i.name, i.why, i.from, i.said())).collect()
    }

    fn command(id: &str, script: &str) -> Command {
        Command { id: id.into(), name: capital(id), script: script.into(), sha256: files::hash_text(script), ..Command::default() }
    }

    const HEAD: &str = "Date,Name";

    fn installs(pair: &Pair, side: Side, lines: &[&str]) {
        let file = stats::file(pair.at(side));
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, format!("\u{feff}{HEAD}\r\n{}\r\n", lines.join("\r\n"))).unwrap();
    }

    #[test]
    fn what_the_shop_leaves_behind_goes_along() {
        use crate::{
            sites::Website,
            walls::{self, Wall},
        };
        let p = Pair::new("shop");
        p.put(Side::Pc, "alpha", &[("a.exe", "one")]);
        assert!(p.sync().trouble.is_none());
        let (picture, site) = (p.base.join("Hills.jpg"), Website { id: "shop".into(), name: "Shop".into(), address: "https://a.example/".into() });
        fs::write(&picture, "hills").unwrap();
        site.keep(b"icon", &p.ours).unwrap();
        let keep = |had: &[walls::Wallpaper], picture: &Path| walls::keep(&[walls::Pair { id: had.first().map_or(String::new(), |w| w.id.clone()), pictures: [Some(picture.to_owned()), None] }], had, &p.ours).unwrap();
        let first = keep(&[], &picture);
        p.edit(Side::Pc, |b| {
            (b.websites, b.wallpapers) = (vec![site], first.clone());
            (b.settings.password, b.settings.wallpapers) = ("secret word".into(), true);
        });
        let plan = p.look();
        let mut names: Vec<&str> = plan.items.iter().map(|i| i.name.as_str()).collect();
        names.sort();
        assert_eq!(names, ["Hills", "Password", "Shop", "Wallpapers on or off"]);
        assert!(!said(&plan).iter().any(|line| format!("{line:?}").contains("secret word")), "nobody reads the password there");
        assert!(p.sync().trouble.is_none());
        p.same();
        assert_eq!((p.text(Side::Drive, "websites\\shop\\icon.ico").as_deref(), p.text(Side::Drive, "wallpapers\\hills\\desktop.jpg").as_deref()), (Some("icon"), Some("hills")));
        assert_eq!(p.book(Side::Drive).settings.password, "secret word");
        assert!(Wall::any(&p.book(Side::Drive).wallpapers, &p.theirs).unwrap().read().is_ok());

        fs::write(&picture, "other hills").unwrap();
        let second = keep(&first, &picture);
        p.edit(Side::Pc, |b| (b.wallpapers, b.websites) = (second.clone(), Vec::new()));
        walls::tidy(&second, &p.ours);
        crate::sites::tidy(&[], &p.ours);
        assert!(p.look().items.iter().any(|i| i.name == "Hills" && i.said().starts_with("Pictures")), "{:?}", said(&p.look()));
        assert!(p.sync().trouble.is_none());
        assert_eq!((p.text(Side::Drive, "wallpapers\\hills\\desktop-2.jpg").as_deref(), p.text(Side::Drive, "wallpapers\\hills\\desktop.jpg")), (Some("other hills"), None));
        assert!(!p.theirs.website("shop").exists());
        p.same();
        fs::remove_dir_all(&p.base).unwrap();
    }

    #[test]
    fn at_first_what_differs_is_asked_about() {
        let p = Pair::new("first");
        for side in Side::BOTH {
            p.put(side, "same", &[("same.pkg", "same")]);
            p.log(side, "B 2026-12-02 10-00-00", "both");
        }
        p.put(Side::Pc, "alpha", &[("alpha 2.pkg", "alpha two"), ("data\\x.txt", "x"), (ICON, "picture")]);
        p.put(Side::Drive, "alpha", &[("alpha 1.pkg", "alpha one"), ("data\\x.txt", "x")]);
        p.put(Side::Pc, "ours", &[("ours.pkg", "ours")]);
        p.put(Side::Drive, "keep", &[("keep.pkg", "keep")]);
        p.put(Side::Drive, "drop", &[("drop.pkg", "drop")]);
        p.edit(Side::Drive, |b| {
            b.shop = Shop { name: "Shop".into(), ..Shop::default() };
            (b.settings.scan, b.settings.main_folder, b.settings.drive_speed) = (true, "D:\\there".into(), 40);
            b.apps[0].usual = 12;
        });
        p.log(Side::Pc, "A 2026-12-01 10-00-00", "a");
        p.log(Side::Drive, "C 2026-12-03 10-00-00", "c");
        installs(&p, Side::Pc, &["1,x", "2,y", "2,y"]);
        installs(&p, Side::Drive, &["2,y", "3,z"]);

        assert_eq!(Found::at(&p.ours.root, p.theirs.root.clone()).last, None);
        let mut plan = p.look();
        assert_eq!(
            said(&plan),
            [
                "Alpha Both None ",
                "Drop Extra Some(Drive) New, 1 KB",
                "Keep Extra Some(Drive) New, 1 KB",
                "Ours Clear Some(Pc) New, 1 KB",
                "Exclude during installs Clear Some(Pc) Changed",
                "Shop details Extra Some(Drive) New",
            ]
        );
        assert_eq!((plan.logs[0].new.len(), plan.logs[1].new.len(), plan.installs), (1, 1, [1, 2]));
        assert_eq!((plan.items[0].differs().as_str(), plan.decided(), plan.first()), ("Installer and icon", false, true));
        plan.items[0].ages = [Some(1), Some(0)];
        assert_eq!(Side::BOTH.map(|s| plan.items[0].note(s)), ["1 day old", "From today"]);
        plan.items[0].from = Some(Side::Pc);
        assert_eq!(plan.items[0].said(), "Installer and icon, 1 KB");
        plan.items[1].from = Some(Side::Pc);
        assert_eq!(plan.items[1].said(), "Will be deleted");
        let book = pc(whole(plan.run(&mut |_, _| true)));
        assert_eq!(book, p.book(Side::Pc));
        assert_eq!(book.apps.iter().map(|a| a.id.as_str()).collect::<Vec<_>>(), ["same", "alpha", "keep", "ours"]);
        assert_eq!((book.shop.name.as_str(), book.apps[0].usual, book.settings.drive_speed), ("Shop", 12, 0));
        let there = p.book(Side::Drive).settings;
        assert_eq!((there.scan, there.main_folder.as_str(), there.drive_speed), (false, "D:\\there", 40), "those are about the place they're in");
        assert_eq!(p.text(Side::Drive, "apps\\alpha\\alpha 2.pkg").as_deref(), Some("alpha two"));
        assert_eq!(p.text(Side::Drive, "apps\\alpha\\icon.ico").as_deref(), Some("picture"));
        assert!(p.text(Side::Drive, "apps\\alpha\\alpha 1.pkg").is_none() && !p.theirs.app("drop").exists());
        assert_eq!(p.logs(Side::Pc).len(), 3);
        assert_eq!(p.text(Side::Pc, "stats\\installs.csv").unwrap(), format!("\u{feff}{HEAD}\r\n1,x\r\n2,y\r\n2,y\r\n3,z\r\n"));
        p.same();
        assert_eq!(Found::at(&p.ours.root, p.theirs.root.clone()).last, Some(win::now().0));
    }

    /// Both sides the same, with three apps, two commands, and everything else.
    fn synced(name: &str) -> Pair {
        let p = Pair::new(name);
        for id in ["one", "two", "three"] {
            p.put(Side::Pc, id, &[(&format!("{id}.pkg"), id), ("extra.txt", "extra")]);
        }
        p.edit(Side::Pc, |b| {
            b.commands = vec![command("list", "dir"), command("time", "date")];
            b.shop = Shop { name: "Shop".into(), phone: "1".into(), ..Shop::default() };
            b.bookmarks = vec![Bookmark { name: "Mail".into(), address: "https://example.com".into(), ..Bookmark::default() }];
        });
        for (name, text) in [("logo.ico", "ico"), ("logo.png", "png")] {
            fs::create_dir_all(p.ours.root.join("shop")).unwrap();
            fs::write(p.ours.root.join("shop").join(name), text).unwrap();
        }
        for n in 1..4 {
            p.log(Side::Pc, &format!("PC 2026-12-0{n} 10-00-00"), "text");
        }
        p.sync();
        p.same();
        p
    }

    #[test]
    fn changes_go_to_the_other_side() {
        let p = synced("changes");
        assert_eq!(p.text(Side::Drive, "shop\\logo.png").as_deref(), Some("png"));
        assert!(p.text(Side::Drive, bookmarks::FILE).unwrap().contains("example.com"));

        // On the main PC.
        p.put(Side::Pc, "one", &[("one 2.pkg", "one two"), ("extra.txt", "extra")]);
        p.put(Side::Pc, "four", &[("four.pkg", "four")]);
        p.edit(Side::Pc, |b| {
            b.apps.retain(|a| a.id != "two");
            b.apps.iter_mut().find(|a| a.id == "three").unwrap().usual = 9;
            b.settings.no_bookmarks = true;
        });
        fs::remove_dir_all(p.ours.app("two")).unwrap();
        fs::remove_file(p.ours.logs().join("PC 2026-12-01 10-00-00.txt")).unwrap();
        // At customers, whatever their clocks said.
        p.edit(Side::Drive, |b| {
            b.commands.remove(1);
            b.shop.phone = "2".into();
            b.bookmarks.clear();
            for a in &mut b.apps {
                (a.usual, a.listed_as) = (30, format!("{} (x64)", a.name));
            }
            b.settings.drive_speed = 25;
        });
        fs::remove_file(p.theirs.root.join(bookmarks::FILE)).unwrap();
        fs::write(p.theirs.root.join("shop\\logo.png"), "other").unwrap();
        fs::remove_file(p.theirs.logs().join("PC 2026-12-02 10-00-00.txt")).unwrap();
        p.log(Side::Drive, "PC 2001-01-01 00-00-00", "new");
        p.log(Side::Drive, "PC 2026-12-03 10-00-00", "text\r\nTried again");
        installs(&p, Side::Drive, &["1,x"]);

        let plan = p.look();
        assert_eq!(
            said(&plan),
            [
                "Four Clear Some(Pc) New, 1 KB",
                "One Clear Some(Pc) Installer, 1 KB",
                "Two Clear Some(Pc) Will be deleted",
                "Bookmarks Clear Some(Drive) Will be deleted",
                "Time Clear Some(Drive) Will be deleted",
                "Bookmarks on or off Clear Some(Pc) Changed",
                "Shop details Clear Some(Drive) Phone and logo, 1 KB",
            ]
        );
        assert_eq!(plan.logs[0], Logs { new: vec!["PC 2001-01-01 00-00-00.txt".into(), "PC 2026-12-03 10-00-00.txt".into()], gone: vec!["PC 2026-12-02 10-00-00.txt".into()] });
        assert_eq!(plan.logs[1], Logs { new: vec![], gone: vec!["PC 2026-12-01 10-00-00.txt".into()] });
        assert_eq!((plan.installs, plan.quiet), ([1, 0], true));
        let book = pc(whole(plan.run(&mut |_, _| true)));
        assert_eq!((book.shop.phone.as_str(), book.commands.len(), book.bookmarks.len(), book.settings.drive_speed), ("2", 1, 0, 0));
        let learned = |id: &str| book.apps.iter().find(|a| a.id == id).map(|a| (a.usual, a.listed_as.clone())).unwrap();
        assert_eq!((learned("one"), learned("three"), learned("four")), ((30, "One (x64)".into()), (30, "Three (x64)".into()), (0, String::new())));
        assert_eq!(p.text(Side::Pc, "shop\\logo.png").as_deref(), Some("other"));
        assert!(p.text(Side::Pc, bookmarks::FILE).is_none() && p.text(Side::Drive, bookmarks::FILE).is_none());
        assert!(!p.theirs.app("two").exists() && p.theirs.app("one").join("extra.txt").exists());
        assert_eq!(p.logs(Side::Pc), ["PC 2001-01-01 00-00-00", "PC 2026-12-03 10-00-00"]);
        assert!(p.text(Side::Pc, "logs\\PC 2026-12-03 10-00-00.txt").unwrap().ends_with("Tried again"));
        p.same();

        // What a run learned is no change by itself, but it comes along.
        p.edit(Side::Drive, |b| b.commands[0].usual = 4);
        let plan = p.look();
        assert!(plan.empty() && plan.quiet);
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.book(Side::Pc).commands[0].usual, 4);
        p.same();
    }

    #[test]
    fn someone_picks_when_both_changed() {
        let p = synced("both");
        p.put(Side::Pc, "one", &[("one.pkg", "ours")]);
        p.put(Side::Drive, "one", &[("one.pkg", "theirs"), ("extra.txt", "extra")]);
        p.edit(Side::Pc, |b| {
            b.apps.retain(|a| a.id != "two");
            b.commands[0] = command("list", "dir ours");
        });
        p.edit(Side::Drive, |b| {
            b.apps.iter_mut().find(|a| a.id == "two").unwrap().presets.push("Home".into());
            b.commands[0] = command("list", "dir theirs");
        });
        // The very same change on both is none.
        for side in Side::BOTH {
            p.edit(side, |b| b.shop.phone = "3".into());
        }
        let mut plan = p.look();
        let happened: Vec<[String; 2]> = plan.items.iter().map(|i| Side::BOTH.map(|s| i.note(s))).collect();
        assert_eq!(happened, [["Installer", "Installer"], ["Deleted", "Presets"], ["Text", "Text"]].map(|h| h.map(str::to_owned)));
        assert!(!plan.decided() && plan.items.iter().all(|i| i.why == Why::Both && i.from.is_none()));
        for (item, from) in plan.items.iter_mut().zip([Side::Drive, Side::Drive, Side::Pc]) {
            item.from = Some(from);
        }
        assert!(plan.decided());
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.text(Side::Pc, "apps\\one\\one.pkg").as_deref(), Some("theirs"));
        assert_eq!(p.book(Side::Pc).apps.iter().find(|a| a.id == "two").unwrap().presets, ["Home"]);
        assert_eq!(p.book(Side::Drive).commands[0].script, "dir ours");
        p.same();
    }

    #[test]
    fn stopping_anywhere_leaves_both_usable() {
        for stop_at in 0.. {
            let p = synced("stop");
            p.put(Side::Pc, "one", &[("one 2.pkg", "one two"), ("more\\a.txt", "a"), ("extra.txt", "changed")]);
            p.put(Side::Drive, "two", &[("two.pkg", "changed"), (ICON, "picture")]);
            p.edit(Side::Pc, |b| b.apps.retain(|a| a.id != "three"));
            let _ = fs::remove_dir_all(p.ours.app("three"));
            p.log(Side::Drive, "PC 2026-12-09 10-00-00", "new");
            let mut steps = 0;
            let out = p.look().run(&mut |_, share| {
                assert!((0.0..=1.0).contains(&share));
                steps += 1;
                steps <= stop_at
            });
            p.sound();
            if !out.stopped {
                assert!(stop_at > 6, "it has to have been stopped in between");
                p.same();
                break;
            }
            assert_eq!(pc(out), p.book(Side::Pc));
            assert!(p.look().items.iter().all(|i| i.why == Why::Clear), "what's done already isn't a change");
            p.sync();
            p.same();
        }
    }

    #[test]
    fn a_drive_pulled_out_in_the_middle_is_put_right() {
        let p = synced("pulled");
        let had = p.book(Side::Drive).apps[0].files.clone();
        p.put(Side::Pc, "one", &[("one 2.pkg", "one two"), ("extra.txt", "changed"), ("new.txt", "new")]);
        let wanted = p.book(Side::Pc).apps[0].clone();
        let (from, to) = (p.ours.app("one"), p.theirs.app("one"));
        let swap = || swap_in(&from, &to, &wanted.files, &had, &mut |_| true).is_ok();

        // Gone before the list was saved.
        assert!(swap() && p.theirs.root.join("apps\\one.old").is_dir());
        mend_all(&p.theirs.root, &p.book(Side::Drive));
        assert_eq!(p.text(Side::Drive, "apps\\one\\one.pkg").as_deref(), Some("one"));
        assert_eq!(p.text(Side::Drive, "apps\\one\\extra.txt").as_deref(), Some("extra"));
        p.sound();
        // Halfway through moving.
        assert!(swap());
        fs::remove_file(to.join("one 2.pkg")).unwrap();
        shift(&p.theirs.root.join("apps\\one.old\\one.pkg"), &to.join("one.pkg")).unwrap();
        mend_all(&p.theirs.root, &p.book(Side::Drive));
        p.sound();
        // Right after that.
        assert!(swap());
        p.edit(Side::Drive, |b| b.apps[0] = wanted.clone());
        mend_all(&p.theirs.root, &p.book(Side::Drive));
        assert!(p.text(Side::Drive, "apps\\one\\one.pkg").is_none());
        p.same();

        // The drive is gone altogether.
        p.put(Side::Pc, "two", &[("two.pkg", "again")]);
        let (plan, away) = (p.look(), p.base.join("away"));
        let mut root = Some(p.theirs.root.clone());
        let out = plan.run(&mut |_, _| {
            _ = root.take().map(|root| fs::rename(root, &away).unwrap());
            true
        });
        let gone = out.trouble.unwrap();
        assert!(gone.what == "The flash drive is gone" && gone.why.contains("after 0 of 1 changes"), "{gone:?}");
        assert!(last_log(&p, Side::Pc).contains("Ended early"));
        assert!(out.left_out.is_empty() && !out.stopped && !p.theirs.root.exists());
        let gone = p.look_from(Side::Pc, true);
        assert_eq!(gone.err().unwrap().what, "Couldn't reach the folder", "it doesn't look like an empty one");
        fs::rename(&away, &p.theirs.root).unwrap();
        p.sync();
        p.same();
    }

    #[test]
    fn a_lost_list_deletes_nothing() {
        let p = synced("lost");
        fs::remove_file(p.theirs.root.join("apps.toml")).unwrap();
        fs::remove_dir_all(p.theirs.logs()).unwrap();
        let plan = p.look();
        assert!(plan.items.iter().all(|i| i.why == Why::Clear && i.from == Some(Side::Pc)) && plan.items.iter().all(|i| i.on(Side::Pc)), "{:?}", said(&plan));
        assert_eq!((plan.logs[0].clone(), plan.logs[1].new.len()), (Logs::default(), 4));
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.book(Side::Pc).apps.len(), 3);
        p.same();

        // Only the logs.
        fs::remove_dir_all(p.ours.logs()).unwrap();
        let plan = p.look();
        assert!(plan.items.is_empty() && plan.logs[1] == Logs::default() && plan.logs[0].new.len() == logs::list(&p.theirs, false).len());
        whole(plan.run(&mut |_, _| true));
        p.same();

        // The one on the PC. What was added to it since stays.
        fs::remove_file(p.ours.root.join("apps.toml")).unwrap();
        fs::remove_dir_all(p.ours.logs()).unwrap();
        p.edit(Side::Pc, |b| b.commands.push(command("later", "dir")));
        let plan = p.look();
        assert!(plan.items.iter().all(|i| i.from == Some(if i.name == "Later" { Side::Pc } else { Side::Drive })), "{:?}", said(&plan));
        whole(plan.run(&mut |_, _| true));
        assert_eq!((p.book(Side::Drive).apps.len(), p.book(Side::Drive).shop.name.is_empty()), (3, false));
        p.same();
    }

    #[test]
    fn a_damaged_list_comes_from_its_backup() {
        let p = synced("damaged");
        p.edit(Side::Drive, |b| b.shop.phone = "2".into());
        let list = p.theirs.root.join("apps.toml");
        for text in ["half a li", "", "\0\0\0"] {
            fs::write(&list, text).unwrap();
            // A look from afar says the same and changes nothing.
            let glance = p.look_from(Side::Pc, false).unwrap();
            assert_eq!((said(&glance), fs::read_to_string(&list).unwrap().as_str()), (vec!["Shop details Clear Some(Drive) Phone".to_owned()], text));
            let plan = p.look();
            assert_eq!(said(&plan), said(&glance));
            assert_eq!(plan.told.as_deref(), Some("The app list on the flash drive was damaged. Its backup is back in place"));
            assert_eq!(p.book(Side::Drive).shop.phone, "2");
            assert!(p.look().told.is_none());
        }
        // Someone deleted it.
        fs::remove_file(&list).unwrap();
        assert!(p.look().told.unwrap().starts_with("The app list on the flash drive was missing."));
        p.sync();
        p.same();
        // The backup is of no use either. Nothing on the PC is lost over that.
        for file in [&list, &p.theirs.logs().join("apps.toml.bak")] {
            fs::write(file, "half").unwrap();
        }
        let plan = p.look();
        assert!(plan.told.as_ref().unwrap().ends_with("it starts empty") && plan.items.iter().all(|i| i.from == Some(Side::Pc) && i.on(Side::Pc)), "{:?}", said(&plan));
        assert_eq!(p.text(Side::Drive, "logs\\apps.damaged.toml").as_deref(), Some("half"));
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.book(Side::Pc).apps.len(), 3);
        p.same();
    }

    #[test]
    fn emptied_logs_are_asked_about() {
        let p = synced("emptied");
        // Any save makes the folder again, so it's there and empty.
        fs::remove_dir_all(p.ours.logs()).unwrap();
        p.edit(Side::Pc, |b| b.settings.drive_speed = 3);
        p.log(Side::Pc, "PC 2026-12-20 10-00-00", "a later one");
        let mut plan = p.look();
        assert!(!plan.decided() && plan.logs[1].gone.is_empty(), "nothing goes by itself");
        let logs = plan.items.len() - 1;
        assert_eq!((plan.items[logs].name.as_str(), plan.items[logs].note(Side::Pc).as_str(), plan.items[logs].note(Side::Drive).as_str()), ("Logs", "All deleted", "4 there"));
        plan.items[logs].from = Some(Side::Drive);
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.logs(Side::Pc).len(), 4);
        p.same();

        // They were really meant to go.
        for log in logs::list(&p.ours, false) {
            fs::remove_file(log.file).unwrap();
        }
        let mut plan = p.look();
        plan.items[0].from = Some(Side::Pc);
        assert_eq!(plan.items[0].said(), "Will be deleted");
        whole(plan.run(&mut |_, _| true));
        assert!(p.logs(Side::Drive).is_empty());
        p.same();
        // Some of them are just some of them.
        for n in 1..4 {
            p.log(Side::Pc, &format!("PC 2026-12-1{n} 10-00-00"), "text");
        }
        p.sync();
        fs::remove_file(p.ours.logs().join("PC 2026-12-11 10-00-00.txt")).unwrap();
        let plan = p.look();
        assert!(plan.items.is_empty() && plan.logs[1].gone.len() == 1);
    }

    #[test]
    fn a_missing_installer_is_copied_again() {
        let p = synced("missing");
        fs::remove_file(p.theirs.app("one").join("one.pkg")).unwrap();
        fs::write(p.ours.app("two").join("two.pkg"), "cut sh").unwrap();
        let plan = p.look();
        assert_eq!(said(&plan), ["One Clear Some(Pc) one.pkg is missing, 1 KB", "Two Clear Some(Drive) two.pkg has changed since it was added, 1 KB"]);
        assert_eq!(plan.weight(), (6, 0));
        whole(plan.run(&mut |_, _| true));
        assert_eq!((p.text(Side::Drive, "apps\\one\\one.pkg").as_deref(), p.text(Side::Pc, "apps\\two\\two.pkg").as_deref()), (Some("one"), Some("two")));
        p.same();

        // All of them, such as by an antivirus.
        fs::remove_dir_all(p.theirs.apps()).unwrap();
        assert_eq!(p.look().items.len(), 3);
        p.sync();
        p.same();

        // Neither side has it.
        for side in Side::BOTH {
            fs::remove_file(p.at(side).app("one").join("one.pkg")).unwrap();
        }
        let plan = p.look();
        assert_eq!(plan.items[0].trouble(), Some("one.pkg is missing on this PC"));
        let out = plan.run(&mut |_, _| true);
        assert!(out.trouble.is_none() && out.left_out.len() == 1 && out.left_out[0].1.why.starts_with("One.pkg is missing"), "{:?}", out.left_out);
        let plan = p.look();
        assert!(!plan.empty() && !plan.useful() && plan.stuck() == 1, "it's said again until it's put right, but nobody is asked to sync");
    }

    #[test]
    fn two_drives_take_turns() {
        let p = synced("turns");
        let second = Pair { base: p.base.join("none"), ours: p.ours.clone(), theirs: Folders { root: p.base.join("second"), work: p.ours.work.clone() } };
        fs::create_dir_all(second.theirs.apps()).unwrap();
        for round in 0..3 {
            second.sync();
            second.same();
            // Each of them still knows what it changed since its own last sync.
            p.edit(Side::Drive, |b| b.shop.phone = format!("first {round}"));
            p.edit(Side::Pc, |b| b.commands[0].name = format!("List {round}"));
            assert_eq!(said(&p.look()), [format!("List {round} Clear Some(Pc) Name"), "Shop details Clear Some(Drive) Phone".to_owned()], "{round}");
            p.sync();
            p.same();
            assert_eq!(said(&second.look()), [format!("List {round} Clear Some(Pc) Name"), "Shop details Clear Some(Pc) Phone".to_owned()], "{round}");
        }
    }

    #[test]
    fn a_damaged_record_loses_no_change() {
        let p = synced("record");
        p.edit(Side::Drive, |b| b.shop.phone = "theirs".into());
        // There's a second one.
        fs::write(p.theirs.root.join(RECORD), "half").unwrap();
        assert_eq!(said(&p.look()), ["Shop details Clear Some(Drive) Phone"]);
        // Both are gone. The one on the PC still says what the PC has not touched since.
        for file in [RECORD, SPARE] {
            let _ = fs::remove_file(p.theirs.root.join(file));
        }
        p.edit(Side::Pc, |b| b.commands[0].name = "Ours".into());
        let mut plan = p.look();
        assert_eq!(said(&plan), ["Ours Clear Some(Pc) Name", "Shop details Both None "]);
        assert_eq!((plan.items[1].differs(), Side::BOTH.map(|s| plan.items[1].note(s))), ("Phone".into(), ["1".to_owned(), "theirs".to_owned()]));
        plan.items[1].from = Some(Side::Drive);
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.book(Side::Pc).shop.phone, "theirs");
        p.same();
        // The other way round, the drive's says what the drive changed.
        for file in [RECORD, SPARE] {
            fs::remove_file(p.ours.root.join(file)).unwrap();
        }
        p.edit(Side::Drive, |b| b.shop.phone = "again".into());
        assert_eq!(said(&p.look()), ["Shop details Clear Some(Drive) Phone"]);
    }

    #[test]
    fn one_file_in_use_holds_up_nothing_else() {
        let p = synced("in use");
        p.edit(Side::Pc, |b| b.commands[0].name = "Files".into());
        p.edit(Side::Pc, |b| b.shop.phone = "2".into());
        let held = fs::OpenOptions::new().write(true).open(p.theirs.root.join("shop\\logo.png")).unwrap();
        let plan = p.look();
        assert_eq!((said(&plan), plan.unread.len(), plan.unread[0].0.as_str()), (vec!["Files Clear Some(Pc) Name".to_owned()], 1, "Shop details"));
        let out = plan.run(&mut |_, _| true);
        assert!(out.trouble.is_none() && out.left_out[0].1.what == "Couldn't read logo.png" && out.left_out[0].1.why.contains("using the file"), "{:?}", out.left_out);
        // With nothing else to do it still doesn't say that both are the same.
        let plan = p.look();
        assert!(!plan.empty() && !plan.useful());
        drop(held);
        assert_eq!(said(&p.look()), ["Shop details Clear Some(Pc) Phone"], "and it's no conflict later");
        p.sync();
        p.same();
        // The install data is open in another program.
        installs(&p, Side::Drive, &["1,x"]);
        let held = fs::OpenOptions::new().write(true).share_mode(0).open(stats::file(&p.theirs)).unwrap();
        assert_eq!(p.look().unread[0].0, "Install data");
        drop(held);
        p.sync();
        p.same();
    }

    #[test]
    fn the_order_comes_along() {
        let p = synced("order");
        let order = |side: Side| p.book(side).apps.iter().map(|a| a.id.clone()).collect::<Vec<_>>();
        p.edit(Side::Pc, |b| b.apps.reverse());
        assert_eq!(said(&p.look()), ["Order of the apps Clear Some(Pc) Changed"]);
        p.sync();
        p.same();
        assert_eq!(order(Side::Drive), ["three", "two", "one"]);
        // From the drive as well, with a new one in between.
        p.put(Side::Drive, "four", &[("four.pkg", "four")]);
        p.edit(Side::Drive, |b| b.apps.sort_by_key(|a| ["two", "four", "one", "three"].iter().position(|id| *id == a.id)));
        assert_eq!(said(&p.look()), ["Four Clear Some(Drive) New, 1 KB", "Order of the apps Clear Some(Drive) Changed"]);
        p.sync();
        p.same();
        assert_eq!(order(Side::Pc), ["two", "four", "one", "three"]);
        // Both did, and then the main PC counts.
        p.edit(Side::Pc, |b| b.apps.swap(0, 1));
        p.edit(Side::Drive, |b| b.apps.swap(2, 3));
        p.sync();
        p.same();
        assert_eq!(order(Side::Drive), ["four", "two", "one", "three"]);
        assert_eq!(woven(&["a".into(), "b".into()], &["x".into(), "b".into(), "y".into(), "a".into()]), ["x", "a", "b", "y"]);
    }

    #[test]
    fn a_file_the_drive_cant_hold_is_said_before() {
        let p = synced("fat32");
        p.put(Side::Pc, "one", &[("one.pkg", "far too large"), ("extra.txt", "extra")]);
        let copy = |side: Side, largest: Option<u64>| Copy { largest, ..Copy::read(side, p.at(side).clone(), Table::try_from(p.book(side)).unwrap()).unwrap() };
        let plan = |largest: Option<u64>| Plan::new([copy(Side::Pc, None), copy(Side::Drive, largest)], None);
        assert!(plan(Some(13)).items[0].trouble().is_none());
        let small = plan(Some(12));
        assert_eq!((small.items[0].trouble(), small.weight().0), (Some("one.pkg is larger than 4 GB, and the flash drive is formatted as FAT32"), 0));
        let out = small.run(&mut |_, _| true);
        assert!(out.trouble.is_none() && out.left_out[0].1.fix.contains("exFAT"));
        assert_eq!(p.text(Side::Drive, "apps\\one\\one.pkg").as_deref(), Some("one"));
    }

    #[test]
    fn the_copy_on_the_drive_does_the_same() {
        let p = synced("from the drive");
        assert_eq!(Found::main_pc(&p.theirs.root), Some(Found { root: p.ours.root.clone(), last: Some(win::now().0), here: Side::Drive }));
        assert_eq!(Found::main_pc(&p.ours.root), None, "the main PC isn't its own other side");
        p.edit(Side::Pc, |b| b.shop.phone = "2".into());
        p.put(Side::Drive, "two", &[("two 2.pkg", "newer")]);
        p.log(Side::Drive, "LAPTOP 2026-12-20 10-00-00", "a customer");
        let plan = p.look_from(Side::Drive, true).unwrap();
        assert_eq!((said(&plan), plan.waits()), (vec!["Two Clear Some(Drive) Installer, 1 KB".to_owned(), "Shop details Clear Some(Pc) Phone".to_owned()], (2, 1)));
        let [ours, theirs] = whole(plan.run(&mut |_, _| true)).books;
        assert_eq!((ours.unwrap(), theirs.unwrap()), (p.book(Side::Pc), p.book(Side::Drive)));
        p.same();
        // Someone else's PC may have a folder with that name.
        let mut other = Past::read(&p.ours.root).unwrap();
        other.id = "another".into();
        other.write(&p.ours.root).unwrap();
        assert_eq!(Found::main_pc(&p.theirs.root), None);
        fs::remove_dir_all(&p.ours.root).unwrap();
        assert_eq!(Found::main_pc(&p.theirs.root), None, "a customer's PC has none");
    }

    #[test]
    fn says_what_was_done_and_what_wasnt() {
        let p = synced("said");
        p.put(Side::Pc, "one", &[("one.pkg", "newer one"), ("extra.txt", "extra")]);
        fs::write(p.ours.app("one").join("one.pkg"), "NEWER one").unwrap();
        p.put(Side::Pc, "three", &[("three.pkg", "newer three"), ("extra.txt", "extra")]);
        p.put(Side::Pc, "two", &[("two.pkg", "newer two"), ("extra.txt", "extra")]);
        // Cancelled after something was left out already.
        let out = p.look().run(&mut |name, _| name != "Two");
        assert!(out.stopped && out.left_out.len() == 1 && out.left_out[0].0 == "One");
        assert_eq!(out.done, [1, 3]);
        let log = last_log(&p, Side::Pc);
        assert!(log.contains("\nTo the flash drive\n  Three, Installer, 1 KB\n") && log.contains("\nLeft out\nOne\n") && log.ends_with("Cancelled\n"), "{log}");

        // Something else changed the list after the two were compared.
        let plan = p.look();
        p.edit(Side::Drive, |b| b.shop.phone = "later".into());
        let out = plan.run(&mut |_, _| true);
        assert_eq!(out.trouble.unwrap().what, "The app list on the flash drive isn't the one that was compared");
        assert_eq!(p.text(Side::Drive, "apps\\two\\two.pkg").as_deref(), Some("two"));

        // An antivirus takes the first one away while the second is copied.
        fs::write(p.ours.app("one").join("one.pkg"), "newer one").unwrap();
        let taken = p.theirs.app("one").join("one.pkg");
        let out = p.look().run(&mut |name, _| {
            if name == "Two" && fs::read_to_string(&taken).is_ok_and(|text| text == "newer one") {
                fs::remove_file(&taken).unwrap();
            }
            true
        });
        assert!(out.left_out.len() == 1 && out.left_out[0].1.what == "One was taken away again" && out.left_out[0].1.why.contains("on the flash drive"), "{:?}", out.left_out);
        p.sync();
        p.same();
        assert_eq!(last_log(&p, Side::Pc), last_log(&p, Side::Drive), "both have it once it's through");
    }

    #[test]
    fn an_older_drive_brings_nothing_old_back() {
        let p = synced("older");
        // The second drive was a copy of the first.
        let second = Pair { base: p.base.join("none"), ours: p.ours.clone(), theirs: Folders { root: p.base.join("second"), work: p.ours.work.clone() } };
        for path in files::list(&p.theirs.root).unwrap() {
            files::copy(&p.theirs.root.join(&path), &second.theirs.root.join(&path), &mut |_| true).unwrap();
        }
        p.put(Side::Pc, "one", &[("one 2.pkg", "newer")]);
        p.sync();
        let plan = second.look();
        assert_eq!(said(&plan), ["One Clear Some(Pc) Installer, 1 KB"]);
        whole(plan.run(&mut |_, _| true));
        second.same();
        p.edit(Side::Drive, |b| b.commands[0].name = "Files".into());
        assert_eq!(said(&p.look()), ["List Clear Some(Drive) Name"], "and the first one still knows what it changed");
    }

    #[test]
    fn what_doesnt_match_is_left_out() {
        let p = synced("broken");
        p.put(Side::Pc, "one", &[("one.pkg", "newer one"), ("extra.txt", "extra")]);
        p.put(Side::Pc, "two", &[("two.pkg", "newer two"), ("extra.txt", "extra")]);
        p.put(Side::Pc, "three", &[("three.pkg", "newer three"), ("extra.txt", "extra")]);
        fs::remove_file(p.ours.app("one").join("one.pkg")).unwrap();
        // The same size, so that only its hash gives it away.
        fs::write(p.ours.app("two").join("two.pkg"), "NEWER two").unwrap();
        // Someone put a file of their own there.
        fs::write(p.theirs.app("three").join("mine.txt"), "mine").unwrap();
        p.edit(Side::Pc, |b| b.commands[0].script = "format".into());
        let plan = p.look();
        let trouble = |i: usize| plan.items[i].trouble().map(str::to_owned);
        assert_eq!((trouble(0), trouble(2), trouble(3)), (Some("one.pkg is missing on this PC".into()), None, Some("its text was changed outside PM Installer on this PC".into())));
        let out = plan.run(&mut |_, _| true);
        assert!(out.trouble.is_none() && !out.stopped);
        let mut left: Vec<&str> = out.left_out.iter().map(|(n, _)| n.as_str()).collect();
        left.sort();
        assert_eq!(left, ["List", "One", "Two"]);
        assert_eq!(p.text(Side::Drive, "apps\\two\\two.pkg").as_deref(), Some("two"));
        assert_eq!(p.text(Side::Drive, "apps\\three\\mine.txt").as_deref(), Some("mine"));
        assert_eq!(p.book(Side::Drive).commands[0].script, "dir");

        // They're still changes of the main PC once they're put right.
        p.put(Side::Pc, "one", &[("one.pkg", "newer one"), ("extra.txt", "extra")]);
        fs::write(p.ours.app("two").join("two.pkg"), "newer two").unwrap();
        p.edit(Side::Pc, |b| b.commands[0] = command("list", "dir /b"));
        assert!(p.look().items.iter().all(|i| i.from == Some(Side::Pc) && i.trouble().is_none()));
        p.sync();
        p.same();
    }

    /// Lists and folders that no version has yet.
    #[test]
    fn what_later_versions_add_comes_along() {
        let p = Pair::new("later");
        let text = |model: &str| format!("[background]\nrandom = true\n\n[[manual]]\nid = \"{model}\"\nname = \"Guide {model}\"\nusual = 3\nfiles = [{{ path = \"en\\\\a.pdf\", size = 3, sha256 = \"{}\" }}]\n", files::hash_text("pdf"));
        let write = |f: &Folders, path: &str, text: &str| {
            fs::create_dir_all(f.root.join(path).parent().unwrap()).unwrap();
            fs::write(f.root.join(path), text).unwrap();
        };
        write(&p.ours, "manuals\\e14\\en\\a.pdf", "pdf");
        write(&p.ours, "background\\pair 1\\desktop.jpg", "picture");
        write(&p.ours, "someone else's.txt", "private");
        let copy = |f: &Folders, text: &str| Copy::read(if f.root == p.ours.root { Side::Pc } else { Side::Drive }, f.clone(), toml::from_str(text).unwrap()).unwrap();
        let plan = Plan::new([copy(&p.ours, &text("e14")), copy(&p.theirs, "")], None);
        assert_eq!(said(&plan), ["Background Clear Some(Pc) New, 1 KB", "Guide e14 Clear Some(Pc) New, 1 KB"]);
        whole(plan.run(&mut |_, _| true));
        assert_eq!(p.text(Side::Drive, "manuals\\e14\\en\\a.pdf").as_deref(), Some("pdf"));
        assert_eq!(p.text(Side::Drive, "background\\pair 1\\desktop.jpg").as_deref(), Some("picture"));
        assert!(p.text(Side::Drive, "someone else's.txt").is_none(), "nothing else is touched");
        let list = p.text(Side::Drive, "apps.toml").unwrap();
        assert!(list.contains("[[manual]]") && list.contains("random = true") && list.contains("usual = 3"));

        // From then on they're compared like everything else.
        write(&p.theirs, "background\\pair 2\\desktop.jpg", "second");
        let plan = Plan::new([copy(&p.ours, &text("e14")), copy(&p.theirs, &list)], None);
        assert_eq!(said(&plan), ["Background Clear Some(Drive) Files, 1 KB"]);
    }

    #[test]
    fn the_newer_program_goes_along() {
        let p = synced("program");
        let (ours, theirs) = (p.base.join("own.exe"), p.theirs.root.join("PM thing.exe"));
        fs::write(&ours, "new program").unwrap();
        for old in [Some("old program"), None] {
            _ = old.map(|text| fs::write(&theirs, text).unwrap());
            let mut plan = p.look();
            plan.program = Some(Program { from: ours.clone(), to: theirs.clone(), side: Side::Drive, was: old.map(|_| "0.1.0".into()) });
            assert!(!plan.empty() && plan.weight() == (11, 0));
            whole(plan.run(&mut |_, _| true));
            assert_eq!(fs::read_to_string(&theirs).unwrap(), "new program");
            assert!(!theirs.with_extension("old").exists() && !theirs.with_extension("update").exists());
            fs::remove_file(&theirs).unwrap();
        }
    }

    #[test]
    fn finds_the_folder_on_the_drive() {
        let base = std::env::temp_dir().join(format!("pm installer find-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        for dir in ["nothing\\apps", "right on it\\apps", "deeper\\Tools\\apps", "deeper\\Films"] {
            fs::create_dir_all(base.join(dir)).unwrap();
        }
        for dir in ["right on it", "deeper\\Tools"] {
            fs::write(base.join(dir).join("apps.toml"), "").unwrap();
        }
        let found = search(&["nothing", "right on it", "deeper"].map(|d| base.join(d)));
        assert_eq!(found, [base.join("right on it"), base.join("deeper\\Tools")]);
        fs::remove_dir_all(&base).unwrap();
    }
}
