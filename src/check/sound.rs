//! Speakers, microphones and the sockets for them.

use crate::win::{
    self, Library,
    com::{Object, Use, ok},
};
use std::{
    ffi::c_void,
    io, mem, ptr,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Foundation::PROPERTYKEY,
        Media::Audio::{WAVEFORMATEX, WAVEHDR},
        System::Com::CoTaskMemFree,
    },
    core::GUID,
};

const ENUMERATOR: GUID = GUID::from_u128(0xbcde0395_e52f_467c_8e3d_c4579291692e);
const AS_ENUMERATOR: GUID = GUID::from_u128(0xa95664d2_9614_4f35_a746_de8db63617e6);
const VOLUME: GUID = GUID::from_u128(0x5cdf2c82_841e_4546_9722_0cf74078229a);
const TOPOLOGY: GUID = GUID::from_u128(0x2a07407e_6497_4a18_9787_32f79bd0d98f);
const PART: GUID = GUID::from_u128(0xae2de0e4_5bca_4f2d_aa46_5d13f8fdb3a9);
const JACK: GUID = GUID::from_u128(0x4509f757_2d46_4637_8e62_ce7db944f57b);
/// Nobody wrote this one down, but every Windows since 7 has it, and Settings uses it itself.
const POLICY: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
const AS_POLICY: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 };
const FORM: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e), pid: 0 };
const ACTIVE: u32 = 1;

type Get = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
type Count = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
type Item = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;

/// Somewhere sound comes out or goes in.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct End {
    pub id: String,
    pub name: String,
    /// What it is, in Windows' numbers: 1 for speakers, 3 for headphones, 9 for a screen.
    pub form: u32,
    /// It could be used right now.
    pub ready: bool,
    /// Windows uses this one.
    pub used: bool,
    pub muted: bool,
    pub volume: f32,
    /// What's in its sockets, if they tell.
    pub plugged: u32,
}

/// Room for one value of any kind.
#[repr(C)]
struct Variant {
    kind: u16,
    gap: [u16; 3],
    data: [usize; 2],
}

unsafe fn text(from: *const u16) -> String {
    if from.is_null() {
        return String::new();
    }
    unsafe { String::from_utf16_lossy(std::slice::from_raw_parts(from, (0..).take_while(|i| *from.add(*i) != 0).count())) }
}

/// Calls something that hands out an object.
unsafe fn made(call: impl FnOnce(*mut *mut c_void) -> i32) -> io::Result<Object> {
    let mut out = ptr::null_mut();
    ok(call(&mut out))?;
    if out.is_null() { Err(io::ErrorKind::NotFound.into()) } else { Ok(Object(out)) }
}

unsafe fn id(device: &Object) -> io::Result<String> {
    let mut at: *mut u16 = ptr::null_mut();
    unsafe {
        ok(device.at::<unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32>(5)(device.0, &mut at))?;
        let id = text(at);
        CoTaskMemFree(at.cast());
        Ok(id)
    }
}

unsafe fn activate(device: &Object, kind: &GUID) -> io::Result<Object> {
    type Activate = unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> i32;
    unsafe { made(|out| device.at::<Activate>(3)(device.0, kind, 23, ptr::null(), out)) }
}

/// The one Windows uses.
unsafe fn used(all: &Object, input: bool) -> io::Result<Object> {
    type Default = unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> i32;
    unsafe { made(|out| all.at::<Default>(4)(all.0, input as i32, 0, out)) }
}

/// How many things are in the sockets of this one.
unsafe fn sockets(device: &Object) -> io::Result<u32> {
    #[repr(C)]
    #[derive(Default)]
    struct Socket {
        about: [u32; 6],
        plugged: i32,
    }
    type Activate = unsafe extern "system" fn(*mut c_void, u32, *const GUID, *mut *mut c_void) -> i32;
    type About = unsafe extern "system" fn(*mut c_void, u32, *mut Socket) -> i32;
    unsafe {
        let topology = activate(device, &TOPOLOGY)?;
        let own = made(|out| topology.at::<Item>(4)(topology.0, 0, out))?;
        let other = made(|out| own.at::<Get>(8)(own.0, out))?;
        let part = other.seen_as(&PART)?;
        let jack = made(|out| part.at::<Activate>(13)(part.0, 23, &JACK, out))?;
        let mut count = 0;
        ok(jack.at::<Count>(3)(jack.0, &mut count))?;
        let mut plugged = 0;
        for i in 0..count {
            let mut one = Socket::default();
            if ok(jack.at::<About>(4)(jack.0, i, &mut one)).is_ok() {
                plugged += (one.plugged != 0) as u32;
            }
        }
        Ok(plugged)
    }
}

/// Everything sound comes out of, or with `input` goes into, with what isn't plugged in right now.
pub fn ends(input: bool) -> io::Result<Vec<End>> {
    type List = unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void) -> i32;
    type Open = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    type Value = unsafe extern "system" fn(*mut c_void, *const PROPERTYKEY, *mut Variant) -> i32;
    type Level = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
    type Mute = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
    const NOT_THERE: u32 = 4;
    let _com = Use::start();
    unsafe {
        let all = Object::new(&ENUMERATOR, &AS_ENUMERATOR)?;
        let first = used(&all, input).and_then(|d| id(&d)).unwrap_or_default();
        let list = made(|out| all.at::<List>(3)(all.0, input as i32, 0xf & !NOT_THERE, out))?;
        let (mut count, mut found) = (0, Vec::new());
        ok(list.at::<Count>(3)(list.0, &mut count))?;
        for i in 0..count {
            let Ok(device) = made(|out| list.at::<Item>(4)(list.0, i, out)) else { continue };
            let mut end = End { id: id(&device)?, ..End::default() };
            let mut state = 0;
            _ = device.at::<Count>(6)(device.0, &mut state);
            // One that someone turned off isn't of any use.
            if state & 2 != 0 {
                continue;
            }
            (end.ready, end.used) = (state == ACTIVE, end.id == first);
            if let Ok(facts) = made(|out| device.at::<Open>(4)(device.0, 0, out)) {
                let value = |key: &PROPERTYKEY| {
                    let mut v: Variant = mem::zeroed();
                    (facts.at::<Value>(5)(facts.0, key, &mut v) >= 0).then_some(v)
                };
                if let Some(v) = value(&NAME).filter(|v| v.kind == 31) {
                    end.name = text(v.data[0] as *const u16);
                    CoTaskMemFree(v.data[0] as *const c_void);
                }
                end.form = value(&FORM).filter(|v| v.kind == 19).map_or(10, |v| v.data[0] as u32);
            }
            if end.ready {
                if let Ok(volume) = activate(&device, &VOLUME) {
                    let mut muted = 0;
                    _ = volume.at::<Level>(9)(volume.0, &mut end.volume);
                    _ = volume.at::<Mute>(15)(volume.0, &mut muted);
                    end.muted = muted != 0;
                }
                end.plugged = sockets(&device).unwrap_or(0);
            }
            found.push(end);
        }
        Ok(found)
    }
}

/// Turns on the one Windows uses, and turns it up if it can hardly be heard. Says what it did.
pub fn unmute(input: bool) -> io::Result<String> {
    type Level = unsafe extern "system" fn(*mut c_void, f32, *const GUID) -> i32;
    type Mute = unsafe extern "system" fn(*mut c_void, i32, *const GUID) -> i32;
    let Some(now) = ends(input)?.into_iter().find(|e| e.used) else { return Err(io::ErrorKind::NotFound.into()) };
    let low = now.volume < if input { 0.5 } else { 0.3 };
    if !now.muted && !low {
        return Ok(format!("{}: on already, at {:.0}%", now.name, now.volume * 100.0));
    }
    let _com = Use::start();
    unsafe {
        let volume = activate(&used(&Object::new(&ENUMERATOR, &AS_ENUMERATOR)?, input)?, &VOLUME)?;
        ok(volume.at::<Mute>(14)(volume.0, 0, ptr::null()))?;
        let to = if input { 0.8 } else { 0.5 };
        if low {
            ok(volume.at::<Level>(7)(volume.0, to, ptr::null()))?;
        }
        Ok(match (now.muted, low) {
            (true, true) => format!("{}: was muted, now on at {:.0}%", now.name, to * 100.0),
            (true, false) => format!("{}: was muted, now on", now.name),
            _ => format!("{}: from {:.0}% to {:.0}%", now.name, now.volume * 100.0, to * 100.0),
        })
    }
}

/// How likely someone wants to hear it there: speakers, headphones, a screen, then the rest.
fn rank(end: &End) -> u32 {
    match end.form {
        1 => 0,
        3 | 5 => 1,
        2 => 2,
        9 => 3,
        _ => 4,
    }
}

/// The one it should be, if that's another one than now.
fn better(all: &[End]) -> Option<&End> {
    let now = all.iter().find(|e| e.used);
    all.iter().filter(|e| e.ready).min_by_key(|e| rank(e)).filter(|best| now.is_none_or(|now| rank(best) < rank(now)))
}

/// Has the sound come out of the speakers. Says what it did.
pub fn pick() -> io::Result<String> {
    type Choose = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
    let all = ends(false)?;
    let now = all.iter().find(|e| e.used).map_or("", |e| e.name.as_str());
    let Some(best) = better(&all) else {
        return if now.is_empty() { Err(io::ErrorKind::NotFound.into()) } else { Ok(format!("It's on {now} already")) };
    };
    let _com = Use::start();
    unsafe {
        let policy = Object::new(&POLICY, &AS_POLICY)?;
        // For everything, for music, and for calls.
        for role in 0..3 {
            ok(policy.at::<Choose>(13)(policy.0, win::wide(&best.id).as_ptr(), role))?;
        }
    }
    Ok(if now.is_empty() { format!("It comes out of {} now", best.name) } else { format!("It came out of {now}, and out of {} now", best.name) })
}

// ───────────────────────────────────────────────────────────── playing and recording

const RATE: u32 = 48_000;

/// Which side it's heard on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    Left,
    Right,
}

/// Two short notes on one side.
fn notes(side: Side) -> Vec<i16> {
    let each = RATE as usize * 45 / 100;
    let mut out = Vec::with_capacity(each * 4);
    for pitch in [523.25f32, 783.99] {
        for i in 0..each {
            let at = i as f32 / RATE as f32;
            // It starts softly and fades, or it would click.
            let loud = (at * 80.0).min(1.0) * (-at * 5.0).exp() * ((each - i) as f32 / 400.0).min(1.0);
            let value = ((at * pitch * std::f32::consts::TAU).sin() * loud * 16_000.0) as i16;
            out.extend(if side == Side::Left { [value, 0] } else { [0, value] });
        }
    }
    out
}

/// A sound file with this in it.
fn file(samples: &[i16], channels: u16, rate: u32) -> Vec<u8> {
    let size = size_of_val(samples) as u32;
    let mut out = Vec::with_capacity(44 + size as usize);
    out.extend(b"RIFF");
    out.extend((36 + size).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes());
    out.extend(channels.to_le_bytes());
    out.extend(rate.to_le_bytes());
    out.extend((rate * u32::from(channels) * 2).to_le_bytes());
    out.extend((channels * 2).to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend(size.to_le_bytes());
    out.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
    out
}

fn sound(samples: &[i16], channels: u16, rate: u32) -> io::Result<()> {
    type Play = unsafe extern "system" fn(*const c_void, *mut c_void, u32) -> i32;
    const FROM_MEMORY_WITHOUT_A_DEFAULT: u32 = 4 | 2;
    let data = file(samples, channels, rate);
    let play: Play = unsafe { Library::open("winmm.dll")?.get(c"PlaySoundW")? };
    // It returns once it's over.
    if unsafe { play(data.as_ptr().cast(), ptr::null_mut(), FROM_MEMORY_WITHOUT_A_DEFAULT) } == 0 { Err(io::ErrorKind::NotFound.into()) } else { Ok(()) }
}

pub fn play(side: Side) -> io::Result<()> {
    sound(&notes(side), 2, RATE)
}

const VOICE: u32 = 16_000;

pub fn play_back(samples: &[i16]) -> io::Result<()> {
    // Many microphones are quiet, and this is only to hear whether it works.
    let most = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0).max(1);
    let louder = (20_000.0 / f32::from(most)).clamp(1.0, 12.0);
    sound(&samples.iter().map(|s| (f32::from(*s) * louder).clamp(-32_000.0, 32_000.0) as i16).collect::<Vec<_>>(), 1, VOICE)
}

/// How loud the loudest of it is, from 0 to 1.
pub fn loudest(samples: &[i16]) -> f32 {
    f32::from(samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0)) / 32_768.0
}

/// Records from the microphone Windows uses, and tells how loud it is on the way.
pub fn record(time: Duration, stop: &AtomicBool, tell: &mut dyn FnMut(f32)) -> io::Result<Vec<i16>> {
    type Open = unsafe extern "system" fn(*mut *mut c_void, u32, *const WAVEFORMATEX, usize, usize, u32) -> u32;
    type With = unsafe extern "system" fn(*mut c_void, *mut WAVEHDR, u32) -> u32;
    type Plain = unsafe extern "system" fn(*mut c_void) -> u32;
    const WHICHEVER: u32 = u32::MAX;
    const DONE: u32 = 1;
    const PIECE: usize = VOICE as usize / 10;
    let library = Library::open("winmm.dll")?;
    let check = |code: u32| match code {
        0 => Ok(()),
        // There's none, or no driver for it.
        2 | 6 => Err(io::Error::from(io::ErrorKind::NotFound)),
        4 => Err(io::ErrorKind::ResourceBusy.into()),
        1 => Err(io::ErrorKind::PermissionDenied.into()),
        code => Err(io::Error::other(format!("Code {code}"))),
    };
    unsafe {
        let (open, start, reset, close): (Open, Plain, Plain, Plain) = (library.get(c"waveInOpen")?, library.get(c"waveInStart")?, library.get(c"waveInReset")?, library.get(c"waveInClose")?);
        let (prepare, add, forget): (With, With, With) = (library.get(c"waveInPrepareHeader")?, library.get(c"waveInAddBuffer")?, library.get(c"waveInUnprepareHeader")?);
        let format = WAVEFORMATEX { wFormatTag: 1, nChannels: 1, nSamplesPerSec: VOICE, nAvgBytesPerSec: VOICE * 2, nBlockAlign: 2, wBitsPerSample: 16, cbSize: 0 };
        let mut device = ptr::null_mut();
        check(open(&mut device, WHICHEVER, &format, 0, 0, 0))?;
        let mut pieces = vec![[0i16; PIECE]; 8];
        let mut heads: Vec<WAVEHDR> = pieces.iter_mut().map(|p| WAVEHDR { lpData: p.as_mut_ptr().cast(), dwBufferLength: PIECE as u32 * 2, ..mem::zeroed() }).collect();
        let size = size_of::<WAVEHDR>() as u32;
        for head in &mut heads {
            prepare(device, head, size);
            add(device, head, size);
        }
        let result = check(start(device));
        let (since, mut next, mut all) = (Instant::now(), 0, Vec::new());
        while result.is_ok() && since.elapsed() < time && !stop.load(Ordering::Relaxed) {
            // Windows writes to it from the outside.
            if ptr::read_volatile(&raw const heads[next].dwFlags) & DONE == 0 {
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            let piece = ptr::read_volatile(&raw const pieces[next]);
            let piece = &piece[..(heads[next].dwBytesRecorded as usize / 2).min(PIECE)];
            tell(loudest(piece));
            all.extend_from_slice(piece);
            add(device, &mut heads[next], size);
            next = (next + 1) % heads.len();
        }
        reset(device);
        for head in &mut heads {
            forget(device, head, size);
        }
        close(device);
        result.map(|()| all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_right_output() {
        let end = |form: u32, ready: bool, used: bool| End { name: form.to_string(), form, ready, used, ..End::default() };
        let picks = |all: &[End]| better(all).map(|e| e.form);
        assert_eq!(picks(&[end(9, true, true), end(1, true, false)]), Some(1), "it was on the screen");
        assert_eq!(picks(&[end(1, true, true), end(9, true, false)]), None);
        assert_eq!(picks(&[end(9, true, true), end(1, false, false)]), None, "nothing is plugged in there");
        assert_eq!(picks(&[end(3, true, true), end(8, true, false)]), None);
        assert_eq!(picks(&[end(10, true, false)]), Some(10), "better than none at all");
    }

    #[test]
    fn makes_sounds() {
        let left = notes(Side::Left);
        assert!(left.iter().step_by(2).any(|s| *s > 5000) && left.iter().skip(1).step_by(2).all(|s| *s == 0));
        let wav = file(&left, 2, RATE);
        assert_eq!((wav.len(), &wav[..4], &wav[8..12]), (44 + left.len() * 2, &b"RIFF"[..], &b"WAVE"[..]));
        assert!(loudest(&left) > 0.2 && loudest(&[]) == 0.0);
    }

    /// Only looks. Nothing is heard, recorded or changed.
    #[test]
    fn looks_at_this_pc() {
        for input in [false, true] {
            match ends(input) {
                Ok(all) => all.iter().for_each(|e| println!("{e:?}")),
                Err(e) => println!("{e}"),
            }
        }
    }
}
