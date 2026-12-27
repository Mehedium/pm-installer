//! Copying and SHA-256 checks. A file is hashed while it's being read, so checking it never
//! costs a second read of a slow flash drive.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Component, Path, PathBuf},
};
use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;

/// One stored file, relative to its app's folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

/// Deletes a folder. A program that just ended, or an antivirus looking at what it left, can hold on
/// to a file for a moment, so this tries for three seconds.
pub fn clear(dir: &Path) -> io::Result<()> {
    for _ in 0..15 {
        match fs::remove_dir_all(dir) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(200)),
            _ => return Ok(()),
        }
    }
    fs::remove_dir_all(dir)
}

/// Empties the work folder after a run. What's named after this process belongs to something else
/// that may still be going on, such as a download that isn't saved yet, and goes with that.
pub fn clear_work(work: &Path) {
    let ours = format!("-{}-", std::process::id());
    for entry in fs::read_dir(work).into_iter().flatten().flatten() {
        if !format!("{}-", entry.file_name().display()).contains(&ours) {
            let _ = if entry.path().is_dir() { clear(&entry.path()) } else { fs::remove_file(entry.path()) };
        }
    }
    // Only if nothing's left in it.
    let _ = fs::remove_dir(work);
}

/// Renames a file or folder that nothing should be using, with the same patience.
pub fn rename(from: &Path, to: &Path) -> io::Result<()> {
    for _ in 0..15 {
        match fs::rename(from, to) {
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied || e.raw_os_error() == Some(32) => std::thread::sleep(std::time::Duration::from_millis(200)),
            other => return other,
        }
    }
    fs::rename(from, to)
}

/// `text` without the characters Windows doesn't allow in a file name, or `other` if nothing's
/// left of it.
pub fn name(text: &str, other: &str) -> String {
    name_within(text, other, 60)
}

pub fn name_within(text: &str, other: &str, most: usize) -> String {
    let clean: String = text.chars().map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c }).take(most).collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ").trim_end_matches('.').trim_end().to_owned();
    if clean.is_empty() { other.to_owned() } else { clean }
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn hash_text(text: &str) -> String {
    hex(&Sha256::digest(text.as_bytes()))
}

/// Opens a file so that nothing can change or delete it until the handle is dropped.
pub fn lock(path: &Path) -> io::Result<File> {
    const FILE_SHARE_READ: u32 = 1;
    OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

/// Reads all of `from`, copying it to `to` if given. `step` gets the bytes of each read and
/// returns false to stop.
pub fn hash(mut from: impl Read, mut to: Option<&mut File>, step: &mut dyn FnMut(u64) -> bool) -> io::Result<(String, u64)> {
    let mut sha = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0;
    loop {
        let n = from.read(&mut buf)?;
        if n == 0 {
            return Ok((hex(&sha.finalize()), total));
        }
        sha.update(&buf[..n]);
        if let Some(to) = to.as_mut() {
            to.write_all(&buf[..n])?;
        }
        total += n as u64;
        if !step(n as u64) {
            return Err(io::Error::new(io::ErrorKind::Interrupted, "Stopped"));
        }
    }
}

/// Copies `from` to `to` and returns its hash and size.
pub fn copy(from: &Path, to: &Path, step: &mut dyn FnMut(u64) -> bool) -> io::Result<(String, u64)> {
    if let Some(dir) = to.parent() {
        fs::create_dir_all(dir)?;
    }
    let source = lock(from)?;
    let mut target = File::create(to)?;
    let done = hash(source, Some(&mut target), step)?;
    target.sync_all()?;
    Ok(done)
}

/// The hash of a file as it really is on the drive. Right after writing one, Windows would only give
/// back what it still has in memory.
pub fn reread(path: &Path, step: &mut dyn FnMut(u64) -> bool) -> io::Result<String> {
    const WRONG_PARAMETER: i32 = 87;
    let open = OpenOptions::new().read(true).custom_flags(FILE_FLAG_NO_BUFFERING).open(path);
    match open.and_then(|file| hash(Direct::new(file), None, step)) {
        // Some drives don't know that. Then it's still better than nothing.
        Err(e) if e.raw_os_error() == Some(WRONG_PARAMETER) => hash(File::open(path)?, None, step),
        other => other,
    }
    .map(|(sha256, _)| sha256)
}

/// Reads past the memory of Windows. That only works in whole pieces, into memory that starts at a
/// whole piece too.
struct Direct {
    file: File,
    space: Vec<u8>,
    start: usize,
    /// What's been read and not handed out yet.
    left: std::ops::Range<usize>,
    over: bool,
}

impl Direct {
    const PIECE: usize = 1 << 20;

    fn new(file: File) -> Direct {
        let space = vec![0; Direct::PIECE + 4096];
        let start = space.as_ptr().align_offset(4096);
        Direct { file, space, start, left: 0..0, over: false }
    }
}

impl Read for Direct {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.left.is_empty() && !self.over {
            let n = self.file.read(&mut self.space[self.start..self.start + Direct::PIECE])?;
            // Only the end of a file is shorter, and nothing can be read from the middle of a piece.
            self.over = n < Direct::PIECE;
            self.left = self.start..self.start + n;
        }
        let n = self.left.len().min(into.len());
        into[..n].copy_from_slice(&self.space[self.left.start..self.left.start + n]);
        self.left.start += n;
        Ok(n)
    }
}

/// Every file under `dir`, relative to it.
pub fn list(dir: &Path) -> io::Result<Vec<PathBuf>> {
    fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let kind = entry.file_type()?;
            if kind.is_dir() {
                walk(root, &entry.path(), out)?;
            } else if kind.is_file() {
                out.push(entry.path().strip_prefix(root).unwrap().to_owned());
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out)?;
    out.sort();
    Ok(out)
}

/// True for a relative path that stays inside its folder.
pub fn stays_inside(path: &str) -> bool {
    !path.is_empty() && Path::new(path).components().all(|c| matches!(c, Component::Normal(_)))
}

pub fn size_text(bytes: u64) -> String {
    let mb = bytes as f64 / 1_048_576.0;
    if mb >= 1_024_000.0 {
        format!("{:.1} TB", mb / 1_048_576.0)
    } else if mb >= 1000.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 1.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{} KB", bytes.div_ceil(1024))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_hash() {
        assert_eq!(hash_text("abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
        let (h, n) = hash(&b"abc"[..], None, &mut |_| true).unwrap();
        assert_eq!((h, n), (hash_text("abc"), 3));
    }

    #[test]
    fn reads_back_what_is_on_the_drive() {
        let file = std::env::temp_dir().join(format!("pm installer reread-{}", std::process::id()));
        for size in [0, 5, 4096, 1 << 20, (1 << 20) + 1, 3_000_000] {
            let data: Vec<u8> = (0..size).map(|n| (n % 251) as u8).collect();
            fs::write(&file, &data).unwrap();
            let mut read = 0;
            let count = &mut |n| {
                read += n;
                true
            };
            assert_eq!(reread(&file, count).unwrap(), hash(&data[..], None, &mut |_| true).unwrap().0, "{size}");
            assert_eq!(read, size as u64);
        }
        fs::remove_file(&file).unwrap();
    }

    #[test]
    fn a_run_clears_up_only_what_it_left() {
        let work = std::env::temp_dir().join(format!("pm installer work-{}", std::process::id()));
        let _ = fs::remove_dir_all(&work);
        let ours = work.join(format!("run-{}-7", std::process::id()));
        for dir in [work.join("vlc-media-player"), work.join("download-manager"), work.join("download-1-0"), ours.clone()] {
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("x"), "x").unwrap();
        }
        fs::write(work.join("vlc-media-player.log"), "x").unwrap();
        clear_work(&work);
        assert_eq!(fs::read_dir(&work).unwrap().flatten().map(|e| e.path()).collect::<Vec<_>>(), [ours.clone()]);
        assert!(ours.join("x").exists());
        fs::remove_dir_all(&ours).unwrap();
        clear_work(&work);
        assert!(!work.exists());
    }

    #[test]
    fn unsafe_paths_are_refused() {
        assert!(stays_inside("setup.exe") && stays_inside("data\\setup.cab"));
        for bad in ["", "..\\x", "a\\..\\..\\x", "C:\\x", "\\x"] {
            assert!(!stays_inside(bad), "{bad}");
        }
    }
}
