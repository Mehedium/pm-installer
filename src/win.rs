//! The few Windows calls the standard library doesn't cover.

use crate::{pc::Disk, trouble::Trouble};
use std::{
    ffi::{OsStr, c_void},
    fs, io, mem,
    os::windows::ffi::OsStrExt,
    path::{Path, PathBuf},
    ptr,
    sync::OnceLock,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::*,
    System::{
        Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize},
        IO::DeviceIoControl,
        Ioctl::{DEVICE_SEEK_PENALTY_DESCRIPTOR, IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_DEVICE_DESCRIPTOR, STORAGE_PROPERTY_ID, STORAGE_PROPERTY_QUERY, StorageDeviceProperty, StorageDeviceSeekPenaltyProperty},
        JobObjects::*,
        Power::{ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState},
        SystemInformation::{GetLocalTime, GlobalMemoryStatusEx, MEMORYSTATUSEX},
        Threading::*,
        TpmBaseServices::{TPM_DEVICE_INFO, Tbsi_GetDeviceInfo},
    },
    UI::{
        Shell::{DefSubclassProc, SetWindowSubclass},
        WindowsAndMessaging::{SPI_SETWORKAREA, WM_DISPLAYCHANGE, WM_SETTINGCHANGE},
    },
};
use windows_sys::core::GUID;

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

impl Program {
    /// Starts `command` in `dir`. With `output`, it gets no window and writes there instead.
    pub fn start(command: &str, dir: &Path, output: Option<&Path>) -> io::Result<Program> {
        unsafe {
            let mut startup: STARTUPINFOW = mem::zeroed();
            startup.cb = size_of::<STARTUPINFOW>() as u32;
            let mut flags = CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT;
            let mut file = ptr::null_mut();
            if let Some(path) = output {
                let inherit = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, lpSecurityDescriptor: ptr::null_mut(), bInheritHandle: 1 };
                file = CreateFileW(wide(path).as_ptr(), GENERIC_WRITE, FILE_SHARE_READ | FILE_SHARE_WRITE, &inherit, CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, ptr::null_mut());
                if file == INVALID_HANDLE_VALUE {
                    return Err(io::Error::last_os_error());
                }
                startup.dwFlags = STARTF_USESTDHANDLES;
                startup.hStdOutput = file;
                startup.hStdError = file;
                flags |= CREATE_NO_WINDOW;
            }
            let job = CreateJobObjectW(ptr::null(), ptr::null());
            let mut info: PROCESS_INFORMATION = mem::zeroed();
            let mut line = wide(command);
            let ok = CreateProcessW(ptr::null(), line.as_mut_ptr(), ptr::null(), ptr::null(), output.is_some() as i32, flags, ptr::null(), wide(dir).as_ptr(), &startup, &mut info);
            let error = io::Error::last_os_error();
            if !file.is_null() {
                CloseHandle(file);
            }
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

    /// Whether anything it started is still running.
    pub fn busy(&self) -> bool {
        unsafe {
            let mut info: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = mem::zeroed();
            let ok = QueryInformationJobObject(self.job, JobObjectBasicAccountingInformation, (&raw mut info).cast(), size_of_val(&info) as u32, ptr::null_mut());
            ok != 0 && info.ActiveProcesses > 0
        }
    }

    pub fn stop(&self) {
        unsafe { TerminateJobObject(self.job, 1223) };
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
        let disk = CreateFileW(wide(format!("\\\\.\\{drive}")).as_ptr(), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, ptr::null(), OPEN_EXISTING, 0, ptr::null_mut());
        if disk == INVALID_HANDLE_VALUE {
            return Disk::Ssd;
        }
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

/// Straight from Windows, since its scripting can't do this for names in every alphabet.
fn shortcut(target: &Path, icon: (&str, i32), link: &Path) -> io::Result<()> {
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const AS_LINK: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const AS_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    type Ask = unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32;
    type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
    type SetTextAndNumber = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;

    /// One of Windows' objects. It starts with a pointer to the list of its functions.
    struct Object(*mut c_void);
    impl Object {
        /// `F` has to be the type of the function at this place.
        unsafe fn at<F: Copy>(&self, place: usize) -> F {
            unsafe { (*self.0.cast::<*const F>()).add(place).read() }
        }
    }
    impl Drop for Object {
        fn drop(&mut self) {
            unsafe { self.at::<unsafe extern "system" fn(*mut c_void) -> u32>(2)(self.0) };
        }
    }
    struct Com(bool);
    impl Drop for Com {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    let ok = |result: i32| match result as u32 {
        0..0x8000_0000 => Ok(()),
        // A plain Windows error in another coat.
        code if code >> 16 == 0x8007 => Err(io::Error::from_raw_os_error((code & 0xffff) as i32)),
        _ => Err(io::Error::from_raw_os_error(result)),
    };
    let (file, target_w, folder) = (wide(link), wide(target), wide(target.parent().unwrap_or(target)));
    unsafe {
        // Dropped last, after the objects.
        let _com = Com(CoInitializeEx(ptr::null(), COINIT_APARTMENTTHREADED as u32) >= 0);
        let mut made = ptr::null_mut();
        ok(CoCreateInstance(&SHELL_LINK, ptr::null_mut(), CLSCTX_INPROC_SERVER, &AS_LINK, &mut made))?;
        let shell_link = Object(made);
        ok(shell_link.at::<SetText>(20)(shell_link.0, target_w.as_ptr()))?;
        ok(shell_link.at::<SetText>(9)(shell_link.0, folder.as_ptr()))?;
        ok(shell_link.at::<SetTextAndNumber>(17)(shell_link.0, wide(icon.0).as_ptr(), icon.1))?;
        let mut made = ptr::null_mut();
        ok(shell_link.at::<Ask>(0)(shell_link.0, &AS_FILE, &mut made))?;
        let on_disk = Object(made);
        ok(on_disk.at::<SetTextAndNumber>(6)(on_disk.0, file.as_ptr(), 1))
    }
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

static SCREEN_CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Calls `tell` when the resolution changes, a screen comes or goes, or the taskbar moves.
pub fn watch_screen(window: isize, tell: impl Fn() + Send + Sync + 'static) {
    unsafe extern "system" fn look(window: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
        if (message == WM_DISPLAYCHANGE || message == WM_SETTINGCHANGE && w == SPI_SETWORKAREA as usize)
            && let Some(tell) = SCREEN_CHANGED.get()
        {
            tell();
        }
        unsafe { DefSubclassProc(window, message, w, l) }
    }
    let _ = SCREEN_CHANGED.set(Box::new(tell));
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

/// Such as `Windows 10.0 build 19045, 8 GB memory`.
pub fn version() -> String {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let key = RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion");
    let get = |name: &str| key.as_ref().ok().and_then(|k| k.get_value::<String, _>(name).ok()).unwrap_or_default();
    // Windows 11 still calls itself 10 here. Its builds start at 22000.
    let build = get("CurrentBuild");
    let name = if build.parse::<u32>().is_ok_and(|b| b >= 22000) { "11" } else { "10" };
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
