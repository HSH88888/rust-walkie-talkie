// SPDX-License-Identifier: MIT
//! One TCP socket carrying the walkie frames, with buffered non-blocking-ish
//! reads (a read timeout returns `Ok(None)` instead of tearing a frame apart).

use std::io::{self, ErrorKind, Read};
use std::net::{Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::proto::{self, Frame};

pub struct Link {
    stream: TcpStream,
    buf: Vec<u8>,
    peer: SocketAddr,
}

impl Link {
    /// Dial `addr` (`"1.2.3.4:7788"`), waiting at most `timeout` to connect.
    pub fn connect(addr: &str, timeout: Duration) -> io::Result<Link> {
        let addrs: Vec<SocketAddr> = addr.to_socket_addrs()?.collect();
        let mut last = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, timeout) {
                Ok(s) => return Link::from_stream(s),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| io::Error::new(ErrorKind::InvalidInput, "no address")))
    }

    pub fn from_stream(stream: TcpStream) -> io::Result<Link> {
        let peer = stream.peer_addr()?;
        let _ = stream.set_nodelay(true);
        let _ = stream.set_read_timeout(Some(Duration::from_millis(20)));
        let _ = stream.set_write_timeout(Some(Duration::from_millis(2000)));
        Ok(Link {
            stream,
            buf: Vec::with_capacity(1064),
            peer,
        })
    }

    pub fn peer(&self) -> SocketAddr {
        self.peer
    }

    pub fn set_read_timeout(&self, d: Option<Duration>) {
        let _ = self.stream.set_read_timeout(d);
    }

    pub fn send(&mut self, frame: &Frame) -> io::Result<()> {
        proto::write_frame(&mut self.stream, frame)
    }

    /// Try to take one frame out of the socket buffer.
    ///
    /// * `Ok(Some(frame))` — a whole frame arrived.
    /// * `Ok(None)` — nothing complete before the read timeout.
    /// * `Err(_)` — the connection is gone (peer close shows as `UnexpectedEof`).
    pub fn recv(&mut self) -> io::Result<Option<Frame>> {
        loop {
            if let Some(frame) = self.take_buffered()? {
                return Ok(Some(frame));
            }
            let mut tmp = [0u8; 1064];
            match self.stream.read(&mut tmp) {
                Ok(0) => {
                    return Err(io::Error::new(
                        ErrorKind::UnexpectedEof,
                        "peer closed the connection",
                    ))
                }
                Ok(n) => self.buf.extend_from_slice(&tmp[..n]),
                Err(ref e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                    return Ok(None)
                }
                Err(ref e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
    }

    fn take_buffered(&mut self) -> io::Result<Option<Frame>> {
        if self.buf.len() < 5 {
            return Ok(None);
        }
        let len = u32::from_le_bytes([self.buf[1], self.buf[2], self.buf[3], self.buf[4]]) as usize;
        if len > proto::MAX_PAYLOAD {
            return Err(io::Error::new(ErrorKind::InvalidData, "frame too large"));
        }
        let total = 5 + len;
        if self.buf.len() < total {
            return Ok(None);
        }
        let kind = self.buf[0];
        let payload = self.buf[5..total].to_vec();
        self.buf.drain(..total);
        Ok(Some(Frame::decode(kind, &payload)?))
    }

    /// Send our `HELLO` and wait for the peer's, tolerating stray pings.
    pub fn handshake(&mut self, name: &str, timeout: Duration) -> io::Result<String> {
        self.send(&Frame::Hello {
            name: name.to_string(),
        })?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(frame) = self.recv()? {
                match frame {
                    Frame::Hello { name } => return Ok(name),
                    Frame::Ping => self.send(&Frame::Pong)?,
                    other => {
                        return Err(io::Error::new(
                            ErrorKind::InvalidData,
                            format!("expected HELLO, got {}", other.kind()),
                        ))
                    }
                }
            }
            if std::time::Instant::now() > deadline {
                return Err(io::Error::new(ErrorKind::TimedOut, "HELLO timeout"));
            }
        }
    }

    pub fn close(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
