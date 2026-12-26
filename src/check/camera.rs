//! What the camera sees. All of it comes from the part of Windows for media, which some editions
//! don't have.

use crate::win::{
    Library,
    com::{Object, Use, ok},
};
use std::{
    ffi::c_void,
    io, ptr,
    sync::atomic::{AtomicBool, Ordering},
};
use windows_sys::{Win32::System::Com::CoTaskMemFree, core::GUID};

/// A picture in red, green and blue, from the top left.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub size: [usize; 2],
    pub rgb: Vec<u8>,
}

impl Picture {
    /// Whether there's hardly anything on it, as with a lid over the lens.
    pub fn dark(&self) -> bool {
        let some = self.rgb.iter().step_by(97);
        let count = some.clone().count().max(1) as u64;
        some.map(|v| u64::from(*v)).sum::<u64>() / count < 6
    }
}

const VIDEO: GUID = GUID::from_u128(0x73646976_0000_0010_8000_00aa00389b71);
const RGB32: GUID = GUID::from_u128(0x00000016_0000_0010_8000_00aa00389b71);
const MAJOR: GUID = GUID::from_u128(0x48eba18e_f8c9_4687_bf11_0a74c9f96a8f);
const SUBTYPE: GUID = GUID::from_u128(0xf7e34c9a_42e8_4714_b74b_cb29d72c35e5);
const SIZE: GUID = GUID::from_u128(0x1652c33d_d6b2_4012_b834_72030849a37d);
const STRIDE: GUID = GUID::from_u128(0x644b4e48_1e02_4516_b0eb_c01ca9d49ac6);
const SOURCE: GUID = GUID::from_u128(0xc60ac5fe_252a_478f_a0ef_bc8fa5f7cad3);
const CAMERAS: GUID = GUID::from_u128(0x8ac3587a_4ae7_42d8_99e0_0a6013eef90f);
const CONVERT: GUID = GUID::from_u128(0xfb394f3d_ccf1_42ee_bbb3_f9b845d5681d);
const AS_SOURCE: GUID = GUID::from_u128(0x279a808d_aec7_40c8_9c6b_a6b492c78a66);
const FIRST: u32 = 0xffff_fffc;

type Set<T> = unsafe extern "system" fn(*mut c_void, *const GUID, T) -> i32;
type Read<T> = unsafe extern "system" fn(*mut c_void, *const GUID, *mut T) -> i32;
type Kind = unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32;
type Now = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;

struct Media {
    platform: Library,
    cameras: Library,
    reader: Library,
    _com: Use,
}

impl Drop for Media {
    fn drop(&mut self) {
        if let Ok(end) = unsafe { self.platform.get::<unsafe extern "system" fn() -> i32>(c"MFShutdown") } {
            unsafe { end() };
        }
    }
}

unsafe fn made(call: impl FnOnce(*mut *mut c_void) -> i32) -> io::Result<Object> {
    let mut out = ptr::null_mut();
    ok(call(&mut out))?;
    if out.is_null() { Err(io::ErrorKind::NotFound.into()) } else { Ok(Object(out)) }
}

impl Media {
    /// Fails on an edition of Windows without it.
    fn open() -> io::Result<Media> {
        const VERSION: u32 = 0x0002_0070;
        const WITHOUT_A_NETWORK: u32 = 1;
        let media = Media { platform: Library::open("mfplat.dll")?, cameras: Library::open("mf.dll")?, reader: Library::open("mfreadwrite.dll")?, _com: Use::many() };
        unsafe { ok(media.platform.get::<unsafe extern "system" fn(u32, u32) -> i32>(c"MFStartup")?(VERSION, WITHOUT_A_NETWORK))? };
        Ok(media)
    }

    unsafe fn attributes(&self) -> io::Result<Object> {
        let make: unsafe extern "system" fn(*mut *mut c_void, u32) -> i32 = unsafe { self.platform.get(c"MFCreateAttributes")? };
        unsafe { made(|out| make(out, 2)) }
    }

    /// The first camera there is.
    unsafe fn camera(&self) -> io::Result<Object> {
        type Every = unsafe extern "system" fn(*mut c_void, *mut *mut *mut c_void, *mut u32) -> i32;
        type Start = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
        unsafe {
            let wanted = self.attributes()?;
            ok(wanted.at::<Set<*const GUID>>(24)(wanted.0, &SOURCE, &CAMERAS))?;
            let (mut list, mut count) = (ptr::null_mut(), 0);
            ok(self.cameras.get::<Every>(c"MFEnumDeviceSources")?(wanted.0, &mut list, &mut count))?;
            if list.is_null() {
                return Err(io::ErrorKind::NotFound.into());
            }
            let all: Vec<Object> = (0..count as usize).map(|i| Object(*list.add(i))).collect();
            CoTaskMemFree(list.cast());
            let first = all.first().ok_or(io::ErrorKind::NotFound)?;
            made(|out| first.at::<Start>(33)(first.0, &AS_SOURCE, out))
        }
    }
}

/// How well a size suits a small picture on the screen: near 640 wide, and not tiny.
fn fits([w, h]: [u32; 2]) -> u32 {
    if w < 320 || h < 180 { u32::MAX } else { w.abs_diff(640) }
}

/// Turns what a camera sends into a picture. Its lines can start at the bottom.
fn picture(data: &[u8], size: [usize; 2], stride: i32) -> Option<Picture> {
    let [w, h] = size;
    let step = stride.unsigned_abs() as usize;
    if w == 0 || h == 0 || step < w * 4 || data.len() < step * (h - 1) + w * 4 {
        return None;
    }
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        let line = if stride < 0 { h - 1 - y } else { y };
        rgb.extend(data[line * step..][..w * 4].chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]));
    }
    Some(Picture { size, rgb })
}

/// Shows what the camera sees until it's told to stop.
pub fn watch(stop: &AtomicBool, tell: &mut dyn FnMut(Picture)) -> io::Result<()> {
    type Open = unsafe extern "system" fn(*mut c_void, *mut c_void, *mut *mut c_void) -> i32;
    type Choose = unsafe extern "system" fn(*mut c_void, u32, *const u32, *mut c_void) -> i32;
    type Next = unsafe extern "system" fn(*mut c_void, u32, u32, *mut u32, *mut u32, *mut i64, *mut *mut c_void) -> i32;
    type Get = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> i32;
    type Lock = unsafe extern "system" fn(*mut c_void, *mut *mut u8, *mut u32, *mut u32) -> i32;
    type Plain = unsafe extern "system" fn(*mut c_void) -> i32;
    let media = Media::open()?;
    let (reader, source);
    unsafe {
        source = media.camera()?;
        let how = media.attributes()?;
        // Cameras send all kinds of formats. This makes them all alike.
        ok(how.at::<Set<u32>>(21)(how.0, &CONVERT, 1))?;
        let open: Open = media.reader.get(c"MFCreateSourceReaderFromMediaSource")?;
        reader = made(|out| open(source.0, how.0, out))?;
        let size_of_kind = |kind: &Object| {
            let mut size = 0u64;
            (kind.at::<Read<u64>>(8)(kind.0, &SIZE, &mut size) >= 0).then_some([(size >> 32) as u32, size as u32])
        };
        let mut best: Option<[u32; 2]> = None;
        for i in 0..200 {
            let Ok(kind) = made(|out| reader.at::<Kind>(5)(reader.0, FIRST, i, out)) else { break };
            if let Some(size) = size_of_kind(&kind).filter(|s| best.is_none_or(|b| fits(*s) < fits(b))) {
                best = Some(size);
                // This is the format it sends in, not yet the one it's turned into.
                _ = reader.at::<Choose>(7)(reader.0, FIRST, ptr::null(), kind.0);
            }
        }
        let make: unsafe extern "system" fn(*mut *mut c_void) -> i32 = media.platform.get(c"MFCreateMediaType")?;
        let wanted = made(|out| make(out))?;
        ok(wanted.at::<Set<*const GUID>>(24)(wanted.0, &MAJOR, &VIDEO))?;
        ok(wanted.at::<Set<*const GUID>>(24)(wanted.0, &SUBTYPE, &RGB32))?;
        ok(reader.at::<Choose>(7)(reader.0, FIRST, ptr::null(), wanted.0))?;
        let now = made(|out| reader.at::<Now>(6)(reader.0, FIRST, out))?;
        let [w, h] = size_of_kind(&now).ok_or(io::ErrorKind::InvalidData)?;
        let mut stride = 0u32;
        if now.at::<Read<u32>>(7)(now.0, &STRIDE, &mut stride) < 0 || stride == 0 {
            stride = w * 4;
        }
        while !stop.load(Ordering::Relaxed) {
            let (mut flags, mut sample) = (0, ptr::null_mut());
            ok(reader.at::<Next>(9)(reader.0, FIRST, 0, ptr::null_mut(), &mut flags, ptr::null_mut(), &mut sample))?;
            if sample.is_null() {
                if flags & 0b11 != 0 {
                    return Err(io::ErrorKind::ConnectionAborted.into());
                }
                continue;
            }
            let sample = Object(sample);
            let buffer = made(|out| sample.at::<Get>(41)(sample.0, out))?;
            let (mut data, mut len) = (ptr::null_mut(), 0);
            ok(buffer.at::<Lock>(3)(buffer.0, &mut data, ptr::null_mut(), &mut len))?;
            let seen = picture(std::slice::from_raw_parts(data, len as usize), [w as usize, h as usize], stride as i32);
            buffer.at::<Plain>(4)(buffer.0);
            if let Some(seen) = seen {
                tell(seen);
            }
        }
        // Otherwise its light can stay on.
        drop(reader);
        source.at::<Plain>(12)(source.0);
    }
    Ok(())
}

/// A picture for a pretend camera, `seconds` after it was turned on.
#[cfg(feature = "dev")]
pub fn pretend(seconds: f32) -> Picture {
    const SIZE: [usize; 2] = [640, 360];
    let (x, y) = (320.0 + 150.0 * (seconds * 0.8).sin(), 170.0 + 40.0 * (seconds * 1.3).cos());
    let mut rgb = Vec::with_capacity(SIZE[0] * SIZE[1] * 3);
    for row in 0..SIZE[1] {
        for column in 0..SIZE[0] {
            let far = ((column as f32 - x).powi(2) + (row as f32 - y).powi(2)).sqrt();
            let wall = [70 + (row / 6) as u8, 84 + (row / 6) as u8, 96 + (column / 12) as u8];
            rgb.extend(if far < 60.0 { [226, 190, 160] } else { wall });
        }
    }
    Picture { size: SIZE, rgb }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turns_what_a_camera_sends_into_a_picture() {
        // Two by two, blue first, with a gap after each line.
        let data = [1, 2, 3, 0, 4, 5, 6, 0, 9, 9, 9, 9, 7, 8, 9, 0, 10, 11, 12, 0, 9, 9, 9, 9];
        assert_eq!(picture(&data, [2, 2], 12).unwrap().rgb, [3, 2, 1, 6, 5, 4, 9, 8, 7, 12, 11, 10]);
        assert_eq!(picture(&data, [2, 2], -12).unwrap().rgb, [9, 8, 7, 12, 11, 10, 3, 2, 1, 6, 5, 4]);
        assert_eq!(picture(&data, [2, 3], 12), None, "too little of it");
        assert!(Picture { size: [100, 10], rgb: vec![2; 3000] }.dark() && !pretend(1.0).dark());
        assert!(fits([640, 480]) < fits([1280, 720]) && fits([160, 120]) == u32::MAX);
    }

    /// The PC this is made on has no camera, so there's nothing to turn on.
    #[test]
    fn says_when_there_is_none() {
        let mut seen = 0;
        let stop = AtomicBool::new(false);
        let result = Media::open().and_then(|media| unsafe { media.camera().map(drop) });
        println!("{result:?}");
        if result.is_err() {
            assert!(watch(&stop, &mut |_| seen += 1).is_err() && seen == 0);
        }
    }
}
