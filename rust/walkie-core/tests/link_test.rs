// SPDX-License-Identifier: MIT
//! End-to-end protocol test over a real localhost TCP socket:
//! HELLO -> RING -> ACCEPT -> AUDIO both ways -> HANGUP -> close.

use std::io::ErrorKind;
use std::net::TcpListener;
use std::thread;
use std::time::{Duration, Instant};

use walkie_core::adpcm::{AdpcmDecoder, AdpcmEncoder, FRAME_BYTES, SAMPLES_PER_FRAME};
use walkie_core::{Frame, Link};

fn sine(seq: u32, freq: f32) -> Vec<i16> {
    (0..SAMPLES_PER_FRAME)
        .map(|i| {
            let t = (seq as f32 * SAMPLES_PER_FRAME as f32 + i as f32) / 16_000.0;
            ((t * freq * std::f32::consts::TAU).sin() * 9000.0) as i16
        })
        .collect()
}

fn next_frame(link: &mut Link, wait: Duration) -> Frame {
    let deadline = Instant::now() + wait;
    loop {
        match link.recv() {
            Ok(Some(f)) => return f,
            Ok(None) => {
                if Instant::now() > deadline {
                    panic!("timed out waiting for a frame");
                }
            }
            Err(e) => panic!("link error: {e}"),
        }
    }
}

#[test]
fn full_call_flow_over_loopback() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();

    let server = thread::spawn(move || {
        let (sock, _) = listener.accept().unwrap();
        let mut link = Link::from_stream(sock).unwrap();
        let peer = link.handshake("SERVER", Duration::from_secs(3)).unwrap();
        assert_eq!(peer, "PHONE-A");

        // Wait for the call request.
        loop {
            match next_frame(&mut link, Duration::from_secs(3)) {
                Frame::Ring => {
                    link.send(&Frame::Accept).unwrap();
                    break;
                }
                Frame::Ping => link.send(&Frame::Pong).unwrap(),
                other => panic!("unexpected {other:?} before RING"),
            }
        }

        // Echo five decoded-then-re-encoded audio frames back.
        let mut dec = AdpcmDecoder::new();
        let mut enc = AdpcmEncoder::new();
        let mut echoed = 0;
        let mut seqs = Vec::new();
        while echoed < 5 {
            match next_frame(&mut link, Duration::from_secs(3)) {
                Frame::Audio { seq, data } => {
                    assert_eq!(data.len(), FRAME_BYTES);
                    let mut pcm = vec![0i16; SAMPLES_PER_FRAME];
                    dec.decode_frame(&data, &mut pcm);
                    assert!(pcm.iter().any(|&s| s != 0), "decoded silence");
                    seqs.push(seq);
                    let back = enc.encode_frame(&pcm);
                    link.send(&Frame::Audio {
                        seq,
                        data: back.to_vec(),
                    })
                    .unwrap();
                    echoed += 1;
                }
                Frame::Ping => link.send(&Frame::Pong).unwrap(),
                other => panic!("unexpected {other:?} during audio"),
            }
        }

        // HANGUP from the caller ends the call.
        match next_frame(&mut link, Duration::from_secs(3)) {
            Frame::Hangup => {}
            other => panic!("expected HANGUP, got {other:?}"),
        }
        link.send(&Frame::Hangup).unwrap();
        link.close();
        seqs
    });

    let mut link = Link::connect(&addr, Duration::from_secs(3)).unwrap();
    let peer = link.handshake("PHONE-A", Duration::from_secs(3)).unwrap();
    assert_eq!(peer, "SERVER");

    link.send(&Frame::Ring).unwrap();
    match next_frame(&mut link, Duration::from_secs(3)) {
        Frame::Accept => {}
        other => panic!("expected ACCEPT, got {other:?}"),
    }

    let mut enc = AdpcmEncoder::new();
    let mut dec = AdpcmDecoder::new();
    for seq in 0..5u32 {
        let pcm = sine(seq, 1000.0);
        let frame = enc.encode_frame(&pcm);
        link.send(&Frame::Audio {
            seq,
            data: frame.to_vec(),
        })
        .unwrap();
        match next_frame(&mut link, Duration::from_secs(3)) {
            Frame::Audio { seq: got, data } => {
                assert_eq!(got, seq);
                let mut out = vec![0i16; SAMPLES_PER_FRAME];
                dec.decode_frame(&data, &mut out);
                // after two lossy hops the waveform must still be recognisable
                assert!(out.iter().any(|&s| s.abs() > 1000));
            }
            other => panic!("expected AUDIO, got {other:?}"),
        }
    }

    link.send(&Frame::Hangup).unwrap();
    match next_frame(&mut link, Duration::from_secs(3)) {
        Frame::Hangup => {}
        other => panic!("expected HANGUP, got {other:?}"),
    }
    // Server closed: the next read reports the closed connection.
    let mut closed = None;
    for _ in 0..50 {
        match link.recv() {
            Ok(Some(_)) => continue,
            Ok(None) => thread::sleep(Duration::from_millis(20)),
            Err(e) => {
                closed = Some(e.kind());
                break;
            }
        }
    }
    assert_eq!(closed, Some(ErrorKind::UnexpectedEof));

    let seqs = server.join().unwrap();
    assert_eq!(seqs, vec![0, 1, 2, 3, 4]);
}

#[test]
fn rejects_garbage_frame() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    let t = thread::spawn(move || {
        use std::io::Write;
        let (mut sock, _) = listener.accept().unwrap();
        sock.write_all(&[99u8, 0, 0, 0, 0]).unwrap();
        thread::sleep(Duration::from_millis(300));
    });
    let mut link = Link::connect(&addr, Duration::from_secs(3)).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    let mut err = None;
    while Instant::now() < deadline {
        match link.recv() {
            Ok(None) => continue,
            Ok(Some(f)) => panic!("unexpected frame {f:?}"),
            Err(e) => {
                err = Some(e.kind());
                break;
            }
        }
    }
    assert_eq!(err, Some(ErrorKind::InvalidData));
    t.join().unwrap();
}
