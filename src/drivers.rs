//! A PC's drivers, kept on the drive from before its Windows was wiped, and put back after that.
//!
//! Nothing here knows any brand or model. Every device tells its own numbers, every driver says which
//! numbers it's for, and in the end Windows decides which one it takes.

use crate::{
    book::Folders,
    devices::{self, Device, Fault},
    files::{self, Record},
    inf::{self, Fit, Inf},
    shell, specs,
    trouble::Trouble,
    win,
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeSet, HashMap, HashSet},
    fmt::Write as _,
    fs::{self, File},
    io::{self, BufReader, BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
    ptr,
    sync::atomic::AtomicBool,
    time::Duration,
};
use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
use zip::{ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

/// The drivers of one model, or some that were added by hand. They're in one zip.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub id: String,
    pub name: String,
    /// What the model calls itself. Empty for drivers that were added by hand.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The day, with the year first.
    pub date: String,
    pub count: usize,
    pub files: Vec<Record>,
}

impl Saved {
    pub fn size(&self) -> u64 {
        self.files.iter().map(|f| f.size).sum()
    }

    fn zip(&self, folders: &Folders) -> PathBuf {
        folders.driver(&self.id).join(self.files.first().map_or("", |f| f.path.as_str()))
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Driver {
    /// Its folder in Windows' own store, which is named after its contents, and in the zip.
    pub folder: String,
    /// The .inf in it.
    pub file: String,
    pub inf: Inf,
}

impl Driver {
    fn new(folder: &str, file: &str, inf: Inf) -> Driver {
        Driver { folder: folder.to_owned(), file: file.to_owned(), inf }
    }

    fn suits(&self, device: &Device, build: u32, exact: bool) -> Option<usize> {
        device.suits(|id| self.inf.fits(id, build), exact)
    }

    /// Windows looks at the date first.
    fn age(&self) -> (&str, Vec<u32>) {
        (&self.inf.date, self.inf.version.split('.').map(|n| n.trim().parse().unwrap_or(0)).collect())
    }

    /// Whether one of `others` is the same driver, or a newer one that does for all these devices
    /// what this one does.
    fn covered<'a>(&self, mut others: impl Iterator<Item = &'a Driver>, all: &[Device], build: u32) -> bool {
        others.any(|o| {
            let newer = || o.file.eq_ignore_ascii_case(&self.file) && o.inf.maker == self.inf.maker && o.age() >= self.age();
            o.folder.eq_ignore_ascii_case(&self.folder) || (newer() && all.iter().all(|d| self.suits(d, build, false).is_none() || o.suits(d, build, false).is_some()))
        })
    }

    /// Whether nobody needs `old` any more once this one is there, on any PC.
    fn replaces(&self, old: &Driver) -> bool {
        let every = || {
            let mine: HashSet<&str> = self.inf.fits.iter().map(|f| f.id.as_str()).collect();
            old.inf.fits.iter().all(|f| mine.contains(f.id.as_str()))
        };
        self.folder.eq_ignore_ascii_case(&old.folder) || (self.file.eq_ignore_ascii_case(&old.file) && self.inf.maker == old.inf.maker && self.age() >= old.age() && every())
    }

    /// Only adds settings to another driver.
    fn extends(&self) -> bool {
        self.inf.class.eq_ignore_ascii_case("Extension")
    }

    /// Others may need what's first here. The screen goes black for a moment with the last ones.
    fn turn(&self) -> usize {
        const ORDER: [&str; 6] = ["system", "hdc", "scsiadapter", "usb", "net", "bluetooth"];
        const LAST: [&str; 3] = ["display", "extension", "softwarecomponent"];
        let class = self.inf.class.to_lowercase();
        let after = || LAST.iter().position(|c| *c == class).map_or(ORDER.len(), |i| ORDER.len() + 1 + i);
        ORDER.iter().position(|c| *c == class).unwrap_or_else(after)
    }
}

// ───────────────────────────────────────────────────────────── this PC

/// This PC, or a folder that stands in for one.
#[derive(Clone, Debug)]
pub struct Here(pub Option<PathBuf>);

/// A driver in Windows' own store.
struct Kept {
    driver: Driver,
    path: PathBuf,
    /// What Windows calls it, such as `oem12.inf`.
    alias: String,
}

fn windows() -> PathBuf {
    std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from)
}

/// Where Windows keeps the driver it calls `alias`.
fn kept_in(alias: &str) -> Option<PathBuf> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::SetupGetInfDriverStoreLocationW;
    let mut path = vec![0u16; 1024];
    let ok = unsafe { SetupGetInfDriverStoreLocationW(win::wide(alias).as_ptr(), ptr::null(), ptr::null(), path.as_mut_ptr(), path.len() as u32, ptr::null_mut()) };
    let end = path.iter().position(|c| *c == 0)?;
    (ok != 0 && end > 0).then(|| String::from_utf16_lossy(&path[..end]).into())
}

impl Here {
    #[cfg(feature = "dev")]
    pub fn pretend(&self) -> Option<Pretend> {
        self.0.as_ref().map(|pc| Pretend::read(pc))
    }

    pub fn devices(&self, gone: bool) -> Vec<Device> {
        #[cfg(feature = "dev")]
        if let Some(pc) = self.pretend() {
            return if gone { pc.devices.into_iter().chain(pc.gone).collect() } else { pc.devices };
        }
        devices::list(gone)
    }

    /// Whether it's connected to a network, and whether its Wi-Fi works.
    pub fn network(&self) -> (bool, bool) {
        #[cfg(feature = "dev")]
        if let Some(pc) = self.pretend() {
            return (pc.connected, pc.wifi);
        }
        devices::network()
    }

    fn build(&self) -> u32 {
        if self.0.is_some() { 19045 } else { win::build() }
    }

    /// The drivers that didn't come with Windows.
    fn store(&self) -> Vec<Kept> {
        let files: Vec<(PathBuf, String)> = match &self.0 {
            Some(pc) => files::list(&pc.join("DriverStore")).unwrap_or_default().into_iter().filter(|f| f.extension().is_some_and(|e| e == "inf")).map(|f| (pc.join("DriverStore").join(&f), f.file_name().unwrap_or_default().to_string_lossy().into_owned())).collect(),
            None => {
                let names = fs::read_dir(windows().join("INF")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().to_lowercase());
                names.filter(|n| n.starts_with("oem") && n.ends_with(".inf")).filter_map(|n| Some((kept_in(&n)?, n))).collect()
            }
        };
        let read = |(file, alias): (PathBuf, String)| {
            let folder = file.parent()?.to_owned();
            let driver = Driver::new(&folder.file_name()?.to_string_lossy(), &file.file_name()?.to_string_lossy(), inf::read(&file).ok()?);
            Some(Kept { driver, path: folder, alias })
        };
        files.into_iter().filter_map(read).collect()
    }

    /// What this PC is called, and what it calls itself.
    pub fn model(&self) -> (String, String) {
        #[cfg(feature = "dev")]
        if let Some(pc) = self.pretend() {
            return (pc.name, pc.model);
        }
        let bios = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("HARDWARE\\DESCRIPTION\\System\\BIOS");
        let text = |name: &str| bios.as_ref().ok().and_then(|k| k.get_value::<String, _>(name).ok()).map(|t| specs::known(&t).to_owned()).unwrap_or_default();
        called(text)
    }

    /// Hands one to Windows, which looks for the devices it's for. Returns the code and what it said.
    fn install(&self, inf: &Path, dir: &Path) -> io::Result<(u32, String)> {
        #[cfg(feature = "dev")]
        {
            let _ = dir;
            // A development build must never touch the drivers of the PC it's made on.
            let pc = self.0.as_ref().ok_or(io::Error::other("Not in a development build"))?;
            Pretend::install(pc, inf)
        }
        #[cfg(not(feature = "dev"))]
        {
            const LIMIT: Duration = Duration::from_secs(20 * 60);
            let out = dir.join("output.txt");
            let line = format!("\"{}\" /add-driver \"{}\" /install", windows().join("System32\\pnputil.exe").display(), inf.display());
            let (program, since) = (win::Program::start(&line, dir, Some(&out))?, std::time::Instant::now());
            let code = loop {
                if let Some(code) = program.wait(200) {
                    break code;
                }
                if since.elapsed() > LIMIT {
                    program.stop();
                    return Err(io::ErrorKind::TimedOut.into());
                }
            };
            Ok((code, String::from_utf8_lossy(&fs::read(&out).unwrap_or_default()).trim().to_owned()))
        }
    }

    /// Waits for what has shown up because of the last drivers.
    fn settle(&self) {
        if self.0.is_none() {
            devices::wait();
        }
    }
}

/// The name and the model of a PC, from what its BIOS says. Many makers put the name someone would
/// recognize somewhere else.
fn called(text: impl Fn(&str) -> String) -> (String, String) {
    let (mut maker, mut product) = (text("SystemManufacturer"), text("SystemProductName"));
    if product.is_empty() {
        // One that was put together by hand only has the name of its motherboard.
        (maker, product) = (text("BaseBoardManufacturer"), text("BaseBoardProduct"));
    }
    if product.is_empty() {
        return Default::default();
    }
    let model = format!("{maker}|{product}").to_lowercase();
    let version = text("SystemVersion");
    if maker.eq_ignore_ascii_case("lenovo") && version.len() > 3 {
        product = version;
    }
    (specs::maker_and_model(&maker, &product), model)
}

// ───────────────────────────────────────────────────────────── what's in a zip

/// The list at the end of each zip, so nobody has to open all the drivers in it to know what
/// they're for.
const LIST: &str = "drivers.txt";

/// What has to be in front of it. A later version of PM Installer may need another list.
const FIRST: &str = "PM Installer drivers 1";

fn write_list(all: &[Driver]) -> String {
    let mut text = format!("{FIRST}\n");
    let clean = |t: &str| t.replace(['\t', '\r', '\n'], " ");
    for d in all {
        let _ = writeln!(text, "D\t{}\t{}\t{}\t{}\t{}\t{}", clean(&d.folder), clean(&d.file), clean(&d.inf.class), clean(&d.inf.maker), clean(&d.inf.date), clean(&d.inf.version));
        for f in &d.inf.fits {
            let _ = writeln!(text, "F\t{}\t{}\t{}", clean(&f.id), f.from, f.until);
        }
    }
    text
}

fn read_list(text: &str) -> Option<Vec<Driver>> {
    let mut all: Vec<Driver> = Vec::new();
    let mut lines = text.lines();
    if lines.next()? != FIRST {
        return None;
    }
    for line in lines {
        match line.split('\t').collect::<Vec<_>>()[..] {
            ["D", folder, file, class, maker, date, version] => {
                // They become part of a path.
                if ![folder, file].into_iter().all(|n| files::stays_inside(n) && !n.contains(['\\', '/'])) {
                    return None;
                }
                all.push(Driver::new(folder, file, Inf { class: class.into(), maker: maker.into(), date: date.into(), version: version.into(), signed: true, ..Inf::default() }));
            }
            ["F", id, from, until] => all.last_mut()?.inf.fits.push(Fit { id: id.into(), from: from.parse().ok()?, until: until.parse().ok()? }),
            _ => return None,
        }
    }
    all.iter_mut().for_each(|d| d.inf.fits.sort());
    Some(all)
}

type Archive = ZipArchive<BufReader<File>>;

fn failed(e: ZipError) -> io::Error {
    match e {
        ZipError::Io(e) => e,
        e => io::Error::new(io::ErrorKind::InvalidData, e),
    }
}

fn open(zip: &Path) -> io::Result<(Archive, Vec<Driver>)> {
    let mut archive = ZipArchive::new(BufReader::new(files::lock(zip)?)).map_err(failed)?;
    let mut text = String::new();
    archive.by_name(LIST).map_err(failed)?.read_to_string(&mut text)?;
    let list = read_list(&text).ok_or(io::Error::from(io::ErrorKind::InvalidData))?;
    Ok((archive, list))
}

/// Saved drivers together with what they're for.
#[derive(Clone, Debug)]
pub struct Pack {
    pub saved: Saved,
    drivers: Vec<Driver>,
}

/// All that are on the drive. Those that can't be read are left out. The second part has the id of
/// each, with the reason.
pub fn packs(list: &[Saved], folders: &Folders) -> (Vec<Pack>, Vec<(String, Trouble)>) {
    let (mut all, mut bad) = (Vec::new(), Vec::new());
    for saved in list {
        match open(&saved.zip(folders)) {
            Ok((_, drivers)) => all.push(Pack { saved: saved.clone(), drivers }),
            Err(e) => bad.push((saved.id.clone(), Trouble::io(format!("The drivers of {} can't be read", saved.name), &e).path("File", &saved.zip(folders)))),
        }
    }
    (all, bad)
}

// ───────────────────────────────────────────────────────────── saving

/// Tells what's going on and how much is done. Gets false back when it should stop.
pub type Tell<'a> = &'a mut dyn FnMut(&str, f32) -> bool;

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "Stopped")
}

/// A folder of drivers on its way into a zip.
struct Going {
    driver: Driver,
    /// Each file, and what it's called in the driver's folder.
    files: Vec<(PathBuf, String)>,
}

/// The files of a driver in Windows' store. What Windows made out of them itself isn't needed.
fn contents(dir: &Path) -> io::Result<Vec<(PathBuf, String)>> {
    let all = files::list(dir)?.into_iter().filter(|f| f.extension().is_none_or(|e| !e.eq_ignore_ascii_case("pnf")));
    Ok(all.map(|f| (dir.join(&f), f.to_string_lossy().replace('\\', "/"))).collect())
}

/// How large a file may get on a flash drive that's formatted the usual way.
const MOST: u64 = u32::MAX as u64 - (1 << 24);

/// Puts drivers in a zip, with those from an older zip that aren't among them, and reads it all once
/// more, because the original may be gone soon. Returns the name of the zip and what's in it.
fn pack(dir: &Path, new: &[Going], old: Option<(Archive, Vec<Driver>)>, tell: Tell) -> io::Result<(Record, Vec<Driver>)> {
    fs::create_dir_all(dir)?;
    let part = dir.join("drivers.part");
    let result = (|| {
        let total = new.iter().flat_map(|g| &g.files).map(|(f, _)| fs::metadata(f).map_or(0, |m| m.len())).sum::<u64>().max(1);
        let mut out = ZipWriter::new(BufWriter::with_capacity(1 << 20, File::create(&part)?));
        // The quickest way to pack, since the laptop may be a weak one.
        let how = SimpleFileOptions::default().compression_level(Some(1));
        let (mut done, mut buf) = (0u64, vec![0u8; 1 << 18]);
        for one in new {
            for (file, name) in &one.files {
                let mut from = files::lock(file)?;
                out.start_file(format!("{}/{name}", one.driver.folder), how).map_err(failed)?;
                loop {
                    let n = from.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    out.write_all(&buf[..n])?;
                    done += n as u64;
                    if !tell("", done as f32 / total as f32 * 0.8) {
                        return Err(stopped());
                    }
                }
                if fs::metadata(&part)?.len() > MOST {
                    return Err(io::Error::from_raw_os_error(112));
                }
            }
        }
        let mut all: Vec<Driver> = new.iter().map(|g| g.driver.clone()).collect();
        if let Some((mut archive, drivers)) = old {
            for driver in drivers {
                copy_over(&mut archive, &driver, &mut out)?;
                all.push(driver);
            }
        }
        out.start_file(LIST, how).map_err(failed)?;
        out.write_all(write_list(&all).as_bytes())?;
        out.finish().map_err(failed)?.into_inner().map_err(|e| e.into_error())?.sync_all()?;

        let size = fs::metadata(&part)?.len().max(1);
        let mut read = 0;
        let (hash, _) = files::hash(files::lock(&part)?, None, &mut |n| {
            read += n;
            tell("", 0.8 + read as f32 / size as f32 * 0.1)
        })?;
        let (mut archive, list) = open(&part)?;
        if list != all.iter().map(|d| Driver { inf: Inf { files: BTreeSet::new(), signed: true, ..d.inf.clone() }, ..d.clone() }).collect::<Vec<_>>() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let count = archive.len();
        for i in 0..count {
            io::copy(&mut archive.by_index(i).map_err(failed)?, &mut io::sink())?;
            if !tell("", 0.9 + i as f32 / count as f32 * 0.1) {
                return Err(stopped());
            }
        }
        drop(archive);
        let name = format!("drivers-{}.zip", &hash[..8]);
        files::rename(&part, &dir.join(&name))?;
        Ok((Record { path: name, size, sha256: hash }, all))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&part);
        // Only if nothing else is in it.
        let _ = fs::remove_dir(dir);
    }
    result
}

/// Takes a driver from one zip to another as it is.
fn copy_over(from: &mut Archive, driver: &Driver, to: &mut ZipWriter<impl Write + Seek>) -> io::Result<()> {
    for i in inside(from, driver)? {
        to.raw_copy_file(from.by_index_raw(i).map_err(failed)?).map_err(failed)?;
    }
    Ok(())
}

/// The places of a driver's files in a zip.
fn inside(archive: &Archive, driver: &Driver) -> io::Result<Vec<usize>> {
    let start = format!("{}/", driver.folder);
    let mut all = Vec::new();
    for (i, name) in archive.file_names().enumerate() {
        if name.map_err(failed)?.starts_with(&start) {
            all.push(i);
        }
    }
    Ok(all)
}

/// Whether everything in a driver's folder can still be read.
fn whole(archive: &mut Archive, driver: &Driver) -> bool {
    let Ok(all) = inside(archive, driver) else { return false };
    !all.is_empty() && all.into_iter().all(|i| archive.by_index(i).is_ok_and(|mut f| io::copy(&mut f, &mut io::sink()).is_ok()))
}

/// What's worth keeping of this PC's drivers: the ones in use, and those for any device it has or
/// had. Of the same driver in several versions only the newest, unless an older one is in use.
fn worth(store: Vec<Kept>, all: &[Device], build: u32) -> Vec<Kept> {
    let used: HashSet<String> = all.iter().map(|d| d.inf.to_lowercase()).collect();
    let fits = |k: &Kept| all.iter().any(|d| k.driver.suits(d, build, false).is_some());
    let (mut mine, mut rest): (Vec<Kept>, Vec<Kept>) = store.into_iter().filter(|k| used.contains(&k.alias.to_lowercase()) || fits(k)).partition(|k| used.contains(&k.alias.to_lowercase()));
    rest.sort_by(|a, b| b.driver.age().cmp(&a.driver.age()));
    for one in rest {
        if !one.driver.covered(mine.iter().map(|k| &k.driver), all, build) {
            mine.push(one);
        }
    }
    mine
}

/// Copies this PC's drivers to the drive. What's there from the same model already stays, unless
/// there's something newer in its place now: two PCs with the same motherboard can have different
/// graphics cards.
pub fn save(here: &Here, list: &[Saved], folders: &Folders, tell: Tell) -> Result<Saved, Trouble> {
    const WHAT: &str = "Couldn't save the drivers";
    let (name, model) = here.model();
    let (all, build) = (here.devices(true), here.build());
    let kept = worth(here.store(), &all, build);
    let mut going = Vec::new();
    for k in kept {
        let files = contents(&k.path).map_err(|e| Trouble::io(WHAT, &e).path("Folder", &k.path))?;
        going.push(Going { driver: k.driver, files });
    }
    if going.is_empty() {
        return Err(Trouble::new("There's nothing to save", "All drivers on this PC came with Windows, so a fresh Windows brings them again.", ""));
    }
    let before = list.iter().find(|s| !model.is_empty() && s.model == model);
    let id = before.map_or_else(|| crate::book::new_id(&name, list.iter().map(|s| s.id.as_str())), |s| s.id.clone());
    // One that can't be read any more has nothing to give.
    let old = before.and_then(|s| open(&s.zip(folders)).ok()).map(|(mut archive, drivers)| {
        let more = drivers.into_iter().filter(|d| !going.iter().any(|g| g.driver.replaces(d))).collect::<Vec<_>>();
        let more = more.into_iter().filter(|d| whole(&mut archive, d)).collect();
        (archive, more)
    });
    let dir = folders.driver(&id);
    let (record, drivers) = pack(&dir, &going, old, tell).map_err(|e| Trouble::io(WHAT, &e).path("Folder", &dir))?;
    let name = if name.is_empty() { "Unknown PC".to_owned() } else { name };
    Ok(Saved { id, name, model, date: win::now().0, count: drivers.len(), files: vec![record] })
}

/// Adds drivers someone has downloaded: a zip with them in it, or the .inf of one that's unpacked.
pub fn add(file: &Path, list: &[Saved], folders: &Folders, tell: Tell) -> Result<Saved, Trouble> {
    const WHAT: &str = "Couldn't add the drivers";
    let zip = crate::zips::is_zip(file);
    let work = folders.work.join(format!("drivers-{}-add", std::process::id()));
    let result = (|| {
        let from = if zip {
            let _ = files::clear(&work);
            fs::create_dir_all(&work).map_err(|e| Trouble::io(WHAT, &e).path("Folder", &work))?;
            let got = crate::zips::unpack(file, &work, false, &|size| if win::free_space(&work) > size { Ok(()) } else { Err(Trouble::io(WHAT, &io::Error::from_raw_os_error(112))) }, &mut |_| tell("", 0.0));
            got.map_err(|e| Trouble::io(WHAT, &e).path("Zip", file)).and_then(|got| got.files.map_err(|t| t.path("Zip", file)))?;
            work.clone()
        } else {
            file.parent().unwrap_or(file).to_owned()
        };
        let going = gather(&from, zip).map_err(|e| Trouble::io(WHAT, &e).path("Folder", &from))?;
        let usable: Vec<Going> = match going {
            Ok(all) => all,
            Err((why, fix)) => return Err(Trouble::new("There's no driver to add in there", why, fix).path("File", file)),
        };
        let name = file.file_stem().map(|s| s.to_string_lossy().replace('_', " ")).unwrap_or_default();
        // The same one again takes the place of the old one.
        let id = list.iter().find(|s| s.model.is_empty() && s.name == name).map_or_else(|| crate::book::new_id(&name, list.iter().map(|s| s.id.as_str())), |s| s.id.clone());
        let dir = folders.driver(&id);
        let (record, drivers) = pack(&dir, &usable, None, tell).map_err(|e| Trouble::io(WHAT, &e).path("Folder", &dir))?;
        Ok(Saved { id, name, model: String::new(), date: win::now().0, count: drivers.len(), files: vec![record] })
    })();
    if zip {
        let _ = files::clear(&work);
    }
    result
}

/// Why nothing in a folder can be used, and what to do about it.
type Useless = (&'static str, &'static str);

/// The drivers in a folder, each with only the files that belong to it. Without `deep`, only those
/// right in it: it may be someone's whole Downloads folder.
fn gather(from: &Path, deep: bool) -> io::Result<Result<Vec<Going>, Useless>> {
    let near: Vec<PathBuf> = fs::read_dir(from)?.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().into()).collect();
    let infs = if deep { files::list(from)? } else { near };
    let infs: Vec<PathBuf> = infs.into_iter().filter(|f| f.extension().is_some_and(|e| e.eq_ignore_ascii_case("inf"))).collect();
    if infs.is_empty() {
        return Ok(Err(("It has no .inf file, which is what a driver starts with. It may hold a setup program instead.", "Look on the maker's site for a driver without a setup program, often called \"INF only\" or \"for IT administrators\". A setup program can be added under Apps.")));
    }
    let mut lists: HashMap<PathBuf, Vec<PathBuf>> = HashMap::new();
    let (mut all, mut seen, mut unsigned): (Vec<Going>, HashSet<String>, bool) = (Vec::new(), HashSet::new(), false);
    for file in infs {
        let bytes = fs::read(from.join(&file))?;
        let inf = inf::read(&from.join(&file))?;
        if inf.class.is_empty() || inf.fits.is_empty() {
            continue;
        }
        if !inf.signed {
            unsigned = true;
            continue;
        }
        let stem = file.file_stem().unwrap_or_default().to_string_lossy();
        let folder = format!("{}_{}", files::name(&stem, "driver"), &files::hex(&<sha2::Sha256 as sha2::Digest>::digest(&bytes))[..12]).to_lowercase();
        if !seen.insert(folder.clone()) {
            continue;
        }
        let dir = from.join(&file).parent().unwrap_or(from).to_owned();
        if !lists.contains_key(&dir) {
            lists.insert(dir.clone(), files::list(&dir)?);
        }
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let own = |f: &&PathBuf| f.as_os_str() == name.as_str() || f.file_name().is_some_and(|n| inf.owns(&n.to_string_lossy()));
        let files = lists[&dir].iter().filter(own).map(|f| (dir.join(f), f.to_string_lossy().replace('\\', "/"))).collect();
        all.push(Going { driver: Driver::new(&folder, &name, inf), files });
    }
    Ok(match all.is_empty() {
        false => Ok(all),
        true if unsigned => Err(("It isn't signed, and Windows only takes drivers that are.", "Get it from the maker of the PC or of the part.")),
        true => Err(("It isn't for 64-bit Windows 10 or 11.", "Download the one for this Windows, 64-bit (x64).")),
    })
}

/// Deletes what belonged to an entry that's gone, and zips that a newer one has taken the place of.
pub fn tidy(id: &str, list: &[Saved], folders: &Folders) {
    let dir = folders.driver(id);
    match list.iter().find(|s| s.id == id) {
        None => _ = files::clear(&dir),
        Some(saved) => {
            let extra = fs::read_dir(&dir).into_iter().flatten().flatten().filter(|e| !saved.files.iter().any(|r| e.file_name() == r.path.as_str()));
            extra.for_each(|e| _ = fs::remove_file(e.path()));
        }
    }
    // Only if nothing's left in it.
    let _ = fs::remove_dir(folders.root.join("drivers"));
}

// ───────────────────────────────────────────────────────────── putting back

/// Which saved drivers this PC could use now. Those from the same model all belong here. Of the
/// others, only the best one for each device that has none: what works is left alone.
fn choose<'a>(all: &[Device], store: &[Kept], packs: &'a [Pack], model: &str, tried: &HashSet<String>, build: u32) -> Vec<(usize, &'a Driver)> {
    let there = |d: &Driver| tried.contains(&d.folder) || d.covered(store.iter().map(|k| &k.driver), all, build);
    let every = || packs.iter().enumerate().flat_map(|(n, p)| p.drivers.iter().map(move |d| (n, d)));
    let own = |n: usize| !model.is_empty() && packs[n].saved.model == model;
    let mut picked: Vec<(usize, &Driver)> = every().filter(|(n, d)| own(*n) && all.iter().any(|one| d.suits(one, build, false).is_some()) && !there(d)).collect();
    for device in all.iter().filter(|d| d.fault().is_some_and(Fault::needs_driver)) {
        if picked.iter().any(|(_, d)| !d.extends() && d.suits(device, build, false).is_some()) {
            continue;
        }
        let best = every().filter(|(_, d)| !d.extends() && !there(d)).filter_map(|(n, d)| Some((d.suits(device, build, true)?, Reverse(d.age()), n, d))).min_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        picked.extend(best.map(|(_, _, n, d)| (n, d)));
    }
    picked.sort_by_key(|(_, d)| d.turn());
    picked
}

/// A device that doesn't work.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub device: Device,
    pub fault: Fault,
    /// There's a driver for it on the drive that wasn't tried yet.
    pub saved: bool,
}

/// How this PC is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub name: String,
    pub model: String,
    pub missing: Vec<Missing>,
    /// How many drivers from the drive it could use.
    pub back: usize,
    pub connected: bool,
    pub wifi: bool,
}

/// Only looks. `tried` are the drivers that were put back already.
pub fn look(here: &Here, packs: &[Pack], tried: &HashSet<String>) -> Found {
    let (name, model) = here.model();
    let (all, build, (connected, wifi)) = (here.devices(false), here.build(), here.network());
    let picked = if packs.is_empty() { Vec::new() } else { choose(&all, &here.store(), packs, &model, tried, build) };
    let mut missing: Vec<Missing> = Vec::new();
    for device in all {
        let Some(fault) = device.fault() else { continue };
        let saved = fault.needs_driver() && picked.iter().any(|(_, d)| !d.extends() && d.suits(&device, build, false).is_some());
        missing.push(Missing { saved, device, fault });
    }
    // Without a network nothing else can be looked for, so that comes first.
    missing.sort_by_cached_key(|m| (!matches!(m.device.glyph(), specs::Glyph::Network), m.device.glyph() != specs::Glyph::Graphics, m.device.name() == devices::UNKNOWN, m.device.name()));
    Found { name, model, missing, back: picked.len(), connected, wifi }
}

/// How it went.
#[derive(Debug, Default)]
pub struct Came {
    /// How many drivers Windows took.
    pub added: usize,
    pub restart: bool,
    /// What didn't work, by the name of the device.
    pub troubles: Vec<(String, Trouble)>,
    pub stopped: bool,
    /// The folders of the drivers that were tried.
    pub tried: HashSet<String>,
    /// The devices that Windows Update has nothing for.
    pub without: HashSet<String>,
}

/// Installs the saved drivers this PC can use. New devices can turn up after some of them, so it
/// looks again until there's nothing left to try.
pub fn put_back(here: &Here, packs: &[Pack], folders: &Folders, tell: Tell) -> Came {
    let (_, model) = here.model();
    let build = here.build();
    let mut came = Came::default();
    let mut archives: HashMap<usize, Archive> = HashMap::new();
    let mut done = 0;
    for _ in 0..5 {
        let all = here.devices(false);
        let picked = choose(&all, &here.store(), packs, &model, &came.tried, build);
        if picked.is_empty() {
            break;
        }
        let total = done + picked.len();
        for (n, driver) in picked {
            if !tell(&format!("Putting back {} of {total}", done + 1), done as f32 / total as f32) {
                came.stopped = true;
                return came;
            }
            done += 1;
            came.tried.insert(driver.folder.clone());
            let device = all.iter().find(|d| driver.suits(d, build, false).is_some());
            let name = device.map_or_else(|| driver.inf.maker.clone(), Device::name);
            match put_one(here, &packs[n], driver, &mut archives, n, folders) {
                Ok(code) => {
                    came.added += (code != 259) as usize;
                    came.restart |= matches!(code, 3010 | 1641);
                }
                Err(why) => came.troubles.push((name.clone(), Trouble { what: format!("The driver of {name} couldn't be put back"), ..why }.fact("Driver", format!("{} {}", driver.file, driver.inf.version)))),
            }
        }
        here.settle();
    }
    came
}

/// 259 is Windows' way to say that it has the same one or a better one.
fn put_one(here: &Here, pack: &Pack, driver: &Driver, archives: &mut HashMap<usize, Archive>, n: usize, folders: &Folders) -> Result<u32, Trouble> {
    const WHAT: &str = "A driver couldn't be put back";
    let zip = pack.saved.zip(folders);
    let dir = folders.work.join(format!("driver-{}-put", std::process::id()));
    let _ = files::clear(&dir);
    let result = (|| {
        let to = dir.join(&driver.folder);
        let unpacked = (|| {
            if let std::collections::hash_map::Entry::Vacant(place) = archives.entry(n) {
                place.insert(open(&zip)?.0);
            }
            let archive = archives.get_mut(&n).unwrap();
            for i in inside(archive, driver)? {
                let mut from = archive.by_index(i).map_err(failed)?;
                let path = from.name().map_err(failed)?.replace('/', "\\");
                let path = path.strip_prefix(&format!("{}\\", driver.folder)).filter(|p| files::stays_inside(p)).ok_or(io::ErrorKind::InvalidData)?.to_owned();
                fs::create_dir_all(to.join(&path).parent().unwrap_or(&to))?;
                io::copy(&mut from, &mut File::create(to.join(&path))?)?;
            }
            io::Result::Ok(())
        })();
        unpacked.map_err(|e| Trouble::io(WHAT, &e).path("Zip", &zip))?;
        let (code, said) = here.install(&to.join(&driver.file), &dir).map_err(|e| Trouble::io(WHAT, &e))?;
        match code {
            0 | 259 | 3010 | 1641 => Ok(code),
            _ => Err(Trouble::new(WHAT, "Windows didn't take it.", "Try Find online, or get the driver from the maker of the PC.").fact("Code", format!("{code} (0x{code:08X})")).fact("Windows says", said)),
        }
    })();
    let _ = files::clear(&dir);
    result
}

// ───────────────────────────────────────────────────────────── from the internet

/// Asks Windows Update for drivers for the devices with these numbers, and installs them one by
/// one. What it prints is for `heard`.
const ONLINE: &str = r##"
$want = @(IDS)
function Code($e) { while ($e.InnerException) { $e = $e.InnerException }; '0x{0:X8}' -f $e.HResult }
try {
    $session = New-Object -ComObject Microsoft.Update.Session
    $found = $session.CreateUpdateSearcher().Search("IsInstalled=0 and Type='Driver'")
} catch { "#lost|$(Code $_.Exception)"; exit 0 }
$all = @($found.Updates | Where-Object { $want -contains $_.DriverHardwareID })
"#found|$($all.Count)"
foreach ($one in $all) {
    $name = "$($one.DriverModel)" -replace '\|', ' '
    "#get|$($one.DriverHardwareID)|$name"
    # Terms are for a person to read.
    if (-not $one.EulaAccepted) { '#bad|terms'; continue }
    try {
        $list = New-Object -ComObject Microsoft.Update.UpdateColl
        [void]$list.Add($one)
        $load = $session.CreateUpdateDownloader()
        $load.Updates = $list
        $came = $load.Download()
        if ($came.ResultCode -notin 2, 3) { "#bad|$('0x{0:X8}' -f $came.GetUpdateResult(0).HResult)"; continue }
        $put = $session.CreateUpdateInstaller()
        $put.Updates = $list
        $put.ForceQuiet = $true
        $came = $put.Install()
        if ($came.ResultCode -notin 2, 3) { "#bad|$('0x{0:X8}' -f $came.GetUpdateResult(0).HResult)"; continue }
        "#done|$($came.RebootRequired)"
    } catch { "#bad|$(Code $_.Exception)" }
}
"#end"
"##;

/// What the script has printed.
#[derive(Debug, Default, PartialEq)]
struct Heard {
    /// How many there are, once that's known.
    total: Option<usize>,
    /// The number of the device, the name, and how it went, if that's known: whether the PC has to be
    /// restarted, or the code.
    all: Vec<(String, String, Option<Result<bool, String>>)>,
    /// Why there's no answer at all.
    lost: Option<String>,
    over: bool,
}

fn heard(text: &str) -> Heard {
    let mut heard = Heard::default();
    for line in text.lines().filter_map(|l| l.trim().strip_prefix('#')) {
        let mut parts = line.splitn(3, '|');
        let (what, first, second) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        match what {
            "found" => heard.total = first.parse().ok(),
            "get" => heard.all.push((first.to_uppercase(), second.to_owned(), None)),
            "done" => _ = heard.all.last_mut().map(|a| a.2 = Some(Ok(first == "True"))),
            "bad" => _ = heard.all.last_mut().map(|a| a.2 = Some(Err(first.to_owned()))),
            "lost" => heard.lost = Some(first.to_owned()),
            "end" => heard.over = true,
            _ => {}
        }
    }
    heard
}

/// What Windows Update's codes mean.
fn online_trouble(what: &str, code: &str) -> Trouble {
    let (why, fix) = match code.to_uppercase().trim_start_matches("0X") {
        "8024402C" | "80072EE7" | "80072EFD" | "80072EE2" | "80072F78" | "80072EFE" | "8024401C" | "80244022" | "80072F8F" | "80240438" => ("Windows Update can't be reached.", "Look at the internet connection and at the PC's date and time, then try again."),
        "80070422" | "8024002E" => ("Windows Update is turned off on this PC.", "Turn it on again, then try again."),
        "80240016" | "8024000B" | "8024001E" => ("Windows is busy with other updates.", "Wait until they're done, or restart the PC, and try again."),
        "80070070" | "80240006" => ("The disk is full.", "Free up some space and try again."),
        "TERMS" => ("It comes with terms that someone has to agree to first.", "Get it in Windows' settings, under Windows Update, Optional updates."),
        _ => ("Windows Update couldn't finish it.", "Restart the PC and try again. If it keeps happening, get the driver from the maker of the PC."),
    };
    let t = Trouble::new(what, why, fix);
    if code == "terms" { t } else { t.fact("Code", code) }
}

pub fn not_online() -> Trouble {
    Trouble::new("This PC isn't online", "Windows Update is on the internet.", "Connect it to Wi-Fi, a network cable, or an Android phone.")
}

/// Gets what's missing from Windows Update. It has no part in what works already.
pub fn online(here: &Here, work: &Path, stop: &AtomicBool, tell: &mut dyn FnMut(&str, Option<f32>)) -> Result<Came, Trouble> {
    const WHAT: &str = "Couldn't look for drivers";
    if !here.network().0 {
        return Err(not_online());
    }
    let mut came = Came::default();
    let mut asked: HashSet<String> = HashSet::new();
    // A new device can turn up once another one works.
    for _ in 0..3 {
        let wanted: Vec<Device> = here.devices(false).into_iter().filter(|d| d.fault().is_some_and(Fault::needs_driver) && !asked.contains(&d.id)).collect();
        if wanted.is_empty() {
            break;
        }
        asked.extend(wanted.iter().map(|d| d.id.clone()));
        tell("Asking Windows Update", None);
        let ids: BTreeSet<&str> = wanted.iter().flat_map(|d| d.ids.iter().map(String::as_str)).collect();
        let script = ONLINE.replace("IDS", &ids.iter().map(shell::quote).collect::<Vec<_>>().join(", "));
        let mut follow = |text: &str| {
            let now = heard(text);
            if let (Some(total), Some((_, name, _))) = (now.total, now.all.last()) {
                tell(&format!("Installing {name}"), Some((now.all.len() - 1) as f32 / total.max(1) as f32));
            }
        };
        let text = here.ask(&script, &wanted, work, stop, &mut follow).map_err(|e| Trouble::io(WHAT, &e))?;
        let now = heard(&text);
        if let Some(code) = now.lost {
            return Err(online_trouble(WHAT, &code));
        }
        for (id, name, how) in &now.all {
            match how {
                Some(Ok(restart)) => {
                    came.added += 1;
                    came.restart |= restart;
                }
                Some(Err(code)) => came.troubles.push((name.clone(), online_trouble(&format!("{name} couldn't be installed"), code).fact("Device", id))),
                None => {}
            }
        }
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            came.stopped = true;
            return Ok(came);
        }
        if !now.over {
            return Err(Trouble::new(WHAT, "Windows Update didn't answer as it should.", "Restart the PC and try again.").fact("Windows says", text));
        }
        came.without.extend(wanted.iter().filter(|d| !now.all.iter().any(|(id, ..)| d.ids.contains(id))).map(|d| d.id.clone()));
        if now.all.is_empty() {
            break;
        }
        here.settle();
    }
    Ok(came)
}

impl Here {
    /// Runs the script, and hands on what it prints.
    fn ask(&self, script: &str, wanted: &[Device], work: &Path, stop: &AtomicBool, follow: &mut dyn FnMut(&str)) -> io::Result<String> {
        #[cfg(feature = "dev")]
        {
            let _ = (script, work);
            let pc = self.0.as_ref().ok_or(io::Error::other("Not in a development build"))?;
            Ok(Pretend::ask(pc, wanted, stop, follow))
        }
        #[cfg(not(feature = "dev"))]
        {
            let _ = wanted;
            let out = shell::command(script, false, None, work, stop, &mut |news| {
                if let shell::News::Printed(text) = news {
                    follow(&text);
                }
            })?;
            Ok(out.text)
        }
    }
}

// ───────────────────────────────────────────────────────────── in plain words

impl Missing {
    /// `asked` says that Windows Update has nothing for it.
    pub fn trouble(&self, asked: bool) -> Trouble {
        let (name, maker, code) = (self.device.name(), self.device.maker(), self.device.problem);
        const LAST: &str = "Look for this PC's model on the site of its maker. If it isn't there either, look up the number below.";
        let (what, why, fix) = match self.fault {
            Fault::NoDriver | Fault::Basic if self.saved => (format!("{name} has no driver yet"), "There's one on the drive.", "Press Put back."),
            Fault::NoDriver | Fault::Basic if asked => (format!("There's no driver to find for {}", if name == devices::UNKNOWN { "this device" } else { &name }), "Neither the drive nor Windows Update has one.", LAST),
            Fault::NoDriver => (format!("{name} has no driver"), "It didn't come with Windows, and there's none on the drive.", "Press Find online."),
            Fault::Basic => (format!("{name} has no driver of its own"), "It runs on the one Windows has for every PC, so it's slow, and the brightness and the resolution may be stuck.", "Press Find online."),
            Fault::Driver if self.saved => (format!("The driver of {name} doesn't start"), "There's another one on the drive.", "Press Put back."),
            Fault::Driver if asked => (format!("The driver of {name} doesn't start"), "Windows Update has no other one.", LAST),
            Fault::Driver => (format!("The driver of {name} doesn't start"), "It's damaged, or it doesn't go with this Windows.", "Restart the PC. If that doesn't help, press Find online."),
            Fault::Restart => (format!("{name} needs a restart"), "Its driver is ready.", "Restart the PC."),
            Fault::Waiting => (format!("{name} waits for another device"), "It can't start before that one does.", "Get the others working first, then restart the PC."),
            Fault::Off if code == 29 => (format!("{name} is turned off"), "It's turned off in the BIOS.", "Turn it on there."),
            Fault::Off => (format!("{name} is turned off"), "Someone turned it off in Device Manager.", "Turn it on there: right-click it, then Enable device."),
            Fault::Broken if self.saved => (format!("{name} doesn't answer as it should"), "It may be the driver. There's another one on the drive.", "Press Put back."),
            Fault::Broken => (format!("{name} may be broken"), "It has a driver, but it doesn't answer as it should.", "Shut the PC down, take it off the power for a minute and start it again. If that and a driver from the maker don't help, it's most likely the part itself."),
        };
        Trouble::new(what, why, fix).fact("Maker", maker).fact("Number", self.device.number()).fact("Code in Device Manager", if code == 0 { String::new() } else { code.to_string() })
    }
}

// ───────────────────────────────────────────────────────────── a pretend PC

/// What's in `devices.toml` of a folder that stands in for a PC. Its drivers are in `DriverStore`.
#[cfg(feature = "dev")]
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pretend {
    pub name: String,
    pub model: String,
    pub connected: bool,
    pub wifi: bool,
    /// How many milliseconds each driver takes.
    pub slow: u64,
    /// The first part of the number of each device that Windows Update has a driver for, its name,
    /// and the code it fails with.
    pub online: Vec<[String; 3]>,
    #[serde(rename = "device")]
    pub devices: Vec<Device>,
    /// They were plugged in once.
    pub gone: Vec<Device>,
}

#[cfg(feature = "dev")]
impl Pretend {
    pub fn read(pc: &Path) -> Pretend {
        fs::read_to_string(pc.join("devices.toml")).ok().and_then(|t| toml::from_str(&t).ok()).unwrap_or_default()
    }

    pub fn write(&self, pc: &Path) -> io::Result<()> {
        fs::create_dir_all(pc)?;
        fs::write(pc.join("devices.toml"), toml::to_string(self).map_err(io::Error::other)?)
    }

    fn install(pc: &Path, file: &Path) -> io::Result<(u32, String)> {
        let mut now = Pretend::read(pc);
        std::thread::sleep(Duration::from_millis(now.slow));
        let inf = inf::read(file)?;
        let driver = Driver::new("", "", inf);
        if driver.inf.version.ends_with(".666") {
            return Ok((0xE000_0247, "Failed to add driver package".into()));
        }
        let from = file.parent().unwrap();
        for one in files::list(from)? {
            files::copy(&from.join(&one), &pc.join("DriverStore").join(from.file_name().unwrap()).join(&one), &mut |_| true)?;
        }
        let mut any = false;
        for device in now.devices.iter_mut().filter(|d| !driver.extends() && d.fault().is_some_and(Fault::needs_driver) && driver.suits(d, 19045, false).is_some()) {
            let named = device.name();
            (device.said, device.problem, device.service, device.inf) = (format!("{} {named}", driver.inf.maker), 0, String::new(), file.file_name().unwrap().to_string_lossy().into_owned());
            any = true;
        }
        if driver.inf.class == "Net" {
            (now.connected, now.wifi) = (true, true);
        }
        now.write(pc)?;
        Ok((if !any { 259 } else if driver.inf.class == "Display" { 3010 } else { 0 }, String::new()))
    }

    fn ask(pc: &Path, wanted: &[Device], stop: &AtomicBool, follow: &mut dyn FnMut(&str)) -> String {
        let mut now = Pretend::read(pc);
        std::thread::sleep(Duration::from_millis(now.slow));
        let has: Vec<(String, [String; 3])> = wanted.iter().filter_map(|d| Some((d.id.clone(), now.online.iter().find(|o| d.id.starts_with(&o[0]))?.clone()))).collect();
        let mut text = format!("#found|{}\n", has.len());
        for (id, [_, name, code]) in &has {
            let Some(device) = now.devices.iter_mut().find(|d| d.id == *id) else { continue };
            let _ = writeln!(text, "#get|{}|{name}", device.ids[0].to_lowercase());
            follow(&text);
            std::thread::sleep(Duration::from_millis(now.slow * 3));
            if stop.load(std::sync::atomic::Ordering::Relaxed) {
                return text;
            }
            if code.is_empty() {
                (device.said, device.problem, device.service, device.inf) = (name.clone(), 0, String::new(), "oem90.inf".into());
                text += "#done|False\n";
            } else {
                let _ = writeln!(text, "#bad|{code}");
            }
        }
        let _ = now.write(pc);
        text + "#end"
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::devices::tests::bare;

    const WIFI: [&str; 3] = ["PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086", "PCI\\VEN_8086&DEV_A0F0", "PCI\\VEN_8086&DEV_A0F0&CC_0280"];
    const GRAPHICS: [&str; 3] = ["PCI\\VEN_1002&DEV_164C&SUBSYS_380117AA", "PCI\\VEN_1002&DEV_164C", "PCI\\VEN_1002&DEV_164C&CC_0300"];
    const SOUND: [&str; 2] = ["HDAUDIO\\FUNC_01&VEN_10EC&DEV_0257&SUBSYS_17AA3801", "HDAUDIO\\FUNC_01&VEN_10EC&DEV_0257"];

    fn device(ids: &[&str]) -> Device {
        bare(ids[0], ids, "")
    }

    /// Puts a driver in the store of a pretend PC.
    fn install(pc: &Path, folder: &str, class: &str, (maker, date, version): (&str, &str, &str), ids: &[&str]) {
        let dir = pc.join("DriverStore").join(folder);
        fs::create_dir_all(dir.join("sub")).unwrap();
        let name = folder.split('_').next().unwrap();
        fs::write(dir.join(format!("{name}.inf")), inf::sample(class, maker, date, version, ids)).unwrap();
        fs::write(dir.join(format!("{name}.PNF")), "made by Windows").unwrap();
        fs::write(dir.join("dummy.cat"), "signature").unwrap();
        fs::write(dir.join("sub\\dummy.sys"), format!("{folder} {}", "x".repeat(50_000))).unwrap();
    }

    fn place(name: &str) -> (PathBuf, Folders) {
        let base = std::env::temp_dir().join(format!("pm installer drivers {name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let folders = Folders { root: base.join("drive"), work: base.join("work") };
        fs::create_dir_all(&folders.root).unwrap();
        (base, folders)
    }

    fn pc(at: PathBuf, name: &str, devices: Vec<Device>) -> Here {
        Pretend { name: name.into(), model: name.to_lowercase(), connected: true, devices, ..Pretend::default() }.write(&at).unwrap();
        Here(Some(at))
    }

    /// A fresh Windows on the same PC: no drivers but its own.
    fn wipe(here: &Here) {
        let pc = here.0.as_ref().unwrap();
        let mut now = Pretend::read(pc);
        now.devices.iter_mut().for_each(|d| (d.problem, d.inf) = (28, String::new()));
        now.write(pc).unwrap();
        fs::remove_dir_all(pc.join("DriverStore")).unwrap();
    }

    fn working(here: &Here) -> Vec<bool> {
        here.devices(false).iter().map(|d| d.fault().is_none()).collect()
    }

    fn quiet() -> impl FnMut(&str, f32) -> bool {
        |_, _| true
    }

    #[test]
    fn a_wiped_pc_gets_its_own_drivers_back() {
        let (base, folders) = place("back");
        let here = pc(base.join("pc"), "Maker Model 1", vec![device(&WIFI), device(&GRAPHICS), device(&SOUND)]);
        let store = here.0.clone().unwrap();
        install(&store, "netwtw_amd64_01", "Net", ("Intel", "3/7/2024", "23.40.0.4"), &[WIFI[1]]);
        install(&store, "u0_amd64_02", "Display", ("AMD", "1/2/2024", "31.0.1.2"), &[GRAPHICS[1]]);
        install(&store, "u0_amd64_03", "Display", ("AMD", "1/2/2023", "30.0.1.2"), &[GRAPHICS[1]]);
        install(&store, "hda_amd64_04", "Media", ("Realtek", "5/5/2023", "6.0.9.1"), &[SOUND[1]]);
        install(&store, "print_amd64_05", "Printer", ("Other", "5/5/2023", "1.0.0.0"), &["USBPRINT\\SOMETHING"]);

        let saved = save(&here, &[], &folders, &mut quiet()).unwrap();
        assert_eq!((saved.name.as_str(), saved.count, saved.files.len()), ("Maker Model 1", 3, 1), "not the older one of two, and nothing for what this PC doesn't have");
        assert!(folders.driver(&saved.id).join(&saved.files[0].path).exists());

        let list = vec![saved.clone()];
        let (packs, bad) = packs(&list, &folders);
        assert!(bad.is_empty() && look(&here, &packs, &HashSet::new()).back == 0, "it has all of them");
        wipe(&here);
        let found = look(&here, &packs, &HashSet::new());
        assert_eq!((found.back, found.missing.iter().map(|m| (m.device.name(), m.saved)).collect::<Vec<_>>()), (3, vec![("Wi-Fi adapter".into(), true), ("Graphics".into(), true), ("Sound".into(), true)]));
        let mut said = Vec::new();
        let came = put_back(&here, &packs, &folders, &mut |s, _| {
            said.push(s.to_owned());
            true
        });
        assert_eq!((came.added, came.restart, came.troubles.len(), came.stopped, working(&here)), (3, true, 0, false, vec![true; 3]));
        assert_eq!(said, ["Putting back 1 of 3", "Putting back 2 of 3", "Putting back 3 of 3"]);
        assert_eq!(fs::read(store.join("DriverStore\\netwtw_amd64_01\\sub\\dummy.sys")).unwrap().len(), 50_016, "every file, in its own folder");
        assert!(!store.join("DriverStore\\netwtw_amd64_01\\netwtw.PNF").exists() && !folders.work.join(format!("driver-{}-put", std::process::id())).exists());
        assert_eq!(look(&here, &packs, &HashSet::new()), Found { name: "Maker Model 1".into(), model: "maker model 1".into(), connected: true, wifi: true, ..Found::default() });

        // Saving once more after a wipe, with only one driver there, loses nothing.
        wipe(&here);
        install(&store, "netwtw_amd64_09", "Net", ("Intel", "8/8/2025", "23.90.0.1"), &[WIFI[1]]);
        let again = save(&here, &list, &folders, &mut quiet()).unwrap();
        let after = super::packs(std::slice::from_ref(&again), &folders).0;
        assert_eq!((again.id == saved.id, again.count, after[0].drivers.iter().map(|d| d.folder.as_str()).collect::<Vec<_>>()), (true, 3, vec!["netwtw_amd64_09", "u0_amd64_02", "hda_amd64_04"]));
        tidy(&again.id, std::slice::from_ref(&again), &folders);
        assert_eq!(files::list(&folders.driver(&again.id)).unwrap(), [PathBuf::from(&again.files[0].path)]);
        wipe(&here);
        assert_eq!(put_back(&here, &after, &folders, &mut quiet()).added, 3);
        assert_eq!(working(&here), [true; 3]);
        // Another PC with the same motherboard, and a card that the newer driver isn't for.
        wipe(&here);
        install(&store, "u0_amd64_07", "Display", ("AMD", "1/2/2026", "32.0.1.2"), &["PCI\\VEN_1002&DEV_7480"]);
        let mut other = Pretend::read(&store);
        other.devices = vec![device(&["PCI\\VEN_1002&DEV_7480"])];
        other.write(&store).unwrap();
        let both = save(&here, std::slice::from_ref(&again), &folders, &mut quiet()).unwrap();
        assert_eq!((both.id == saved.id, both.count), (true, 4), "the first one's graphics driver is still there");
        tidy(&again.id, &[], &folders);
        assert!(!folders.root.join("drivers").exists());
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn any_mix_of_parts_finds_what_fits() {
        let (base, folders) = place("mix");
        // Two laptops with a Wi-Fi card that's in the third as well, which nobody saved.
        let (one, two) = (pc(base.join("one"), "One", vec![device(&WIFI)]), pc(base.join("two"), "Two", vec![device(&WIFI[1..]), device(&SOUND)]));
        install(one.0.as_ref().unwrap(), "exact_amd64_01", "Net", ("Intel", "1/1/2022", "1.0"), &[WIFI[0]]);
        install(two.0.as_ref().unwrap(), "newer_amd64_02", "Net", ("Intel", "1/1/2024", "3.0"), &[WIFI[1]]);
        install(two.0.as_ref().unwrap(), "extra_amd64_03", "Extension", ("Intel", "1/1/2024", "3.0"), &[WIFI[1], GRAPHICS[1]]);
        install(two.0.as_ref().unwrap(), "hda_amd64_04", "Media", ("Realtek", "1/1/2024", "6.0"), &[SOUND[1]]);
        // What only fits a whole kind of device is no reason to put it on another PC.
        install(two.0.as_ref().unwrap(), "any_amd64_05", "Net", ("Other", "1/1/2025", "9.0"), &["PCI\\CC_0280", WIFI[1]]);
        let mut list = Vec::new();
        for here in [&one, &two] {
            list.push(save(here, &list, &folders, &mut quiet()).unwrap());
        }
        let (packs, _) = packs(&list, &folders);

        let unlike = |sound: &str| Device { inf: "hdaudio.inf".into(), problem: 0, said: sound.into(), ..device(&SOUND) };
        let nobodys = [device(&["PCI\\VEN_ABCD&DEV_1234", "PCI\\VEN_ABCD&DEV_1234&CC_FF00", "PCI\\CC_0280"])];
        let third = pc(base.join("three"), "Three", vec![device(&WIFI), device(&GRAPHICS), unlike("High Definition Audio Device"), nobodys[0].clone()]);
        let found = look(&third, &packs, &HashSet::new());
        let seen: Vec<_> = found.missing.iter().map(|m| (m.device.name(), m.saved)).collect();
        assert_eq!((found.back, seen), (1, vec![("Wi-Fi adapter".into(), true), ("Graphics".into(), false), ("Unknown device".into(), false)]), "sound works, so nobody touches it");
        let came = put_back(&third, &packs, &folders, &mut quiet());
        assert_eq!((came.added, working(&third)), (1, vec![true, false, true, false]));
        let store = files::list(&third.0.as_ref().unwrap().join("DriverStore")).unwrap();
        assert!(store.iter().all(|f| f.starts_with("exact_amd64_01")), "the most exact one, even if it's older: {store:?}");

        // When Windows doesn't take that one, the next best gets its turn.
        let picky = pc(base.join("four"), "Four", vec![device(&WIFI)]);
        let tried = HashSet::from(["exact_amd64_01".to_owned()]);
        let next = choose(&picky.devices(false), &[], &packs, "four", &tried, 19045);
        assert_eq!(next.iter().map(|(_, d)| d.folder.as_str()).collect::<Vec<_>>(), ["any_amd64_05"]);
        // Two of the same model are both looked through, whatever their names say.
        assert!(choose(&picky.devices(false), &[], &packs, "", &HashSet::new(), 19045).len() == 1, "a PC without a name isn't the same as others without one");
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn what_fails_does_not_stop_the_rest() {
        let (base, folders) = place("fails");
        let here = pc(base.join("pc"), "Model", vec![device(&WIFI), device(&SOUND)]);
        let store = here.0.clone().unwrap();
        install(&store, "bad_amd64_01", "Net", ("Intel", "1/1/2024", "1.666"), &[WIFI[1]]);
        install(&store, "hda_amd64_02", "Media", ("Realtek", "1/1/2024", "6.0"), &[SOUND[1]]);
        let mut calls = 0;
        let stopped = save(&here, &[], &folders, &mut |_, _| {
            calls += 1;
            calls < 2
        });
        assert!(stopped.is_err() && files::list(&folders.root).unwrap().is_empty(), "nothing's left of one that was cancelled");
        let saved = save(&here, &[], &folders, &mut quiet()).unwrap();
        wipe(&here);
        let list = [saved.clone()];
        let (all, _) = packs(&list, &folders);
        assert!(put_back(&here, &all, &folders, &mut |_, _| false).stopped);
        let came = put_back(&here, &all, &folders, &mut quiet());
        assert_eq!((came.added, came.troubles.len(), working(&here)), (1, 1, vec![false, true]));
        let why = &came.troubles[0].1;
        assert!(why.what == "The driver of Wi-Fi adapter couldn't be put back" && why.detail.contains("Failed to add driver package") && why.detail.contains("bad.inf 1.666"), "{why:?}");
        assert_eq!(look(&here, &all, &came.tried).back, 0, "it isn't offered twice");

        // A zip that was damaged on the drive says so, and saving again puts it right.
        let zip = folders.driver(&saved.id).join(&saved.files[0].path);
        fs::write(&zip, "half a zip").unwrap();
        let (none, bad) = packs(&list, &folders);
        assert!(none.is_empty() && bad[0].0 == saved.id && bad[0].1.what == "The drivers of Model can't be read");
        assert_eq!(save(&here, &list, &folders, &mut quiet()).unwrap().count, 1);
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn takes_drivers_someone_downloaded() {
        let (base, folders) = place("added");
        let text = inf::sample("Net", "Realtek", "2/2/2025", "10.1", &["PCI\\VEN_10EC&DEV_8168"]);
        let zip = base.join("downloads\\Realtek_LAN.zip");
        crate::zips::tests::make(&zip, &[("Win10/rt.inf", text.as_bytes()), ("Win10/dummy.cat", b"signature"), ("Win10/x64/dummy.sys", b"driver"), ("Setup.exe", b"MZ")]);
        let saved = add(&zip, &[], &folders, &mut quiet()).unwrap();
        assert_eq!((saved.name.as_str(), saved.model.as_str(), saved.count), ("Realtek LAN", "", 1));
        let zipped = folders.driver(&saved.id).join(&saved.files[0].path);
        let (archive, drivers) = open(&zipped).unwrap();
        let names: Vec<String> = archive.file_names().map(|n| n.unwrap().replace(&drivers[0].folder, "*")).collect();
        assert_eq!(names, ["*/dummy.cat", "*/rt.inf", "*/x64/dummy.sys", LIST], "only what belongs to it");
        drop(archive);
        // It serves any PC with that part.
        let here = pc(base.join("pc"), "Any", vec![device(&["PCI\\VEN_10EC&DEV_8168&SUBSYS_1", "PCI\\VEN_10EC&DEV_8168", "PCI\\VEN_10EC&DEV_8168&CC_0200"])]);
        let list = vec![saved.clone()];
        assert_eq!(put_back(&here, &packs(&list, &folders).0, &folders, &mut quiet()).added, 1);
        assert_eq!(add(&zip, &list, &folders, &mut quiet()).unwrap().id, saved.id, "the same one again takes its own place");

        // One that's unpacked, in a folder with other things.
        let dir = base.join("downloads\\loose");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("rt.inf"), &text).unwrap();
        for name in ["dummy.sys", "holiday.jpg"] {
            fs::write(dir.join(name), "x").unwrap();
        }
        let loose = add(&dir.join("rt.inf"), &list, &folders, &mut quiet()).unwrap();
        assert_eq!((loose.id.as_str(), open(&folders.driver(&loose.id).join(&loose.files[0].path)).unwrap().0.len()), ("rt", 3));

        // What can't be used says why.
        let why = |name: &str, text: &str| {
            let zip = base.join(format!("downloads\\{name}.zip"));
            crate::zips::tests::make(&zip, &[(name, text.as_bytes())]);
            add(&zip, &[], &folders, &mut quiet()).unwrap_err().why
        };
        assert!(why("Setup.exe", "MZ").starts_with("It has no .inf file"));
        assert!(why("a.inf", &text.replace("CatalogFile", "; CatalogFile")).starts_with("It isn't signed"));
        assert!(why("b.inf", &text.replace("NTamd64", "NTarm64")).starts_with("It isn't for 64-bit"));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn gets_the_rest_from_windows_update() {
        let (base, folders) = place("online");
        let here = pc(base.join("pc"), "Model", vec![device(&WIFI), device(&SOUND), device(&GRAPHICS)]);
        let at = here.0.clone().unwrap();
        let change = |f: &dyn Fn(&mut Pretend)| {
            let mut now = Pretend::read(&at);
            f(&mut now);
            now.write(&at).unwrap();
        };
        let go = || online(&here, &folders.work, &AtomicBool::new(false), &mut |_, _| {});
        change(&|p| p.connected = false);
        assert_eq!(go().unwrap_err(), not_online());
        change(&|p| {
            p.connected = true;
            p.online = vec![["PCI\\VEN_8086".into(), "Intel Wi-Fi 6 AX201".into(), "".into()], ["HDAUDIO".into(), "Realtek Audio".into(), "0x80240016".into()]];
        });
        let came = go().unwrap();
        assert_eq!((came.added, came.troubles.len(), working(&here)), (1, 1, vec![true, false, false]));
        assert!(came.troubles[0].1.what == "Realtek Audio couldn't be installed" && came.troubles[0].1.why.contains("busy"));
        assert_eq!(came.without, HashSet::from([device(&GRAPHICS).id]));
        fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn follows_what_the_script_prints() {
        assert_eq!(heard("#lost|0x80072EE7").lost.as_deref(), Some("0x80072EE7"));
        let now = heard("Some warning\n#found|2\n#get|pci\\ven_8086&dev_a0f0|Intel | Wi-Fi\n#done|True\n#get|usb\\vid_1&pid_2|Camera\n#bad|0x80240016\n#end\n");
        assert_eq!((now.total, now.over, now.all), (Some(2), true, vec![("PCI\\VEN_8086&DEV_A0F0".into(), "Intel | Wi-Fi".into(), Some(Ok(true))), ("USB\\VID_1&PID_2".into(), "Camera".into(), Some(Err("0x80240016".into())))]));
        assert!(!heard("#found|1\n#get|a|b").over);
        assert!(online_trouble("X", "0x80072ee7").why.contains("reached") && online_trouble("X", "terms").detail.is_empty());
    }

    #[test]
    fn a_name_someone_would_recognize() {
        let with = |all: &[(&str, &str)]| called(|name| all.iter().find(|(n, _)| *n == name).map_or(String::new(), |(_, v)| (*v).to_owned()));
        assert_eq!(with(&[("SystemManufacturer", "Dell Inc."), ("SystemProductName", "Latitude 5420")]), ("Dell Latitude 5420".into(), "dell inc.|latitude 5420".into()));
        assert_eq!(with(&[("SystemManufacturer", "LENOVO"), ("SystemProductName", "82H8"), ("SystemVersion", "IdeaPad 3 15ITL6")]), ("LENOVO IdeaPad 3 15ITL6".into(), "lenovo|82h8".into()));
        assert_eq!(with(&[("BaseBoardManufacturer", "ASRock"), ("BaseBoardProduct", "B450M Pro4")]), ("ASRock B450M Pro4".into(), "asrock|b450m pro4".into()));
        assert_eq!(with(&[]), Default::default());
    }

    #[test]
    fn says_plainly_what_a_device_needs() {
        let with = |problem: u32, saved: bool| Missing { device: Device { problem, ..device(&WIFI) }, fault: Device { problem, ..device(&WIFI) }.fault().unwrap(), saved };
        let what = |problem: u32, saved: bool, asked: bool| with(problem, saved).trouble(asked).what;
        assert_eq!(what(28, true, false), "Wi-Fi adapter has no driver yet");
        assert_eq!(what(28, false, false), "Wi-Fi adapter has no driver");
        assert_eq!(what(28, false, true), "There's no driver to find for Wi-Fi adapter");
        assert_eq!(what(43, false, true), "Wi-Fi adapter may be broken");
        assert_eq!(what(22, false, false), "Wi-Fi adapter is turned off");
        assert_eq!(what(51, false, true), "Wi-Fi adapter waits for another device");
        assert_eq!(with(28, false).trouble(false).detail, "Maker: Intel\nNumber: PCI\\VEN_8086&DEV_A0F0&SUBSYS_00748086\nCode in Device Manager: 28");
    }

    /// Only reads. Every driver that's in use here has to be among those worth keeping, and a zip of
    /// real ones has to give back exactly what went in.
    #[test]
    fn keeps_the_real_drivers_of_this_pc() {
        let here = Here(None);
        assert!(here.install(Path::new("x.inf"), Path::new(".")).is_err(), "a development build leaves this PC alone");
        let since = std::time::Instant::now();
        let (store, now, ever, build) = (here.store(), here.devices(false), here.devices(true), here.build());
        println!("{} drivers and {} devices read in {:?}", store.len(), now.len(), since.elapsed());
        let size = |all: &[Kept]| all.iter().flat_map(|k| contents(&k.path).unwrap()).map(|(f, _)| fs::metadata(f).unwrap().len()).sum::<u64>() >> 20;
        println!("{:?}: {} MB in all", here.model(), size(&store));
        let kept = worth(here.store(), &now, build);
        println!("{} worth keeping for what's there, {} MB", kept.len(), size(&kept));
        let kept = worth(store, &ever, build);
        println!("{} with what was there once, {} MB", kept.len(), size(&kept));
        for device in now.iter().filter(|d| d.inf.starts_with("oem")) {
            let its = kept.iter().find(|k| k.alias.eq_ignore_ascii_case(&device.inf));
            assert!(its.is_some_and(|k| k.driver.suits(device, build, false).is_some()), "{} runs on {}", device.said, device.inf);
        }
        let (base, _) = place("real");
        let mut small: Vec<Going> = kept.into_iter().map(|k| Going { files: contents(&k.path).unwrap(), driver: k.driver }).collect();
        let weight = |g: &Going| g.files.iter().map(|(f, _)| fs::metadata(f).unwrap().len()).sum::<u64>();
        small.sort_by_cached_key(weight);
        small.truncate(12);
        let (record, drivers) = pack(&base, &small, None, &mut quiet()).unwrap();
        let (mut archive, list) = open(&base.join(&record.path)).unwrap();
        println!("{} of them: {} KB, zipped {} KB", drivers.len(), small.iter().map(weight).sum::<u64>() >> 10, record.size >> 10);
        assert!(list.len() == small.len() && list.iter().zip(&small).all(|(l, g)| l.inf.fits == g.driver.inf.fits && !l.inf.maker.is_empty()));
        for one in &small {
            assert!(one.files.iter().any(|(_, n)| n.eq_ignore_ascii_case(&one.driver.file)));
            for (file, name) in &one.files {
                let mut back = Vec::new();
                archive.by_name(&format!("{}/{name}", one.driver.folder)).unwrap().read_to_end(&mut back).unwrap();
                assert!(back == fs::read(file).unwrap(), "{name}");
            }
        }
        drop(archive);
        fs::remove_dir_all(&base).unwrap();
    }

    /// Packs everything that would be saved of this PC, to see how long it takes and that Windows lets
    /// go of every file. Only reads, but writes a zip of a few GB to the temp folder and deletes it.
    #[test]
    #[ignore = "takes a while and a few GB"]
    fn saves_the_whole_pc() {
        let here = Here(None);
        let (base, _) = place("whole");
        let kept = worth(here.store(), &here.devices(true), here.build());
        let going: Vec<Going> = kept.into_iter().map(|k| Going { files: contents(&k.path).unwrap(), driver: k.driver }).collect();
        let bare: Vec<&str> = going.iter().filter(|g| !g.files.iter().any(|(_, n)| n.to_lowercase().ends_with(".cat"))).map(|g| g.driver.folder.as_str()).collect();
        println!("{} drivers, without a signature beside them: {bare:?}", going.len());
        let since = std::time::Instant::now();
        let (record, _) = pack(&base, &going, None, &mut quiet()).unwrap();
        println!("{} MB in {:?}", record.size >> 20, since.elapsed());
        let (since, zip) = (std::time::Instant::now(), base.join(&record.path));
        let (mut archive, list) = open(&zip).unwrap();
        let big = list.iter().max_by_key(|d| inside(&archive, d).unwrap().len()).unwrap();
        assert!(whole(&mut archive, big));
        println!("the largest one, {}, unpacked in {:?}", big.folder, since.elapsed());
        drop(archive);
        fs::remove_dir_all(&base).unwrap();
    }
}
