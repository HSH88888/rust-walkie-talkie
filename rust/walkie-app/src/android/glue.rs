// SPDX-License-Identifier: MIT
//! NativeActivity plumbing: a tiny android_native_app_glue replacement that
//! boots the Rust UI on its own thread, watches the window and input queue, and
//! hooks the lifecycle callbacks the framework hands us.

use std::os::raw::{c_int, c_void};
use std::ptr::null_mut;
use std::slice;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use walkie_core::ring::SampleRing;
use walkie_core::SAMPLES_PER_FRAME;

use super::audio::AndroidAudio;
use super::ffi::*;
use crate::engine::{self, Bus};
use crate::state::{self, mode, AppState, Mode, Phase};
use crate::ui::canvas::Canvas;
use crate::ui::{Action, TouchPhase, Ui};

pub struct App {
    pub state: Arc<AppState>,
    pub bus: Arc<Bus>,
    pub audio: Arc<AndroidAudio>,
    pub ui: Mutex<Ui>,
}

static APP: OnceLock<Arc<App>> = OnceLock::new();
static WINDOW: AtomicUsize = AtomicUsize::new(0);
// Held while drawing into the window and while swapping/releasing it, so a
// surface teardown (on_window_destroyed, other thread) can never free the
// ANativeWindow underneath a draw in progress.
static WINDOW_LOCK: Mutex<()> = Mutex::new(());
static ACTIVITY: AtomicUsize = AtomicUsize::new(0);
static QUEUE: AtomicUsize = AtomicUsize::new(0);
static SCALE_MILLI: AtomicU32 = AtomicU32::new(1000);
static DIRTY: AtomicBool = AtomicBool::new(true);
static GEOM_READY: AtomicBool = AtomicBool::new(false);

fn window_lock() -> std::sync::MutexGuard<'static, ()> {
    WINDOW_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

pub fn app() -> Option<&'static Arc<App>> {
    APP.get()
}

fn cstr(ptr: *const std::os::raw::c_char) -> String {
    if ptr.is_null() {
        return String::new();
    }
    unsafe { std::ffi::CStr::from_ptr(ptr).to_string_lossy().to_string() }
}

#[no_mangle]
pub extern "C" fn ANativeActivity_onCreate(
    activity: *mut c_void,
    _saved_state: *mut c_void,
    _saved_size: usize,
) {
    unsafe {
        let act = &*(activity as *mut ANativeActivity);
        ACTIVITY.store(activity as usize, Ordering::Release);

        let st = Arc::new(AppState::new());
        *st.data_dir.lock().unwrap() = cstr(act.internalDataPath);
        st.load_target();

        let cap = Arc::new(SampleRing::new(SAMPLES_PER_FRAME * 24));
        let play = Arc::new(SampleRing::new(SAMPLES_PER_FRAME * 24));
        let audio = Arc::new(AndroidAudio::new(st.clone(), cap.clone(), play.clone()));
        let bus = Arc::new(Bus {
            capture: cap,
            play,
            audio: audio.clone(),
        });
        let app = Arc::new(App {
            state: st.clone(),
            bus: bus.clone(),
            audio: audio.clone(),
            ui: Mutex::new(Ui::new()),
        });
        let _ = APP.set(app.clone());

        if !act.callbacks.is_null() {
            let cb = &mut *act.callbacks;
            cb.onStart = Some(on_start);
            cb.onResume = Some(on_resume);
            cb.onPause = Some(on_pause);
            cb.onStop = Some(on_stop);
            cb.onDestroy = Some(on_destroy);
            cb.onWindowFocusChanged = Some(on_focus);
            cb.onNativeWindowCreated = Some(on_window_created);
            cb.onNativeWindowResized = Some(on_window_resized);
            cb.onNativeWindowRedrawNeeded = Some(on_window_redraw);
            cb.onNativeWindowDestroyed = Some(on_window_destroyed);
            cb.onInputQueueCreated = Some(on_input_created);
            cb.onInputQueueDestroyed = Some(on_input_destroyed);
            cb.onContentRectChanged = Some(on_content_rect);
            cb.onConfigurationChanged = Some(on_config);
            cb.onLowMemory = Some(on_low_memory);
        }

        ANativeActivity_setWindowFlags(
            activity as *mut ANativeActivity,
            AWINDOW_FLAG_KEEP_SCREEN_ON,
            0,
        );
        log(ANDROID_LOG_INFO, "walkie onCreate");

        match mode() {
            Mode::Server => engine::start_server(st.clone(), bus.clone()),
            Mode::Client => engine::start_client(st.clone(), bus.clone()),
        }
        st.log("BOOT OK");

        let main_app = app.clone();
        let _ = thread::Builder::new()
            .name("walkie-ui".into())
            .spawn(move || main_loop(main_app));
    }
}

fn main_loop(app: Arc<App>) {
    let start = Instant::now();
    let mut last_draw = Instant::now() - Duration::from_secs(2);
    loop {
        if app.state.stop_all.load(Ordering::Relaxed) {
            thread::sleep(Duration::from_millis(200));
            continue;
        }
        let win = WINDOW.load(Ordering::Acquire);
        if win != 0 {
            let phase = app.state.phase();
            let animated = matches!(
                phase,
                Phase::Incoming | Phase::Ringing | Phase::Talking | Phase::Connecting
            );
            let interval = if animated { 60 } else { 150 };
            let due = last_draw.elapsed().as_millis() as u64 >= interval;
            if DIRTY.swap(false, Ordering::AcqRel) || due {
                // Take the lock first, then re-read WINDOW: it may have been
                // destroyed between the load above and this point.
                let guard = window_lock();
                if WINDOW.load(Ordering::Acquire) == win {
                    unsafe { draw(win as *mut ANativeWindow, &app, start) };
                }
                drop(guard);
                last_draw = Instant::now();
            }
        }
        unsafe { poll_input(&app) };
        thread::sleep(Duration::from_millis(12));
    }
}

unsafe fn draw(win: *mut ANativeWindow, app: &Arc<App>, start: Instant) {
    if !GEOM_READY.swap(true, Ordering::AcqRel) {
        ANativeWindow_setBuffersGeometry(win, 0, 0, WINDOW_FORMAT_RGBA_8888);
    }
    let mut buf: ANativeWindow_Buffer = std::mem::zeroed();
    if ANativeWindow_lock(win, &mut buf, null_mut()) != 0 {
        return;
    }
    if buf.bits.is_null() || buf.width <= 0 || buf.height <= 0 || buf.stride < buf.width {
        ANativeWindow_unlockAndPost(win);
        return;
    }
    let stride = buf.stride;
    let len = (stride as usize).saturating_mul(buf.height as usize);
    let px = slice::from_raw_parts_mut(buf.bits as *mut u32, len);
    let scale = (buf.width as f32 / 1080.0).max(0.2);
    SCALE_MILLI.store((scale * 1000.0) as u32, Ordering::Relaxed);
    {
        let mut c = Canvas::new(px, buf.width, buf.height, stride, scale);
        if let Ok(mut ui) = app.ui.lock() {
            ui.draw(&mut c, &app.state, start);
        }
    }
    ANativeWindow_unlockAndPost(win);
}

unsafe fn poll_input(app: &Arc<App>) {
    let q = QUEUE.load(Ordering::Acquire) as *mut AInputQueue;
    if q.is_null() {
        return;
    }
    let mut guard = 0;
    while AInputQueue_hasEvents(q) > 0 && guard < 24 {
        guard += 1;
        let mut ev: *mut AInputEvent = null_mut();
        if AInputQueue_getEvent(q, &mut ev) < 0 || ev.is_null() {
            break;
        }
        let mut handled = 0;
        let typ = AInputEvent_getType(ev);
        if typ == AINPUT_EVENT_TYPE_MOTION {
            handled = handle_motion(app, ev);
        } else if typ == AINPUT_EVENT_TYPE_KEY {
            handled = handle_key(app, ev);
        }
        AInputQueue_finishEvent(q, ev, handled);
    }
}

unsafe fn handle_motion(app: &Arc<App>, ev: *mut AInputEvent) -> c_int {
    let action = AMotionEvent_getAction(ev) & AMOTION_EVENT_ACTION_MASK;
    let phase = match action {
        AMOTION_EVENT_ACTION_DOWN | AMOTION_EVENT_ACTION_POINTER_DOWN => TouchPhase::Down,
        AMOTION_EVENT_ACTION_UP | AMOTION_EVENT_ACTION_POINTER_UP => TouchPhase::Up,
        AMOTION_EVENT_ACTION_MOVE => TouchPhase::Move,
        AMOTION_EVENT_ACTION_CANCEL => TouchPhase::Cancel,
        _ => return 0,
    };
    let x = AMotionEvent_getX(ev, 0);
    let y = AMotionEvent_getY(ev, 0);
    let scale = SCALE_MILLI.load(Ordering::Relaxed) as f32 / 1000.0;
    let scale = if scale > 0.1 { scale } else { 1.0 };
    let act = match app.ui.lock() {
        Ok(mut ui) => ui.touch(x / scale, y / scale, phase),
        Err(_) => return 0,
    };
    if act != Action::None {
        apply(app, act);
        DIRTY.store(true, Ordering::Release);
    }
    1
}

unsafe fn handle_key(app: &Arc<App>, ev: *mut AInputEvent) -> c_int {
    let action = AKeyEvent_getAction(ev);
    let code = AKeyEvent_getKeyCode(ev);
    if code == AKEYCODE_BACK {
        if action == AKEY_EVENT_ACTION_DOWN {
            let editing = app
                .ui
                .lock()
                .map(|ui| ui.editing)
                .unwrap_or(false);
            if editing {
                if let Ok(mut ui) = app.ui.lock() {
                    ui.editing = false;
                }
                DIRTY.store(true, Ordering::Release);
            } else {
                app.state.stop_all.store(true, Ordering::Relaxed);
                let activity = ACTIVITY.load(Ordering::Acquire) as *mut ANativeActivity;
                if !activity.is_null() {
                    ANativeActivity_finish(activity);
                }
            }
        }
        return 1;
    }
    if code == AKEYCODE_VOLUME_UP && action == AKEY_EVENT_ACTION_DOWN {
        if mode() == Mode::Client && app.state.phase() == Phase::Talking {
            app.state.ptt.store(true, Ordering::Relaxed);
            DIRTY.store(true, Ordering::Release);
            return 1;
        }
    }
    if code == AKEYCODE_VOLUME_DOWN && action == AKEY_EVENT_ACTION_DOWN {
        app.state.ptt.store(false, Ordering::Relaxed);
        DIRTY.store(true, Ordering::Release);
        return 1;
    }
    0
}

fn apply(app: &Arc<App>, act: Action) {
    let st = &app.state;
    match act {
        Action::CopyAddress => {
            st.request(state::ACT_COPY_ADDRESS);
            st.log("COPY ADDRESS TO CLIPBOARD");
        }
        Action::OpenGithub => {
            st.request(state::ACT_OPEN_GITHUB);
            st.log("OPENING room.txt ON GITHUB");
        }
        Action::RefreshRoom => {
            st.request(state::ACT_REFRESH_ROOM);
            st.log("REFRESHING room.txt");
        }
        Action::AskMic => {
            st.need_mic.store(true, Ordering::Relaxed);
            st.request(state::ACT_ASK_MIC);
        }
        Action::ToggleHandsFree => st.toggle_hands_free(),
        Action::Answer => {
            let mut hub = st.hub.lock().unwrap();
            if let Some(id) = hub.incoming {
                hub.answer_req = Some(id);
            }
        }
        Action::Hangup => match mode() {
            Mode::Server => {
                st.hub.lock().unwrap().hangup_req = true;
                st.log("HANGUP REQUESTED");
            }
            Mode::Client => st.cmd_hangup(),
        },
        Action::Call => st.cmd_call(),
        Action::Ptt(on) => st.ptt.store(on, Ordering::Relaxed),
        Action::EditAddress => {
            let target = st.target();
            if let Ok(mut ui) = app.ui.lock() {
                ui.editing = true;
                ui.edit_buf = target;
            }
        }
        Action::Key(c) => {
            if let Ok(mut ui) = app.ui.lock() {
                if ui.edit_buf.chars().count() < 21 {
                    ui.edit_buf.push(c);
                }
            }
        }
        Action::KeyDel => {
            if let Ok(mut ui) = app.ui.lock() {
                ui.edit_buf.pop();
            }
        }
        Action::KeyClear => {
            if let Ok(mut ui) = app.ui.lock() {
                ui.edit_buf.clear();
            }
        }
        Action::KeyCancel => {
            if let Ok(mut ui) = app.ui.lock() {
                ui.editing = false;
            }
        }
        Action::KeyOk => {
            let buf = app
                .ui
                .lock()
                .map(|ui| ui.edit_buf.trim().to_string())
                .unwrap_or_default();
            if walkie_core::room::parse_typed(&buf).is_some() {
                st.set_target(&buf);
                *st.manual_target.lock().unwrap() = true;
                st.save_target();
                st.log(format!("TARGET {buf}"));
                if mode() == Mode::Client {
                    st.set_phase(Phase::Connecting);
                }
                if let Ok(mut ui) = app.ui.lock() {
                    ui.editing = false;
                }
            } else {
                st.log("BAD ADDRESS — USE IPv4:PORT");
            }
        }
        Action::None => {}
    }
}

// -- lifecycle --------------------------------------------------------------

unsafe extern "C" fn on_start(_a: *mut ANativeActivity) {}
unsafe extern "C" fn on_stop(_a: *mut ANativeActivity) {}
unsafe extern "C" fn on_config(_a: *mut ANativeActivity) {}
unsafe extern "C" fn on_low_memory(_a: *mut ANativeActivity) {}
unsafe extern "C" fn on_content_rect(_a: *mut ANativeActivity, _r: *const ARect) {}
unsafe extern "C" fn on_focus(_a: *mut ANativeActivity, _f: c_int) {}

unsafe extern "C" fn on_resume(_a: *mut ANativeActivity) {
    if let Some(app) = APP.get() {
        app.state.paused.store(false, Ordering::Relaxed);
        app.audio.pause(false);
        DIRTY.store(true, Ordering::Release);
    }
}

unsafe extern "C" fn on_pause(_a: *mut ANativeActivity) {
    if let Some(app) = APP.get() {
        app.state.paused.store(true, Ordering::Relaxed);
        app.audio.pause(true);
    }
}

unsafe extern "C" fn on_destroy(_a: *mut ANativeActivity) {
    if let Some(app) = APP.get() {
        app.state.stop_all.store(true, Ordering::Relaxed);
    }
    log(ANDROID_LOG_INFO, "walkie onDestroy");
}

unsafe extern "C" fn on_window_created(_a: *mut ANativeActivity, w: *mut ANativeWindow) {
    if w.is_null() {
        return;
    }
    ANativeWindow_acquire(w);
    GEOM_READY.store(false, Ordering::Release);
    let _guard = window_lock();
    let old = WINDOW.swap(w as usize, Ordering::AcqRel);
    if old != 0 {
        ANativeWindow_release(old as *mut ANativeWindow);
    }
    DIRTY.store(true, Ordering::Release);
}

unsafe extern "C" fn on_window_resized(_a: *mut ANativeActivity, _w: *mut ANativeWindow) {
    DIRTY.store(true, Ordering::Release);
}

unsafe extern "C" fn on_window_redraw(_a: *mut ANativeActivity, _w: *mut ANativeWindow) {
    DIRTY.store(true, Ordering::Release);
}

unsafe extern "C" fn on_window_destroyed(_a: *mut ANativeActivity, _w: *mut ANativeWindow) {
    let _guard = window_lock();
    let old = WINDOW.swap(0, Ordering::AcqRel);
    if old != 0 {
        ANativeWindow_release(old as *mut ANativeWindow);
    }
}

unsafe extern "C" fn on_input_created(_a: *mut ANativeActivity, q: *mut AInputQueue) {
    QUEUE.store(q as usize, Ordering::Release);
}

unsafe extern "C" fn on_input_destroyed(_a: *mut ANativeActivity, _q: *mut AInputQueue) {
    QUEUE.store(0, Ordering::Release);
}
