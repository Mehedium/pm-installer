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

/// The site an address belongs to.
pub fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split(['/', '?', ':']).next().unwrap_or(rest)
}

/// What a server said, with the contents still to be read.
pub struct Answer {
    /// The session, the connection and the request.
    handles: [Handle; 3],
    url: String,
}

/// Fetches `url`, handing over each piece as it arrives.
pub fn get(url: &str, take: &mut dyn FnMut(&[u8]) -> Result<(), Trouble>) -> Result<(), Trouble> {
    let answer = ask(url, "")?;
    if answer.code() == 200 { answer.read(take) } else { Err(answer.refused()) }
}

/// Asks for `url`, with extra header lines if there are any. Any answer at all is a success.
pub fn ask(url: &str, headers: &str) -> Result<Answer, Trouble> {
    let handles = unsafe { open(url, headers) }.map_err(|e| explain(&e, url))?;
    Ok(Answer { handles, url: url.to_owned() })
}

impl Answer {
    fn request(&self) -> *mut c_void {
        self.handles[2].0
    }

    pub fn code(&self) -> u32 {
        let (mut value, mut len) = (0u32, 4u32);
        let ok = unsafe { WinHttpQueryHeaders(self.request(), WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, ptr::null(), (&raw mut value).cast(), &mut len, ptr::null_mut()) };
        if ok == 0 { 0 } else { value }
    }

    /// A header line's value, or nothing.
    pub fn header(&self, name: &str) -> String {
        let mut text = vec![0u16; 4096];
        let mut len = text.len() as u32 * 2;
        let ok = unsafe { WinHttpQueryHeaders(self.request(), WINHTTP_QUERY_CUSTOM, wide(name).as_ptr(), text.as_mut_ptr().cast(), &mut len, ptr::null_mut()) };
        if ok == 0 { String::new() } else { String::from_utf16_lossy(&text[..len as usize / 2]).trim().to_owned() }
    }

    /// The full size, 0 if the server doesn't say.
    pub fn size(&self) -> u64 {
        self.header("Content-Length").parse().unwrap_or(0)
    }

    /// Where it came from in the end, which is another address after a redirect.
    pub fn address(&self) -> String {
        let mut text = vec![0u16; 4096];
        let mut len = text.len() as u32 * 2;
        let ok = unsafe { WinHttpQueryOption(self.request(), WINHTTP_OPTION_URL, text.as_mut_ptr().cast(), &mut len) };
        if ok == 0 { self.url.clone() } else { String::from_utf16_lossy(&text[..len as usize / 2]).trim_end_matches('\0').to_owned() }
    }

    pub fn read(&self, take: &mut dyn FnMut(&[u8]) -> Result<(), Trouble>) -> Result<(), Trouble> {
        let total = self.size();
        let mut piece = vec![0u8; 64 << 10];
        let mut got = 0u64;
        loop {
            let mut n = 0;
            check(unsafe { WinHttpReadData(self.request(), piece.as_mut_ptr().cast(), piece.len() as u32, &mut n) }).map_err(|e| explain(&e, &self.url))?;
            if n == 0 {
                break;
            }
            got += n as u64;
            take(&piece[..n as usize])?;
        }
        if total > 0 && got != total {
            return Err(Trouble::new("The download was cut short", "The connection dropped before all of it arrived.", "Check the internet connection and try again.").fact("Address", &self.url).fact("Received", format!("{got} of {total} bytes")));
        }
        Ok(())
    }

    /// All of it as text, unless that's more than `most` bytes.
    pub fn text(&self, most: usize) -> Result<String, Trouble> {
        let mut text = Vec::new();
        self.read(&mut |piece| {
            text.extend_from_slice(piece);
            if text.len() > most { Err(Trouble::new("The answer makes no sense", format!("{} sent far more than was asked for.", host(&self.url)), "Try again later.").fact("Address", &self.url)) } else { Ok(()) }
        })?;
        Ok(String::from_utf8_lossy(&text).into_owned())
    }

    /// Why there's no file in this answer.
    pub fn refused(&self) -> Trouble {
        let (code, host) = (self.code(), host(&self.url));
        let trouble = match code {
            300..=399 => Trouble::new("That link isn't safe", format!("{host} passes it on to an address without encryption, where someone could swap the file on its way."), "Look on the app's site for a download link that starts with https."),
            404 | 410 => Trouble::new("There's nothing at that link", format!("{host} says the file isn't there. It was moved or removed."), "Open the app's site, and copy the link of its download button again."),
            400..=499 => Trouble::new(format!("{host} refused"), "Some sites only let a browser download, or want you to sign in first.", "Download the file in a browser, then pick it with Choose file or Replace."),
            _ => Trouble::new("The download page had a problem", format!("{host} answered with an error instead of the file. That's on its side and usually passes."), "Try again in a few minutes."),
        };
        trouble.fact("Address", &self.url).fact("Answer", code)
    }
}

unsafe fn open(url: &str, headers: &str) -> io::Result<[Handle; 3]> {
    // The dev build may talk to a test server on this PC, nothing else.
    let local = cfg!(feature = "dev").then(|| url.strip_prefix("http://127.0.0.1:")).flatten();
    let (host, port, path, secure) = if let Some((port, path)) = local.and_then(|rest| rest.split_once('/')) {
        ("127.0.0.1", port.parse().map_err(io::Error::other)?, path, 0)
    } else {
        let (host, path) = url.strip_prefix("https://").and_then(|r| r.split_once('/')).ok_or(io::ErrorKind::InvalidInput)?;
        let (host, port) = match host.split_once(':') {
            Some((host, port)) => (host, port.parse().map_err(io::Error::other)?),
            None => (host, INTERNET_DEFAULT_HTTPS_PORT),
        };
        (host, port, path, WINHTTP_FLAG_SECURE)
    };
    unsafe {
        // Some sites pick the file by the system. This says the same on every PC.
        const NAME: &str = concat!("PM-Installer/", env!("CARGO_PKG_VERSION"), " (Windows NT 10.0; Win64; x64)");
        let session = Handle::new(WinHttpOpen(wide(NAME).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, ptr::null(), ptr::null(), 0))?;
        check(WinHttpSetTimeouts(session.0, 8_000, 8_000, 15_000, 15_000))?;
        let connection = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let request = Handle::new(WinHttpOpenRequest(connection.0, wide("GET").as_ptr(), wide(format!("/{path}")).as_ptr(), ptr::null(), ptr::null(), ptr::null(), secure))?;
        let lines = wide(headers);
        let (lines, len) = if headers.is_empty() { (ptr::null(), 0) } else { (lines.as_ptr(), lines.len() as u32 - 1) };
        check(WinHttpSendRequest(request.0, lines, len, ptr::null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(request.0, ptr::null_mut()))?;
        Ok([session, connection, request])
    }
}

fn explain(e: &io::Error, url: &str) -> Trouble {
    let code = e.raw_os_error().unwrap_or(0) as u32;
    let host = host(url);
    let (what, why, fix) = match code {
        ERROR_WINHTTP_NAME_NOT_RESOLVED | ERROR_WINHTTP_CANNOT_CONNECT => (format!("Couldn't reach {host}"), "This PC isn't online, its network blocks that site, or there's no such site.".to_owned(), "Connect it to the internet and try again. Everything else works without it."),
        ERROR_WINHTTP_TIMEOUT => (format!("{host} didn't answer in time"), "The connection is very slow or keeps dropping.".into(), "Try again on a better connection."),
        ERROR_WINHTTP_SECURE_FAILURE => ("The secure connection failed".into(), "Windows didn't accept the site's certificate. A wrong date on this PC is the usual reason, or an antivirus that inspects web traffic.".into(), "Check this PC's date and time, then try again."),
        ERROR_WINHTTP_CONNECTION_ERROR => ("The connection was cut".into(), format!("Something between this PC and {host} closed it, such as a firewall or weak Wi-Fi."), "Try again, or use another network."),
        ERROR_WINHTTP_REDIRECT_FAILED => ("That link leads nowhere".into(), format!("{host} keeps passing it on, or passes it on to an address without encryption."), "Open the app's site, and copy the link of its download button again."),
        _ => ("The download failed".into(), "Windows couldn't complete the connection.".into(), "Check the internet connection and the link, and try again."),
    };
    Trouble::new(what, why, fix).fact("Address", url).fact("Network error", code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_site() {
        for (url, site) in [("https://github.com/a/b", "github.com"), ("https://a.example:8443?x=/", "a.example"), ("http://127.0.0.1:80/", "127.0.0.1")] {
            assert_eq!(host(url), site);
        }
    }
}
