// SPDX-License-Identifier: MIT
//! Screen layout and touch handling for both apps.  Pure drawing code: it only
//! reads `AppState`, so the same layout can be rendered to a PNG on the host.

pub mod canvas;
pub mod font_data;

use std::time::Instant;

use canvas::{rgb, vertical_meter, Canvas};

use crate::state::{mode, AppState, Mode, Phase, RoomState, VERSION};

pub const BG: u32 = rgb(11, 15, 20);
pub const CARD: u32 = rgb(19, 26, 34);
pub const CARD_HI: u32 = rgb(28, 38, 49);
pub const LINE: u32 = rgb(38, 51, 64);
pub const TEXT: u32 = rgb(232, 239, 245);
pub const MUTED: u32 = rgb(143, 163, 179);
pub const DIM: u32 = rgb(88, 105, 120);
pub const GREEN: u32 = rgb(46, 211, 160);
pub const OKC: u32 = rgb(70, 220, 140);
pub const AMBER: u32 = rgb(242, 169, 59);
pub const RED: u32 = rgb(229, 72, 77);
pub const BLUE: u32 = rgb(72, 152, 255);
pub const INK: u32 = rgb(9, 12, 16);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    CopyAddress,
    OpenGithub,
    RefreshRoom,
    Answer,
    Hangup,
    Call,
    ToggleHandsFree,
    Ptt(bool),
    EditAddress,
    Key(char),
    KeyDel,
    KeyClear,
    KeyCancel,
    KeyOk,
    AskMic,
    None,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TouchPhase {
    Down,
    Move,
    Up,
    Cancel,
}

struct Hit {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    action: Action,
}

pub struct Ui {
    hit: Vec<Hit>,
    pressed: Option<Action>,
    pub editing: bool,
    pub edit_buf: String,
    pub ptt_held: bool,
    pub flash: f32,
}

impl Default for Ui {
    fn default() -> Self {
        Self::new()
    }
}

impl Ui {
    pub fn new() -> Ui {
        Ui {
            hit: Vec::new(),
            pressed: None,
            editing: false,
            edit_buf: String::new(),
            ptt_held: false,
            flash: 0.0,
        }
    }

    // -- touch -------------------------------------------------------------
    pub fn touch(&mut self, x: f32, y: f32, phase: TouchPhase) -> Action {
        match phase {
            TouchPhase::Down => {
                let found = self.hit_at(x, y);
                self.pressed = found;
                match found {
                    Some(Action::Ptt(_)) => {
                        self.ptt_held = true;
                        Action::Ptt(true)
                    }
                    Some(a) => a,
                    None => Action::None,
                }
            }
            TouchPhase::Move => Action::None,
            TouchPhase::Up | TouchPhase::Cancel => {
                let pressed = self.pressed.take();
                if self.ptt_held {
                    self.ptt_held = false;
                    return Action::Ptt(false);
                }
                match pressed {
                    Some(a) if phase == TouchPhase::Up => {
                        if self.hit_at(x, y) == Some(a) {
                            a
                        } else {
                            Action::None
                        }
                    }
                    _ => Action::None,
                }
            }
        }
    }

    fn hit_at(&self, x: f32, y: f32) -> Option<Action> {
        for h in self.hit.iter().rev() {
            if x >= h.x && x <= h.x + h.w && y >= h.y && y <= h.y + h.h {
                return Some(h.action);
            }
        }
        None
    }

    fn add_hit(&mut self, x: f32, y: f32, w: f32, h: f32, action: Action) {
        self.hit.push(Hit {
            x,
            y,
            w,
            h,
            action,
        });
    }

    // -- widgets -----------------------------------------------------------
    #[allow(clippy::too_many_arguments)]
    fn button(
        &mut self,
        c: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        fill: u32,
        fg: u32,
        enabled: bool,
        action: Action,
    ) {
        let color = if enabled { fill } else { rgb(24, 31, 40) };
        let fg = if enabled { fg } else { DIM };
        c.round_rect(x, y, w, h, 18.0, color);
        let size = (h * 0.30).clamp(18.0, 34.0);
        c.text_center(x + w * 0.5, y + (h - c.line_height(size)) * 0.5 - 2.0, size, fg, label);
        if enabled {
            self.add_hit(x, y, w, h, action);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn button2(
        &mut self,
        c: &mut Canvas,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        label: &str,
        sub: &str,
        fill: u32,
        fg: u32,
        enabled: bool,
        action: Action,
    ) {
        let color = if enabled { fill } else { rgb(24, 31, 40) };
        let fg = if enabled { fg } else { DIM };
        c.round_rect(x, y, w, h, 18.0, color);
        let size = (h * 0.26).clamp(18.0, 30.0);
        c.text_center(x + w * 0.5, y + h * 0.5 - size * 1.05, size, fg, label);
        let ss = (size * 0.60).max(14.0);
        c.text_center(x + w * 0.5, y + h * 0.5 + size * 0.38, ss, canvas::mix(fg, CARD_HI, 0.35), sub);
        if enabled {
            self.add_hit(x, y, w, h, action);
        }
    }

    // -- main draw ---------------------------------------------------------
    pub fn draw(&mut self, c: &mut Canvas, st: &AppState, now: Instant) {
        self.hit.clear();
        self.flash = now.elapsed().as_secs_f32();
        c.fill(BG);
        let dh = c.dh();
        let pad = 24.0;
        let w = c.dw() - pad * 2.0;

        // header
        let mut y = 44.0;
        c.text(pad + 6.0, y, 44.0, TEXT, "WALKIE");
        let tag = mode_label_box();
        let tw = c.measure(22.0, tag) + 26.0;
        c.round_rect(pad + 6.0 + c.measure(44.0, "WALKIE") + 14.0, y + 10.0, tw, 34.0, 10.0, LINE);
        c.text(
            pad + 6.0 + c.measure(44.0, "WALKIE") + 27.0,
            y + 13.0,
            22.0,
            GREEN,
            tag,
        );
        c.text_right(pad + w, y + 16.0, 20.0, DIM, VERSION);
        y += 60.0;
        c.hline(pad, y, w, 2.0, LINE);
        y += 18.0;

        // status card
        let status_h = 300.0;
        c.round_rect(pad, y, w, status_h, 24.0, CARD);
        let phase = st.phase();
        let pulse = ((self.flash * 2.2).sin() * 0.5 + 0.5) as f32;
        let (accent, blink) = phase_style(phase);
        let dot_alpha = if blink {
            0.35 + 0.65 * pulse
        } else {
            1.0
        };
        c.circle(pad + 40.0, y + 52.0, 9.0, canvas::with_alpha(accent, dot_alpha));
        let head = phase.headline();
        let mut size = 56.0;
        while c.measure(size, head) > w - 80.0 && size > 26.0 {
            size -= 2.0;
        }
        c.text(pad + 64.0, y + 22.0, size, accent, head);

        let detail = st.detail();
        let mut ds = 24.0;
        while c.measure(ds, &detail) > w - 60.0 && ds > 14.0 {
            ds -= 1.0;
        }
        c.text(pad + 40.0, y + 104.0, ds, MUTED, &detail);

        // peer + timer line
        let peer = st.peer.lock().unwrap().clone();
        let mut line2 = String::new();
        if !peer.is_empty() {
            line2.push_str(&format!("PEER {peer}"));
        }
        if phase == Phase::Talking {
            let s = st.call_seconds();
            if !line2.is_empty() {
                line2.push_str("   ");
            }
            line2.push_str(&format!("{:02}:{:02}", s / 60, s % 60));
        }
        if !line2.is_empty() {
            c.text(pad + 40.0, y + 146.0, 24.0, TEXT, &line2);
        }

        // meters
        let mw = (w - 80.0 - 24.0) * 0.5;
        let ty = y + 208.0;
        let tx = st.tx_level.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
        let rx = st.rx_level.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
        c.text(pad + 40.0, ty - 2.0, 18.0, DIM, "TX");
        vertical_meter(c, pad + 40.0 + 34.0, ty + 3.0, mw - 34.0, 12.0, tx, GREEN);
        c.text(pad + 40.0 + mw + 40.0, ty - 2.0, 18.0, DIM, "RX");
        vertical_meter(c, pad + 40.0 + mw + 74.0, ty + 3.0, mw - 34.0, 12.0, rx, BLUE);

        // audio / permission warnings
        if !st.mic_ok.load(std::sync::atomic::Ordering::Relaxed) {
            let warn = if st.need_mic.load(std::sync::atomic::Ordering::Relaxed) {
                "MIC PERMISSION NEEDED — TAP TO ALLOW"
            } else {
                "MIC NOT AVAILABLE"
            };
            c.round_rect(pad + 40.0, y + status_h - 46.0, c.measure(20.0, warn) + 30.0, 32.0, 10.0, canvas::mix(CARD, AMBER, 0.16));
            c.text(pad + 55.0, y + status_h - 42.0, 20.0, AMBER, warn);
            self.add_hit(pad + 40.0, y + status_h - 46.0, c.measure(20.0, warn) + 30.0, 32.0, Action::AskMic);
        } else if let Ok(err) = st.audio_error.try_lock() {
            if !err.is_empty() {
                let e = err.clone();
                if !e.is_empty() {
                    c.text(pad + 40.0, y + status_h - 40.0, 18.0, RED, &e);
                }
            }
        }
        y += status_h + 18.0;

        // mode specific middle + bottom
        let bottom_h = match mode() {
            Mode::Server => 30.0 + 22.0 + 112.0 + 16.0 + 156.0 + 16.0 + 106.0 + 24.0,
            Mode::Client => 30.0 + 22.0 + 104.0 + 16.0 + 250.0 + 16.0 + 150.0 + 24.0,
        };
        let buttons_top = (dh - bottom_h).max(y + 60.0);

        match mode() {
            Mode::Server => {
                self.server_body(c, st, pad, y, w, buttons_top);
                self.server_buttons(c, st, pad, w, buttons_top, dh);
            }
            Mode::Client => {
                self.client_body(c, st, pad, y, w, buttons_top);
                self.client_buttons(c, st, pad, w, buttons_top, dh);
            }
        }

        if self.editing {
            self.keypad(c, st, dh);
        }
    }

    // -- server ------------------------------------------------------------
    fn server_body(&mut self, c: &mut Canvas, st: &AppState, x: f32, y: f32, w: f32, log_top: f32) {
        let h = 236.0;
        c.round_rect(x, y, w, h, 22.0, CARD);
        let local = st.local_ip.lock().unwrap().clone();
        let public = st.public_ip.lock().unwrap().clone();
        let room = st.room_raw.lock().unwrap().clone();
        let room_line = {
            let r = walkie_core::room::parse(&room);
            let t = r.text();
            if t.is_empty() {
                "--".to_string()
            } else {
                t
            }
        };
        let rows = [
            ("LOCAL", local.clone(), DIM),
            ("PUBLIC", public.clone(), TEXT),
            ("ROOM", room_line, TEXT),
        ];
        let mut ry = y + 26.0;
        for (label, value, color) in rows {
            c.text(x + 34.0, ry, 20.0, DIM, label);
            c.text(x + 180.0, ry - 4.0, 28.0, color, &value);
            ry += 58.0;
        }
        let (chip, chip_color) = match st.room_state() {
            RoomState::MatchesPublic => ("ROOM OK", OKC),
            RoomState::Unset => ("NO PUBLIC IP", AMBER),
            RoomState::Different => ("DIFFERS", AMBER),
            RoomState::FetchFailed => ("UNREADABLE", RED),
            RoomState::Unknown => ("...", DIM),
        };
        let cw = c.measure(18.0, chip) + 26.0;
        c.round_rect(
            x + w - cw - 24.0,
            y + 20.0,
            cw,
            30.0,
            9.0,
            canvas::mix(CARD, chip_color, 0.18),
        );
        c.text(x + w - cw - 24.0 + 13.0, y + 24.0, 18.0, chip_color, chip);

        let step1 = format!("FORWARD TCP {} TO {}", st.port(), local);
        let step2 = format!("PUT {} IN room.txt ON GITHUB", format!("{public}:{}", st.port()));
        let steps = [
            ("1", step1.as_str()),
            ("2", step2.as_str()),
            ("3", "CALLERS TYPE THAT ADDRESS IN THE CLIENT APP"),
        ];
        let log_h = 176.0;
        let log_y = log_top - log_h;
        self.log_card(c, st, x, log_y, w, log_h);
        self.help_card(c, st, x, log_y - 16.0 - 240.0, w, 240.0, "HOW TO GET CALLED", &steps);
        self.channel_card(c, st, x, y + h + 16.0, w, (log_y - 16.0 - 240.0) - 16.0 - (y + h + 16.0));
    }

    fn server_buttons(&mut self, c: &mut Canvas, st: &AppState, x: f32, w: f32, top: f32, dh: f32) {
        let mut y = top;
        let gap = 16.0;
        let third = (w - gap * 2.0) / 3.0;
        self.button(c, x, y, third, 106.0, "COPY IP", BLUE, TEXT, true, Action::CopyAddress);
        self.button(c, x + third + gap, y, third, 106.0, "GITHUB", CARD_HI, TEXT, true, Action::OpenGithub);
        self.button(c, x + (third + gap) * 2.0, y, third, 106.0, "REFRESH", CARD_HI, TEXT, true, Action::RefreshRoom);
        y += 106.0 + gap;

        let phase = st.phase();
        let incoming = phase == Phase::Incoming;
        let talking = phase == Phase::Talking;
        let half = (w - gap) * 0.5;
        self.button(
            c,
            x,
            y,
            half,
            156.0,
            "ANSWER",
            GREEN,
            INK,
            incoming,
            Action::Answer,
        );
        self.button(
            c,
            x + half + gap,
            y,
            half,
            156.0,
            "HANGUP",
            RED,
            TEXT,
            incoming || talking,
            Action::Hangup,
        );
        y += 156.0 + gap;

        let hands = st.hands_free.load(std::sync::atomic::Ordering::Relaxed);
        let (label, sub) = if hands {
            ("HANDS-FREE ON", "TAP FOR PUSH-TO-TALK")
        } else {
            ("PUSH-TO-TALK", "TAP FOR HANDS-FREE")
        };
        self.button2(
            c,
            x,
            y,
            w,
            112.0,
            label,
            sub,
            canvas::mix(CARD, GREEN, 0.16),
            GREEN,
            true,
            Action::ToggleHandsFree,
        );

        let hint = format!("TCP {} - FORWARD THIS PORT TO THE PHONE IN YOUR ROUTER", st.port());
        let mut hs = 19.0;
        while c.measure(hs, &hint) > w && hs > 12.0 {
            hs -= 1.0;
        }
        c.text_center(x + w * 0.5, dh - 44.0, hs, DIM, &hint);
    }

    // -- client ------------------------------------------------------------
    fn client_body(&mut self, c: &mut Canvas, st: &AppState, x: f32, y: f32, w: f32, log_top: f32) {
        let h = 190.0;
        c.round_rect(x, y, w, h, 22.0, CARD);
        c.text(x + 34.0, y + 22.0, 19.0, DIM, "ROOM ADDRESS");
        let target = st.target();
        let mut ts = 38.0;
        while c.measure(ts, &target) > w - 260.0 && ts > 18.0 {
            ts -= 2.0;
        }
        c.text(x + 34.0, y + 54.0, ts, TEXT, &target);
        c.text(x + 34.0, y + 122.0, 18.0, DIM, "TAP TO TYPE  ·  AUTO-LOADED FROM room.txt");
        let bw = 190.0;
        self.button(
            c,
            x + w - bw - 20.0,
            y + h - 76.0,
            bw,
            56.0,
            "REFRESH",
            CARD_HI,
            TEXT,
            true,
            Action::RefreshRoom,
        );
        self.add_hit(x + 20.0, y + 10.0, w - 40.0, h - 90.0, Action::EditAddress);

        let steps = [
            ("1", "TAP CALL - THE HOST MUST PRESS ANSWER"),
            ("2", "HOLD PTT OR SWITCH TO HANDS-FREE"),
            ("3", "HANG UP RELEASES THE CHANNEL"),
        ];
        let log_h = 176.0;
        let log_y = log_top - log_h;
        self.log_card(c, st, x, log_y, w, log_h);
        self.help_card(c, st, x, log_y - 16.0 - 240.0, w, 240.0, "HOW TO TALK", &steps);
        self.channel_card(c, st, x, y + h + 16.0, w, (log_y - 16.0 - 240.0) - 16.0 - (y + h + 16.0));
    }

    fn help_card(
        &mut self,
        c: &mut Canvas,
        _st: &AppState,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        title: &str,
        steps: &[(&str, &str)],
    ) {
        c.round_rect(x, y, w, h, 22.0, CARD);
        c.text(x + 30.0, y + 18.0, 18.0, DIM, title);
        let mut yy = y + 52.0;
        for (num, text) in steps {
            c.circle(x + 44.0, yy + 14.0, 15.0, canvas::mix(CARD, GREEN, 0.22));
            c.text_center(x + 44.0, yy + 2.0, 18.0, GREEN, num);
            let mut size = 21.0;
            while c.measure(size, text) > w - 110.0 && size > 12.0 {
                size -= 1.0;
            }
            c.text(x + 72.0, yy, size, TEXT, text);
            yy += c.line_height(size) * 0.8 + 22.0;
            if yy > y + h - 40.0 {
                break;
            }
        }
    }

    fn client_buttons(&mut self, c: &mut Canvas, st: &AppState, x: f32, w: f32, top: f32, dh: f32) {
        let mut y = top;
        let gap = 16.0;
        let hands = st.hands_free.load(std::sync::atomic::Ordering::Relaxed);
        let phase = st.phase();
        let talking = phase == Phase::Talking;
        let (label, sub) = if hands {
            ("HANDS-FREE ON", "TAP FOR PUSH-TO-TALK")
        } else {
            ("PUSH-TO-TALK", "TAP FOR HANDS-FREE")
        };
        self.button2(
            c,
            x,
            y,
            w,
            104.0,
            label,
            sub,
            canvas::mix(CARD, GREEN, 0.16),
            GREEN,
            true,
            Action::ToggleHandsFree,
        );
        y += 104.0 + gap;

        // big PTT pad
        let ptt_on = !hands;
        let fill = if ptt_on && self.ptt_held { GREEN } else { CARD_HI };
        let fg = if ptt_on && self.ptt_held { INK } else { TEXT };
        c.round_rect(x, y, w, 250.0, 24.0, fill);
        c.text_center(x + w * 0.5, y + 70.0, 46.0, fg, "PTT");
        let sub = if ptt_on {
            "HOLD TO TALK"
        } else {
            "HANDS-FREE - TAP MODE ABOVE"
        };
        c.text_center(x + w * 0.5, y + 140.0, 22.0, canvas::mix(fg, CARD_HI, 0.3), sub);
        if talking && ptt_on {
            self.add_hit(x, y, w, 250.0, Action::Ptt(true));
        }
        y += 250.0 + gap;

        let can_call = phase == Phase::Ready || phase == Phase::Incoming;
        let can_hang = talking || phase == Phase::Ringing;
        if can_hang {
            self.button(c, x, y, w, 150.0, "HANG UP", RED, TEXT, true, Action::Hangup);
        } else {
            self.button(
                c,
                x,
                y,
                w,
                150.0,
                if phase == Phase::Ringing { "CALLING..." } else { "CALL" },
                GREEN,
                INK,
                can_call && phase != Phase::Ringing,
                Action::Call,
            );
        }
        let hint = format!("TCP {} - THE HOST MUST RUN THE SERVER APP", st.port());
        let mut hs = 19.0;
        while c.measure(hs, &hint) > w && hs > 12.0 {
            hs -= 1.0;
        }
        c.text_center(x + w * 0.5, dh - 44.0, hs, DIM, &hint);
    }

    /// Big channel dial: rings, a sweep while idle, level arcs while talking.
    fn channel_card(&mut self, c: &mut Canvas, st: &AppState, x: f32, y: f32, w: f32, h: f32) {
        if h < 200.0 {
            return;
        }
        c.round_rect(x, y, w, h, 22.0, CARD);
        let cx = x + w * 0.5;
        let cy = y + h * 0.5;
        let phase = st.phase();
        let (accent, _) = phase_style(phase);
        let r = ((h * 0.5 - 34.0).min(w * 0.34)).clamp(70.0, 250.0);

        for i in 0..3 {
            let rr = r * (1.0 - i as f32 * 0.31);
            c.ring(cx, cy, rr, 1.5, canvas::mix(CARD, accent, 0.16));
        }
        // sweep (idle / connecting) or pulsing halo (incoming / ringing)
        let t = self.flash;
        match phase {
            Phase::Waiting | Phase::Ready | Phase::Connecting | Phase::Offline => {
                let ang = t * 1.6;
                for k in 0..28 {
                    let f = k as f32 / 28.0;
                    let a = ang - f * 0.9;
                    let rr = r * (0.66 + 0.34 * f);
                    let (sx, sy) = (cx + rr * a.sin(), cy - rr * a.cos());
                    c.circle(sx, sy, 3.0, canvas::mix(CARD, accent, 0.10 + 0.5 * f));
                }
            }
            Phase::Incoming | Phase::Ringing => {
                let p = (t * 1.1).fract();
                c.ring(cx, cy, r * (0.7 + 0.35 * p), 2.0, canvas::mix(CARD, accent, 0.45 * (1.0 - p)));
                let p2 = ((t * 1.1) + 0.5).fract();
                c.ring(cx, cy, r * (0.7 + 0.35 * p2), 2.0, canvas::mix(CARD, accent, 0.35 * (1.0 - p2)));
            }
            Phase::Talking => {
                let tx = st.tx_level.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
                let rx = st.rx_level.load(std::sync::atomic::Ordering::Relaxed) as f32 / 1000.0;
                c.circle(cx, cy, r * 0.62, canvas::mix(CARD, accent, 0.06 + 0.10 * rx));
                c.arc(cx, cy, r * 0.92, 7.0, 0.0, 0.02 + rx * 5.9, canvas::mix(CARD, BLUE, 0.9));
                c.arc(cx, cy, r * 0.76, 7.0, 0.0, 0.02 + tx * 5.9, canvas::mix(CARD, GREEN, 0.9));
            }
            _ => {}
        }
        c.text_center(cx, cy - 46.0, 62.0, accent, &format!("{}", st.port()));
        c.text_center(cx, cy + 26.0, 20.0, DIM, "TCP CHANNEL");
        let sub = match phase {
            Phase::Waiting => "LISTENING",
            Phase::Incoming => "ANSWER OR DECLINE",
            Phase::Talking => "ON AIR",
            Phase::Ready => "LINKED",
            Phase::Ringing => "WAITING FOR ANSWER",
            Phase::Connecting => "DIALING",
            Phase::Offline => "NO LINK",
            Phase::Error => "CHECK THE LOG",
            Phase::Booting => "STARTING",
        };
        c.text_center(cx, cy + 56.0, 18.0, canvas::mix(CARD, accent, 0.75), sub);
    }

    fn log_card(&mut self, c: &mut Canvas, st: &AppState, x: f32, y: f32, w: f32, h: f32) {
        if h < 80.0 {
            return;
        }
        c.round_rect(x, y, w, h, 22.0, CARD);
        c.text(x + 30.0, y + 18.0, 18.0, DIM, "EVENTS");
        c.text_right(x + w - 30.0, y + 18.0, 18.0, DIM, "NEWEST FIRST");
        let log = st.log.lock().unwrap();
        let lines: Vec<String> = log.iter().rev().cloned().collect();
        let mut ly = y + 52.0;
        for (i, line) in lines.iter().enumerate() {
            let mut size = 23.0;
            while c.measure(size, line) > w - 70.0 && size > 12.0 {
                size -= 1.0;
            }
            let color = if i == 0 { TEXT } else { MUTED };
            c.text(x + 30.0, ly, size, color, line);
            ly += c.line_height(size) * 0.82;
            if ly > y + h - 30.0 {
                break;
            }
        }
    }

    // -- keypad overlay ----------------------------------------------------
    fn keypad(&mut self, c: &mut Canvas, st: &AppState, dh: f32) {
        // dim everything behind the panel
        c.dim(0.0, 0.0, c.dw(), dh, 0.62);

        let pad = 24.0;
        let w = c.dw() - pad * 2.0;
        let key_h = 96.0;
        let gap = 14.0;
        let panel_h = 172.0 + key_h * 5.0 + gap * 4.0 + 92.0;
        let top = (dh - panel_h - 24.0).max(20.0);
        c.round_rect(pad, top, w, panel_h, 26.0, CARD);
        c.text(pad + 30.0, top + 24.0, 22.0, DIM, "ROOM ADDRESS  IP:PORT");
        let buf = self.edit_buf.clone();
        let mut bs = 44.0;
        while c.measure(bs, &format!("{buf}")) > w - 70.0 && bs > 20.0 {
            bs -= 2.0;
        }
        c.text(pad + 30.0, top + 58.0, bs, TEXT, &buf);
        let cw = c.measure(bs, &buf);
        let blink = ((self.flash * 2.0) as i32) % 2 == 0;
        if blink {
            c.rect(pad + 32.0 + cw, top + 58.0, 3.0, bs * 0.9, GREEN);
        }
        let ok_addr = walkie_core::room::parse_typed(&buf).is_some();
        let note = if ok_addr {
            "LOOKS GOOD — PRESS OK"
        } else {
            "NEED IPv4:PORT  (e.g. 121.130.5.8:7788)"
        };
        c.text(pad + 30.0, top + 118.0, 18.0, if ok_addr { OKC } else { AMBER }, note);

        let kw = (w - gap * 2.0) / 3.0;
        let rows: [[&str; 3]; 5] = [
            ["1", "2", "3"],
            ["4", "5", "6"],
            ["7", "8", "9"],
            [".", "0", ":"],
            ["DEL", "CLR", "OK"],
        ];
        let mut ky = top + 160.0;
        for row in rows {
            for (i, label) in row.iter().enumerate() {
                let x = pad + i as f32 * (kw + gap);
                let (fill, fg) = match *label {
                    "OK" => (GREEN, INK),
                    "DEL" | "CLR" => (CARD_HI, MUTED),
                    _ => (CARD_HI, TEXT),
                };
                c.round_rect(x, ky, kw, key_h, 16.0, fill);
                c.text_center(x + kw * 0.5, ky + (key_h - c.line_height(36.0)) * 0.5 - 2.0, 36.0, fg, label);
                let action = match *label {
                    "DEL" => Action::KeyDel,
                    "CLR" => Action::KeyClear,
                    "OK" => Action::KeyOk,
                    s => Action::Key(s.chars().next().unwrap()),
                };
                self.add_hit(x, ky, kw, key_h, action);
            }
            ky += key_h + gap;
        }
        // cancel fills the last strip
        let cancel_h = 70.0;
        c.round_rect(pad, top + panel_h - cancel_h - 16.0, w, cancel_h, 16.0, canvas::mix(CARD, RED, 0.22));
        c.text_center(
            pad + w * 0.5,
            top + panel_h - cancel_h - 16.0 + (cancel_h - c.line_height(26.0)) * 0.5,
            26.0,
            RED,
            "CANCEL",
        );
        self.add_hit(
            pad,
            top + panel_h - cancel_h - 16.0,
            w,
            cancel_h,
            Action::KeyCancel,
        );

        let _ = st;
    }
}

fn mode_label_box() -> &'static str {
    match mode() {
        Mode::Server => "SERVER",
        Mode::Client => "CLIENT",
    }
}

fn phase_style(p: Phase) -> (u32, bool) {
    match p {
        Phase::Talking => (OKC, false),
        Phase::Incoming => (AMBER, true),
        Phase::Ringing => (GREEN, true),
        Phase::Waiting | Phase::Ready => (GREEN, false),
        Phase::Connecting => (MUTED, true),
        Phase::Error => (RED, true),
        Phase::Offline => (MUTED, false),
        Phase::Booting => (MUTED, false),
    }
}

/// Element-wise helpers used by the preview renderer.
pub fn design_scale(width: i32) -> f32 {
    width as f32 / 1080.0
}

/// Convenience used by both the device renderer and the host preview.
pub fn render(c: &mut Canvas, ui: &mut Ui, st: &AppState, now: Instant) {
    ui.draw(c, st, now);
}

pub fn port() -> u16 {
    walkie_core::PORT
}
