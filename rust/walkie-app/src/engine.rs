// SPDX-License-Identifier: MIT
//! Network side of both apps: the server listens on TCP 7788 and answers calls,
//! the client dials the address published in `room.txt`.
//!
//! The engine never touches Android.  Audio rings and a small `AudioCtl` trait
//! are handed in by the platform layer, which keeps this file testable on the
//! host and readable on its own.

use std::io;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use walkie_core::adpcm::{level, AdpcmDecoder, AdpcmEncoder, SAMPLES_PER_FRAME};
use walkie_core::room::Room;
use walkie_core::tone::ToneKind;
use walkie_core::{Frame, Link, SampleRing};

use crate::state::{self, AppState, Phase};

/// Latency guard: never let more than three frames (60 ms) queue up.
const MAX_BACKLOG: usize = SAMPLES_PER_FRAME * 3;
const SESSION_TIMEOUT: Duration = Duration::from_secs(20);
const PING_EVERY: Duration = Duration::from_secs(5);
const RING_TIMEOUT: Duration = Duration::from_secs(35);
const ANSWER_TIMEOUT: Duration = Duration::from_secs(60);

pub trait AudioCtl: Send + Sync {
    /// Start/stop the AAudio input stream (mic).
    fn set_mic(&self, on: bool);
    /// Play a call tone; `None` stops it.
    fn tone(&self, kind: Option<ToneKind>);
    /// Ask the Java side to buzz the phone.
    fn vibrate(&self);
}

pub struct Bus {
    pub capture: Arc<SampleRing>,
    pub play: Arc<SampleRing>,
    pub audio: Arc<dyn AudioCtl>,
}

impl Bus {
    pub fn new(audio: Arc<dyn AudioCtl>) -> Bus {
        Bus {
            capture: Arc::new(SampleRing::new(SAMPLES_PER_FRAME * 24)),
            play: Arc::new(SampleRing::new(SAMPLES_PER_FRAME * 24)),
            audio,
        }
    }
}

fn encode_and_send(
    link: &mut Link,
    bus: &Bus,
    enc: &mut AdpcmEncoder,
    seq: &mut u32,
    pcm: &mut [i16],
    state: &AppState,
) -> io::Result<()> {
    bus.capture.skip_to_latest(MAX_BACKLOG);
    if bus.capture.available() < SAMPLES_PER_FRAME {
        return Ok(());
    }
    let n = bus.capture.pop(pcm);
    if n < pcm.len() {
        for s in pcm[n..].iter_mut() {
            *s = 0;
        }
    }
    state
        .tx_level
        .store((level(pcm) * 1000.0) as u32, Ordering::Relaxed);
    let data = enc.encode_frame(pcm);
    link.send(&Frame::Audio {
        seq: *seq,
        data: data.to_vec(),
    })?;
    *seq = seq.wrapping_add(1);
    state.tx_frames.fetch_add(1, Ordering::Relaxed);
    Ok(())
}

fn play_audio(
    bus: &Bus,
    dec: &mut AdpcmDecoder,
    data: &[u8],
    pcm: &mut [i16],
    state: &AppState,
    seq: u32,
    last_seq: &mut Option<u32>,
) {
    if data.len() != walkie_core::FRAME_BYTES {
        return;
    }
    dec.decode_frame(data, pcm);
    if let Some(prev) = *last_seq {
        let gap = seq.wrapping_sub(prev).wrapping_sub(1);
        if gap > 0 && gap < 1000 {
            state.rx_lost.fetch_add(gap, Ordering::Relaxed);
        }
    }
    *last_seq = Some(seq);
    state
        .rx_level
        .store((level(pcm) * 1000.0) as u32, Ordering::Relaxed);
    state.rx_frames.fetch_add(1, Ordering::Relaxed);
    bus.play.skip_to_latest(MAX_BACKLOG * 6);
    bus.play.push(pcm);
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

pub fn start_server(state: Arc<AppState>, bus: Arc<Bus>) {
    let st = state.clone();
    let _ = thread::Builder::new()
        .name("walkie-listen".into())
        .spawn(move || {
            let port = st.port();
            let bind = format!("0.0.0.0:{}", port);
            let listener = match TcpListener::bind(&bind) {
                Ok(l) => l,
                Err(e) => {
                    st.set_phase(Phase::Error);
                    st.set_detail(format!("CANNOT BIND :{port}"));
                    st.log(format!("BIND FAILED: {e}"));
                    return;
                }
            };
            st.listening.store(true, Ordering::Relaxed);
            st.set_phase(Phase::Waiting);
            st.set_detail(format!("LISTENING {bind}"));
            st.log(format!("LISTENING {bind}"));

            for incoming in listener.incoming() {
                if st.stop_all.load(Ordering::Relaxed) {
                    break;
                }
                match incoming {
                    Ok(sock) => {
                        let id = {
                            let mut hub = st.hub.lock().unwrap();
                            hub.next()
                        };
                        let st2 = st.clone();
                        let bus2 = bus.clone();
                        let _ = thread::Builder::new()
                            .name(format!("walkie-s{id}"))
                            .spawn(move || {
                                if let Err(e) = server_session(id, sock, st2.clone(), bus2.clone()) {
                                    st2.log(format!("SESSION {id} ENDED: {e}"));
                                }
                            });
                    }
                    Err(e) => {
                        st.log(format!("ACCEPT ERROR: {e}"));
                        thread::sleep(Duration::from_millis(300));
                    }
                }
            }
        });
}

fn server_session(id: u64, sock: TcpStream, state: Arc<AppState>, bus: Arc<Bus>) -> io::Result<()> {
    let mut link = Link::from_stream(sock)?;
    let peer = link.peer().to_string();
    let name = link.handshake("SERVER", Duration::from_secs(4))?;

    // One caller at a time: a second connection is told the line is busy.
    let accepted = {
        let mut hub = state.hub.lock().unwrap();
        if hub.connected.is_some() {
            false
        } else {
            hub.connected = Some(id);
            hub.hangup_req = false;
            true
        }
    };
    if !accepted {
        let _ = link.send(&Frame::Reject {
            reason: "BUSY".into(),
        });
        link.close();
        state.log(format!("REJECTED {peer} (BUSY)"));
        return Ok(());
    }

    {
        let mut p = state.peer.lock().unwrap();
        *p = peer.clone();
    }
    state.set_phase(Phase::Waiting);
    state.set_detail(format!("LINKED {peer} - WAITING"));
    state.log(format!("CLIENT LINKED {peer} [{name}]"));

    let mut enc = AdpcmEncoder::new();
    let mut dec = AdpcmDecoder::new();
    let mut pcm_tx = vec![0i16; SAMPLES_PER_FRAME];
    let mut pcm_rx = vec![0i16; SAMPLES_PER_FRAME];
    let mut seq: u32 = 0;
    let mut last_seq: Option<u32> = None;
    let mut last_rx = Instant::now();
    let mut last_ping = Instant::now();
    let mut ringing_since: Option<Instant> = None;
    let mut talking = false;
    let result: io::Result<()> = loop {
        if state.stop_all.load(Ordering::Relaxed) {
            let _ = link.send(&Frame::Hangup);
            break Err(io::Error::new(io::ErrorKind::Other, "shutdown"));
        }

        // ---- user commands from the screen --------------------------------
        let (hang, answer_now) = {
            let mut hub = state.hub.lock().unwrap();
            let hang = hub.hangup_req;
            if hang {
                hub.hangup_req = false;
            }
            let answer_now = !talking && hub.incoming == Some(id) && hub.answer_req == Some(id);
            if answer_now {
                hub.answer_req = None;
                hub.incoming = None;
                hub.active = Some(id);
            }
            (hang, answer_now)
        };

        if answer_now {
            talking = true;
            ringing_since = None;
            bus.audio.tone(None);
            bus.audio.tone(Some(ToneKind::Beep));
            bus.audio.set_mic(true);
            link.send(&Frame::Accept)?;
            state.set_phase(Phase::Talking);
            state.set_detail(format!("IN CALL WITH {peer}"));
            state.log("CALL ANSWERED");
            bus.audio.vibrate();
        }

        if hang {
            let frame = if talking {
                Frame::Hangup
            } else if ringing_since.is_some() {
                Frame::Reject {
                    reason: "DENIED".into(),
                }
            } else {
                Frame::Ping
            };
            let _ = link.send(&frame);
            if talking {
                state.log("HUNG UP");
            } else if ringing_since.is_some() {
                state.log("CALL DECLINED");
            }
            end_call(&state, &bus, id, &peer, talking || ringing_since.is_some());
            talking = false;
            ringing_since = None;
        }

        if let Some(t) = ringing_since {
            if t.elapsed() > ANSWER_TIMEOUT {
                let _ = link.send(&Frame::Hangup);
                state.log("NO ANSWER - CALL DROPPED");
                end_call(&state, &bus, id, &peer, true);
                ringing_since = None;
            }
        }

        // ---- uplink --------------------------------------------------------
        if talking && state.tx_enabled() {
            encode_and_send(&mut link, &bus, &mut enc, &mut seq, &mut pcm_tx, &state)?;
        } else {
            bus.capture.clear();
            state.tx_level.store(0, Ordering::Relaxed);
        }

        // ---- downlink ------------------------------------------------------
        match link.recv() {
            Ok(Some(frame)) => {
                last_rx = Instant::now();
                match frame {
                    Frame::Ring => {
                        if talking {
                            let _ = link.send(&Frame::Reject {
                                reason: "IN CALL".into(),
                            });
                        } else if ringing_since.is_none() {
                            let mut hub = state.hub.lock().unwrap();
                            hub.incoming = Some(id);
                            drop(hub);
                            ringing_since = Some(Instant::now());
                            state.set_phase(Phase::Incoming);
                            state.set_detail(format!("CALL FROM {peer}"));
                            state.log(format!("INCOMING CALL {peer}"));
                            state.request(state::ACT_VIBRATE);
                            bus.audio.tone(Some(ToneKind::Incoming));
                        }
                    }
                    Frame::Audio { seq, data } => {
                        if talking {
                            play_audio(&bus, &mut dec, &data, &mut pcm_rx, &state, seq, &mut last_seq);
                        }
                    }
                    Frame::Ping => {
                        let _ = link.send(&Frame::Pong);
                    }
                    Frame::Pong => {}
                    Frame::Hangup => {
                        state.log(format!("{peer} HUNG UP"));
                        let was = talking || ringing_since.is_some();
                        end_call(&state, &bus, id, &peer, was);
                        talking = false;
                        ringing_since = None;
                    }
                    Frame::Reject { reason } => {
                        state.log(format!("{peer} REJECTED: {reason}"));
                        let was = talking || ringing_since.is_some();
                        end_call(&state, &bus, id, &peer, was);
                        talking = false;
                        ringing_since = None;
                    }
                    Frame::Hello { .. } | Frame::Accept => {}
                }
            }
            Ok(None) => {}
            Err(e) => {
                state.log(format!("LINK LOST: {e}"));
                break Err(e);
            }
        }

        if last_rx.elapsed() > SESSION_TIMEOUT {
            state.log("PEER SILENT - LINK CLOSED");
            break Err(io::Error::new(io::ErrorKind::TimedOut, "peer silent"));
        }
        if last_ping.elapsed() > PING_EVERY {
            last_ping = Instant::now();
            let _ = link.send(&Frame::Ping);
        }
    };

    bus.audio.set_mic(false);
    bus.audio.tone(None);
    bus.capture.clear();
    bus.play.clear();
    state.tx_level.store(0, Ordering::Relaxed);
    state.rx_level.store(0, Ordering::Relaxed);
    {
        let mut hub = state.hub.lock().unwrap();
        if hub.connected == Some(id) {
            hub.connected = None;
        }
        if hub.incoming == Some(id) {
            hub.incoming = None;
        }
        if hub.active == Some(id) {
            hub.active = None;
        }
        if hub.answer_req == Some(id) {
            hub.answer_req = None;
        }
    }
    {
        let mut p = state.peer.lock().unwrap();
        if *p == peer {
            p.clear();
        }
    }
    state.set_phase(Phase::Waiting);
    state.set_detail(format!("LISTENING 0.0.0.0:{}", state.port()));
    link.close();
    result
}

/// Drop back to an idle, still-connected channel after a call ends.
fn end_call(state: &Arc<AppState>, bus: &Arc<Bus>, id: u64, peer: &str, was_active: bool) {
    bus.audio.set_mic(false);
    bus.audio.tone(None);
    bus.capture.clear();
    bus.play.clear();
    state.tx_level.store(0, Ordering::Relaxed);
    state.rx_level.store(0, Ordering::Relaxed);
    {
        let mut hub = state.hub.lock().unwrap();
        if hub.incoming == Some(id) {
            hub.incoming = None;
        }
        if hub.active == Some(id) {
            hub.active = None;
        }
        if hub.answer_req == Some(id) {
            hub.answer_req = None;
        }
    }
    if was_active {
        state.set_phase(Phase::Waiting);
        state.set_detail(format!("LINKED {peer} - WAITING"));
    }
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

pub fn start_client(state: Arc<AppState>, bus: Arc<Bus>) {
    let st = state.clone();
    let _ = thread::Builder::new()
        .name("walkie-client".into())
        .spawn(move || loop {
            if st.stop_all.load(Ordering::Relaxed) {
                return;
            }
            if st.paused.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            let target = st.target();
            let addr = match walkie_core::room::parse_typed(&target) {
                Some(Room::Address(a)) => a.to_string(),
                _ => {
                    st.set_phase(Phase::Offline);
                    st.set_detail("NO VALID ROOM ADDRESS — SET ONE BELOW");
                    thread::sleep(Duration::from_millis(400));
                    continue;
                }
            };
            st.set_phase(Phase::Connecting);
            st.set_detail(format!("DIALING {addr}"));
            let mut link = match Link::connect(&addr, Duration::from_secs(5)) {
                Ok(l) => l,
                Err(_) => {
                    st.set_phase(Phase::Offline);
                    st.set_detail(format!("CANNOT REACH {addr}"));
                    thread::sleep(Duration::from_millis(1500));
                    continue;
                }
            };
            let name = {
                let ip = st.local_ip.lock().unwrap().clone();
                if ip == "--" {
                    "CLIENT".to_string()
                } else {
                    ip
                }
            };
            let host = match link.handshake(&name, Duration::from_secs(4)) {
                Ok(h) => h,
                Err(e) => {
                    st.log(format!("HANDSHAKE FAILED: {e}"));
                    st.set_phase(Phase::Offline);
                    st.set_detail(format!("{addr} DID NOT ANSWER"));
                    link.close();
                    thread::sleep(Duration::from_millis(1200));
                    continue;
                }
            };
            st.set_phase(Phase::Ready);
            st.set_detail(format!("LINK {addr} HOST {host}"));
            st.log(format!("CONNECTED {addr}"));
            bus.audio.tone(Some(ToneKind::Beep));

            client_loop(&mut link, &st, &bus, &addr);

            bus.audio.set_mic(false);
            bus.audio.tone(None);
            bus.capture.clear();
            bus.play.clear();
            link.close();
            if st.stop_all.load(Ordering::Relaxed) {
                return;
            }
            st.set_phase(Phase::Offline);
            st.set_detail(format!("LINK LOST — RETRYING {addr}"));
            thread::sleep(Duration::from_millis(1500));
        });
}

fn client_loop(link: &mut Link, state: &Arc<AppState>, bus: &Arc<Bus>, addr: &str) {
    let mut enc = AdpcmEncoder::new();
    let mut dec = AdpcmDecoder::new();
    let mut pcm_tx = vec![0i16; SAMPLES_PER_FRAME];
    let mut pcm_rx = vec![0i16; SAMPLES_PER_FRAME];
    let mut seq: u32 = 0;
    let mut last_seq: Option<u32> = None;
    let mut last_rx = Instant::now();
    let mut last_ping = Instant::now();
    let mut ringing_since: Option<Instant> = None;
    let mut talking = false;

    loop {
        if state.stop_all.load(Ordering::Relaxed) {
            let _ = link.send(&Frame::Hangup);
            return;
        }

        // the published room address changed under us: redial it
        if state.target() != addr {
            let _ = link.send(&Frame::Hangup);
            state.log("ADDRESS CHANGED - REDIALING");
            return;
        }

        if state.cmd_call.swap(false, Ordering::Relaxed) {
            if state.phase() == Phase::Ready {
                match link.send(&Frame::Ring) {
                    Ok(()) => {
                        state.set_phase(Phase::Ringing);
                        state.set_detail("CALLING HOST...");
                        state.log("CALL PLACED");
                        bus.audio.tone(Some(ToneKind::Ringback));
                        ringing_since = Some(Instant::now());
                    }
                    Err(e) => {
                        state.log(format!("SEND FAILED: {e}"));
                        return;
                    }
                }
            }
        }

        if state.cmd_hangup.swap(false, Ordering::Relaxed) {
            let phase = state.phase();
            if phase == Phase::Ringing || phase == Phase::Talking {
                let _ = link.send(&Frame::Hangup);
                bus.audio.tone(None);
                bus.audio.set_mic(false);
                bus.capture.clear();
                talking = false;
                ringing_since = None;
                state.set_phase(Phase::Ready);
                state.set_detail("CALL ENDED");
                state.log("HUNG UP");
            }
        }

        if let Some(t) = ringing_since {
            if t.elapsed() > RING_TIMEOUT {
                let _ = link.send(&Frame::Hangup);
                bus.audio.tone(Some(ToneKind::Error));
                state.set_phase(Phase::Ready);
                state.log("NO ANSWER");
                ringing_since = None;
            }
        }

        if talking && state.tx_enabled() {
            if let Err(e) = encode_and_send(link, bus, &mut enc, &mut seq, &mut pcm_tx, state) {
                state.log(format!("SEND FAILED: {e}"));
                return;
            }
        } else {
            bus.capture.clear();
            state.tx_level.store(0, Ordering::Relaxed);
        }

        match link.recv() {
            Ok(Some(frame)) => {
                last_rx = Instant::now();
                match frame {
                    Frame::Accept => {
                        if state.phase() == Phase::Ringing {
                            talking = true;
                            ringing_since = None;
                            bus.audio.tone(None);
                            bus.audio.tone(Some(ToneKind::Beep));
                            bus.audio.set_mic(true);
                            bus.audio.vibrate();
                            state.set_phase(Phase::Talking);
                            state.set_detail("IN CALL");
                            state.log("HOST ANSWERED — TALK");
                        }
                    }
                    Frame::Reject { reason } => {
                        bus.audio.tone(Some(ToneKind::Error));
                        bus.audio.vibrate();
                        talking = false;
                        ringing_since = None;
                        state.set_phase(Phase::Ready);
                        state.log(format!("CALL REFUSED: {reason}"));
                    }
                    Frame::Hangup => {
                        bus.audio.tone(Some(ToneKind::Beep));
                        bus.audio.set_mic(false);
                        talking = false;
                        ringing_since = None;
                        state.set_phase(Phase::Ready);
                        state.set_detail("HOST HUNG UP");
                        state.log("HOST HUNG UP");
                    }
                    Frame::Audio { seq, data } => {
                        if talking {
                            play_audio(bus, &mut dec, &data, &mut pcm_rx, state, seq, &mut last_seq);
                        }
                    }
                    Frame::Ping => {
                        let _ = link.send(&Frame::Pong);
                    }
                    Frame::Ring => {
                        // The host paged us: a walkie answers on the spot.
                        if state.phase() == Phase::Ready {
                            let _ = link.send(&Frame::Accept);
                            talking = true;
                            bus.audio.tone(None);
                            bus.audio.tone(Some(ToneKind::Beep));
                            bus.audio.set_mic(true);
                            bus.audio.vibrate();
                            state.set_phase(Phase::Talking);
                            state.set_detail("HOST CALLED — AUTO ANSWER");
                            state.log("HOST CALLED — TALK");
                        }
                    }
                    Frame::Hello { .. } | Frame::Pong => {}
                }
            }
            Ok(None) => {}
            Err(e) => {
                state.log(format!("LINK LOST: {e}"));
                return;
            }
        }

        if last_rx.elapsed() > SESSION_TIMEOUT {
            state.log("HOST SILENT — RECONNECTING");
            return;
        }
        if last_ping.elapsed() > PING_EVERY {
            last_ping = Instant::now();
            let _ = link.send(&Frame::Ping);
        }
    }
}
