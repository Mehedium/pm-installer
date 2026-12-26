//! Where fingers are on the touchpad. Only the newer kind tells that, the one Windows calls a
//! precision touchpad. The others look like a mouse.

use crate::win::{self, Library};
use std::{
    collections::HashMap,
    ffi::c_void,
    io, mem, ptr,
    sync::{Mutex, PoisonError},
};
use windows_sys::Win32::{
    Devices::HumanInterfaceDevice::{HIDP_CAPS, HIDP_VALUE_CAPS},
    UI::Input::*,
};

/// Each finger that's on it, from 0 to 1 across and down.
type Fingers = Vec<[f32; 2]>;

const DIGITIZER: u16 = 0x0d;
const TOUCHPAD: u16 = 0x05;
const TIP: u16 = 0x42;
const DESKTOP: u16 = 0x01;
const ACROSS: u16 = 0x30;
const DOWN: u16 = 0x31;
const DONE: i32 = 0x0011_0000;

/// One finger's place in what a touchpad reports, with the lowest and highest value of each way.
struct Finger {
    link: u16,
    across: (i32, i32),
    down: (i32, i32),
}

struct Pad {
    /// What Windows needs to make sense of its reports.
    facts: Vec<u64>,
    fingers: Vec<Finger>,
}

struct Listener {
    /// Holds the two functions below.
    _hid: Library,
    value: Value,
    usages: Usages,
    caps: Caps,
    values: Values,
    pads: HashMap<usize, Pad>,
    tell: Box<dyn Fn(Fingers) + Send>,
}

type Value = unsafe extern "system" fn(i32, u16, u16, u16, *mut u32, *const c_void, *const u8, u32) -> i32;
type Usages = unsafe extern "system" fn(i32, u16, u16, *mut u16, *mut u32, *const c_void, *const u8, u32) -> i32;
type Caps = unsafe extern "system" fn(*const c_void, *mut HIDP_CAPS) -> i32;
type Values = unsafe extern "system" fn(i32, *mut HIDP_VALUE_CAPS, *mut u16, *const c_void) -> i32;

static LISTENER: Mutex<Option<Listener>> = Mutex::new(None);

/// Whether this PC has one that tells where fingers are.
pub fn there() -> bool {
    unsafe {
        let mut count = 0;
        let size = size_of::<RAWINPUTDEVICELIST>() as u32;
        if GetRawInputDeviceList(ptr::null_mut(), &mut count, size) != 0 || count == 0 {
            return false;
        }
        let mut all: Vec<RAWINPUTDEVICELIST> = vec![mem::zeroed(); count as usize + 8];
        count = all.len() as u32;
        let found = GetRawInputDeviceList(all.as_mut_ptr(), &mut count, size);
        if found == u32::MAX {
            return false;
        }
        all[..found as usize].iter().filter(|d| d.dwType == RIM_TYPEHID).any(|d| {
            let mut about: RID_DEVICE_INFO = mem::zeroed();
            about.cbSize = size_of::<RID_DEVICE_INFO>() as u32;
            let mut size = about.cbSize;
            let got = GetRawInputDeviceInfoW(d.hDevice, RIDI_DEVICEINFO, (&raw mut about).cast(), &mut size);
            got != u32::MAX && got > 0 && (about.Anonymous.hid.usUsagePage, about.Anonymous.hid.usUsage) == (DIGITIZER, TOUCHPAD)
        })
    }
}

fn register(on: bool) -> io::Result<()> {
    let window = win::own_window().ok_or(io::ErrorKind::NotFound)?;
    let ask = RAWINPUTDEVICE { usUsagePage: DIGITIZER, usUsage: TOUCHPAD, dwFlags: if on { 0 } else { RIDEV_REMOVE }, hwndTarget: if on { window as _ } else { ptr::null_mut() } };
    if unsafe { RegisterRawInputDevices(&ask, 1, size_of::<RAWINPUTDEVICE>() as u32) } == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Tells every time a finger moves on it, while the window is in front.
pub fn listen(tell: impl Fn(Fingers) + Send + 'static) -> io::Result<()> {
    let hid = Library::open("hid.dll")?;
    let listener = unsafe { Listener { value: hid.get(c"HidP_GetUsageValue")?, usages: hid.get(c"HidP_GetUsages")?, caps: hid.get(c"HidP_GetCaps")?, values: hid.get(c"HidP_GetValueCaps")?, _hid: hid, pads: HashMap::new(), tell: Box::new(tell) } };
    *LISTENER.lock().unwrap_or_else(PoisonError::into_inner) = Some(listener);
    register(true)
}

pub fn stop() {
    if LISTENER.lock().unwrap_or_else(PoisonError::into_inner).take().is_some() {
        _ = register(false);
    }
}

/// What the window got from Windows. It does nothing unless someone listens.
pub fn heard(input: isize) {
    let mut listener = LISTENER.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(listener) = &mut *listener else { return };
    let head = size_of::<RAWINPUTHEADER>();
    let mut size = 0;
    unsafe {
        if GetRawInputData(input as _, RID_INPUT, ptr::null_mut(), &mut size, head as u32) != 0 || (size as usize) < head + 8 {
            return;
        }
        // Whole numbers of eight bytes, which is how Windows wants it to start.
        let mut data = vec![0u64; (size as usize).div_ceil(8)];
        if GetRawInputData(input as _, RID_INPUT, data.as_mut_ptr().cast(), &mut size, head as u32) == u32::MAX {
            return;
        }
        let about = data.as_ptr().cast::<RAWINPUTHEADER>().read();
        if about.dwType != RIM_TYPEHID {
            return;
        }
        let bytes = std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), size as usize);
        let number = |at: usize| u32::from_ne_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        let (each, count) = (number(head), number(head + 4));
        let reports = &bytes[head + 8..];
        let device = about.hDevice as usize;
        if !listener.pads.contains_key(&device) {
            let pad = listener.meet(about.hDevice).unwrap_or(Pad { facts: Vec::new(), fingers: Vec::new() });
            listener.pads.insert(device, pad);
        }
        let pad = &listener.pads[&device];
        if each == 0 || pad.fingers.is_empty() {
            return;
        }
        let fingers: Fingers = reports.chunks_exact(each).take(count).flat_map(|report| pad.fingers.iter().filter_map(|f| listener.place(pad, f, report))).collect();
        if !fingers.is_empty() {
            (listener.tell)(fingers);
        }
    }
}

impl Listener {
    /// Asks a touchpad how it reports.
    unsafe fn meet(&self, device: *mut c_void) -> Option<Pad> {
        unsafe {
            let mut size = 0;
            GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, ptr::null_mut(), &mut size);
            let mut facts = vec![0u64; (size as usize).div_ceil(8)];
            if size == 0 || GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, facts.as_mut_ptr().cast(), &mut size) == u32::MAX {
                return None;
            }
            let mut caps: HIDP_CAPS = mem::zeroed();
            if (self.caps)(facts.as_ptr().cast(), &mut caps) != DONE {
                return None;
            }
            let mut count = caps.NumberInputValueCaps;
            let mut all: Vec<HIDP_VALUE_CAPS> = vec![mem::zeroed(); count as usize];
            if (self.values)(0, all.as_mut_ptr(), &mut count, facts.as_ptr().cast()) != DONE {
                return None;
            }
            let range = |link: u16, usage: u16| all.iter().find(|v| v.UsagePage == DESKTOP && v.LinkCollection == link && v.Anonymous.NotRange.Usage == usage).map(|v| (v.LogicalMin, v.LogicalMax)).filter(|(low, high)| high > low);
            let mut links: Vec<u16> = all.iter().map(|v| v.LinkCollection).collect();
            links.sort_unstable();
            links.dedup();
            let fingers = links.into_iter().filter_map(|link| Some(Finger { link, across: range(link, ACROSS)?, down: range(link, DOWN)? })).collect();
            Some(Pad { facts, fingers })
        }
    }

    /// Where this finger is, if it touches.
    unsafe fn place(&self, pad: &Pad, finger: &Finger, report: &[u8]) -> Option<[f32; 2]> {
        let facts = pad.facts.as_ptr().cast();
        let (mut on, mut count) = ([0u16; 16], 16);
        unsafe {
            if (self.usages)(0, DIGITIZER, finger.link, on.as_mut_ptr(), &mut count, facts, report.as_ptr(), report.len() as u32) != DONE || !on[..(count as usize).min(16)].contains(&TIP) {
                return None;
            }
            let at = |usage: u16, (low, high): (i32, i32)| {
                let mut value = 0;
                let ok = (self.value)(0, DESKTOP, finger.link, usage, &mut value, facts, report.as_ptr(), report.len() as u32) == DONE;
                ok.then(|| ((value as i32 - low) as f32 / (high - low) as f32).clamp(0.0, 1.0))
            };
            Some([at(ACROSS, finger.across)?, at(DOWN, finger.down)?])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only looks. The PC this is made on has none.
    #[test]
    fn looks_for_a_touchpad() {
        println!("a touchpad that tells about fingers: {}", there());
        // Nobody listens, so this does nothing.
        heard(0);
        stop();
    }
}
