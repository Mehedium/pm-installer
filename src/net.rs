//! Downloads over HTTPS with Windows' own WinHTTP, so no network library is needed.

use crate::{trouble::Trouble, win::wide};
use std::{ffi::c_void, io, ptr};
use windows_sys::Win32::Networking::WinHttp::*;

/// Closes itself.
struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Result<Handle, io::Error> {
        if h.is_null() { Err(io::Error::last_os_error()) } else { Ok(Handle(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn check(ok: i32) -> io::Result<()> {
    if ok == 0 { Err(io::Error::last_os_error()) } else { Ok(()) }
}

/// Fetches `url`, handing over each piece as it arrives with the full size, 0 if unknown.
pub fn get(url: &str, take: &mut dyn FnMut(&[u8], u64) -> Result<(), Trouble>) -> Result<(), Trouble> {
    let failed = |e: io::Error| explain(&e).fact("Address", url);
    unsafe {
        let request = open(url).map_err(failed)?;
        let number = |what: u32| {
            let (mut value, mut len) = (0u32, 4u32);
            let ok = WinHttpQueryHeaders(request[2].0, what | WINHTTP_QUERY_FLAG_NUMBER, ptr::null(), (&raw mut value).cast(), &mut len, ptr::null_mut());
            if ok == 0 { 0 } else { value }
        };
        match number(WINHTTP_QUERY_STATUS_CODE) {
            200 => {}
            404 => return Err(Trouble::new("No update information found", "The download page answered, but it has no released version.", "Try again later, or look at the project's page.").fact("Address", url).fact("Answer", 404)),
            code => return Err(Trouble::new("The download page had a problem", "It answered with an error instead of the file. That's on its side and usually passes.", "Try again in a few minutes.").fact("Address", url).fact("Answer", code)),
        }
        let total = number(WINHTTP_QUERY_CONTENT_LENGTH) as u64;
        let mut piece = vec![0u8; 64 << 10];
        let mut got = 0u64;
        loop {
            let mut n = 0;
            check(WinHttpReadData(request[2].0, piece.as_mut_ptr().cast(), piece.len() as u32, &mut n)).map_err(failed)?;
            if n == 0 {
                break;
            }
            got += n as u64;
            take(&piece[..n as usize], total)?;
        }
        if total > 0 && got != total {
            return Err(Trouble::new("The download was cut short", "The connection dropped before all of it arrived.", "Check the internet connection and try again.").fact("Address", url).fact("Received", format!("{got} of {total} bytes")));
        }
    }
    Ok(())
}

/// The session, connection and request, with the answer's headers in.
unsafe fn open(url: &str) -> io::Result<[Handle; 3]> {
    // The dev build may talk to a test server on this PC, nothing else.
    let local = cfg!(feature = "dev").then(|| url.strip_prefix("http://127.0.0.1:")).flatten();
    let (host, port, path, secure) = if let Some((port, path)) = local.and_then(|rest| rest.split_once('/')) {
        ("127.0.0.1", port.parse().map_err(io::Error::other)?, path, 0)
    } else {
        let (host, path) = url.strip_prefix("https://").and_then(|r| r.split_once('/')).ok_or(io::ErrorKind::InvalidInput)?;
        (host, INTERNET_DEFAULT_HTTPS_PORT, path, WINHTTP_FLAG_SECURE)
    };
    unsafe {
        let session = Handle::new(WinHttpOpen(wide(concat!("PM-Installer/", env!("CARGO_PKG_VERSION"))).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, ptr::null(), ptr::null(), 0))?;
        check(WinHttpSetTimeouts(session.0, 8_000, 8_000, 15_000, 15_000))?;
        let connection = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), wide(format!("/{path}")).as_ptr(), ptr::null(), ptr::null(), ptr::null(), secure))?;
        check(WinHttpSendRequest(request.0, ptr::null(), 0, ptr::null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, ptr::null_mut()))?;
        Ok([session, connection, request])
    }
}

fn explain(e: &io::Error) -> Trouble {
    let code = e.raw_os_error().unwrap_or(0) as u32;
    let (what, why, fix) = match code {
        ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT => ("Couldn't reach GitHub", "This PC isn't online, or its network blocks github.com.", "Connect it to the internet and try again. Everything else works without it."),
        ERROR_WINHTTP_TIMEOUT => ("GitHub didn't answer in time", "The connection is very slow or keeps dropping.", "Try again on a better connection."),
        ERROR_WINHTTP_SECURE_FAILURE => ("The secure connection failed", "Windows didn't accept the site's certificate. A wrong date on this PC is the usual reason, or an antivirus that inspects web traffic.", "Check this PC's date and time, then try again."),
        ERROR_WINHTTP_CONNECTION_ERROR => ("The connection was cut", "Something between this PC and GitHub closed it, such as a firewall or weak Wi-Fi.", "Try again, or use another network."),
        _ => ("The download failed", "Windows couldn't complete the connection.", "Check the internet connection and try again."),
    };
    Trouble::new(what, why, fix).fact("Network error", code)
}
