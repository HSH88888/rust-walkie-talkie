// SPDX-License-Identifier: MIT
//! AAudio bound directly through FFI: one low-latency 16 kHz mono input stream
//! and one output stream.  The callbacks only move samples through lock-free
//! rings, so the network thread never blocks the audio device.

use std::os::raw::{c_int, c_void};
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use walkie_core::resample::Resampler;
use walkie_core::ring::SampleRing;
use walkie_core::tone::{Tone, ToneKind};
use walkie_core::SAMPLE_RATE;

use super::ffi::*;
use crate::engine::AudioCtl;
use crate::state::{self, AppState};

const MAX_MONO: usize = 4096;

struct OutCtx {
    play: Arc<SampleRing>,
    tone: Mutex<Option<Tone>>,
    rate: i32,
    ch: i32,
    mono: Vec<i16>,
    res: Vec<i16>,
    rs: Resampler,
}

struct InCtx {
    cap: Arc<SampleRing>,
    rate: i32,
    ch: i32,
    mono: Vec<i16>,
    res: Vec<i16>,
    rs: Resampler,
}

unsafe extern "C" fn out_callback(
    _stream: *mut AAudioStream,
    user: *mut c_void,
    data: *mut c_void,
    frames: c_int,
) -> i32 {
    let ctx = &mut *(user as *mut OutCtx);
    if data.is_null() || frames <= 0 {
        return AAUDIO_CALLBACK_RESULT_CONTINUE;
    }
    let total = frames as usize * ctx.ch as usize;
    let dst = slice::from_raw_parts_mut(data as *mut i16, total);

    let need = if ctx.rate == SAMPLE_RATE as i32 {
        (frames as usize).min(MAX_MONO)
    } else {
        ((frames as f64 * SAMPLE_RATE as f64 / ctx.rate as f64).ceil() as usize + 2).min(MAX_MONO)
    };
    let mono = &mut ctx.mono[..need];
    mono.fill(0);

    let mut toned = false;
    if !mono.is_empty() {
        if let Ok(mut guard) = ctx.tone.try_lock() {
            if let Some(tone) = guard.as_mut() {
                tone.fill(mono);
                toned = true;
                if tone.finished() {
                    *guard = None;
                }
            }
        }
        if !toned {
            ctx.play.pop(mono);
        }
    }

    if ctx.rate == SAMPLE_RATE as i32 {
        if ctx.ch == 1 {
            let n = dst.len().min(mono.len());
            dst[..n].copy_from_slice(&mono[..n]);
            for s in dst[n..].iter_mut() {
                *s = 0;
            }
        } else {
            for i in 0..frames as usize {
                let v = mono.get(i).copied().unwrap_or(0);
                for c in 0..ctx.ch as usize {
                    dst[i * ctx.ch as usize + c] = v;
                }
            }
        }
    } else {
        ctx.res.clear();
        ctx.rs.process_i16(mono, &mut ctx.res);
        for i in 0..frames as usize {
            let v = ctx.res.get(i).copied().unwrap_or(0);
            for c in 0..ctx.ch as usize {
                dst[i * ctx.ch as usize + c] = v;
            }
        }
    }
    AAUDIO_CALLBACK_RESULT_CONTINUE
}

unsafe extern "C" fn in_callback(
    _stream: *mut AAudioStream,
    user: *mut c_void,
    data: *mut c_void,
    frames: c_int,
) -> i32 {
    let ctx = &mut *(user as *mut InCtx);
    if data.is_null() || frames <= 0 {
        return AAUDIO_CALLBACK_RESULT_CONTINUE;
    }
    // A device may hand us a callback larger than our scratch buffer; keeping
    // the whole batch would index past ctx.mono and panic inside the AAudio
    // callback thread.
    let frames = (frames as usize).min(MAX_MONO);
    let ch = ctx.ch.max(1) as usize;
    let src = slice::from_raw_parts(data as *const i16, frames * ch);
    let mono = &mut ctx.mono[..frames];
    if ch == 1 {
        mono.copy_from_slice(&src[..frames]);
    } else {
        for i in 0..frames {
            let mut acc = 0i32;
            for c in 0..ch {
                acc += src[i * ch + c] as i32;
            }
            mono[i] = (acc / ch as i32).clamp(-32768, 32767) as i16;
        }
    }
    if ctx.rate == SAMPLE_RATE as i32 {
        ctx.cap.push(mono);
    } else {
        ctx.res.clear();
        ctx.rs.process_i16(mono, &mut ctx.res);
        ctx.cap.push(&ctx.res);
    }
    AAUDIO_CALLBACK_RESULT_CONTINUE
}

pub struct AndroidAudio {
    state: Arc<AppState>,
    cap: Arc<SampleRing>,
    play: Arc<SampleRing>,
    out: AtomicPtr<AAudioStream>,
    inp: AtomicPtr<AAudioStream>,
    out_ctx: *mut OutCtx,
    in_ctx: *mut InCtx,
    mic_on: AtomicBool,
    paused: AtomicBool,
    pub rate: AtomicU32,
    pub channels: AtomicU32,
}

unsafe impl Send for AndroidAudio {}
unsafe impl Sync for AndroidAudio {}

impl AndroidAudio {
    pub fn new(state: Arc<AppState>, cap: Arc<SampleRing>, play: Arc<SampleRing>) -> AndroidAudio {
        let out_ctx = Box::into_raw(Box::new(OutCtx {
            play: play.clone(),
            tone: Mutex::new(None),
            rate: SAMPLE_RATE as i32,
            ch: 1,
            mono: vec![0i16; MAX_MONO],
            res: vec![0i16; MAX_MONO],
            rs: Resampler::new(SAMPLE_RATE, SAMPLE_RATE),
        }));
        let in_ctx = Box::into_raw(Box::new(InCtx {
            cap: cap.clone(),
            rate: SAMPLE_RATE as i32,
            ch: 1,
            mono: vec![0i16; MAX_MONO],
            res: vec![0i16; MAX_MONO],
            rs: Resampler::new(SAMPLE_RATE, SAMPLE_RATE),
        }));
        let audio = AndroidAudio {
            state,
            cap,
            play,
            out: AtomicPtr::new(std::ptr::null_mut()),
            inp: AtomicPtr::new(std::ptr::null_mut()),
            out_ctx,
            in_ctx,
            mic_on: AtomicBool::new(false),
            paused: AtomicBool::new(false),
            rate: AtomicU32::new(SAMPLE_RATE),
            channels: AtomicU32::new(1),
        };
        audio.open_output();
        audio
    }

    fn open_output(&self) {
        unsafe {
            let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
            let res = AAudio_createStreamBuilder(&mut builder);
            if res != AAUDIO_OK || builder.is_null() {
                self.fail(&format!("AAUDIO BUILDER FAILED ({res})"));
                return;
            }
            AAudioStreamBuilder_setDirection(builder, AAUDIO_DIRECTION_OUTPUT);
            AAudioStreamBuilder_setFormat(builder, AAUDIO_FORMAT_PCM_I16);
            AAudioStreamBuilder_setSampleRate(builder, SAMPLE_RATE as i32);
            AAudioStreamBuilder_setChannelCount(builder, 1);
            AAudioStreamBuilder_setPerformanceMode(builder, AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
            AAudioStreamBuilder_setDataCallback(builder, Some(out_callback), self.out_ctx as *mut c_void);
            let mut stream: *mut AAudioStream = std::ptr::null_mut();
            let res = AAudioStreamBuilder_openStream(builder, &mut stream);
            AAudioStreamBuilder_delete(builder);
            if res != AAUDIO_OK || stream.is_null() {
                self.fail(&format!("SPEAKER OPEN FAILED ({res})"));
                return;
            }
            let rate = AAudioStream_getSampleRate(stream);
            let ch = AAudioStream_getChannelCount(stream);
            let rate = if rate > 0 { rate } else { SAMPLE_RATE as i32 };
            let ch = if ch > 0 { ch } else { 1 };
            let ctx = &mut *self.out_ctx;
            ctx.rate = rate;
            ctx.ch = ch;
            ctx.rs = Resampler::new(SAMPLE_RATE, rate as u32);
            self.rate.store(rate as u32, Ordering::Relaxed);
            self.channels.store(ch as u32, Ordering::Relaxed);
            self.out.store(stream, Ordering::Release);
            AAudioStream_requestStart(stream);
            log(
                ANDROID_LOG_INFO,
                &format!("AAudio out {} Hz {} ch", rate, ch),
            );
        }
    }

    fn open_input(&self) {
        if !self.inp.load(Ordering::Acquire).is_null() {
            return;
        }
        unsafe {
            let mut builder: *mut AAudioStreamBuilder = std::ptr::null_mut();
            let res = AAudio_createStreamBuilder(&mut builder);
            if res != AAUDIO_OK || builder.is_null() {
                self.fail(&format!("MIC BUILDER FAILED ({res})"));
                return;
            }
            AAudioStreamBuilder_setDirection(builder, AAUDIO_DIRECTION_INPUT);
            AAudioStreamBuilder_setFormat(builder, AAUDIO_FORMAT_PCM_I16);
            AAudioStreamBuilder_setSampleRate(builder, SAMPLE_RATE as i32);
            AAudioStreamBuilder_setChannelCount(builder, 1);
            AAudioStreamBuilder_setPerformanceMode(builder, AAUDIO_PERFORMANCE_MODE_LOW_LATENCY);
            AAudioStreamBuilder_setDataCallback(builder, Some(in_callback), self.in_ctx as *mut c_void);
            let mut stream: *mut AAudioStream = std::ptr::null_mut();
            let res = AAudioStreamBuilder_openStream(builder, &mut stream);
            AAudioStreamBuilder_delete(builder);
            if res != AAUDIO_OK || stream.is_null() {
                self.fail(&format!("MIC OPEN FAILED ({res})"));
                return;
            }
            let rate = AAudioStream_getSampleRate(stream).max(1);
            let ch = AAudioStream_getChannelCount(stream).max(1);
            let ctx = &mut *self.in_ctx;
            ctx.rate = rate;
            ctx.ch = ch;
            ctx.rs = Resampler::new(rate as u32, SAMPLE_RATE);
            self.inp.store(stream, Ordering::Release);
            log(
                ANDROID_LOG_INFO,
                &format!("AAudio in {} Hz {} ch", rate, ch),
            );
        }
    }

    fn fail(&self, msg: &str) {
        log(ANDROID_LOG_ERROR, msg);
        if let Ok(mut e) = self.state.audio_error.try_lock() {
            *e = msg.to_string();
        }
    }

    pub fn pause(&self, on: bool) {
        self.paused.store(on, Ordering::Relaxed);
        unsafe {
            let out = self.out.load(Ordering::Acquire);
            let inp = self.inp.load(Ordering::Acquire);
            if on {
                if !out.is_null() {
                    AAudioStream_requestStop(out);
                }
                if !inp.is_null() {
                    AAudioStream_requestStop(inp);
                }
            } else if !out.is_null() {
                AAudioStream_requestStart(out);
                if self.mic_on.load(Ordering::Relaxed) && !inp.is_null() {
                    AAudioStream_requestStart(inp);
                }
            }
        }
        self.cap.clear();
        self.play.clear();
    }
}

impl AudioCtl for AndroidAudio {
    fn set_mic(&self, on: bool) {
        if self.paused.load(Ordering::Relaxed) && on {
            self.mic_on.store(true, Ordering::Relaxed);
            return;
        }
        self.mic_on.store(on, Ordering::Relaxed);
        unsafe {
            if on {
                self.open_input();
                let stream = self.inp.load(Ordering::Acquire);
                if !stream.is_null() {
                    AAudioStream_requestStart(stream);
                }
            } else {
                self.cap.clear();
                let stream = self.inp.load(Ordering::Acquire);
                if !stream.is_null() {
                    AAudioStream_requestStop(stream);
                }
            }
        }
    }

    fn tone(&self, kind: Option<ToneKind>) {
        let rate = self.rate.load(Ordering::Relaxed);
        let ctx = unsafe { &*self.out_ctx };
        if let Ok(mut guard) = ctx.tone.lock() {
            *guard = kind.map(|k| Tone::new(rate, k));
        }
    }

    fn vibrate(&self) {
        self.state.request(state::ACT_VIBRATE);
    }
}
