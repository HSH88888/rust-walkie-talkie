// SPDX-License-Identifier: MIT
//! Host-only preview renderer: draws the phone screen to a PPM so the layout can
//! be checked without a device.
//!
//!     cargo run --bin preview -- server 1080 2340 /tmp/server.ppm

use std::io::Write;
use std::time::Instant;

use walkie::state::*;
use walkie::ui::canvas::Canvas;
use walkie::ui::Ui;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let scene = args.get(1).cloned().unwrap_or_else(|| "server".into());
    let w: i32 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(1080);
    let h: i32 = args.get(3).map(|s| s.parse().unwrap()).unwrap_or(2340);
    let out = args.get(4).cloned().unwrap_or_else(|| "/tmp/preview.ppm".into());

    let st = AppState::new();
    st.set_ips(
        Some(u32::from_be_bytes([192, 168, 0, 12])),
        Some(u32::from_be_bytes([121, 130, 10, 4])),
    );
    match scene.as_str() {
        "incoming" => {
            st.set_room("121.130.10.4:7788", true);
            st.set_phase(Phase::Incoming);
            st.set_detail("CALL FROM 121.130.10.4:51233");
            *st.peer.lock().unwrap() = "121.130.10.4:51233".into();
            st.log("LISTENING 0.0.0.0:7788");
            st.log("INCOMING CALL 121.130.10.4:51233 [PHONE-A]");
        }
        "talking" => {
            st.set_room("121.130.10.4:7788", true);
            st.set_phase(Phase::Talking);
            st.set_detail("IN CALL WITH 121.130.10.4:51233");
            *st.peer.lock().unwrap() = "121.130.10.4:51233".into();
            st.tx_level.store(620, std::sync::atomic::Ordering::Relaxed);
            st.rx_level.store(380, std::sync::atomic::Ordering::Relaxed);
            st.log("LISTENING 0.0.0.0:7788");
            st.log("INCOMING CALL 121.130.10.4:51233 [PHONE-A]");
            st.log("CALL ANSWERED");
        }
        "client" | "ready" => {
            st.set_target("121.130.10.4:7788");
            st.set_room("121.130.10.4:7788", true);
            st.set_phase(Phase::Ready);
            st.set_detail("LINK 121.130.10.4:7788 HOST SERVER");
            st.log("CONNECTED 121.130.10.4:7788");
        }
        "keypad" => {
            st.set_target("121.130.10.4:7788");
            st.set_room("121.130.10.4:7788", true);
            st.set_phase(Phase::Offline);
            st.set_detail("CANNOT REACH 121.130.10.4:7788");
            st.log("CONNECT FAILED");
        }
        "ringing" => {
            st.set_target("121.130.10.4:7788");
            st.set_room("121.130.10.4:7788", true);
            st.set_phase(Phase::Ringing);
            st.set_detail("CALLING HOST...");
            st.log("CONNECTED 121.130.10.4:7788");
            st.log("CALL PLACED");
        }
        _ => {
            st.set_room("0.0.0.0:7788", true);
            st.set_phase(Phase::Waiting);
            st.set_detail("LISTENING 0.0.0.0:7788");
            st.log("BOOT OK");
            st.log("LISTENING 0.0.0.0:7788");
        }
    }
    st.set_mic(true);

    let mut px = vec![0u32; (w * h) as usize];
    let scale = w as f32 / 1080.0;
    {
        let mut c = Canvas::new(&mut px, w, h, w, scale);
        let mut ui = Ui::new();
        if scene == "keypad" {
            ui.editing = true;
            ui.edit_buf = "121.130.10.4:778".into();
        }
        ui.draw(&mut c, &st, Instant::now());
    }

    let mut f = std::fs::File::create(&out).unwrap();
    write!(f, "P6\n{} {}\n255\n", w, h).unwrap();
    let mut row = Vec::with_capacity(w as usize * 3);
    for y in 0..h {
        row.clear();
        for x in 0..w {
            let p = px[(y * w + x) as usize];
            row.push((p & 0xff) as u8);
            row.push(((p >> 8) & 0xff) as u8);
            row.push(((p >> 16) & 0xff) as u8);
        }
        f.write_all(&row).unwrap();
    }
    println!("wrote {out}");
    println!("mode={:?} phase={:?}", mode(), st.phase());
}
