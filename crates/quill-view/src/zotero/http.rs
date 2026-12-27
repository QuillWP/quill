//! One HTTP request to a program on this computer. Zotero answers a POST
//! only from something that does not look like a web page, so the request
//! names Quill and carries no Origin.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// Nothing is listening.
    NoAnswer,
    /// The answer was cut off or was not HTTP.
    Broken,
}

/// The longest answer read: a bibliography of thousands of works.
const MAX_ANSWER: u64 = 64 << 20;

/// POST `body` and wait for the answer: its status and its body. There is
/// no limit to the wait, since Zotero answers when the person is done in
/// its window.
pub fn post(port: u16, path: &str, body: &str) -> Result<(u16, String), Error> {
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s =
        TcpStream::connect_timeout(&to, Duration::from_secs(5)).map_err(|_| Error::NoAnswer)?;
    let head = format!(
        "POST {path} HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\nUser-Agent: Quill\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = s.set_nodelay(true);
    s.write_all(&[head.as_bytes(), body.as_bytes()].concat())
        .map_err(|_| Error::Broken)?;
    let mut answer = Vec::new();
    // Stop at the stated length, in case the connection is kept open.
    let mut chunk = [0; 16 << 10];
    loop {
        let n = s.read(&mut chunk).map_err(|_| Error::Broken)?;
        answer.extend_from_slice(&chunk[..n]);
        if answer.len() as u64 > MAX_ANSWER {
            return Err(Error::Broken);
        }
        if n == 0 || whole(&answer) {
            return parse(&answer).ok_or(Error::Broken);
        }
    }
}

/// Where the headers end and the body starts.
fn body_start(answer: &[u8]) -> Option<usize> {
    answer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| i + 4)
}

fn stated_length(head: &str) -> Option<usize> {
    head.lines().find_map(|l| {
        let (name, value) = l.split_once(':')?;
        name.eq_ignore_ascii_case("content-length")
            .then(|| value.trim().parse().ok())?
    })
}

fn whole(answer: &[u8]) -> bool {
    let Some(start) = body_start(answer) else {
        return false;
    };
    stated_length(&String::from_utf8_lossy(&answer[..start]))
        .is_some_and(|n| answer.len() - start >= n)
}

pub(super) fn parse(answer: &[u8]) -> Option<(u16, String)> {
    let start = body_start(answer)?;
    let head = String::from_utf8_lossy(&answer[..start]);
    let mut words = head.split_whitespace();
    if !words.next()?.starts_with("HTTP/") {
        return None;
    }
    let status = words.next()?.parse().ok()?;
    let body = &answer[start..];
    let body = match stated_length(&head) {
        Some(n) => body.get(..n)?,
        None => body,
    };
    Some((status, String::from_utf8_lossy(body).into_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_read_with_and_without_a_length() {
        let ok = |s: &str| parse(s.as_bytes());
        assert_eq!(
            ok("HTTP/1.0 200 OK\r\nX: y\r\n\r\n{}"),
            Some((200, "{}".into()))
        );
        assert_eq!(
            ok("HTTP/1.1 503 Busy\r\ncontent-length: 2\r\n\r\nabc"),
            Some((503, "ab".into()))
        );
        assert_eq!(ok("HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc"), None);
        assert_eq!(ok("SSH-2.0\r\n\r\n"), None);
        assert_eq!(ok("HTTP/1.0 200 OK\r\n"), None);
    }
}
