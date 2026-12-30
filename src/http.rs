//! Plain HTTPS requests through Windows' own WinHTTP.

use crate::win::wide;
use std::{ffi::c_void, ptr::{null, null_mut}};
use windows_sys::Win32::Networking::WinHttp::*;

/// Says what the program is and nothing about who runs it.
const AGENT: &str = concat!("LyricStatus/", env!("CARGO_PKG_VERSION"));
/// Longer answers than this are cut off. Nothing asked for here comes close.
const MOST: usize = 8 << 20;

struct Handle(*mut c_void);

impl Handle {
    fn new(p: *mut c_void) -> Option<Self> {
        (!p.is_null()).then_some(Self(p))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// One server. The connection stays open between requests.
pub struct Host {
    // Closed in this order.
    server: Handle,
    _session: Handle,
}

pub struct Reply {
    pub status: u32,
    pub body: String,
    /// Seconds the server asks to wait before the next request.
    pub wait: Option<f64>,
}

impl Host {
    pub fn new(name: &str) -> Option<Self> {
        unsafe {
            let session = Handle::new(WinHttpOpen(wide(AGENT).as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0))?;
            WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 20_000);
            let zip = WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE;
            WinHttpSetOption(session.0, WINHTTP_OPTION_DECOMPRESSION, (&raw const zip).cast(), 4);
            let server = Handle::new(WinHttpConnect(session.0, wide(name).as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
            Some(Self { server, _session: session })
        }
    }

    /// None when the server could not be reached. Redirects are never followed,
    /// so nothing in `headers` can end up anywhere else.
    pub fn ask(&self, method: &str, path: &str, headers: &str, body: &str) -> Option<Reply> {
        let mut head = wide(headers);
        unsafe {
            let ask = Handle::new(WinHttpOpenRequest(self.server.0, wide(method).as_ptr(), wide(path).as_ptr(), null(), null(), null(), WINHTTP_FLAG_SECURE))?;
            let off = WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES;
            WinHttpSetOption(ask.0, WINHTTP_OPTION_DISABLE_FEATURE, (&raw const off).cast(), 4);
            let n = body.len() as u32;
            let sent = WinHttpSendRequest(ask.0, head.as_ptr(), head.len() as u32 - 1, body.as_ptr().cast(), n, n, 0) != 0;
            // They may hold a token, which should not linger in memory.
            head.fill(0);
            std::hint::black_box(&head);
            if !sent || WinHttpReceiveResponse(ask.0, null_mut()) == 0 {
                return None;
            }
            let (mut status, mut n) = (0u32, 4u32);
            WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, null(), (&raw mut status).cast(), &mut n, null_mut());
            let number = |name: &str| header(&ask, name).and_then(|v| v.trim().parse::<f64>().ok()).filter(|v| v.is_finite() && *v >= 0.);
            let mut wait = number("Retry-After");
            if wait.is_none() && number("X-RateLimit-Remaining") == Some(0.) {
                wait = number("X-RateLimit-Reset-After");
            }
            let mut bytes = vec![];
            let mut part = [0u8; 16384];
            while bytes.len() < MOST {
                let mut n = 0;
                if WinHttpReadData(ask.0, part.as_mut_ptr().cast(), part.len() as u32, &mut n) == 0 {
                    return None;
                }
                if n == 0 {
                    break;
                }
                bytes.extend_from_slice(&part[..n as usize]);
            }
            Some(Reply { status, body: String::from_utf8_lossy(&bytes).into_owned(), wait })
        }
    }
}

fn header(ask: &Handle, name: &str) -> Option<String> {
    let mut b = [0u16; 64];
    let mut n = size_of_val(&b) as u32;
    let ok = unsafe { WinHttpQueryHeaders(ask.0, WINHTTP_QUERY_CUSTOM, wide(name).as_ptr(), b.as_mut_ptr().cast(), &mut n, null_mut()) };
    (ok != 0).then(|| String::from_utf16_lossy(&b[..n as usize / 2]))
}

/// `s` as part of an address.
pub fn escape(s: &str) -> String {
    s.bytes().fold(String::with_capacity(s.len() * 3), |mut o, b| {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
        o
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_hold_any_text() {
        assert_eq!(escape("A&B = ساقی?"), "A%26B%20%3D%20%D8%B3%D8%A7%D9%82%DB%8C%3F");
    }
}
