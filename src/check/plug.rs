//! What's plugged into this PC: USB, screens and memory cards. It only looks.

use crate::win::{self, Card, Device};
use std::{collections::BTreeMap, mem, path::Path, ptr};
use windows_sys::Win32::{
    Devices::{
        DeviceAndDriverInstallation::*,
        Display::*,
        Properties::{DEVPKEY_Device_Address, DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPKEY_Device_InstanceId},
        Usb::*,
    },
    Foundation::{DEVPROPKEY, GENERIC_WRITE},
    System::Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER},
};

/// Something in a USB port.
#[derive(Clone, Debug, PartialEq)]
pub struct Plugged {
    /// The hub and the number on it. A port for USB 3 is on two of them, and this is the first.
    pub port: (String, u32),
    pub name: String,
    pub speed: &'static str,
}

fn text(data: &[u16]) -> String {
    String::from_utf16_lossy(data.split(|c| *c == 0).next().unwrap_or_default())
}

unsafe fn property(node: u32, key: &DEVPROPKEY) -> Option<Vec<u16>> {
    let (mut kind, mut data, mut size) = (0, vec![0u16; 512], 1024);
    let ok = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, data.as_mut_ptr().cast(), &mut size, 0) } == CR_SUCCESS;
    ok.then(|| {
        data.truncate(size.div_ceil(2) as usize);
        data
    })
}

/// The device an interface belongs to.
unsafe fn node(interface: &[u16]) -> Option<u32> {
    let (mut kind, mut id, mut size, mut node) = (0, [0u16; 512], 1024, 0);
    unsafe {
        let ok = CM_Get_Device_Interface_PropertyW(interface.as_ptr(), &DEVPKEY_Device_InstanceId, &mut kind, id.as_mut_ptr().cast(), &mut size, 0) == CR_SUCCESS && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS;
        ok.then_some(node)
    }
}

/// What the devices right under this hub are called, by the number of their port.
unsafe fn names(hub: u32) -> BTreeMap<u32, String> {
    let mut all = BTreeMap::new();
    unsafe {
        let mut node = 0;
        let mut found = CM_Get_Child(&mut node, hub, 0);
        while found == CR_SUCCESS {
            if let Some([low, high]) = property(node, &DEVPKEY_Device_Address).as_deref() {
                let said = [DEVPKEY_Device_FriendlyName, DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc].iter().filter_map(|key| property(node, key)).map(|t| text(&t)).find(|t| !t.trim().is_empty());
                all.insert(u32::from(*low) | u32::from(*high) << 16, said.unwrap_or_default());
            }
            let this = node;
            found = CM_Get_Sibling(&mut node, this, 0);
        }
    }
    all
}

/// How fast something runs, going by the two answers Windows has for it.
fn speed(old: u8, flags: u32) -> &'static str {
    const NOW: u32 = 1;
    const ABLE: u32 = 1 << 1;
    const PLUS: u32 = 1 << 2;
    match old {
        _ if flags & PLUS != 0 => "10 Gbit/s",
        _ if flags & NOW != 0 => "5 Gbit/s",
        3 => "5 Gbit/s",
        2 if flags & ABLE != 0 => "480 Mbit/s, though it can do 5 Gbit/s",
        2 => "480 Mbit/s",
        1 => "12 Mbit/s",
        _ => "1.5 Mbit/s",
    }
}

/// Everything in every USB port, what's built in as well.
pub fn usb() -> Vec<Plugged> {
    #[repr(C, packed)]
    struct Connector {
        about: USB_PORT_CONNECTOR_PROPERTIES,
        rest: [u16; 300],
    }
    let short = |link: &str| link.rsplit(['\\', '?']).find(|p| p.contains('#')).unwrap_or(link).to_lowercase();
    let mut all: Vec<Plugged> = Vec::new();
    for hub in win::interfaces(&GUID_DEVINTERFACE_USB_HUB) {
        let Some(device) = Device::open(&hub, GENERIC_WRITE) else { continue };
        let own = short(&text(&hub));
        unsafe {
            let ask: USB_NODE_INFORMATION = mem::zeroed();
            let Some(about) = device.ask::<_, USB_NODE_INFORMATION>(IOCTL_USB_GET_NODE_INFORMATION, &ask) else { continue };
            let ports = { about.u.HubInformation.HubDescriptor.bNumberOfPorts };
            let mut called = None;
            for number in 1..=u32::from(ports) {
                let ask = USB_NODE_CONNECTION_INFORMATION_EX { ConnectionIndex: number, ..mem::zeroed() };
                let Some(now) = device.ask::<_, USB_NODE_CONNECTION_INFORMATION_EX>(IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX, &ask) else { continue };
                if { now.ConnectionStatus } != DeviceConnected {
                    continue;
                }
                let ask = USB_NODE_CONNECTION_INFORMATION_EX_V2 { ConnectionIndex: number, Length: size_of::<USB_NODE_CONNECTION_INFORMATION_EX_V2>() as u32, SupportedUsbProtocols: USB_PROTOCOLS { ul: 0b111 }, Flags: mem::zeroed() };
                let flags = device.ask::<_, USB_NODE_CONNECTION_INFORMATION_EX_V2>(IOCTL_USB_GET_NODE_CONNECTION_INFORMATION_EX_V2, &ask).map_or(0, |more| more.Flags.ul);
                // The other half of the same port, if it has one.
                let ask = USB_PORT_CONNECTOR_PROPERTIES { ConnectionIndex: number, ..mem::zeroed() };
                let twin = device.ask::<_, Connector>(IOCTL_USB_GET_PORT_CONNECTOR_PROPERTIES, &ask).and_then(|c| {
                    let link: [u16; 301] = ptr::read_unaligned((&raw const c.about.CompanionHubSymbolicLinkName).cast());
                    let number = { c.about.CompanionPortNumber };
                    (number > 0 && link[0] != 0).then(|| (short(&text(&link)), u32::from(number)))
                });
                let port = twin.map_or((own.clone(), number), |t| t.min((own.clone(), number)));
                let name = called.get_or_insert_with(|| node(&hub).map(|n| names(n)).unwrap_or_default()).get(&number).cloned().unwrap_or_default();
                let one = Plugged { port, name: if now.DeviceIsHub { "USB hub".into() } else if name.is_empty() { "USB device".into() } else { name }, speed: speed(now.Speed, flags) };
                match all.iter_mut().find(|p| p.port == one.port) {
                    // A hub for USB 3 is in both halves.
                    Some(old) => old.speed = [old.speed, one.speed].into_iter().find(|s| s.contains("Gbit")).unwrap_or(one.speed),
                    None => all.push(one),
                }
            }
        }
    }
    all
}

// ───────────────────────────────────────────────────────────── screens

#[derive(Clone, Debug, PartialEq)]
pub struct Screen {
    pub name: String,
    /// Such as `HDMI`. Empty for the one that's built in.
    pub by: &'static str,
}

/// Every screen that's connected, whether Windows shows something on it or not.
pub fn screens() -> Vec<Screen> {
    let mut all: Vec<((u32, i32, u32), Screen)> = Vec::new();
    unsafe {
        for _ in 0..3 {
            let (mut paths, mut modes) = (0, 0);
            if GetDisplayConfigBufferSizes(QDC_ALL_PATHS, &mut paths, &mut modes) != 0 {
                break;
            }
            let mut path: Vec<DISPLAYCONFIG_PATH_INFO> = vec![mem::zeroed(); paths as usize];
            let mut mode: Vec<DISPLAYCONFIG_MODE_INFO> = vec![mem::zeroed(); modes as usize];
            // A screen can come or go between the two questions.
            if QueryDisplayConfig(QDC_ALL_PATHS, &mut paths, path.as_mut_ptr(), &mut modes, mode.as_mut_ptr(), ptr::null_mut()) != 0 {
                continue;
            }
            for target in path.iter().take(paths as usize).map(|p| p.targetInfo).filter(|t| t.targetAvailable != 0) {
                let key = (target.adapterId.LowPart, target.adapterId.HighPart, target.id);
                if all.iter().any(|(k, _)| *k == key) {
                    continue;
                }
                let by = match target.outputTechnology {
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HDMI => "HDMI",
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_HD15 => "VGA",
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DVI => "DVI",
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EXTERNAL | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_USB_TUNNEL => "DisplayPort",
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED => "",
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_MIRACAST | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INDIRECT_VIRTUAL => continue,
                    _ => "a cable",
                };
                let mut about: DISPLAYCONFIG_TARGET_DEVICE_NAME = mem::zeroed();
                about.header = DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME, size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32, adapterId: target.adapterId, id: target.id };
                DisplayConfigGetDeviceInfo(&mut about.header);
                let name = text(&about.monitorFriendlyDeviceName);
                all.push((key, Screen { name: if name.trim().is_empty() { "Screen".into() } else { name }, by }));
            }
            break;
        }
    }
    all.into_iter().map(|(_, screen)| screen).collect()
}

/// The drives with a card in them.
pub fn cards() -> Vec<Card> {
    win::cards()
}

// ───────────────────────────────────────────────────────────── what a drive depends on

/// The kind of a disk, and its number among those of its kind.
fn place(name: &[u16]) -> Option<(u32, u32)> {
    let answer: STORAGE_DEVICE_NUMBER = unsafe { Device::open(name, 0)?.ask(IOCTL_STORAGE_GET_DEVICE_NUMBER, &0u32) }?;
    Some((answer.DeviceType, answer.DeviceNumber))
}

/// The number of the disk a path is on.
pub fn number(path: &Path) -> Option<u32> {
    place(&win::wide(format!("\\\\.\\{}", win::drive_of(path)?))).map(|p| p.1)
}

/// Every device between a drive and the PC, by the place in Windows' tree of devices. None if that
/// can't be told.
pub fn under(path: &Path) -> Option<Vec<String>> {
    let wanted = place(&win::wide(format!("\\\\.\\{}", win::drive_of(path)?)))?;
    let disk = win::interfaces(&GUID_DEVINTERFACE_DISK).into_iter().find(|name| place(name) == Some(wanted))?;
    let mut all = Vec::new();
    unsafe {
        let mut at = node(&disk)?;
        loop {
            let mut id = [0u16; 512];
            if CM_Get_Device_IDW(at, id.as_mut_ptr(), id.len() as u32, 0) != CR_SUCCESS {
                break;
            }
            all.push(text(&id).to_uppercase());
            let this = at;
            if CM_Get_Parent(&mut at, this, 0) != CR_SUCCESS {
                break;
            }
        }
    }
    Some(all)
}

/// The class of a device, such as `USB`.
#[cfg(test)]
pub fn class(id: &str) -> String {
    unsafe {
        let mut node = 0;
        if CM_Locate_DevNodeW(&mut node, win::wide(id).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return String::new();
        }
        property(node, &windows_sys::Win32::Devices::Properties::DEVPKEY_Device_Class).map(|t| text(&t)).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_how_fast_a_port_is() {
        assert_eq!([speed(0, 0), speed(1, 0), speed(2, 0), speed(3, 0b11), speed(3, 0b1111)], ["1.5 Mbit/s", "12 Mbit/s", "480 Mbit/s", "5 Gbit/s", "10 Gbit/s"]);
        assert_eq!(speed(2, 0b10), "480 Mbit/s, though it can do 5 Gbit/s", "a fast stick in a slow port, or one with a bad contact");
    }

    /// Only looks.
    #[test]
    fn looks_at_this_pc() {
        for one in usb() {
            println!("{one:?}");
        }
        println!("{:?}\n{:?}", screens(), cards());
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        let under = under(Path::new(&system)).unwrap();
        println!("{under:#?}\n{}", class(&under[0]));
        assert!(under.len() > 2 && under.last().is_some_and(|id| id.starts_with("HTREE")) && class(&under[0]) == "DiskDrive");
        assert!(super::under(Path::new("\\\\server\\share")).is_none());
    }
}
