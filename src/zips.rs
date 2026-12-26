//! Apps that come in a zip. A zip is read once, from front to back: each block is hashed and
//! unpacked in the same go, so a slow flash drive never has to give it twice.

use crate::{files, icons, installer, installer::Kind, trouble::Trouble, win};
use egui::ColorImage;
use sha2::{Digest, Sha256};
use std::{
    cell::Cell,
    cmp::Reverse,
    collections::HashSet,
    fs::{self, File},
    io::{self, BufWriter, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    rc::Rc,
};
use zip::{CompressionMethod, ZipArchive, result::ZipError};

/// What can be run, in a zip or beside one.
const RUNS: [&str; 8] = ["exe", "msi", "msix", "appx", "msixbundle", "appxbundle", "bat", "cmd"];

/// One file in a zip.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// With backslashes, and never outside the folder it's unpacked to.
    pub path: String,
    pub size: u64,
}

impl Entry {
    /// Its folder, if it's in one, and its name.
    pub fn parts(&self) -> (&str, &str) {
        self.path.rsplit_once('\\').unwrap_or(("", &self.path))
    }
}

pub fn runs(path: &str) -> bool {
    path.rsplit_once('.').is_some_and(|(_, ext)| RUNS.iter().any(|r| ext.eq_ignore_ascii_case(r)))
}

pub fn is_zip(file: &Path) -> bool {
    file.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))
}

// ───────────────────────────────────────────────────────────── reading

/// Hands the zip's bytes to the unpacker. Everything ahead is read in large blocks and hashed on
/// the way. Before `going` is set, only the list at the end is being looked at.
struct Reader<'a> {
    file: File,
    len: u64,
    at: u64,
    block: Vec<u8>,
    block_at: u64,
    going: Rc<Cell<bool>>,
    sha: Sha256,
    hashed: u64,
    step: &'a mut dyn FnMut(u64) -> bool,
}

impl<'a> Reader<'a> {
    const LARGE: u64 = 1 << 20;
    const SMALL: u64 = 1 << 16;

    fn open(zip: &Path, going: Rc<Cell<bool>>, step: &'a mut dyn FnMut(u64) -> bool) -> io::Result<Reader<'a>> {
        let file = files::lock(zip)?;
        let len = file.metadata()?.len();
        Ok(Reader { file, len, at: 0, block: Vec::new(), block_at: 0, going, sha: Sha256::new(), hashed: 0, step })
    }

    fn fill(&mut self, at: u64, most: u64) -> io::Result<()> {
        self.file.seek(SeekFrom::Start(at))?;
        self.block.clear();
        self.block_at = at;
        (&mut self.file).take(most).read_to_end(&mut self.block)?;
        if self.block.is_empty() { Err(io::ErrorKind::UnexpectedEof.into()) } else { Ok(()) }
    }

    /// The next block nobody has read yet.
    fn ahead(&mut self) -> io::Result<()> {
        self.fill(self.hashed, Self::LARGE)?;
        self.sha.update(&self.block);
        self.hashed += self.block.len() as u64;
        // Not "Interrupted", which readers take as a reason to try again.
        if (self.step)(self.block.len() as u64) { Ok(()) } else { Err(io::Error::other("Stopped")) }
    }

    /// Reads whatever is left and returns the hash and size of the whole file.
    fn finish(mut self) -> io::Result<(String, u64)> {
        while self.hashed < self.len {
            self.ahead()?;
        }
        Ok((files::hex(&self.sha.finalize()), self.hashed))
    }
}

impl Read for Reader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.at >= self.len || buf.is_empty() {
            return Ok(0);
        }
        if self.at < self.block_at || self.at >= self.block_at + self.block.len() as u64 {
            if !self.going.get() {
                self.fill(self.at, Self::SMALL)?;
            } else if self.at < self.hashed {
                self.fill(self.at, Self::SMALL.min(self.hashed - self.at))?;
            } else {
                while self.at >= self.hashed {
                    self.ahead()?;
                }
            }
        }
        let from = &self.block[(self.at - self.block_at) as usize..];
        let n = from.len().min(buf.len());
        buf[..n].copy_from_slice(&from[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl Seek for Reader<'_> {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let at = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(by) => self.len.checked_add_signed(by),
            SeekFrom::Current(by) => self.at.checked_add_signed(by),
        };
        self.at = at.ok_or(io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

// ───────────────────────────────────────────────────────────── what's inside

const CANT: &str = "That zip can't be used";

fn damaged(e: ZipError) -> Trouble {
    match e {
        ZipError::Io(e) if e.raw_os_error().is_some() => Trouble::io("Couldn't read the zip", &e),
        e => Trouble::new("The zip is damaged", "Its contents don't add up. The download was probably cut short.", "Download it again and replace this one.").fact("Problem", e),
    }
}

/// Everything in it, with its place in the zip and whether it's a folder. Fails for a zip that
/// couldn't be unpacked fully.
fn contents<R: Read + Seek>(zip: &ZipArchive<R>) -> Result<Vec<(usize, Entry, bool)>, Trouble> {
    let list = zip.metadata();
    let mut seen = HashSet::new();
    let mut all = Vec::new();
    for i in 0..list.len() {
        let entry = list.entry(i).map_err(damaged)?;
        let name = entry.name().map_err(damaged)?;
        // What a Mac adds to every zip it makes.
        if name.starts_with("__MACOSX/") || name.ends_with(".DS_Store") {
            continue;
        }
        if entry.encrypted() {
            return Err(Trouble::new(CANT, "It has a password, so nothing can be unpacked on the customer's PC.", "Unpack it yourself, then add the installer inside, or zip it again without a password."));
        }
        if !matches!(entry.compression(), CompressionMethod::Stored | CompressionMethod::Deflated | CompressionMethod::Deflate64) {
            return Err(Trouble::new(CANT, "It's packed in a way that Windows can't open either.", "Unpack it with 7-Zip, then zip it again in Windows: right-click it, Send to, Compressed folder.").fact("Method", format!("{:?}", entry.compression())));
        }
        // The same path, or it held a drive letter or a way out of its folder.
        let plain = name.split(['/', '\\']).filter(|p| !p.is_empty() && *p != ".").collect::<Vec<_>>().join("\\");
        let path = entry.enclosed_name().map(|p| p.to_string_lossy().into_owned()).filter(|p| *p == plain && files::stays_inside(p));
        let Some(path) = path.filter(|p| seen.insert(p.to_lowercase())) else {
            return Err(Trouble::new(CANT, "It holds a file with a name Windows doesn't allow, or two with the same name.", "Unpack it yourself, then add the installer inside.").fact("File", &name));
        };
        all.push((i, Entry { path, size: entry.size() }, entry.is_dir()));
    }
    Ok(all)
}

/// The one folder that holds everything, if there is one. Empty if not.
fn root(all: &[(usize, Entry, bool)]) -> String {
    let mut tops = all.iter().filter(|(.., dir)| !dir).map(|(_, e, _)| e.path.split_once('\\').map(|(top, _)| top));
    match tops.next() {
        Some(Some(top)) if tops.all(|t| t.is_some_and(|t| t.eq_ignore_ascii_case(top))) => format!("{top}\\"),
        _ => String::new(),
    }
}

/// The files in a zip that can be run.
pub fn programs(zip: &Path) -> Result<Vec<Entry>, Trouble> {
    let file = files::lock(zip).map_err(|e| Trouble::io("Couldn't read the zip", &e).path("File", zip))?;
    let zip = ZipArchive::new(io::BufReader::new(file)).map_err(damaged)?;
    Ok(contents(&zip)?.into_iter().filter(|(_, e, dir)| !dir && runs(&e.path)).map(|(_, e, _)| e).collect())
}

/// The names of the files in the same folder of the zip.
fn beside(zip: &Path, which: &Entry) -> Vec<String> {
    let all = files::lock(zip).ok().and_then(|f| ZipArchive::new(io::BufReader::new(f)).ok()).and_then(|z| contents(&z).ok());
    all.unwrap_or_default().into_iter().filter(|(_, e, dir)| !dir && e.parts().0 == which.parts().0).map(|(_, e, _)| e.parts().1.to_owned()).collect()
}

/// The one to run, most likely: near the top, and called something like setup or like the zip.
fn guess<'a>(list: &'a [Entry], zip: &Path) -> Option<&'a Entry> {
    let own: String = zip.file_stem()?.to_string_lossy().to_lowercase().chars().take_while(|c| c.is_alphanumeric()).collect();
    list.iter().min_by_key(|e| {
        let name = e.parts().1.to_lowercase();
        let has = |all: &[&str]| all.iter().any(|part| name.contains(part));
        let sort = match () {
            _ if has(&["setup", "install"]) => 0,
            _ if name.ends_with(".exe") || name.ends_with(".bat") || name.ends_with(".cmd") => 2,
            _ => 1,
        };
        let other_pc = if has(&["arm64", "arm32", "aarch64"]) { 2 } else { has(&["x86", "win32", "32bit", "32-bit", "x32"]) as u8 };
        (has(&["unins"]), e.path.matches('\\').count(), sort, other_pc, !name.starts_with(&own), Reverse(e.size))
    })
}

/// What there is to know about a zip before it's added.
pub struct Found {
    pub list: Vec<Entry>,
    /// The file to run, and what running it silently takes.
    pub inside: String,
    pub kind: Kind,
    pub args: String,
    pub silent: bool,
    /// It runs as it is, without installing anything.
    pub portable: bool,
    /// What the program calls itself.
    pub name: Option<String>,
    /// Its icon as a file, and as a picture `side` pixels wide.
    pub ico: Option<Vec<u8>>,
    pub picture: Option<ColorImage>,
}

/// Looks into a zip, at the file that's `wanted` or the likeliest one.
pub fn look(zip: &Path, wanted: Option<&str>, side: usize, work: &Path) -> Result<Found, Trouble> {
    let list = programs(zip).map_err(|t| t.path("Zip", zip))?;
    let Some(run) = list.iter().find(|e| Some(e.path.as_str()) == wanted).or_else(|| guess(&list, zip)) else {
        return Err(Trouble::new("There's nothing to run in that zip", "It holds no installer and no program. It may be the source code, or another zip.", "Unpack it and look for the installer, or download a different file from the app's site.").path("Zip", zip));
    };
    let inside = run.path.clone();
    let dir = work.join(format!("look-{}-{}", std::process::id(), files::hash_text(&format!("{}|{inside}", zip.display())).get(..12).unwrap_or("x")));
    let file = dir.join(run.parts().1);
    let result = take_one(zip, run, &file).and_then(|()| {
        let (kind, args, silent) = installer::detect_among(&file, || beside(zip, run)).map_err(|e| Trouble::io("Couldn't read the file in the zip", &e).fact("File", &inside))?;
        let named = run.parts().1.to_lowercase();
        let portable = kind == Kind::Unknown && named.ends_with(".exe") && args.is_empty() && !named.contains("setup") && !named.contains("install");
        // Only dummy installers carry this app's own name.
        let name = win::product_name(&file).filter(|n| n != "PM Installer");
        Ok(Found { inside: inside.clone(), kind, args, silent, portable, name, ico: icons::ico(&file, work), picture: icons::read(&file, side, work), list: Vec::new() })
    });
    let _ = files::clear(&dir);
    result.map(|found| Found { list, ..found })
}

fn take_one(zip: &Path, which: &Entry, to: &Path) -> Result<(), Trouble> {
    let failed = |e: io::Error| Trouble::io("Couldn't unpack the file in the zip", &e).fact("File", &which.path).path("To", to);
    fs::create_dir_all(to.parent().unwrap_or(to)).map_err(failed)?;
    let mut zip = ZipArchive::new(io::BufReader::new(files::lock(zip).map_err(failed)?)).map_err(damaged)?;
    let Some((index, ..)) = contents(&zip)?.into_iter().find(|(_, e, _)| e == which) else { return Err(damaged(ZipError::FileNotFound)) };
    write(&mut zip, index, which.size, to)
}

// ───────────────────────────────────────────────────────────── unpacking

fn write<R: Read + Seek>(zip: &mut ZipArchive<R>, index: usize, size: u64, to: &Path) -> Result<(), Trouble> {
    let mut from = zip.by_index(index).map_err(damaged)?;
    let put = |e: io::Error| Trouble::io("Couldn't unpack it to this PC", &e).path("File", to);
    let mut out = BufWriter::with_capacity(1 << 18, File::create(to).map_err(put)?);
    let mut buf = vec![0u8; 1 << 16];
    let mut total = 0;
    loop {
        let n = from.read(&mut buf).map_err(|e| damaged(ZipError::Io(e)))?;
        if n == 0 {
            break;
        }
        total += n as u64;
        // One that says it's small and isn't would fill the disk.
        if total > size {
            break;
        }
        out.write_all(&buf[..n]).map_err(put)?;
    }
    if total != size {
        return Err(damaged(ZipError::InvalidArchive("a file has a different size than the zip says".into())).path("File", to));
    }
    out.flush().map_err(put)
}

/// The zip's hash and size, and what came out of it. When the hash isn't the one on record,
/// what came out can't be trusted.
pub struct Unpacked {
    pub hash: String,
    pub size: u64,
    /// Every file, held so that nothing can change it, and the folder in front of each path that
    /// was left out.
    pub files: Result<(Vec<File>, String), Trouble>,
}

/// Unpacks everything into `to`. `room` gets the size of it all and may refuse. With `flat`, a
/// single folder around everything is left out.
pub fn unpack(zip: &Path, to: &Path, flat: bool, room: &dyn Fn(u64) -> Result<(), Trouble>, step: &mut dyn FnMut(u64) -> bool) -> io::Result<Unpacked> {
    let going = Rc::new(Cell::new(false));
    let mut again = |n| step(n);
    let archive = ZipArchive::new(Reader::open(zip, going.clone(), &mut again)?);
    let mut archive = match archive {
        Ok(archive) => archive,
        // It may be the wrong file altogether, which its hash gives away.
        Err(e) => {
            let (hash, size) = files::hash(files::lock(zip)?, None, step)?;
            return Ok(Unpacked { hash, size, files: Err(damaged(e)) });
        }
    };
    going.set(true);
    let result = contents(&archive).and_then(|all| {
        room(all.iter().map(|(_, e, _)| e.size).sum())?;
        let root = if flat { root(&all) } else { String::new() };
        let mut held = Vec::new();
        for (index, entry, dir) in all {
            // A folder that is the root itself has nothing left.
            let Some(path) = entry.path.get(root.len()..).filter(|p| !p.is_empty()) else { continue };
            let target: PathBuf = to.join(path);
            let folder = if dir { Some(target.as_path()) } else { target.parent() };
            fs::create_dir_all(folder.unwrap_or(to)).map_err(|e| Trouble::io("Couldn't unpack it to this PC", &e).path("Folder", &target))?;
            if !dir {
                write(&mut archive, index, entry.size, &target)?;
                held.push(files::lock(&target).map_err(|e| Trouble::io("Couldn't unpack it to this PC", &e).path("File", &target))?);
            }
        }
        Ok((held, root))
    });
    let (hash, size) = archive.into_inner().finish()?;
    Ok(Unpacked { hash, size, files: result })
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use zip::{ZipWriter, write::SimpleFileOptions};

    /// Makes a zip of names and contents. A name that ends in a slash is a folder.
    pub fn make(to: &Path, all: &[(&str, &[u8])]) {
        fs::create_dir_all(to.parent().unwrap()).unwrap();
        let mut zip = ZipWriter::new(File::create(to).unwrap());
        for (name, data) in all {
            if name.ends_with('/') {
                zip.add_directory(*name, SimpleFileOptions::default()).unwrap();
            } else {
                zip.start_file(*name, SimpleFileOptions::default().compression_method(CompressionMethod::Deflated)).unwrap();
                zip.write_all(data).unwrap();
            }
        }
        zip.finish().unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pm installer zip {name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unpacks_and_hashes_in_one_reading() {
        let dir = scratch("unpack");
        let zip = dir.join("App.zip");
        // Hard to compress, and larger than a few blocks.
        let mut seed = 1u32;
        let big: Vec<u8> = (0..5 << 20).map(|_| { seed = seed.wrapping_mul(1664525).wrapping_add(1013904223); (seed >> 24) as u8 }).collect();
        make(&zip, &[("App 1.2/", b""), ("App 1.2/app.exe", &big), ("App 1.2/data/লেখা.txt", b"hello"), ("App 1.2/empty/", b""), ("__MACOSX/App 1.2/._app.exe", b"x"), ("App 1.2/none.txt", b"")]);
        let whole = files::hash(File::open(&zip).unwrap(), None, &mut |_| true).unwrap();

        for flat in [false, true] {
            let to = dir.join(format!("out {flat}"));
            let (mut read, needs) = (0, Cell::new(0));
            let out = unpack(&zip, &to, flat, &|n| { needs.set(n); Ok(()) }, &mut |n| { read += n; true }).unwrap();
            assert_eq!((&out.hash, out.size), (&whole.0, whole.1));
            assert_eq!(read, whole.1, "every byte is read once, and only once");
            assert_eq!(needs.get(), big.len() as u64 + 5);
            let (held, root) = out.files.unwrap();
            assert_eq!((held.len(), root.as_str()), (3, if flat { "App 1.2\\" } else { "" }));
            let base = if flat { to.clone() } else { to.join("App 1.2") };
            assert!(fs::read(base.join("app.exe")).unwrap() == big && fs::read(base.join("data\\লেখা.txt")).unwrap() == b"hello");
            assert!(base.join("empty").is_dir() && !to.join("__MACOSX").exists());
            assert!(fs::write(base.join("app.exe"), "changed").is_err(), "nothing can change it before it runs");
        }
        // Stopped, refused, damaged, and no zip at all.
        assert!(unpack(&zip, &dir.join("a"), false, &|_| Ok(()), &mut |_| false).is_err());
        assert_eq!(unpack(&zip, &dir.join("b"), false, &|_| Err(Trouble::new("Full", "", "")), &mut |_| true).unwrap().files.unwrap_err().what, "Full");
        let mut bytes = fs::read(&zip).unwrap();
        let middle = bytes.len() / 2;
        bytes[middle] ^= 0x55;
        fs::write(&zip, &bytes).unwrap();
        let out = unpack(&zip, &dir.join("c"), false, &|_| Ok(()), &mut |_| true).unwrap();
        assert!(out.hash != whole.0 && out.files.unwrap_err().what == "The zip is damaged");
        fs::write(&zip, "not a zip").unwrap();
        let out = unpack(&zip, &dir.join("d"), false, &|_| Ok(()), &mut |_| true).unwrap();
        assert!(out.hash == files::hash_text("not a zip") && out.files.is_err());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn refuses_what_could_do_harm() {
        let dir = scratch("refuse");
        let zip = dir.join("a.zip");
        for bad in ["../evil.exe", "C:/evil.exe", "a/../../evil.exe", "setup.exe:hidden", "aux.exe"] {
            make(&zip, &[(bad, b"x")]);
            assert_eq!(programs(&zip).unwrap_err().what, CANT, "{bad}");
            let out = unpack(&zip, &dir.join("in\\deep"), false, &|_| Ok(()), &mut |_| true).unwrap();
            assert!(out.files.is_err() && !dir.join("evil.exe").exists() && !dir.join("in\\evil.exe").exists(), "{bad}");
        }
        make(&zip, &[("Setup.exe", b"x"), ("setup.exe", b"y")]);
        assert_eq!(programs(&zip).unwrap_err().what, CANT);
        // Marked as having a password, in both of its headers.
        make(&zip, &[("setup.exe", b"x")]);
        let mut bytes = fs::read(&zip).unwrap();
        for (mark, at) in [(b"PK\x03\x04", 6), (b"PK\x01\x02", 8)] {
            let i = bytes.windows(4).position(|w| w == mark).unwrap();
            bytes[i + at] |= 1;
        }
        fs::write(&zip, bytes).unwrap();
        assert!(programs(&zip).unwrap_err().why.contains("password"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn finds_the_file_to_run() {
        let best = |zip: &str, all: &[(&str, u64)]| {
            let list: Vec<Entry> = all.iter().map(|(path, size)| Entry { path: path.to_string(), size: *size }).collect();
            guess(&list, Path::new(zip)).unwrap().path.clone()
        };
        assert_eq!(best("Driver.zip", &[("readme.exe", 9), ("setup.exe", 1), ("driver.msi", 50)]), "setup.exe");
        assert_eq!(best("obs-studio-30.zip", &[("bin\\64bit\\obs64.exe", 9), ("bin\\64bit\\obs-ffmpeg-mux.exe", 1), ("bin\\64bit\\get.exe", 99)]), "bin\\64bit\\obs64.exe");
        assert_eq!(best("tool.zip", &[("tool.exe", 9), ("redist\\vc_setup.exe", 50)]), "tool.exe", "what's near the top counts first");
        assert_eq!(best("app.zip", &[("app-arm64-setup.exe", 9), ("app-x86-setup.exe", 9), ("app-x64-setup.exe", 9)]), "app-x64-setup.exe");
        assert_eq!(best("app.zip", &[("uninstall.exe", 90), ("main.exe", 9)]), "main.exe");
    }

    #[test]
    fn tells_an_installer_from_a_portable_app() {
        let dir = scratch("look");
        let zip = dir.join("My_Tool.zip");
        make(&zip, &[("My Tool/tool.exe", b"MZ just a program"), ("My Tool/tool.dll", b"MZ")]);
        let found = look(&zip, None, 32, &dir).unwrap();
        assert!(found.portable && found.inside == "My Tool\\tool.exe" && found.list.len() == 1);
        assert!(found.name.is_none(), "a file with nothing to say has no name");
        make(&zip, &[("tool.exe", b"MZ Nullsoft.NSIS.exehead"), ("other.bat", b"exit")]);
        let found = look(&zip, None, 32, &dir).unwrap();
        assert!(!found.portable && found.kind == Kind::Nsis && found.args == "/S" && found.silent);
        assert_eq!(look(&zip, Some("other.bat"), 32, &dir).unwrap().kind, Kind::Script);
        // An older InstallShield setup is told by the files beside it, not by those elsewhere.
        make(&zip, &[("Old/setup.exe", b"MZ InstallShield"), ("Old/data1.hdr", b"x"), ("setup.iss", b"x")]);
        let found = look(&zip, None, 32, &dir).unwrap();
        assert!(found.kind == Kind::InstallShield && !found.silent && found.args == "/s /SMS");
        let explorer = fs::read("C:\\Windows\\explorer.exe").unwrap();
        make(&zip, &[("viewer.exe", &explorer)]);
        let found = look(&zip, None, 40, &dir).unwrap();
        assert_eq!(found.picture.unwrap().width(), 40);
        let ico = dir.join("icon.ico");
        fs::write(&ico, found.ico.unwrap()).unwrap();
        assert!(icons::read(&ico, 64, &dir).unwrap().pixels().iter().filter(|p| p.a() > 200).count() > 64 * 16, "its icon can be read back");
        make(&zip, &[("readme.txt", b"hello")]);
        assert!(look(&zip, None, 32, &dir).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2, "nothing is left behind but the zip and the icon");
        let _ = fs::remove_dir_all(&dir);
    }
}
