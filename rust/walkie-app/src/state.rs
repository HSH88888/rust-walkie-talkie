// SPDX-License-Identifier: MIT
//! Shared runtime state between the UI thread, the network threads and the
//! small Java side.  Everything here is plain `std`, so it also builds on the
//! host for previews and tests.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use walkie_core::room::{self, Room};
use walkie_core::PORT;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Server,
    Client,
}

pub const fn mode() -> Mode {
    if cfg!(feature = "client") {
        Mode::Client
    } else {
        Mode::Server
    }
}

pub const fn mode_label() -> &'static str {
    match mode() {
        Mode::Server => "SERVER",
        Mode::Client => "CLIENT",
    }
}

/// Java `strings.xml` carries the Korean label; this is the on-screen one.
pub const VERSION: &str = "1.0.0";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Phase {
    Booting,
    Waiting,
    Incoming,
    Connecting,
    Ready,
    Ringing,
    Talking,
    Error,
    Offline,
}

impl Phase {
    pub fn from_u8(v: u8) -> Phase {
        match v {
            1 => Phase::Waiting,
            2 => Phase::Incoming,
            3 => Phase::Connecting,
            4 => Phase::Ready,
            5 => Phase::Ringing,
            6 => Phase::Talking,
            7 => Phase::Error,
            8 => Phase::Offline,
            _ => Phase::Booting,
        }
    }

    pub fn as_u8(self) -> u8 {
        match self {
            Phase::Booting => 0,
            Phase::Waiting => 1,
            Phase::Incoming => 2,
            Phase::Connecting => 3,
            Phase::Ready => 4,
            Phase::Ringing => 5,
            Phase::Talking => 6,
            Phase::Error => 7,
            Phase::Offline => 8,
        }
    }

    pub fn headline(self) -> &'static str {
        match self {
            Phase::Booting => "STARTING",
            Phase::Waiting => "WAITING FOR CALL",
            Phase::Incoming => "INCOMING CALL!",
            Phase::Connecting => "CONNECTING...",
            Phase::Ready => "READY",
            Phase::Ringing => "RINGING...",
            Phase::Talking => "TALKING",
            Phase::Error => "ERROR",
            Phase::Offline => "OFFLINE",
        }
    }
}

/// Room address comparison result, as Java reports it back.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RoomState {
    Unknown,
    MatchesPublic,
    /// `0.0.0.0` — the host never wrote its public address.
    Unset,
    Different,
    FetchFailed,
}

pub const ROOM_MATCH: u8 = 1;
pub const ROOM_UNSET: u8 = 2;
pub const ROOM_DIFF: u8 = 3;
pub const ROOM_FAIL: u8 = 4;

/// Actions the Java side picks up with `nativePollAction`.
pub const ACT_NONE: u32 = 0;
pub const ACT_COPY_ADDRESS: u32 = 1;
pub const ACT_OPEN_GITHUB: u32 = 2;
pub const ACT_REFRESH_ROOM: u32 = 3;
pub const ACT_VIBRATE: u32 = 4;
pub const ACT_ASK_MIC: u32 = 5;

/// Which session (if any) owns the call on the server side.
#[derive(Default)]
pub struct Hub {
    pub next_id: u64,
    /// The one client link this server keeps open (idle between calls).
    pub connected: Option<u64>,
    pub incoming: Option<u64>,
    pub active: Option<u64>,
    pub answer_req: Option<u64>,
    pub hangup_req: bool,
}

impl Hub {
    pub fn next(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }
}

pub struct AppState {
    pub phase: AtomicU8,
    pub mic_ok: AtomicBool,
    pub hands_free: AtomicBool,
    pub ptt: AtomicBool,
    pub paused: AtomicBool,

    pub local_ip: Mutex<String>,
    pub public_ip: Mutex<String>,
    pub room_raw: Mutex<String>,
    pub room_state: AtomicU8,
    pub peer: Mutex<String>,
    pub detail: Mutex<String>,
    pub target: Mutex<String>,
    pub manual_target: Mutex<bool>,
    pub audio_error: Mutex<String>,

    pub call_started: Mutex<Option<Instant>>,
    pub tx_level: AtomicU32,
    pub rx_level: AtomicU32,
    pub tx_frames: AtomicU32,
    pub rx_frames: AtomicU32,
    pub rx_lost: AtomicU32,

    pub log: Mutex<VecDeque<String>>,
    pub pending_action: AtomicU32,
    pub hub: Mutex<Hub>,
    pub need_mic: AtomicBool,
    pub listening: AtomicBool,
    pub stop_all: AtomicBool,
    pub cmd_call: AtomicBool,
    pub cmd_hangup: AtomicBool,

    /// Where `room.txt` and the edited target are cached.
    pub data_dir: Mutex<String>,
    /// TCP port to listen on (defaults to 7788; tests use another one).
    pub port: AtomicU32,
}

impl AppState {
    pub fn new() -> AppState {
        AppState {
            phase: AtomicU8::new(Phase::Booting.as_u8()),
            mic_ok: AtomicBool::new(false),
            hands_free: AtomicBool::new(true),
            ptt: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            local_ip: Mutex::new(String::from("--")),
            public_ip: Mutex::new(String::from("--")),
            room_raw: Mutex::new(String::new()),
            room_state: AtomicU8::new(0),
            peer: Mutex::new(String::new()),
            detail: Mutex::new(String::new()),
            target: Mutex::new(format!("--:{}", PORT)),
            manual_target: Mutex::new(false),
            audio_error: Mutex::new(String::new()),
            call_started: Mutex::new(None),
            tx_level: AtomicU32::new(0),
            rx_level: AtomicU32::new(0),
            tx_frames: AtomicU32::new(0),
            rx_frames: AtomicU32::new(0),
            rx_lost: AtomicU32::new(0),
            log: Mutex::new(VecDeque::new()),
            pending_action: AtomicU32::new(ACT_NONE),
            hub: Mutex::new(Hub::default()),
            need_mic: AtomicBool::new(false),
            listening: AtomicBool::new(false),
            stop_all: AtomicBool::new(false),
            cmd_call: AtomicBool::new(false),
            cmd_hangup: AtomicBool::new(false),
            data_dir: Mutex::new(String::new()),
            port: AtomicU32::new(PORT as u32),
        }
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed) as u16
    }

    pub fn set_port(&self, port: u16) {
        self.port.store(port as u32, Ordering::Relaxed);
    }

    pub fn phase(&self) -> Phase {
        Phase::from_u8(self.phase.load(Ordering::Relaxed))
    }

    pub fn set_phase(&self, p: Phase) {
        let old = self.phase.swap(p.as_u8(), Ordering::Relaxed);
        if old != p.as_u8() {
            let mut started = self.call_started.lock().unwrap();
            if p == Phase::Talking {
                *started = Some(Instant::now());
            } else {
                *started = None;
            }
        }
    }

    pub fn room_state(&self) -> RoomState {
        match self.room_state.load(Ordering::Relaxed) {
            ROOM_MATCH => RoomState::MatchesPublic,
            ROOM_UNSET => RoomState::Unset,
            ROOM_DIFF => RoomState::Different,
            ROOM_FAIL => RoomState::FetchFailed,
            _ => RoomState::Unknown,
        }
    }

    pub fn room(&self) -> Room {
        room::parse(&self.room_raw.lock().unwrap())
    }

    pub fn log(&self, line: impl Into<String>) {
        let mut log = self.log.lock().unwrap();
        log.push_back(line.into());
        while log.len() > 6 {
            log.pop_front();
        }
    }

    pub fn set_detail(&self, text: impl Into<String>) {
        *self.detail.lock().unwrap() = text.into();
    }

    pub fn detail(&self) -> String {
        self.detail.lock().unwrap().clone()
    }

    pub fn target(&self) -> String {
        self.target.lock().unwrap().clone()
    }

    pub fn set_target(&self, text: &str) {
        *self.target.lock().unwrap() = text.to_string();
    }

    /// Mic is live only while talking; PTT gates the uplink inside a call.
    pub fn tx_enabled(&self) -> bool {
        self.phase() == Phase::Talking
            && (self.hands_free.load(Ordering::Relaxed) || self.ptt.load(Ordering::Relaxed))
    }

    pub fn toggle_hands_free(&self) {
        let v = self.hands_free.load(Ordering::Relaxed);
        self.hands_free.store(!v, Ordering::Relaxed);
        if v {
            self.log("MODE: PTT (HOLD TO TALK)");
        } else {
            self.log("MODE: HANDS-FREE");
        }
    }

    pub fn set_mic(&self, ok: bool) {
        self.mic_ok.store(ok, Ordering::Relaxed);
        if !ok {
            self.need_mic.store(true, Ordering::Relaxed);
        }
    }

    pub fn call_seconds(&self) -> u32 {
        self.call_started
            .lock()
            .unwrap()
            .map(|t| t.elapsed().as_secs() as u32)
            .unwrap_or(0)
    }

    /// UI -> engine: place a call (client) or answer one (server).
    pub fn cmd_call(&self) {
        self.cmd_call.store(true, Ordering::Relaxed);
    }

    /// UI -> engine: end the current call / decline the incoming one.
    pub fn cmd_hangup(&self) {
        self.cmd_hangup.store(true, Ordering::Relaxed);
    }

    pub fn request(&self, act: u32) {
        self.pending_action.store(act, Ordering::Release);
    }

    pub fn take_action(&self) -> u32 {
        self.pending_action.swap(ACT_NONE, Ordering::AcqRel)
    }

    pub fn set_ips(&self, local: Option<u32>, public: Option<u32>) {
        if let Some(ip) = local {
            *self.local_ip.lock().unwrap() = fmt_ip(ip);
        }
        if let Some(ip) = public {
            *self.public_ip.lock().unwrap() = fmt_ip(ip);
        }
        self.recompute_room();
    }

    pub fn set_room(&self, body: &str, fetch_ok: bool) {
        {
            let mut raw = self.room_raw.lock().unwrap();
            *raw = body.to_string();
        }
        if !fetch_ok {
            self.room_state.store(ROOM_FAIL, Ordering::Relaxed);
            return;
        }
        self.recompute_room();
        // A published address wins unless the user typed one by hand.
        if !*self.manual_target.lock().unwrap() {
            if let Some(addr) = self.room().dialable() {
                self.set_target(&addr.to_string());
                self.save_target();
            }
        }
    }

    fn recompute_room(&self) {
        let room = self.room();
        let public = self.public_ip.lock().unwrap().clone();
        let state = match room {
            Room::Address(_) => {
                if room::matches_public(&room, &public, PORT) {
                    ROOM_MATCH
                } else {
                    ROOM_DIFF
                }
            }
            Room::Unset { .. } => ROOM_UNSET,
            Room::Empty => ROOM_FAIL,
        };
        self.room_state.store(state, Ordering::Relaxed);
    }

    pub fn public_address(&self) -> String {
        format!("{}:{}", self.public_ip.lock().unwrap(), PORT)
    }

    fn target_path(&self) -> Option<std::path::PathBuf> {
        let dir = self.data_dir.lock().unwrap().clone();
        if dir.is_empty() {
            None
        } else {
            Some(std::path::Path::new(&dir).join("client_target.txt"))
        }
    }

    pub fn save_target(&self) {
        if let Some(path) = self.target_path() {
            let _ = std::fs::write(path, self.target());
        }
    }

    pub fn load_target(&self) {
        if let Some(path) = self.target_path() {
            if let Ok(text) = std::fs::read_to_string(path) {
                let text = text.trim().to_string();
                if room::parse_typed(&text).is_some() {
                    self.set_target(&text);
                    *self.manual_target.lock().unwrap() = true;
                }
            }
        }
    }
}

/// Java packs an IPv4 address big-endian: `a<<24 | b<<16 | c<<8 | d`.
pub fn fmt_ip(v: u32) -> String {
    format!(
        "{}.{}.{}.{}",
        (v >> 24) & 0xff,
        (v >> 16) & 0xff,
        (v >> 8) & 0xff,
        v & 0xff
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ip_formatting() {
        assert_eq!(fmt_ip(u32::from_be_bytes([121, 130, 10, 4])), "121.130.10.4");
        assert_eq!(fmt_ip(u32::from_be_bytes([0, 0, 0, 0])), "0.0.0.0");
        assert_eq!(fmt_ip(u32::from_be_bytes([255, 255, 255, 255])), "255.255.255.255");
    }

    #[test]
    fn phase_roundtrip() {
        for p in [
            Phase::Booting,
            Phase::Waiting,
            Phase::Incoming,
            Phase::Ready,
            Phase::Ringing,
            Phase::Talking,
            Phase::Error,
            Phase::Offline,
            Phase::Connecting,
        ] {
            assert_eq!(Phase::from_u8(p.as_u8()), p);
        }
    }

    #[test]
    fn room_state_follows_public_ip() {
        let st = AppState::new();
        st.set_room("121.130.10.4:7788", true);
        st.set_ips(None, Some(u32::from_be_bytes([121, 130, 10, 4])));
        assert_eq!(st.room_state(), RoomState::MatchesPublic);
        assert_eq!(st.target(), "121.130.10.4:7788");
        st.set_room("0.0.0.0:7788", true);
        assert_eq!(st.room_state(), RoomState::Unset);
    }

    #[test]
    fn manual_target_is_not_overwritten() {
        let st = AppState::new();
        *st.manual_target.lock().unwrap() = true;
        st.set_target("192.168.0.9:7788");
        st.set_room("121.130.10.4:7788", true);
        assert_eq!(st.target(), "192.168.0.9:7788");
    }
}
