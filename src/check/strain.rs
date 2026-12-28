//! Tests that put a PC to work: its memory, how fast a disk reads, and whether the processor keeps
//! its speed. They only write to memory of their own.

use crate::win::{self, Library};
use std::{
    ffi::c_void,
    fs, io,
    path::{Path, PathBuf},
    ptr,
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, GENERIC_READ, HANDLE, INVALID_HANDLE_VALUE},
    Storage::FileSystem::{CreateFileW, FILE_BEGIN, FILE_FLAG_NO_BUFFERING, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, SetFilePointerEx},
    System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL},
};

const MB: usize = 1 << 20;

/// The user interface stays quick while one of these runs.
fn step_back() {
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

// ───────────────────────────────────────────────────────────── memory

/// What goes into each place in turn. Neighbouring bits that stick together show in the first two,
/// places that are mixed up in the last two.
const PATTERNS: [fn(u64) -> u64; 4] = [|_| 0x5555_5555_5555_5555, |_| 0xaaaa_aaaa_aaaa_aaaa, |i| i.wrapping_mul(0x9e37_79b9_7f4a_7c15), |i| !i];

pub struct Memory {
    pub bytes: u64,
    /// How many places gave back something else.
    pub wrong: u64,
}

/// How much of the free memory a test may take. Windows and whatever is open keep enough, so
/// nothing has to be moved to the disk for this.
fn spare((total, free): (u64, u64)) -> u64 {
    free.saturating_sub((total / 5).max(700 << 20))
}

/// Writes to the memory nobody uses and reads it back, for `most` at the longest.
pub fn memory(most: Duration, stop: &AtomicBool, tell: &mut dyn FnMut(f32)) -> Memory {
    const BLOCK: usize = 64 * MB;
    step_back();
    let since = Instant::now();
    let over = || stop.load(Relaxed) || since.elapsed() >= most;
    let mut blocks: Vec<Vec<u64>> = Vec::new();
    let room = spare(win::memory());
    while spare(win::memory()) >= BLOCK as u64 && blocks.len() * BLOCK < room as usize {
        let mut block: Vec<u64> = Vec::new();
        if block.try_reserve_exact(BLOCK / 8).is_err() || over() {
            break;
        }
        block.resize(BLOCK / 8, 1);
        blocks.push(block);
    }
    let mut wrong = 0;
    let all = (blocks.len() * PATTERNS.len() * 2).max(1) as f32;
    let mut done = 0;
    'all: {
        for (n, pattern) in PATTERNS.iter().enumerate() {
            for (b, block) in blocks.iter_mut().enumerate() {
                fill(block, (b * BLOCK) as u64, *pattern);
                done += 1;
                tell((done as f32 / all).max(since.elapsed().as_secs_f32() / most.as_secs_f32()).min(1.0));
                if over() {
                    // What was filled last still counts.
                    wrong += check(block, (b * BLOCK) as u64, *pattern);
                    break 'all;
                }
            }
            for (b, block) in blocks.iter().enumerate() {
                wrong += check(block, (b * BLOCK) as u64, *pattern);
                done += 1;
                tell((done as f32 / all).max(since.elapsed().as_secs_f32() / most.as_secs_f32()).min(1.0));
                if over() && n + 1 == PATTERNS.len() {
                    break 'all;
                }
            }
        }
    }
    Memory { bytes: (blocks.len() * BLOCK) as u64, wrong }
}

/// Volatile, so the compiler really writes and reads each of them.
fn fill(block: &mut [u64], from: u64, pattern: fn(u64) -> u64) {
    for (i, place) in block.iter_mut().enumerate() {
        unsafe { ptr::write_volatile(place, pattern(from + i as u64)) };
    }
}

fn check(block: &[u64], from: u64, pattern: fn(u64) -> u64) -> u64 {
    block.iter().enumerate().filter(|(i, place)| unsafe { ptr::read_volatile(*place) } != pattern(from + *i as u64)).count() as u64
}

// ───────────────────────────────────────────────────────────── reading a disk

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reads {
    /// Bytes a second.
    pub speed: f32,
    /// The longest it took for a single megabyte.
    pub longest: Duration,
    /// Places that couldn't be read at all.
    pub failed: u32,
}

/// Memory that starts where a disk can write to it directly.
struct Buffer(Vec<u8>, usize);

impl Buffer {
    fn new() -> Buffer {
        let space = vec![0u8; MB + 4096];
        let start = space.as_ptr().align_offset(4096);
        Buffer(space, start)
    }

    fn at(&mut self) -> *mut u8 {
        unsafe { self.0.as_mut_ptr().add(self.1) }
    }
}

struct Raw(HANDLE);

impl Raw {
    /// Past everything Windows keeps in memory.
    fn open(path: &Path) -> io::Result<Raw> {
        let file = unsafe { CreateFileW(win::wide(path).as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, FILE_FLAG_NO_BUFFERING, ptr::null_mut()) };
        if file == INVALID_HANDLE_VALUE { Err(io::Error::last_os_error()) } else { Ok(Raw(file)) }
    }

    fn read(&self, at: Option<u64>, into: *mut u8) -> io::Result<usize> {
        let mut len = 0;
        unsafe {
            if let Some(at) = at
                && SetFilePointerEx(self.0, at as i64, ptr::null_mut(), FILE_BEGIN) == 0
            {
                return Err(io::Error::last_os_error());
            }
            if ReadFile(self.0, into, MB as u32, &mut len, ptr::null_mut()) == 0 { Err(io::Error::last_os_error()) } else { Ok(len as usize) }
        }
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// How fast it reads from its start, its middle and near its end, and whether it can read at a
/// hundred places in between. `number` is the one Windows gives the disk. Only an administrator may
/// do that. Anyone else gets the speed of the files Windows is made of.
pub fn disk(number: u32, bytes: u64, windows: bool, stop: &AtomicBool, tell: &mut dyn FnMut(f32)) -> io::Result<Reads> {
    match Raw::open(Path::new(&format!("\\\\.\\PhysicalDrive{number}"))) {
        Ok(disk) => Ok(across(&disk, bytes, stop, tell)),
        Err(e) if windows && e.raw_os_error() == Some(5) => files(stop, tell),
        Err(e) => Err(e),
    }
}

fn across(disk: &Raw, bytes: u64, stop: &AtomicBool, tell: &mut dyn FnMut(f32)) -> Reads {
    const EACH: Duration = Duration::from_millis(1200);
    const SPOTS: u64 = 100;
    let whole = |at: u64| at / MB as u64 * MB as u64;
    let last = whole(bytes.saturating_sub(64 * MB as u64));
    let (mut buffer, mut out) = (Buffer::new(), Reads::default());
    let (mut read, mut took) = (0usize, Duration::ZERO);
    for (n, start) in [0, whole(last / 2), last.saturating_sub(whole(bytes / 50))].into_iter().enumerate() {
        let since = Instant::now();
        let mut at = Some(start);
        while since.elapsed() < EACH && !stop.load(Relaxed) {
            let one = Instant::now();
            match disk.read(at.take(), buffer.at()) {
                Ok(0) => break,
                Ok(len) => read += len,
                // It gave up on this one, so the next place is as good as any.
                Err(_) => {
                    out.failed += 1;
                    at = Some(start + (since.elapsed().as_millis() as u64 + 16) * MB as u64);
                }
            }
            out.longest = out.longest.max(one.elapsed());
        }
        took += since.elapsed();
        tell((n + 1) as f32 * 0.25);
    }
    out.speed = read as f32 / took.as_secs_f32().max(0.001);
    // A bad spot can keep a disk busy for a long time, so this ends early if it has to.
    let since = Instant::now();
    for n in 0..SPOTS {
        if stop.load(Relaxed) || since.elapsed() > Duration::from_secs(8) {
            break;
        }
        let one = Instant::now();
        out.failed += disk.read(Some(whole(last / SPOTS * n)), buffer.at()).is_err() as u32;
        out.longest = out.longest.max(one.elapsed());
        tell(0.75 + n as f32 / SPOTS as f32 * 0.25);
    }
    out
}

/// The largest files of Windows itself, one after the other.
fn files(stop: &AtomicBool, tell: &mut dyn FnMut(f32)) -> io::Result<Reads> {
    const MOST: Duration = Duration::from_secs(3);
    let folder = std::env::var_os("SystemRoot").map_or_else(|| "C:\\Windows".into(), PathBuf::from).join("System32");
    let mut all: Vec<(u64, PathBuf)> = fs::read_dir(folder)?.flatten().filter_map(|e| Some((e.metadata().ok().filter(|m| m.is_file())?.len(), e.path()))).collect();
    all.sort_by_key(|(size, _)| std::cmp::Reverse(*size));
    let (mut buffer, mut out) = (Buffer::new(), Reads::default());
    let (since, mut read) = (Instant::now(), 0usize);
    'files: for (_, path) in all.into_iter().take(60) {
        let Ok(file) = Raw::open(&path) else { continue };
        loop {
            if since.elapsed() > MOST || stop.load(Relaxed) {
                break 'files;
            }
            let one = Instant::now();
            let len = file.read(None, buffer.at()).unwrap_or(0);
            out.longest = out.longest.max(one.elapsed());
            read += len;
            tell(since.elapsed().as_secs_f32() / MOST.as_secs_f32());
            if len < MB {
                break;
            }
        }
    }
    out.speed = read as f32 / since.elapsed().as_secs_f32().max(0.001);
    Ok(out)
}

// ───────────────────────────────────────────────────────────── the processor under load

/// How fast the processor runs, in percent of the speed on its label. Windows has a counter for it,
/// though not on every PC.
struct Pace {
    query: *mut c_void,
    counter: *mut c_void,
    collect: unsafe extern "system" fn(*mut c_void) -> u32,
    value: unsafe extern "system" fn(*mut c_void, u32, *mut u32, *mut Value) -> u32,
    close: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct Value {
    status: u32,
    number: f64,
}

impl Pace {
    fn new() -> io::Result<Pace> {
        type Open = unsafe extern "system" fn(*const u16, usize, *mut *mut c_void) -> u32;
        type Add = unsafe extern "system" fn(*mut c_void, *const u16, usize, *mut *mut c_void) -> u32;
        let library = Library::open("pdh.dll")?;
        unsafe {
            let (open, add): (Open, Add) = (library.get(c"PdhOpenQueryW")?, library.get(c"PdhAddEnglishCounterW")?);
            let mut pace = Pace { query: ptr::null_mut(), counter: ptr::null_mut(), collect: library.get(c"PdhCollectQueryData")?, value: library.get(c"PdhGetFormattedCounterValue")?, close: library.get(c"PdhCloseQuery")? };
            let name = win::wide("\\Processor Information(_Total)\\% Processor Performance");
            if open(ptr::null(), 0, &mut pace.query) != 0 || add(pace.query, name.as_ptr(), 0, &mut pace.counter) != 0 || (pace.collect)(pace.query) != 0 {
                return Err(io::ErrorKind::Unsupported.into());
            }
            Ok(pace)
        }
    }

    /// The average since it was last asked.
    fn now(&self) -> Option<f32> {
        const DOUBLE: u32 = 0x200;
        let mut value = Value { status: 0, number: 0.0 };
        let ok = unsafe { (self.collect)(self.query) == 0 && (self.value)(self.counter, DOUBLE, ptr::null_mut(), &mut value) == 0 };
        (ok && value.number > 1.0).then_some(value.number as f32)
    }
}

impl Drop for Pace {
    fn drop(&mut self) {
        if !self.query.is_null() {
            unsafe { (self.close)(self.query) };
        }
    }
}

/// What was measured in one second: the percentage of its label, if Windows knows, and how much
/// work got done.
pub type Second = (Option<f32>, f32);

#[derive(Clone, Debug, PartialEq)]
pub enum Kept {
    /// It kept this many percent of its speed.
    Speed(u32),
    /// It slowed down to that after so many seconds.
    Slowed(u32, usize),
}

/// Every processor starts faster than it can keep up, so only what's far below that is a fault: less
/// than its label promises, or less than half of what it began with where Windows doesn't tell.
pub fn judge(all: &[Second]) -> Option<Kept> {
    const WARM: usize = 30;
    if all.len() < WARM + 20 {
        return None;
    }
    let mean = |part: &[f32]| part.iter().sum::<f32>() / part.len().max(1) as f32;
    let known: Vec<f32> = all.iter().filter_map(|s| s.0).collect();
    // As a share of what it should be, and what's still fine.
    let (speeds, least) = if known.len() * 10 >= all.len() * 9 {
        (known, 85.0)
    } else {
        let start = mean(&all[1..8].iter().map(|s| s.1).collect::<Vec<_>>()).max(1.0);
        (all.iter().map(|s| s.1 / start * 100.0).collect(), 50.0)
    };
    let kept = mean(&speeds[speeds.len() - 20..]);
    let slowed = speeds.windows(5).position(|w| mean(w) < least);
    Some(match slowed {
        Some(at) if kept < least => Kept::Slowed(kept.round() as u32, at),
        _ => Kept::Speed(kept.round() as u32),
    })
}

/// Keeps every core busy for that long.
pub fn load(seconds: usize, stop: &AtomicBool, tell: &mut dyn FnMut(usize, Option<f32>)) -> Vec<Second> {
    let (done, over) = (AtomicU64::new(0), AtomicBool::new(false));
    let mut all = Vec::new();
    thread::scope(|s| {
        for n in 0..thread::available_parallelism().map_or(2, usize::from) {
            let (done, over) = (&done, &over);
            s.spawn(move || {
                step_back();
                let (mut x, mut y) = (0x2545_f491_4f6c_dd1du64 ^ n as u64, 1.000_1f64);
                while !over.load(Relaxed) {
                    for _ in 0..200_000 {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        y = (y * 1.000_000_1 + (x & 7) as f64).sqrt();
                    }
                    std::hint::black_box((x, y));
                    done.fetch_add(1, Relaxed);
                }
            });
        }
        let pace = Pace::new().ok();
        let mut since = Instant::now();
        while all.len() < seconds && !stop.load(Relaxed) {
            thread::sleep(Duration::from_millis(100));
            if since.elapsed() < Duration::from_secs(1) {
                continue;
            }
            let work = done.swap(0, Relaxed) as f32 / since.elapsed().as_secs_f32();
            since = Instant::now();
            let now = pace.as_ref().and_then(Pace::now);
            all.push((now, work));
            tell(all.len(), now);
        }
        over.store(true, Relaxed);
    });
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_memory_that_forgets() {
        let mut block = vec![0u64; 1000];
        for pattern in PATTERNS {
            fill(&mut block, 5000, pattern);
            assert_eq!(check(&block, 5000, pattern), 0);
            block[7] ^= 1 << 40;
            assert_eq!(check(&block, 5000, pattern), 1);
        }
        // The PC this runs on may have nothing to spare. The margin is for what other programs take meanwhile.
        let full = spare(win::memory()) < 512 << 20;
        let tested = memory(Duration::from_millis(1500), &AtomicBool::new(false), &mut |_| {});
        println!("{} MB in under two seconds", tested.bytes >> 20);
        assert!(tested.wrong == 0 && (tested.bytes > 0 || full));
        assert_eq!([(16 << 30, 2 << 30), (4 << 30, 1 << 30), (16 << 30, 8 << 30)].map(spare), [0, (1 << 30) - (4 << 30) / 5, (8 << 30) - (16 << 30) / 5], "a full PC is left alone");
    }

    #[test]
    fn only_a_real_slowdown_counts() {
        let run = |speeds: &[(usize, f32)], known: bool| -> Vec<Second> { speeds.iter().flat_map(|(n, s)| std::iter::repeat_n((known.then_some(*s), *s * 10.0), *n)).collect() };
        // From its highest speed down to what it can keep: that's how it's built.
        assert_eq!(judge(&run(&[(28, 190.0), (92, 112.0)], true)), Some(Kept::Speed(112)));
        assert_eq!(judge(&run(&[(40, 150.0), (80, 40.0)], true)), Some(Kept::Slowed(40, 38)));
        // For a moment only.
        assert_eq!(judge(&run(&[(40, 120.0), (10, 50.0), (70, 118.0)], true)), Some(Kept::Speed(118)));
        assert_eq!(judge(&run(&[(28, 190.0), (92, 112.0)], false)), Some(Kept::Speed(59)));
        assert!(matches!(judge(&run(&[(40, 150.0), (80, 40.0)], false)), Some(Kept::Slowed(27, _))));
        assert_eq!(judge(&run(&[(20, 100.0)], true)), None, "too short to tell");
    }

    /// Only reads, and only for a moment.
    #[test]
    fn measures_this_pc() {
        let go = AtomicBool::new(false);
        println!("{:?}", files(&go, &mut |_| {}).unwrap());
        assert!(files(&go, &mut |_| {}).unwrap().speed > 1e6);
        let all = load(2, &go, &mut |_, _| {});
        println!("{all:?}");
        assert!(all.len() == 2 && all.iter().all(|s| s.1 > 0.0));
        assert!(disk(900, 1 << 40, false, &go, &mut |_| {}).is_err());
    }
}
