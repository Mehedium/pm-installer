//! The few Windows calls the standard library doesn't cover.

use crate::{pc::Disk, trouble::Trouble};
use std::{
    ffi::{CStr, CString, OsStr, c_char, c_void},
    fs, io, mem,
    os::windows::ffi::OsStrExt,
    path::{Component, Path, PathBuf, Prefix},
    ptr,
    sync::OnceLock,
};
use windows_sys::Win32::{
    Devices::DeviceAndDriverInstallation::{CM_GET_DEVICE_INTERFACE_LIST_PRESENT, CM_Get_Device_Interface_List_SizeW, CM_Get_Device_Interface_ListW},
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    Security::{EqualSid, GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser},
    Storage::FileSystem::*,
    System::{
        Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        Diagnostics::{
            Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode},
            ToolHelp::*,
        },
        IO::DeviceIoControl,
        Ioctl::{
            DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_PREDICT_FAILURE, IOCTL_STORAGE_QUERY_PROPERTY, NVMeDataTypeLogPage, PropertyStandardQuery, ProtocolTypeNvme, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PREDICT_FAILURE, STORAGE_PROPERTY_ID,
            STORAGE_PROPERTY_QUERY, STORAGE_PROTOCOL_SPECIFIC_DATA, StorageDeviceProperty, StorageDeviceProtocolSpecificProperty, StorageDeviceSeekPenaltyProperty,
        },
        JobObjects::*,
        LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        Power::*,
        RemoteDesktop::ProcessIdToSessionId,
        SystemInformation::{GetLocalTime, GetSystemTimePreciseAsFileTime, GlobalMemoryStatusEx, MEMORYSTATUSEX, SetSystemTime},
        Threading::*,
        Time::{FileTimeToSystemTime, GetDynamicTimeZoneInformation},
        TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo},
    },
    UI::{
        Input::KeyboardAndMouse::{INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput},
        Shell::{DefSubclassProc, SHCNE_ASSOCCHANGED, SHCNF_FLUSH, SHCNF_IDLIST, SHChangeNotify, SetWindowSubclass},
        WindowsAndMessaging::{
            ANIMATIONINFO, EnumWindows, GWL_EXSTYLE, GetClassNameW, GetMessageTime, GetShellWindow, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowThreadProcessId, HWND_BROADCAST, IsWindowVisible, SM_MAXIMUMTOUCHES, SMTO_ABORTIFHUNG, SPI_GETANIMATION, SPI_GETDESKWALLPAPER,
            SPI_SETANIMATION, SPI_SETDESKWALLPAPER, SPI_SETWORKAREA, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SendMessageTimeoutW, SetWindowLongPtrW, SystemParametersInfoW, WM_DEVICECHANGE, WM_DISPLAYCHANGE, WM_INPUT, WM_SETTINGCHANGE, WS_EX_NOACTIVATE,
        },
    },
};
use windows_sys::core::{BOOL, GUID};

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain([0]).collect()
}

/// A running program together with everything it starts.
pub struct Program {
    process: HANDLE,
    job: HANDLE,
}

// The handles belong to this value alone and Windows lets any thread use them.
unsafe impl Send for Program {}

/// Only for the test that opens a console, which runs alone.
#[cfg(test)]
pub static TERMINAL_COUNTS: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

impl Program {
    /// Starts `command` in `dir`. With `output`, it gets no window and writes there instead.
    pub fn start(command: &str, dir: &Path, output: Option<&Path>) -> io::Result<Program> {
        Program::start_with(command, dir, output, None)
    }

    /// The same for one that can wait for a signal.
    pub fn start_with(command: &str, dir: &Path, output: Option<&Path>, signal: Option<&Signal>) -> io::Result<Program> {
        unsafe {
            let mut startup: STARTUPINFOEXW = mem::zeroed();
            startup.StartupInfo.cb = size_of::<STARTUPINFOW>() as u32;
            let mut flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT;
            let mut shared: Vec<HANDLE> = Vec::new();
            let mut list = [0usize; 16];
            if let Some(path) = output {
                let inherit = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 1 };
                let file = CreateFileW(wide(path).as_ptr(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, ptr::null_mut());
                if file == INVALID_HANDLE_VALUE {
                    return Err(io::Error::last_os_error());
                }
                shared.push(file);
                // Nobody can press a key in a window that isn't there, so one that asks for it
                // gets an empty answer instead of waiting for ever.
                let nothing = CreateFileW(wide("NUL").as_ptr(), GENERIC_READ, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, OPEN_EXISTING, 0, ptr::null_mut());
                if nothing != INVALID_HANDLE_VALUE {
                    shared.push(nothing);
                    startup.StartupInfo.hStdInput = nothing;
                }
                shared.extend(signal.map(|s| s.0));
                startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
                startup.StartupInfo.hStdOutput = file;
                startup.StartupInfo.hStdError = file;
                flags |= CREATE_NO_WINDOW;
                // Only its own files. Otherwise it could keep those of another one open, which is
                // started at the same moment.
                let mut size = size_of_val(&list);
                if InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), 1, 0, &mut size) != 0 {
                    startup.lpAttributeList = list.as_mut_ptr().cast();
                    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
                    flags |= EXTENDED_STARTUPINFO_PRESENT;
                    UpdateProcThreadAttribute(startup.lpAttributeList, 0, PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize, shared.as_ptr().cast(), size_of_val(&shared[..]), ptr::null_mut(), ptr::null());
                }
            }
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            let mut info: PROCESS_INFORMATION = mem::zeroed();
            let mut line = wide(command);
            let ok = CreateProcessW(ptr::null(), line.as_mut_ptr(), ptr::null(), ptr::null(), output.is_some() as i32, flags, ptr::null(), wide(dir).as_ptr(), &startup.StartupInfo, &mut info);
            let error = io::Error::last_os_error();
            if !startup.lpAttributeList.is_null() {
                DeleteProcThreadAttributeList(startup.lpAttributeList);
            }
            let theirs = signal.map(|s| s.0);
            shared.iter().filter(|h| Some(**h) != theirs).for_each(|h| {
                CloseHandle(*h);
            });
            if ok == 0 {
                CloseHandle(job);
                return Err(error);
            }
            // Joined to the job before its first instruction, so no child escapes.
            AssignProcessToJobObject(job, info.hProcess);
            ResumeThread(info.hThread);
            CloseHandle(info.hThread);
            Ok(Program { process: info.hProcess, job })
        }
    }

    /// The exit code, or `None` if it's still running after `ms`.
    pub fn wait(&self, ms: u32) -> Option<u32> {
        unsafe {
            if WaitForSingleObject(self.process, ms) != WAIT_OBJECT_0 {
                return None;
            }
            let mut code = 0;
            GetExitCodeProcess(self.process, &mut code);
            Some(code)
        }
    }

    fn account(&self) -> Option<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION> {
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = mem::zeroed();
            let ok = QueryInformationJobObject(self.job, JobObjectBasicAccountingInformation, (&raw mut info).cast(), size_of_val(&info) as u32, ptr::null_mut());
            (ok != 0).then_some(info)
        }
    }

    /// Whether anything it started is still running.
    pub fn busy(&self) -> bool {
        self.account().is_some_and(|info| info.ActiveProcesses > 0)
    }

    /// The processor time it has used so far, in seconds.
    #[cfg(test)]
    pub fn worked(&self) -> f64 {
        self.account().map_or(0.0, |info| (info.TotalUserTime + info.TotalKernelTime) as f64 / 1e7)
    }

    /// Whether it ends together with PM Installer, however that ends.
    pub fn tie(&self, on: bool) {
        unsafe {
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = if on { JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE } else { 0 };
            SetInformationJobObject(self.job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size_of_val(&limits) as u32);
        }
    }

    /// Whether it, or anything it started, has opened a window that wasn't there `before`.
    pub fn opened(&self, before: &[isize]) -> bool {
        windows().into_iter().filter(|w| !before.contains(w)).any(|window| unsafe {
            let mut name = [0u16; 64];
            let len = GetClassNameW(window as HWND, name.as_mut_ptr(), name.len() as i32).max(0) as usize;
            // Windows Terminal shows the consoles of other programs, and doesn't say whose.
            let terminal = String::from_utf16_lossy(&name[..len]) == "CASCADIA_HOSTING_WINDOW_CLASS";
            // Tests that run side by side would see each other's.
            #[cfg(test)]
            let terminal = terminal && TERMINAL_COUNTS.load(std::sync::atomic::Ordering::Relaxed);
            if terminal {
                return true;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(window as HWND, &mut pid);
            let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if process.is_null() {
                return false;
            }
            let mut inside = 0;
            let ok = IsProcessInJob(process, self.job, &mut inside);
            CloseHandle(process);
            ok != 0 && inside != 0
        })
    }

    pub fn stop(&self) {
        unsafe { TerminateJobObject(self.job, 1223) };
    }
}

/// The windows on the screen, apart from this program's own.
pub fn windows() -> Vec<isize> {
    unsafe extern "system" fn look(window: HWND, all: LPARAM) -> BOOL {
        unsafe {
            let (mut pid, mut place) = (0, mem::zeroed::<RECT>());
            GetWindowThreadProcessId(window, &mut pid);
            let seen = IsWindowVisible(window) != 0 && GetWindowRect(window, &mut place) != 0 && place.right > place.left && place.bottom > place.top;
            if seen && pid != GetCurrentProcessId() {
                (*(all as *mut Vec<isize>)).push(window as isize);
            }
        }
        1
    }
    let mut all: Vec<isize> = Vec::new();
    unsafe { EnumWindows(Some(look), (&raw mut all) as LPARAM) };
    all
}

/// Something a program can wait for without doing anything. Programs that are started with an
/// output can use it by its number.
pub struct Signal(HANDLE);

unsafe impl Send for Signal {}

impl Signal {
    pub fn new() -> io::Result<Signal> {
        let inherit = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 1 };
        let event = unsafe { CreateEventW(&inherit, 1, 0, ptr::null()) };
        if event.is_null() { Err(io::Error::last_os_error()) } else { Ok(Signal(event)) }
    }

    pub fn number(&self) -> usize {
        self.0 as usize
    }

    pub fn give(&self) {
        unsafe { SetEvent(self.0) };
    }
}

impl Drop for Signal {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// With this a window can be clicked without becoming the active one, so what someone is typing in
/// stays where it is.
pub fn stay_behind(window: isize, on: bool) {
    unsafe {
        let style = GetWindowLongPtrW(window as HWND, GWL_EXSTYLE);
        let flag = WS_EX_NOACTIVATE as isize;
        SetWindowLongPtrW(window as HWND, GWL_EXSTYLE, if on { style | flag } else { style & !flag });
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.process);
            CloseHandle(self.job);
        }
    }
}

/// True for the first copy of the app. The lock lasts until the process ends.
pub fn first_copy() -> bool {
    unsafe {
        CreateMutexW(ptr::null(), 0, wide("Local\\PM Installer.single").as_ptr());
        GetLastError() != ERROR_ALREADY_EXISTS
    }
}

/// All memory and what's free of it, in bytes.
pub fn memory() -> (u64, u64) {
    unsafe {
        let mut m: MEMORYSTATUSEX = mem::zeroed();
        m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
        GlobalMemoryStatusEx(&mut m);
        (m.ullTotalPhys, m.ullAvailPhys)
    }
}

/// The version of the security chip Windows 11 asks for.
pub fn tpm() -> &'static str {
    unsafe {
        let mut info: TPM_DEVICE_INFO = mem::zeroed();
        info.structVersion = 1;
        match Tbsi_GetDeviceInfo(size_of::<TPM_DEVICE_INFO>() as u32, (&raw mut info).cast()) {
            0 if info.tpmVersion == 2 => "2.0",
            0 => "1.2",
            _ => "None, or turned off",
        }
    }
}

/// The kind of disk Windows is on.
pub fn disk() -> Disk {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    unsafe {
        let Some(disk) = open_disk(&drive) else { return Disk::Ssd };
        let about: Option<STORAGE_DEVICE_DESCRIPTOR> = ask_disk(disk, StorageDeviceProperty);
        let seeks: Option<DEVICE_SEEK_PENALTY_DESCRIPTOR> = ask_disk(disk, StorageDeviceSeekPenaltyProperty);
        CloseHandle(disk);
        if about.is_some_and(|a| [BusTypeMmc, BusTypeSd].contains(&a.BusType)) {
            Disk::Emmc
        } else if seeks.is_some_and(|s| s.IncursSeekPenalty) {
            Disk::Hdd
        } else {
            Disk::Ssd
        }
    }
}

/// Only to ask about it, which needs no rights. `drive` is such as `C:`.
unsafe fn open_disk(drive: &str) -> Option<HANDLE> {
    let disk = unsafe { CreateFileW(wide(format!("\\\\.\\{drive}")).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut()) };
    (disk != INVALID_HANDLE_VALUE).then_some(disk)
}

/// Whether a drive such as `E:` is a flash drive, a card, or a disk that's connected by USB.
fn plugged(drive: &str) -> bool {
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    unsafe {
        match GetDriveTypeW(wide(format!("{drive}\\")).as_ptr()) {
            DRIVE_REMOVABLE => true,
            // Large ones often say they're built in.
            DRIVE_FIXED => open_disk(drive).is_some_and(|disk| {
                let about: Option<STORAGE_DEVICE_DESCRIPTOR> = ask_disk(disk, StorageDeviceProperty);
                CloseHandle(disk);
                about.is_some_and(|a| a.BusType == BusTypeUsb)
            }),
            _ => false,
        }
    }
}

/// The drive a file or folder is on, such as `E:`. None on a network.
pub fn drive_of(path: &Path) -> Option<String> {
    match path.components().next() {
        Some(Component::Prefix(p)) => match p.kind() {
            Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => Some(format!("{}:", letter.to_ascii_uppercase() as char)),
            _ => None,
        },
        _ => None,
    }
}

/// Whether it can be unplugged with the drive it's on.
pub fn on_plugged(path: &Path) -> bool {
    drive_of(path).is_some_and(|drive| plugged(&drive))
}

/// The root folders of every drive that was plugged in.
pub fn plugged_drives() -> Vec<PathBuf> {
    let all = unsafe {
        // A card reader without a card would ask for one in a window of its own.
        SetThreadErrorMode(SEM_FAILCRITICALERRORS, ptr::null_mut());
        GetLogicalDrives()
    };
    (0..26u8).filter(|i| all >> i & 1 == 1).map(|i| format!("{}:", (b'A' + i) as char)).filter(|drive| plugged(drive)).map(|drive| PathBuf::from(drive + "\\")).collect()
}

/// `T` has to be the plain data Windows answers this question with.
unsafe fn ask_disk<T>(disk: HANDLE, question: STORAGE_PROPERTY_ID) -> Option<T> {
    unsafe {
        let ask = STORAGE_PROPERTY_QUERY { PropertyId: question, QueryType: PropertyStandardQuery, AdditionalParameters: [0] };
        let mut answer: T = mem::zeroed();
        let mut len = 0;
        let ok = DeviceIoControl(disk, IOCTL_STORAGE_QUERY_PROPERTY, (&raw const ask).cast(), size_of_val(&ask) as u32, (&raw mut answer).cast(), size_of::<T>() as u32, &mut len, ptr::null_mut());
        (ok != 0).then_some(answer)
    }
}

/// Sends a device one question. `Q` and `A` have to be the plain data it's asked and answers with.
/// Returns the answer and how many bytes of it are filled in.
unsafe fn ask_device<Q, A>(device: HANDLE, code: u32, question: &Q) -> Option<(A, usize)> {
    unsafe {
        let mut answer: A = mem::zeroed();
        let mut len = 0;
        let ok = DeviceIoControl(device, code, (&raw const *question).cast(), size_of::<Q>() as u32, (&raw mut answer).cast(), size_of::<A>() as u32, &mut len, ptr::null_mut());
        (ok != 0).then_some((answer, len as usize))
    }
}

/// What a disk keeps about its own health.
pub enum Smart {
    Nvme([u8; 512]),
    /// `spins` is unknown for some. `failing` when the disk itself expects to.
    Ata { model: String, spins: Option<bool>, failing: bool, table: [u8; 512] },
}

/// The health record of the disk with this number, if it's built in and has one.
pub fn smart(number: u32) -> Option<Smart> {
    #[repr(C)]
    struct Ask {
        property: STORAGE_PROPERTY_ID,
        kind: i32,
        log: STORAGE_PROTOCOL_SPECIFIC_DATA,
    }
    #[repr(C)]
    struct Log {
        head: [u32; 2],
        about: STORAGE_PROTOCOL_SPECIFIC_DATA,
        data: [u8; 512],
    }
    /// Longer than what Windows describes a disk with, which is followed by its names.
    #[repr(C, align(8))]
    struct About([u8; 1024]);
    unsafe {
        let disk = open_disk(&format!("PhysicalDrive{number}"))?;
        let answer = (|| {
            let About(names) = ask_disk(disk, StorageDeviceProperty)?;
            let about: STORAGE_DEVICE_DESCRIPTOR = ptr::read_unaligned(names.as_ptr().cast());
            // Behind some controllers an NVMe disk only shows as part of an array.
            if [BusTypeNvme, BusTypeRAID].contains(&about.BusType) {
                const HEALTH: u32 = 2;
                let log = STORAGE_PROTOCOL_SPECIFIC_DATA {
                    ProtocolType: ProtocolTypeNvme,
                    DataType: NVMeDataTypeLogPage as u32,
                    ProtocolDataRequestValue: HEALTH,
                    ProtocolDataOffset: size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() as u32,
                    ProtocolDataLength: 512,
                    ..mem::zeroed()
                };
                let ask = Ask { property: StorageDeviceProtocolSpecificProperty, kind: PropertyStandardQuery, log };
                if let Some((log, size)) = ask_device::<_, Log>(disk, IOCTL_STORAGE_QUERY_PROPERTY, &ask)
                    && size == size_of::<Log>()
                {
                    return Some(Smart::Nvme(log.data));
                }
            }
            if ![BusTypeSata, BusTypeAta, BusTypeRAID].contains(&about.BusType) {
                return None;
            }
            let (found, _) = ask_device::<_, STORAGE_PREDICT_FAILURE>(disk, IOCTL_STORAGE_PREDICT_FAILURE, &())?;
            let model = names.get(about.ProductIdOffset as usize..).filter(|_| about.ProductIdOffset > 0).and_then(|n| CStr::from_bytes_until_nul(n).ok());
            let seeks: Option<DEVICE_SEEK_PENALTY_DESCRIPTOR> = ask_disk(disk, StorageDeviceSeekPenaltyProperty);
            Some(Smart::Ata { model: model.map(|m| m.to_string_lossy().trim().to_owned()).unwrap_or_default(), spins: seeks.map(|s| s.IncursSeekPenalty), failing: found.PredictFailure != 0, table: found.VendorSpecific })
        })();
        CloseHandle(disk);
        answer
    }
}

/// A battery as it describes itself. What it doesn't know has all bits set, or is empty.
pub struct Cell {
    pub about: BATTERY_INFORMATION,
    pub now: BATTERY_STATUS,
    /// How long it still lasts.
    pub seconds: u32,
    pub maker: String,
    pub made: Option<BATTERY_MANUFACTURE_DATE>,
}

/// The batteries this PC runs on. One that only bridges a power cut isn't among them.
pub fn batteries() -> Vec<Cell> {
    interfaces(&GUID_DEVICE_BATTERY).iter().filter_map(|name| unsafe { cell(Device::open(name, GENERIC_READ)?.0) }).collect()
}

/// What to open every device of this kind by, each with the zero that ends it.
pub fn interfaces(kind: &GUID) -> Vec<Vec<u16>> {
    unsafe {
        let mut len = 0;
        if CM_Get_Device_Interface_List_SizeW(&mut len, kind, ptr::null(), CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != 0 || len == 0 {
            return Vec::new();
        }
        let mut names = vec![0u16; len as usize];
        if CM_Get_Device_Interface_ListW(kind, ptr::null(), names.as_mut_ptr(), len, CM_GET_DEVICE_INTERFACE_LIST_PRESENT) != 0 {
            return Vec::new();
        }
        names.split(|c| *c == 0).filter(|n| !n.is_empty()).map(|n| n.iter().copied().chain([0]).collect()).collect()
    }
}

/// A device to ask things.
pub struct Device(HANDLE);

impl Device {
    /// `rights` can be 0, which is enough for many questions.
    pub fn open(name: &[u16], rights: u32) -> Option<Device> {
        let device = unsafe { CreateFileW(name.as_ptr(), rights, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut()) };
        (device != INVALID_HANDLE_VALUE).then_some(Device(device))
    }

    /// `Q` and `A` have to be the plain data it's asked and answers with.
    pub unsafe fn ask<Q, A>(&self, code: u32, question: &Q) -> Option<A> {
        unsafe { ask_device(self.0, code, question) }.map(|(answer, _)| answer)
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// A drive with something in it that can be taken out.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// Such as `E:`.
    pub drive: String,
    pub bytes: u64,
    /// It sits in a slot for memory cards, not in a USB port.
    pub slot: bool,
}

pub fn cards() -> Vec<Card> {
    let mut all = Vec::new();
    for drive in plugged_drives().iter().filter_map(|d| drive_of(d)) {
        let mut bytes = 0;
        unsafe {
            if GetDiskFreeSpaceExW(wide(format!("{drive}\\")).as_ptr(), ptr::null_mut(), &mut bytes, ptr::null_mut()) == 0 {
                continue;
            }
            let about: Option<STORAGE_DEVICE_DESCRIPTOR> = open_disk(&drive).and_then(|disk| {
                let about = ask_disk(disk, StorageDeviceProperty);
                CloseHandle(disk);
                about
            });
            all.push(Card { drive, bytes, slot: about.is_some_and(|a| [BusTypeMmc, BusTypeSd].contains(&a.BusType)) });
        }
    }
    all
}

unsafe fn cell(device: HANDLE) -> Option<Cell> {
    unsafe {
        // A place for a battery without one in it has no tag.
        let (tag, _) = ask_device::<u32, u32>(device, IOCTL_BATTERY_QUERY_TAG, &0)?;
        if tag == BATTERY_TAG_INVALID {
            return None;
        }
        let ask = |level| BATTERY_QUERY_INFORMATION { BatteryTag: tag, InformationLevel: level, AtRate: 0 };
        let (about, _) = ask_device::<_, BATTERY_INFORMATION>(device, IOCTL_BATTERY_QUERY_INFORMATION, &ask(BatteryInformation))?;
        if about.Capabilities & BATTERY_SYSTEM_BATTERY == 0 || about.Capabilities & BATTERY_IS_SHORT_TERM != 0 {
            return None;
        }
        let (now, _) = ask_device::<_, BATTERY_STATUS>(device, IOCTL_BATTERY_QUERY_STATUS, &BATTERY_WAIT_STATUS { BatteryTag: tag, ..Default::default() })?;
        let maker = ask_device::<_, [u16; MAX_BATTERY_STRING_SIZE as usize]>(device, IOCTL_BATTERY_QUERY_INFORMATION, &ask(BatteryManufactureName));
        Some(Cell {
            about,
            now,
            seconds: ask_device::<_, u32>(device, IOCTL_BATTERY_QUERY_INFORMATION, &ask(BatteryEstimatedTime)).map_or(BATTERY_UNKNOWN_TIME, |a| a.0),
            maker: maker.map(|(text, size)| String::from_utf16_lossy(text[..(size / 2).min(text.len())].split(|c| *c == 0).next().unwrap_or_default())).unwrap_or_default(),
            made: ask_device::<_, BATTERY_MANUFACTURE_DATE>(device, IOCTL_BATTERY_QUERY_INFORMATION, &ask(BatteryManufactureDate)).map(|a| a.0),
        })
    }
}

pub fn free_space(dir: &Path) -> u64 {
    let mut free = 0;
    unsafe { GetDiskFreeSpaceExW(wide(dir).as_ptr(), &mut free, ptr::null_mut(), ptr::null_mut()) };
    free
}

/// Makes shortcuts to `target` at each of `links`, over any that are there. `icon` is a file and
/// the place of the icon in it.
pub fn shortcuts(target: &Path, icon: (&str, i32), links: &[PathBuf]) -> Result<(), Trouble> {
    links.iter().try_for_each(|link| {
        let made = link.parent().map_or(Ok(()), fs::create_dir_all).and_then(|()| shortcut(target, icon, link));
        made.map_err(|e| Trouble::io("Couldn't make a shortcut", &e).path("File", link).path("To", target))
    })
}

/// Windows' own objects, for what it has no plain function for.
pub mod com {
    use super::*;

    /// One of them. It starts with a pointer to the list of its functions.
    pub struct Object(pub *mut c_void);

    type Ask = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;

    impl Object {
        /// A new one of this class, seen as this kind. Only while a [`Use`] is around.
        pub fn new(class: &GUID, kind: &GUID) -> io::Result<Object> {
            let mut made = ptr::null_mut();
            ok(unsafe { CoCreateInstance(class, ptr::null_mut(), CLSCTX_INPROC_SERVER, kind, &mut made) })?;
            Ok(Object(made))
        }

        /// The same object, seen as another kind.
        pub fn seen_as(&self, kind: &GUID) -> io::Result<Object> {
            let mut made = ptr::null_mut();
            ok(unsafe { self.at::<Ask>(0)(self.0, kind, &mut made) })?;
            Ok(Object(made))
        }

        /// `F` has to be the type of the function at this place.
        pub unsafe fn at<F: Copy>(&self, place: usize) -> F {
            unsafe { (*self.0.cast::<*const F>()).add(place).read() }
        }
    }

    impl Drop for Object {
        fn drop(&mut self) {
            unsafe { self.at::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
        }
    }

    /// Has to outlive the objects.
    pub struct Use(bool);

    impl Use {
        pub fn start() -> Use {
            Use(unsafe { CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) } >= 0)
        }

        /// For objects that work on threads of their own.
        pub fn many() -> Use {
            Use(unsafe { CoInitializeEx(ptr::null(), COINIT_MULTITHREADED as u32) } >= 0)
        }
    }

    impl Drop for Use {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }

    pub fn ok(result: i32) -> io::Result<()> {
        match result as u32 {
            0..0x8000_0000 => Ok(()),
            // A plain Windows error in another coat.
            code if code >> 16 == 0x8007 => Err(io::Error::from_raw_os_error((code & 0xffff) as i32)),
            _ => Err(io::Error::from_raw_os_error(result)),
        }
    }
}

const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
const AS_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
const AS_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
type SetTextAndNumber = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;

/// Straight from Windows, since its scripting can't do this for names in every alphabet.
fn shortcut(target: &Path, icon: (&str, i32), link: &Path) -> io::Result<()> {
    type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
    let (file, target_w, folder) = (wide(link), wide(target), wide(target.parent().unwrap_or(target)));
    let _com = com::Use::start();
    let made = com::Object::new(&SHELL_LINK, &AS_LINK)?;
    unsafe {
        com::ok(made.at::<SetText>(20)(made.0, target_w.as_ptr()))?;
        com::ok(made.at::<SetText>(9)(made.0, folder.as_ptr()))?;
        com::ok(made.at::<SetTextAndNumber>(17)(made.0, wide(icon.0).as_ptr(), icon.1))?;
        let on_disk = made.seen_as(&AS_FILE)?;
        com::ok(on_disk.at::<SetTextAndNumber>(6)(on_disk.0, file.as_ptr(), 1))
    }
}

/// What a shortcut opens, whether that's still there or not.
pub fn shortcut_target(link: &Path) -> Option<PathBuf> {
    type GetPath = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32;
    let _com = com::Use::start();
    let made = com::Object::new(&SHELL_LINK, &AS_LINK).ok()?;
    let mut path = [0u16; 1024];
    unsafe {
        let on_disk = made.seen_as(&AS_FILE).ok()?;
        com::ok(on_disk.at::<SetTextAndNumber>(5)(on_disk.0, wide(link).as_ptr(), 0)).ok()?;
        com::ok(made.at::<GetPath>(3)(made.0, path.as_mut_ptr(), path.len() as i32, ptr::null_mut(), 0)).ok()?;
    }
    let path = String::from_utf16_lossy(&path[..path.iter().position(|c| *c == 0)?]);
    (!path.is_empty()).then(|| path.into())
}

/// The program behind the desktop and the taskbar, or 0 while there's none.
pub fn shell_program() -> u32 {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), &mut pid) };
    pid
}

/// Whether the desktop belongs to the account this program runs as. On a PC with an ordinary user,
/// an administrator's name and password in Windows' question make it run as someone else.
pub fn desktop_is_mine() -> bool {
    unsafe fn user(process: HANDLE) -> Option<Vec<u64>> {
        unsafe {
            let mut token = ptr::null_mut();
            if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
                return None;
            }
            // Numbers this large keep what's in it where Windows expects it.
            let (mut data, mut len) = (vec![0u64; 64], 0);
            let good = GetTokenInformation(token, TokenUser, data.as_mut_ptr().cast(), size_of_val(&data[..]) as u32, &mut len) != 0;
            CloseHandle(token);
            good.then_some(data)
        }
    }
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, shell_program());
        if process.is_null() {
            return true;
        }
        let both = (user(process), user(GetCurrentProcess()));
        CloseHandle(process);
        let (Some(theirs), Some(mine)) = both else { return true };
        let sid = |data: &[u64]| (*data.as_ptr().cast::<TOKEN_USER>()).User.Sid;
        EqualSid(sid(&theirs), sid(&mine)) != 0
    }
}

/// Ends a program where it stands.
fn end(pid: u32) -> io::Result<()> {
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let ended = TerminateProcess(process, 1) != 0;
        let error = io::Error::last_os_error();
        WaitForSingleObject(process, 5_000);
        CloseHandle(process);
        if ended { Ok(()) } else { Err(error) }
    }
}

/// The running copies of a program, and whether any of them has a window open. One that runs for
/// someone else who's signed in counts as having one, since that can't be seen from here.
pub fn copies(program: &str) -> (Vec<u32>, bool) {
    unsafe extern "system" fn look(window: HWND, shown: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(window) != 0 && GetWindowTextLengthW(window) > 0 {
                let mut pid = 0;
                GetWindowThreadProcessId(window, &mut pid);
                (*(shown as *mut Vec<u32>)).push(pid);
            }
        }
        1
    }
    unsafe {
        let mut all = Vec::new();
        let list = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if list != INVALID_HANDLE_VALUE {
            let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(list, &mut entry);
            while more != 0 {
                let len = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
                if String::from_utf16_lossy(&entry.szExeFile[..len]).eq_ignore_ascii_case(program) {
                    all.push(entry.th32ProcessID);
                }
                more = Process32NextW(list, &mut entry);
            }
            CloseHandle(list);
        }
        let mut shown: Vec<u32> = Vec::new();
        EnumWindows(Some(look), (&raw mut shown) as LPARAM);
        let session = |pid: u32| {
            let mut id = 0;
            (ProcessIdToSessionId(pid, &mut id) != 0).then_some(id)
        };
        let mine = session(GetCurrentProcessId());
        let open = all.iter().any(|pid| shown.contains(pid) || session(*pid).is_some_and(|id| Some(id) != mine));
        (all, open)
    }
}

/// Ends every copy of a program.
pub fn end_all(program: &str) -> io::Result<()> {
    // Some of them go together with the first.
    copies(program).0.into_iter().for_each(|pid| _ = end(pid));
    if copies(program).0.is_empty() { Ok(()) } else { Err(io::Error::new(io::ErrorKind::TimedOut, format!("{program} is still running"))) }
}

/// Asks an SQLite database something, with the SQLite that's part of Windows, and returns the first
/// column of the answer. Creates a database that isn't there.
pub fn sqlite(file: &Path, question: &str) -> io::Result<Vec<String>> {
    type Open = unsafe extern "system" fn(*const c_char, *mut *mut c_void, i32, *const c_char) -> i32;
    type Prepare = unsafe extern "system" fn(*mut c_void, *const c_char, i32, *mut *mut c_void, *mut *const c_char) -> i32;
    type Text = unsafe extern "system" fn(*mut c_void, i32) -> *const c_char;
    type Simple = unsafe extern "system" fn(*mut c_void) -> i32;
    const READ_WRITE_CREATE: i32 = 2 | 4;
    const ROW: i32 = 100;
    const DONE: i32 = 101;
    let (path, question) = (CString::new(file.to_string_lossy().as_bytes())?, CString::new(question)?);
    unsafe {
        let library = Library::open("winsqlite3.dll")?;
        let open: Open = library.get(c"sqlite3_open_v2")?;
        let prepare: Prepare = library.get(c"sqlite3_prepare_v2")?;
        let text: Text = library.get(c"sqlite3_column_text")?;
        let step: Simple = library.get(c"sqlite3_step")?;
        let finish: Simple = library.get(c"sqlite3_finalize")?;
        let close: Simple = library.get(c"sqlite3_close")?;

        let (mut database, mut asked, mut all) = (ptr::null_mut(), ptr::null_mut(), Vec::new());
        let mut code = open(path.as_ptr(), &mut database, READ_WRITE_CREATE, ptr::null());
        if code == 0 {
            code = prepare(database, question.as_ptr(), -1, &mut asked, ptr::null_mut());
        }
        while code == 0 || code == ROW {
            code = step(asked);
            if code == ROW {
                let value = text(asked, 0);
                if !value.is_null() {
                    all.push(CStr::from_ptr(value).to_string_lossy().into_owned());
                }
            }
        }
        // Both take nothing for an answer.
        finish(asked);
        close(database);
        if code == DONE { Ok(all) } else { Err(io::Error::other(format!("SQLite error {code}"))) }
    }
}

/// One of Windows' libraries that not every PC has, or that only a single page needs. It's loaded
/// when it's asked for, so the app starts without it.
#[derive(Clone, Copy)]
pub struct Library(HMODULE);

unsafe impl Send for Library {}

impl Library {
    /// It stays loaded from then on.
    pub fn open(name: &str) -> io::Result<Library> {
        let library = unsafe { LoadLibraryExW(wide(name).as_ptr(), ptr::null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32) };
        if library.is_null() { Err(io::Error::last_os_error()) } else { Ok(Library(library)) }
    }

    /// `F` has to be the type of the function with this name.
    pub unsafe fn get<F: Copy>(&self, name: &CStr) -> io::Result<F> {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        let found = unsafe { GetProcAddress(self.0, name.as_ptr().cast()) }.ok_or_else(io::Error::last_os_error)?;
        Ok(unsafe { mem::transmute_copy(&found) })
    }
}

/// Whether Windows itself calls the charger too weak. None if it doesn't say.
pub fn weak_charger() -> Option<bool> {
    const POWER: GUID = GUID::from_u128(0x1394825d_62ce_4364_98d5_aa28c7fbd15b);
    const INADEQUATE: i32 = 1;
    type Make = unsafe extern "system" fn(*const u16, u32, *mut *mut c_void) -> i32;
    type Drop = unsafe extern "system" fn(*mut c_void) -> i32;
    type Find = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type Get = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
    let _com = com::Use::start();
    let library = Library::open("combase.dll").ok()?;
    let name = wide("Windows.System.Power.PowerManager");
    unsafe {
        let (make, find, drop): (Make, Find, Drop) = (library.get(c"WindowsCreateString").ok()?, library.get(c"RoGetActivationFactory").ok()?, library.get(c"WindowsDeleteString").ok()?);
        let (mut text, mut made, mut state) = (ptr::null_mut(), ptr::null_mut(), 0);
        com::ok(make(name.as_ptr(), name.len() as u32 - 1, &mut text)).ok()?;
        let found = find(text, &POWER, &mut made);
        drop(text);
        com::ok(found).ok()?;
        let power = com::Object(made);
        com::ok(power.at::<Get>(12)(power.0, &mut state)).ok()?;
        Some(state == INADEQUATE)
    }
}

/// Whether the PC runs on its charger, and how full its battery is in percent if it has one.
pub fn power() -> (bool, Option<u32>) {
    unsafe {
        let mut now: SYSTEM_POWER_STATUS = mem::zeroed();
        GetSystemPowerStatus(&mut now);
        // 128 stands for no battery, and 255 for not knowing.
        let battery = now.BatteryFlag & 128 == 0 && now.BatteryLifePercent <= 100;
        (now.ACLineStatus != 0, battery.then_some(now.BatteryLifePercent.into()))
    }
}

/// Ends the program behind the taskbar. Windows starts it again by itself, and it reads its
/// settings anew.
pub fn restart_shell() -> io::Result<()> {
    let old = shell_program();
    end(old)?;
    let since = std::time::Instant::now();
    let mut helped = false;
    while [0, old].contains(&shell_program()) {
        if since.elapsed().as_secs() >= 5 && !std::mem::replace(&mut helped, true) {
            let _ = std::process::Command::new("explorer.exe").spawn();
        }
        if since.elapsed().as_secs() >= 20 {
            return Err(io::Error::new(io::ErrorKind::TimedOut, "The desktop didn't come back within 20 seconds"));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Ok(())
}

/// The part of a window's screen that the taskbar leaves free: left, top, right and bottom.
pub fn work_area(window: isize) -> Option<[i32; 4]> {
    // For trying a screen of another size, such as 800x560. In a file, it can change on the way.
    #[cfg(feature = "dev")]
    if let Ok(size) = std::env::var("PM_INSTALLER_SCREEN").map(|s| fs::read_to_string(&s).unwrap_or(s).trim().to_owned()) {
        let (w, h) = size.split_once('x')?;
        return Some([0, 0, w.parse().ok()?, h.parse().ok()?]);
    }
    unsafe {
        let mut info: MONITORINFO = mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        (GetMonitorInfoW(MonitorFromWindow(window as HWND, MONITOR_DEFAULTTONEAREST), &mut info) != 0).then(|| [info.rcWork.left, info.rcWork.top, info.rcWork.right, info.rcWork.bottom])
    }
}

/// Something about the PC that Windows tells every window.
pub enum Changed {
    /// The resolution changed, a screen came or went, or the taskbar moved.
    Screen,
    /// A drive was plugged in or pulled out.
    Drives,
    /// So was something else, or a device got its driver.
    Devices,
}

static CHANGED: OnceLock<Box<dyn Fn(Changed) + Send + Sync>> = OnceLock::new();
static WINDOW: OnceLock<isize> = OnceLock::new();

/// When what the window is hearing about right now happened, in milliseconds.
pub fn message_time() -> u32 {
    unsafe { GetMessageTime() as u32 }
}

/// Whether the screen feels fingers.
pub fn touch_screen() -> bool {
    unsafe { GetSystemMetrics(SM_MAXIMUMTOUCHES) > 0 }
}

/// Keeps the Start menu from opening when the Windows key is let go: it only does that when nothing
/// else was pressed in between, and no keyboard has this key.
pub fn only_a_key() {
    const NONE: u16 = 0xe8;
    let key = |up: u32| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: NONE, wScan: 0, dwFlags: up, time: 0, dwExtraInfo: 0 } } };
    let both = [key(0), key(KEYEVENTF_KEYUP)];
    unsafe { SendInput(2, both.as_ptr(), size_of::<INPUT>() as i32) };
}

/// PM Installer's own window, once it's there.
pub fn own_window() -> Option<isize> {
    WINDOW.get().copied()
}

/// Calls `tell` whenever that happens.
pub fn watch(window: isize, tell: impl Fn(Changed) + Send + Sync + 'static) {
    unsafe extern "system" fn look(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        const DBT_DEVICEARRIVAL: usize = 0x8000;
        const DBT_DEVICEREMOVECOMPLETE: usize = 0x8004;
        const DBT_DEVNODES_CHANGED: usize = 0x0007;
        let changed = match message {
            WM_DISPLAYCHANGE => Some(Changed::Screen),
            WM_SETTINGCHANGE if w == SPI_SETWORKAREA as usize => Some(Changed::Screen),
            WM_DEVICECHANGE if [DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE].contains(&w) => Some(Changed::Drives),
            WM_DEVICECHANGE if w == DBT_DEVNODES_CHANGED => Some(Changed::Devices),
            WM_INPUT => {
                crate::check::pad::heard(l);
                None
            }
            _ => None,
        };
        if let (Some(changed), Some(tell)) = (changed, CHANGED.get()) {
            tell(changed);
        }
        unsafe { DefSubclassProc(window, message, w, l) }
    }
    let _ = CHANGED.set(Box::new(tell));
    let _ = WINDOW.set(window);
    unsafe { SetWindowSubclass(window as HWND, Some(look), 1, 0) };
}

/// Keeps the PC awake while this thread wants it to be.
pub fn stay_awake(on: bool) {
    let flags = if on { ES_CONTINUOUS | ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { ES_CONTINUOUS };
    unsafe { SetThreadExecutionState(flags) };
}

/// Local date and time as `2026-12-22` and `14-05-09`.
pub fn now() -> (String, String) {
    let t = unsafe {
        let mut t = mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    (format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay), format!("{:02}-{:02}-{:02}", t.wHour, t.wMinute, t.wSecond))
}

/// What Windows calls this PC's time zone, whatever its language.
pub fn zone() -> String {
    let info = unsafe {
        let mut info = mem::zeroed();
        GetDynamicTimeZoneInformation(&mut info);
        info
    };
    let name = info.TimeZoneKeyName;
    String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or_default())
}

/// Moves the clock by this many seconds.
pub fn move_clock(seconds: f64) -> io::Result<()> {
    unsafe {
        let mut now: FILETIME = mem::zeroed();
        GetSystemTimePreciseAsFileTime(&mut now);
        let there = ((now.dwHighDateTime as i64) << 32 | now.dwLowDateTime as i64) + (seconds * 1e7) as i64;
        let there = FILETIME { dwHighDateTime: (there >> 32) as u32, dwLowDateTime: there as u32 };
        let mut time: SYSTEMTIME = mem::zeroed();
        if FileTimeToSystemTime(&there, &mut time) == 0 || SetSystemTime(&time) == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

/// The icons on the desktop have changed.
pub fn redraw_desktop() {
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST | SHCNF_FLUSH, ptr::null(), ptr::null()) };
}

/// The picture on the desktop. Empty for a plain colour.
pub fn wallpaper() -> String {
    let mut name = [0u16; 1024];
    unsafe { SystemParametersInfoW(SPI_GETDESKWALLPAPER, name.len() as u32, name.as_mut_ptr().cast(), 0) };
    String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or_default())
}

pub fn set_wallpaper(picture: &str) -> io::Result<()> {
    let set = unsafe { SystemParametersInfoW(SPI_SETDESKWALLPAPER, 0, wide(picture).as_mut_ptr().cast(), SPIF_UPDATEINIFILE | SPIF_SENDCHANGE) };
    if set == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// One of Windows' effects, 1 for on. `ask` is one of the `SPI_GET` numbers for a yes or no.
pub fn effect(ask: u32) -> Option<u32> {
    let mut on: BOOL = 0;
    (unsafe { SystemParametersInfoW(ask, 0, (&raw mut on).cast(), 0) } != 0).then_some((on != 0) as u32)
}

pub fn set_effect(tell: u32, on: u32) -> io::Result<()> {
    // These take the value itself where others take a pointer to it.
    let set = unsafe { SystemParametersInfoW(tell, 0, on as usize as *mut c_void, SPIF_UPDATEINIFILE) };
    if set == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Whether windows grow and shrink when they're opened and closed.
pub fn window_animation() -> Option<u32> {
    let mut info = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: 0 };
    (unsafe { SystemParametersInfoW(SPI_GETANIMATION, info.cbSize, (&raw mut info).cast(), 0) } != 0).then_some((info.iMinAnimate != 0) as u32)
}

pub fn set_window_animation(on: u32) -> io::Result<()> {
    let mut info = ANIMATIONINFO { cbSize: size_of::<ANIMATIONINFO>() as u32, iMinAnimate: on as i32 };
    let set = unsafe { SystemParametersInfoW(SPI_SETANIMATION, info.cbSize, (&raw mut info).cast(), SPIF_UPDATEINIFILE) };
    if set == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Tells every open window that some of Windows' settings changed.
pub fn settings_changed(what: &str) {
    let what = wide(what);
    unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as LPARAM, SMTO_ABORTIFHUNG, 200, ptr::null_mut()) };
}

/// The kind of file this PC hibernates to: 1 for a small one, 2 for a full one, 0 for none.
pub fn hibernation() -> u32 {
    unsafe {
        let mut can: SYSTEM_POWER_CAPABILITIES = mem::zeroed();
        if GetPwrCapabilities(&mut can) && can.HiberFilePresent { can.HiberFileType as u32 } else { 0 }
    }
}

/// Fills in names between percent signs, such as `%ProgramFiles%`.
pub fn expand(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        match after.split_once('%').and_then(|(name, more)| Some((std::env::var(name).ok()?, more))) {
            Some((value, more)) => {
                out.push_str(&value);
                rest = more;
            }
            None => {
                out.push('%');
                rest = after;
            }
        }
    }
    out + rest
}

/// Such as 19045. Windows 11 still calls itself 10, but its builds start at 22000.
pub fn build() -> u32 {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    key.and_then(|k| k.get_value::<String, _>("CurrentBuild")).ok().and_then(|b| b.parse().ok()).unwrap_or(0)
}

/// Such as `Windows 10 build 19045, 8 GB memory`.
pub fn version() -> String {
    let build = build();
    let name = if build >= 22000 { "11" } else { "10" };
    format!("Windows {name} build {build}, {:.0} GB memory", memory().0 as f64 / (1u64 << 30) as f64)
}

/// Waits until another program has ended, for ten seconds at most.
pub fn wait_for(pid: u32) {
    unsafe {
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !process.is_null() {
            WaitForSingleObject(process, 10_000);
            CloseHandle(process);
        }
    }
}

/// The product name stored inside an exe.
pub fn product_name(path: &Path) -> Option<String> {
    about(path, "ProductName")
}

/// A line of what an exe says about itself, such as `ProductVersion`.
pub fn about(path: &Path, what: &str) -> Option<String> {
    unsafe {
        let path = wide(path);
        let size = GetFileVersionInfoSizeW(path.as_ptr(), ptr::null_mut());
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let find = |key: &str| {
            let (mut at, mut len) = (ptr::null_mut(), 0);
            (VerQueryValueW(data.as_ptr().cast(), wide(key).as_ptr(), &mut at, &mut len) != 0 && len > 0).then_some((at, len))
        };
        let (langs, _) = find("\\VarFileInfo\\Translation").filter(|(_, len)| *len >= 4)?;
        let [lang, page] = *langs.cast::<[u16; 2]>();
        let (text, len) = find(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{what}"))?;
        let name = String::from_utf16_lossy(std::slice::from_raw_parts(text.cast::<u16>(), len as usize));
        let name = name.trim_matches(['\0', ' ']).to_owned();
        (!name.is_empty()).then_some(name)
    }
}
