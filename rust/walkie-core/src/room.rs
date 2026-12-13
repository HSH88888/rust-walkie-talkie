// SPDX-License-Identifier: MIT
//! `room.txt` parsing: the one line the host publishes so callers can find it.
//!
//! Accepted forms: `1.2.3.4:7788`, ` 1.2.3.4:7788  # comment`, `0.0.0.0:7788`.
//! Blank lines and `#` comments are ignored.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};

/// Result of reading a room line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Room {
    /// A reachable `host:port` the client can dial.
    Address(SocketAddrV4),
    /// `0.0.0.0:port` — the host has not written its public address yet.
    Unset { port: u16 },
    /// No usable line at all.
    Empty,
}

impl Room {
    pub fn text(&self) -> String {
        match self {
            Room::Address(a) => a.to_string(),
            Room::Unset { port } => format!("0.0.0.0:{port}"),
            Room::Empty => String::from("--"),
        }
    }

    pub fn dialable(&self) -> Option<SocketAddr> {
        match self {
            Room::Address(a) => Some(SocketAddr::V4(*a)),
            _ => None,
        }
    }
}

/// Strip a `#` comment and surrounding whitespace from one line.
pub fn strip_comment(line: &str) -> &str {
    let cut = line.find('#').unwrap_or(line.len());
    line[..cut].trim()
}

/// Parse the first usable `IP:PORT` line of a `room.txt` body.
pub fn parse(body: &str) -> Room {
    for raw in body.lines() {
        let line = strip_comment(raw);
        if line.is_empty() {
            continue;
        }
        if let Some(room) = parse_line(line) {
            return room;
        }
    }
    Room::Empty
}

fn parse_line(line: &str) -> Option<Room> {
    let (host, port) = line.rsplit_once(':')?;
    let port: u16 = port.trim().parse().ok()?;
    if port == 0 {
        return None;
    }
    let host = host.trim();
    let ip: Ipv4Addr = host.parse().ok()?;
    if ip.is_unspecified() {
        return Some(Room::Unset { port });
    }
    Some(Room::Address(SocketAddrV4::new(ip, port)))
}

/// Validate a user-typed address (the client screen keypad writes this).
pub fn parse_typed(text: &str) -> Option<Room> {
    let line = strip_comment(text);
    if line.is_empty() {
        return None;
    }
    parse_line(line)
}

/// `true` when the published room address matches `public_ip:port`.
pub fn matches_public(room: &Room, public_ip: &str, port: u16) -> bool {
    let want = format!("{public_ip}:{port}");
    match room {
        Room::Address(a) => a.to_string() == want,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_address() {
        assert_eq!(
            parse("121.130.10.4:7788"),
            Room::Address("121.130.10.4:7788".parse().unwrap())
        );
    }

    #[test]
    fn ignores_comments_and_blank_lines() {
        let body = "# my room\n\n  \n121.130.10.4:7788  # home\n";
        assert_eq!(parse(body).text(), "121.130.10.4:7788");
    }

    #[test]
    fn unspecified_host_is_unset() {
        assert_eq!(parse("0.0.0.0:7788"), Room::Unset { port: 7788 });
        assert!(parse("0.0.0.0:7788").dialable().is_none());
    }

    #[test]
    fn garbage_is_empty() {
        for bad in ["", "hello", "1.2.3.4", "1.2.3.4:0", "1.2.3.4:abc", "999.1.1.1:80"] {
            assert_eq!(parse(bad), Room::Empty, "should reject {bad:?}");
        }
    }

    #[test]
    fn typed_address_validation() {
        assert!(parse_typed("192.168.0.5:7788").is_some());
        assert!(parse_typed("192.168.0.5").is_none());
        assert!(parse_typed("").is_none());
    }

    #[test]
    fn public_match() {
        let room = parse("121.130.10.4:7788");
        assert!(matches_public(&room, "121.130.10.4", 7788));
        assert!(!matches_public(&room, "121.130.10.5", 7788));
        assert!(!matches_public(&Room::Unset { port: 7788 }, "1.2.3.4", 7788));
    }
}
