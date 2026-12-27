//! What a drive hangs on, from its disk up to the PC itself. It only looks.

use crate::win::{self, Device};
use std::path::Path;
use windows_sys::Win32::{
    Devices::{DeviceAndDriverInstallation::*, Properties::DEVPKEY_Device_InstanceId},
    System::Ioctl::{GUID_DEVINTERFACE_DISK, IOCTL_STORAGE_GET_DEVICE_NUMBER, STORAGE_DEVICE_NUMBER},
};

fn text(data: &[u16]) -> String {
    String::from_utf16_lossy(data.split(|c| *c == 0).next().unwrap_or_default())
}

/// The device an interface belongs to.
unsafe fn node(interface: &[u16]) -> Option<u32> {
    let (mut kind, mut id, mut size, mut node) = (0, [0u16; 512], 1024, 0);
    unsafe {
        let ok = CM_Get_Device_Interface_PropertyW(interface.as_ptr(), &DEVPKEY_Device_InstanceId, &mut kind, id.as_mut_ptr().cast(), &mut size, 0) == CR_SUCCESS && CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) == CR_SUCCESS;
        ok.then_some(node)
    }
}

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
        let (mut kind, mut data, mut size) = (0, [0u16; 128], 256);
        let found = CM_Get_DevNode_PropertyW(node, &windows_sys::Win32::Devices::Properties::DEVPKEY_Device_Class, &mut kind, data.as_mut_ptr().cast(), &mut size, 0) == CR_SUCCESS;
        if found { text(&data) } else { String::new() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only looks.
    #[test]
    fn looks_at_this_pc() {
        let system = std::env::var("SystemDrive").unwrap() + "\\";
        let under = under(Path::new(&system)).unwrap();
        println!("{under:#?}\n{}", class(&under[0]));
        assert!(under.len() > 2 && under.last().is_some_and(|id| id.starts_with("HTREE")) && class(&under[0]) == "DiskDrive");
        assert!(super::under(Path::new("\\\\server\\share")).is_none());
    }
}
