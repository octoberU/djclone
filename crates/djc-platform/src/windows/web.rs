//! Downloads with Windows' own HTTP client, which knows the proxy and the certificates of the system.

use std::ffi::c_void;
use std::io::{self, Read};
use windows::Win32::Networking::WinHttp::*;
use windows::core::{HSTRING, PCWSTR, w};

/// Milliseconds. Pausing a download can take as long as the last one.
const TIMEOUTS: [i32; 4] = [15_000, 15_000, 15_000, 20_000];

struct Handle(*mut c_void);

// SAFETY: WinHTTP handles are not tied to a thread.
unsafe impl Send for Handle {}

impl Handle {
    fn new(raw: *mut c_void) -> io::Result<Self> {
        if raw.is_null() { Err(io::Error::last_os_error()) } else { Ok(Self(raw)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { _ = WinHttpCloseHandle(self.0) };
    }
}

pub struct Web(Handle);

/// The body of an answer. Fields go before their parents, so they are closed in the right order.
pub struct Reply {
    request: Handle,
    _server: Handle,
    /// 200 for the whole file, 206 for the part that was asked for.
    pub status: u32,
    /// Where the part starts.
    pub from: u64,
}

impl Web {
    pub fn new() -> io::Result<Self> {
        let [resolve, connect, send, receive] = TIMEOUTS;
        unsafe {
            let kind = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
            let web = Handle::new(WinHttpOpen(w!("DJ Clone"), kind, PCWSTR::null(), PCWSTR::null(), 0))?;
            WinHttpSetTimeouts(web.0, resolve, connect, send, receive)?;
            Ok(Self(web))
        }
    }

    /// Asks for a file, or for the rest of it after `from` bytes. Follows redirects.
    pub fn get(&self, url: &str, from: u64) -> io::Result<Reply> {
        let bad = || io::Error::new(io::ErrorKind::InvalidInput, format!("{url} is not a web address"));
        let (scheme, rest) = url.split_once("://").ok_or_else(bad)?;
        let secure = match scheme {
            "https" => true,
            "http" => false,
            _ => return Err(bad()),
        };
        let (server, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (server, port) = match server.split_once(':') {
            Some((server, port)) => (server, port.parse().map_err(|_| bad())?),
            None => (server, if secure { 443 } else { 80 }),
        };
        unsafe {
            let server = Handle::new(WinHttpConnect(self.0.0, &HSTRING::from(server), port, 0))?;
            let flags = if secure { WINHTTP_FLAG_SECURE } else { WINHTTP_OPEN_REQUEST_FLAGS(0) };
            let request = Handle::new(WinHttpOpenRequest(
                server.0,
                w!("GET"),
                &HSTRING::from(path),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            ))?;
            let range: Vec<u16> = format!("Range: bytes={from}-").encode_utf16().collect();
            WinHttpSendRequest(request.0, (from > 0).then_some(&range), None, 0, 0, 0)?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())?;
            let mut reply = Reply { request, _server: server, status: 0, from: 0 };
            reply.status = reply.header(WINHTTP_QUERY_STATUS_CODE).and_then(|s| s.parse().ok()).unwrap_or(0);
            if reply.status == 206 {
                // Such as `bytes 100-199/200`.
                let range = reply.header(WINHTTP_QUERY_CONTENT_RANGE).unwrap_or_default();
                let start = range.trim_start_matches("bytes ").split('-').next().and_then(|s| s.parse().ok());
                reply.from = start.ok_or_else(|| io::Error::other("the server sent an unknown part"))?;
            }
            Ok(reply)
        }
    }
}

impl Reply {
    fn header(&self, which: u32) -> Option<String> {
        let mut text = [0u16; 128];
        let mut bytes = size_of_val(&text) as u32;
        let to = Some(text.as_mut_ptr().cast());
        unsafe { WinHttpQueryHeaders(self.request.0, which, PCWSTR::null(), to, &mut bytes, std::ptr::null_mut()) }
            .ok()?;
        String::from_utf16(&text[..bytes as usize / 2]).ok()
    }
}

impl Read for Reply {
    fn read(&mut self, to: &mut [u8]) -> io::Result<usize> {
        let mut read = 0;
        let most = to.len().min(u32::MAX as usize) as u32;
        unsafe { WinHttpReadData(self.request.0, to.as_mut_ptr().cast(), most, &mut read)? };
        Ok(read as usize)
    }
}
