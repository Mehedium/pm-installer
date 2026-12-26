//! Wi-Fi, Bluetooth and the network cable: what they pick up. Switching them on is a script's job,
//! since only the newer part of Windows can do that.

use crate::win::Library;
use std::{
    ffi::c_void,
    io, mem, ptr,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    Win32::{
        Devices::Bluetooth::{BLUETOOTH_DEVICE_INFO, BLUETOOTH_DEVICE_SEARCH_PARAMS, BLUETOOTH_FIND_RADIO_PARAMS},
        Foundation::{CloseHandle, HANDLE},
        NetworkManagement::{
            IpHelper::{FreeMibTable, GetIfTable2, MIB_IF_TABLE2},
            Ndis::MediaConnectStateConnected,
            WiFi::{WLAN_AVAILABLE_NETWORK_CONNECTED, WLAN_AVAILABLE_NETWORK_LIST, WLAN_INTERFACE_INFO_LIST, WLAN_RADIO_STATE, dot11_radio_state_off, wlan_intf_opcode_radio_state},
        },
    },
    core::GUID,
};

const DENIED: u32 = 5;
const NOT_RUNNING: u32 = 1062;

#[derive(Clone, Debug, PartialEq)]
pub struct Network {
    pub name: String,
    /// In percent.
    pub signal: u32,
    /// This PC uses it.
    pub joined: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Wifi {
    /// Windows has no adapter it can use.
    None,
    /// A switch or a key on the PC, or Windows itself turned it off.
    Off {
        by_hand: bool,
    },
    /// Windows 11 keeps the list to itself until Location is on.
    Hidden,
    Networks(Vec<Network>),
}

struct Session {
    library: Library,
    handle: HANDLE,
}

type Close = unsafe extern "system" fn(HANDLE, *const c_void) -> u32;
type Free = unsafe extern "system" fn(*const c_void);

impl Drop for Session {
    fn drop(&mut self) {
        if let Ok(close) = unsafe { self.library.get::<Close>(c"WlanCloseHandle") } {
            unsafe { close(self.handle, ptr::null()) };
        }
    }
}

/// Looks for networks for a few seconds.
pub fn wifi(stop: &AtomicBool) -> io::Result<Wifi> {
    type Open = unsafe extern "system" fn(u32, *const c_void, *mut u32, *mut HANDLE) -> u32;
    type Adapters = unsafe extern "system" fn(HANDLE, *const c_void, *mut *mut WLAN_INTERFACE_INFO_LIST) -> u32;
    type Scan = unsafe extern "system" fn(HANDLE, *const GUID, *const c_void, *const c_void, *const c_void) -> u32;
    type List = unsafe extern "system" fn(HANDLE, *const GUID, u32, *const c_void, *mut *mut WLAN_AVAILABLE_NETWORK_LIST) -> u32;
    type Query = unsafe extern "system" fn(HANDLE, *const GUID, i32, *const c_void, *mut u32, *mut *mut c_void, *mut i32) -> u32;
    let library = Library::open("wlanapi.dll")?;
    unsafe {
        let (open, adapters, scan): (Open, Adapters, Scan) = (library.get(c"WlanOpenHandle")?, library.get(c"WlanEnumInterfaces")?, library.get(c"WlanScan")?);
        let (list, query, free): (List, Query, Free) = (library.get(c"WlanGetAvailableNetworkList")?, library.get(c"WlanQueryInterface")?, library.get(c"WlanFreeMemory")?);
        let mut session = Session { library, handle: ptr::null_mut() };
        match open(2, ptr::null(), &mut 0, &mut session.handle) {
            0 => {}
            // Without an adapter its service may never have been started.
            NOT_RUNNING => return Ok(Wifi::None),
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
        let mut found = ptr::null_mut();
        match adapters(session.handle, ptr::null(), &mut found) {
            0 => {}
            code => return Err(io::Error::from_raw_os_error(code as i32)),
        }
        let all: Vec<GUID> = std::slice::from_raw_parts((*found).InterfaceInfo.as_ptr(), (*found).dwNumberOfItems as usize).iter().map(|i| i.InterfaceGuid).collect();
        free(found.cast());
        if all.is_empty() {
            return Ok(Wifi::None);
        }

        // One that's off can't look for anything.
        let mut off = Vec::new();
        for one in &all {
            let (mut size, mut data) = (0, ptr::null_mut());
            if query(session.handle, one, wlan_intf_opcode_radio_state, ptr::null(), &mut size, &mut data, ptr::null_mut()) != 0 {
                continue;
            }
            let state = data.cast::<WLAN_RADIO_STATE>().read_unaligned();
            free(data);
            let parts = &state.PhyRadioState[..(state.dwNumberOfPhys as usize).min(64)];
            let hard = !parts.is_empty() && parts.iter().all(|p| p.dot11HardwareRadioState == dot11_radio_state_off);
            let soft = !parts.is_empty() && parts.iter().all(|p| p.dot11SoftwareRadioState == dot11_radio_state_off);
            if hard || soft {
                off.push(hard);
            }
        }
        if off.len() == all.len() {
            return Ok(Wifi::Off { by_hand: off.contains(&true) });
        }

        for one in &all {
            if scan(session.handle, one, ptr::null(), ptr::null(), ptr::null()) == DENIED {
                return Ok(Wifi::Hidden);
            }
        }
        // Windows promises to be done with looking after four seconds.
        let since = Instant::now();
        while since.elapsed() < Duration::from_millis(4200) && !stop.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(100));
        }
        let mut networks: Vec<Network> = Vec::new();
        for one in &all {
            let mut found = ptr::null_mut();
            match list(session.handle, one, 0, ptr::null(), &mut found) {
                0 => {}
                DENIED => return Ok(Wifi::Hidden),
                _ => continue,
            }
            for n in std::slice::from_raw_parts((*found).Network.as_ptr(), (*found).dwNumberOfItems as usize) {
                let name = String::from_utf8_lossy(&n.dot11Ssid.ucSSID[..(n.dot11Ssid.uSSIDLength as usize).min(32)]).into_owned();
                add(&mut networks, Network { name, signal: n.wlanSignalQuality.min(100), joined: n.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0 });
            }
            free(found.cast());
        }
        networks.sort_by_key(|n| std::cmp::Reverse((n.joined, n.signal)));
        Ok(Wifi::Networks(networks))
    }
}

/// One that's known has a second entry for its password.
fn add(all: &mut Vec<Network>, new: Network) {
    match all.iter_mut().find(|n| n.name == new.name && !n.name.is_empty()) {
        Some(old) => (old.signal, old.joined) = (old.signal.max(new.signal), old.joined || new.joined),
        None => all.push(new),
    }
}

/// The names of Bluetooth devices nearby. None if there's no Bluetooth that's switched on.
pub fn bluetooth() -> io::Result<Option<Vec<String>>> {
    type FindRadio = unsafe extern "system" fn(*const BLUETOOTH_FIND_RADIO_PARAMS, *mut HANDLE) -> *mut c_void;
    type FindDevice = unsafe extern "system" fn(*const BLUETOOTH_DEVICE_SEARCH_PARAMS, *mut BLUETOOTH_DEVICE_INFO) -> *mut c_void;
    type NextDevice = unsafe extern "system" fn(*mut c_void, *mut BLUETOOTH_DEVICE_INFO) -> i32;
    type Done = unsafe extern "system" fn(*mut c_void) -> i32;
    let library = Library::open("BluetoothApis.dll")?;
    unsafe {
        let (radio, end_radio): (FindRadio, Done) = (library.get(c"BluetoothFindFirstRadio")?, library.get(c"BluetoothFindRadioClose")?);
        let (first, next, end): (FindDevice, NextDevice, Done) = (library.get(c"BluetoothFindFirstDevice")?, library.get(c"BluetoothFindNextDevice")?, library.get(c"BluetoothFindDeviceClose")?);
        let mut handle = ptr::null_mut();
        let found = radio(&BLUETOOTH_FIND_RADIO_PARAMS { dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32 }, &mut handle);
        if found.is_null() {
            return Ok(None);
        }
        end_radio(found);
        // It listens for about eight seconds.
        let ask = BLUETOOTH_DEVICE_SEARCH_PARAMS {
            dwSize: size_of::<BLUETOOTH_DEVICE_SEARCH_PARAMS>() as u32,
            fReturnAuthenticated: 1,
            fReturnRemembered: 0,
            fReturnUnknown: 1,
            fReturnConnected: 1,
            fIssueInquiry: 1,
            cTimeoutMultiplier: 6,
            hRadio: handle,
        };
        let mut one: BLUETOOTH_DEVICE_INFO = mem::zeroed();
        one.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
        let (mut names, looking) = (Vec::new(), first(&ask, &mut one));
        while !looking.is_null() {
            let name = String::from_utf16_lossy(one.szName.split(|c| *c == 0).next().unwrap_or_default());
            names.push(if name.trim().is_empty() { "Without a name".to_owned() } else { name });
            one = mem::zeroed();
            one.dwSize = size_of::<BLUETOOTH_DEVICE_INFO>() as u32;
            if next(looking, &mut one) == 0 {
                end(looking);
                break;
            }
        }
        CloseHandle(handle);
        Ok(Some(names))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cable {
    pub name: String,
    /// Bits a second, or 0 with nothing plugged in.
    pub speed: u64,
}

/// Every socket for a network cable that Windows can use.
pub fn cables() -> io::Result<Vec<Cable>> {
    const ETHERNET: u32 = 6;
    // It's a real one, and something can be plugged into it.
    const REAL: u8 = 1 | 4;
    unsafe {
        let mut table: *mut MIB_IF_TABLE2 = ptr::null_mut();
        let code = GetIfTable2(&mut table);
        if code != 0 {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let rows = std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let text = |t: &[u16]| String::from_utf16_lossy(t.split(|c| *c == 0).next().unwrap_or_default());
        let all = rows.iter().filter(|r| r.Type == ETHERNET && r.InterfaceAndOperStatusFlags._bitfield & REAL == REAL).map(|r| (text(&r.Description), r)).filter(|(name, _)| !name.contains("Bluetooth"));
        let all = all.map(|(name, r)| Cable { name, speed: if r.MediaConnectState == MediaConnectStateConnected { r.TransmitLinkSpeed } else { 0 } }).collect();
        FreeMibTable(table.cast());
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_known_network_counts_once() {
        let one = |name: &str, signal: u32, joined: bool| Network { name: name.into(), signal, joined };
        let mut all = Vec::new();
        for n in [one("Shop", 70, false), one("Shop", 82, true), one("", 20, false), one("", 30, false)] {
            add(&mut all, n);
        }
        assert_eq!(all, [one("Shop", 82, true), one("", 20, false), one("", 30, false)], "those that hide their name can be different ones");
    }

    /// Only asks. The PC this is made on has a cable, and neither Wi-Fi nor Bluetooth.
    #[test]
    fn asks_this_pc() {
        println!("{:?}\n{:?}\n{:?}", cables().unwrap(), wifi(&AtomicBool::new(false)), bluetooth());
    }
}
