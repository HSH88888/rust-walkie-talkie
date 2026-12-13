// SPDX-License-Identifier: MIT
//! Drives the real engine (server + client, real TCP) with a fake audio backend,
//! so the call flow and the audio path are proven before they reach a phone.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use walkie::engine::{start_client, start_server, AudioCtl, Bus};
use walkie::state::{AppState, Phase};
use walkie_core::adpcm::SAMPLES_PER_FRAME;
use walkie_core::tone::ToneKind;

const P_A: u16 = 17781;
const P_B: u16 = 17782;
const P_C: u16 = 17783;
const P_D: u16 = 17784;

#[derive(Default)]
struct FakeAudio {
    mic_on: Mutex<bool>,
    tones: Mutex<Vec<Option<ToneKind>>>,
    buzzes: Mutex<u32>,
}

impl AudioCtl for FakeAudio {
    fn set_mic(&self, on: bool) {
        *self.mic_on.lock().unwrap() = on;
    }
    fn tone(&self, kind: Option<ToneKind>) {
        self.tones.lock().unwrap().push(kind);
    }
    fn vibrate(&self) {
        *self.buzzes.lock().unwrap() += 1;
    }
}

struct Node {
    state: Arc<AppState>,
    audio: Arc<FakeAudio>,
    bus: Arc<Bus>,
}

fn wait_for<F: Fn() -> bool>(what: &str, limit: Duration, f: F) {
    let start = Instant::now();
    while start.elapsed() < limit {
        if f() {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!("timed out waiting for {what}\n{}", dump_all());
}

static DUMP: Mutex<Vec<(String, Arc<AppState>)>> = Mutex::new(Vec::new());

fn register(name: &str, st: &Arc<AppState>) {
    DUMP.lock().unwrap().push((name.to_string(), st.clone()));
}

fn dump_all() -> String {
    let guard = DUMP.lock().unwrap();
    let mut out = String::new();
    for (name, st) in guard.iter() {
        out.push_str(&format!(
            "\n[{name}] phase={:?} detail={:?} peer={:?} mic={} tx={} rx={} lost={}\n  log={:?}\n",
            st.phase(),
            st.detail(),
            st.peer.lock().unwrap(),
            st.mic_ok.load(Ordering::Relaxed),
            st.tx_frames.load(Ordering::Relaxed),
            st.rx_frames.load(Ordering::Relaxed),
            st.rx_lost.load(Ordering::Relaxed),
            st.log.lock().unwrap(),
        ));
    }
    out
}

fn spawn_server(port: u16) -> Node {
    let st = Arc::new(AppState::new());
    st.set_port(port);
    let audio = Arc::new(FakeAudio::default());
    let bus = Arc::new(Bus::new(audio.clone()));
    start_server(st.clone(), bus.clone());
    let node = Node {
        state: st,
        audio,
        bus,
    };
    register(&format!("server:{port}"), &node.state);
    wait_for("server listening", Duration::from_secs(6), || {
        node.state.phase() == Phase::Waiting
    });
    node
}

fn spawn_client(port: u16) -> Node {
    let st = Arc::new(AppState::new());
    st.set_target(&format!("127.0.0.1:{port}"));
    let audio = Arc::new(FakeAudio::default());
    let bus = Arc::new(Bus::new(audio.clone()));
    start_client(st.clone(), bus.clone());
    register(&format!("client:{port}"), &st);
    Node {
        state: st,
        audio,
        bus,
    }
}

fn answer(server: &Node) {
    let mut hub = server.state.hub.lock().unwrap();
    let id = hub.incoming.expect("incoming session");
    hub.answer_req = Some(id);
}

#[test]
fn server_and_client_complete_a_call() {
    let server = spawn_server(P_A);
    let client = spawn_client(P_A);

    wait_for("client link", Duration::from_secs(8), || {
        client.state.phase() == Phase::Ready
    });
    assert!(
        client.state.detail().contains("HOST SERVER"),
        "{}",
        client.state.detail()
    );

    // caller presses CALL
    client.state.cmd_call();
    wait_for("ringing", Duration::from_secs(5), || {
        client.state.phase() == Phase::Ringing && server.state.phase() == Phase::Incoming
    });
    assert!(!*server.audio.mic_on.lock().unwrap(), "mic off while ringing");
    assert_eq!(
        server.state.take_action(),
        walkie::state::ACT_VIBRATE,
        "server asks Java for one buzz"
    );

    // host presses ANSWER
    answer(&server);
    wait_for("talking", Duration::from_secs(5), || {
        client.state.phase() == Phase::Talking && server.state.phase() == Phase::Talking
    });
    assert!(*server.audio.mic_on.lock().unwrap(), "server mic on");
    assert!(*client.audio.mic_on.lock().unwrap(), "client mic on");
    assert!(
        client
            .audio
            .tones
            .lock()
            .unwrap()
            .iter()
            .any(|t| *t == Some(ToneKind::Beep)),
        "pickup beep"
    );

    // audio: push 1 kHz-ish PCM into the caller's mic ring, expect it on the host
    let pcm: Vec<i16> = (0..SAMPLES_PER_FRAME * 12)
        .map(|i| ((i as f32 / 16.0).sin() * 8000.0) as i16)
        .collect();
    client.bus.capture.push(&pcm);
    wait_for("host hears audio", Duration::from_secs(6), || {
        server.state.rx_frames.load(Ordering::Relaxed) > 2
            && server.bus.play.available() > 0
    });

    // caller hangs up
    client.state.cmd_hangup();
    wait_for("call released", Duration::from_secs(8), || {
        client.state.phase() == Phase::Ready && server.state.phase() == Phase::Waiting
    });
    assert!(!*server.audio.mic_on.lock().unwrap(), "mic off after hangup");
    assert!(!*client.audio.mic_on.lock().unwrap(), "client mic off");
    assert!(client.state.tx_frames.load(Ordering::Relaxed) > 0);
}

#[test]
fn busy_line_is_refused() {
    let server = spawn_server(P_B);
    let a = spawn_client(P_B);
    wait_for("first client", Duration::from_secs(8), || {
        a.state.phase() == Phase::Ready
    });
    a.state.cmd_call();
    wait_for("incoming", Duration::from_secs(5), || {
        server.state.phase() == Phase::Incoming
    });

    let b = spawn_client(P_B);
    wait_for("second caller refused", Duration::from_secs(8), || {
        b.state
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|l| l.contains("REFUSED"))
    });
    assert_ne!(b.state.phase(), Phase::Talking);
}

#[test]
fn client_without_server_stays_offline() {
    let client = spawn_client(P_C);
    wait_for("offline", Duration::from_secs(10), || {
        client.state.phase() == Phase::Offline
    });
    assert!(
        client.state.detail().contains("CANNOT REACH"),
        "{}",
        client.state.detail()
    );
}

#[test]
fn hands_free_off_stops_the_uplink() {
    let server = spawn_server(P_D);
    let client = spawn_client(P_D);
    wait_for("client", Duration::from_secs(8), || client.state.phase() == Phase::Ready);
    client.state.cmd_call();
    wait_for("ringing", Duration::from_secs(5), || {
        server.state.phase() == Phase::Incoming
    });
    answer(&server);
    wait_for("talking", Duration::from_secs(5), || {
        client.state.phase() == Phase::Talking
    });

    // switch the caller to push-to-talk and stay silent: no frames must flow
    client.state.hands_free.store(false, Ordering::Relaxed);
    client.bus.capture.push(&vec![1000i16; SAMPLES_PER_FRAME * 8]);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(client.state.tx_frames.load(Ordering::Relaxed), 0);

    // holding PTT lets them through
    client.state.ptt.store(true, Ordering::Relaxed);
    client.bus.capture.push(&vec![1000i16; SAMPLES_PER_FRAME * 8]);
    wait_for("ptt uplink", Duration::from_secs(5), || {
        client.state.tx_frames.load(Ordering::Relaxed) > 0
    });
}
