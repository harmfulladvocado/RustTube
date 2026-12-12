//! Lets GPUI render video frames from libVLC.

use std::alloc::{alloc, dealloc, handle_alloc_error, Layout};
use std::ffi::{c_char, c_int, c_uint, c_void, CString};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use libloading::Library;

type Instance = c_void;
type Media = c_void;
type MediaPlayer = c_void;

type LockCb = unsafe extern "C" fn(*mut c_void, *mut *mut c_void);
type UnlockCb = unsafe extern "C" fn(*mut c_void, *mut c_void, *const *mut c_void);
type DisplayCb = unsafe extern "C" fn(*mut c_void, *mut c_void);
type FormatCb = unsafe extern "C" fn(
    *mut *mut c_void,
    *mut c_char,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
    *mut c_uint,
) -> c_uint;
type CleanupCb = unsafe extern "C" fn(*mut c_void);

enum MediaNewLocation {
    V3(unsafe extern "C" fn(*mut Instance, *const c_char) -> *mut Media),
    V4(unsafe extern "C" fn(*const c_char) -> *mut Media),
}

enum PlayerNewFromMedia {
    V3(unsafe extern "C" fn(*mut Media) -> *mut MediaPlayer),
    V4(
        unsafe extern "C" fn(
            *mut Instance,
            *mut Media,
            *const c_void,
            *mut c_void,
        ) -> *mut MediaPlayer,
    ),
}

enum SetTime {
    V3(unsafe extern "C" fn(*mut MediaPlayer, i64) -> c_int),
    V4(unsafe extern "C" fn(*mut MediaPlayer, i64, bool) -> c_int),
}

struct VlcApi {
    _library: Library,
    new: unsafe extern "C" fn(c_int, *const *const c_char) -> *mut Instance,
    release: unsafe extern "C" fn(*mut Instance),
    media_new_location: MediaNewLocation,
    media_release: unsafe extern "C" fn(*mut Media),
    player_new_from_media: PlayerNewFromMedia,
    player_add_slave: unsafe extern "C" fn(*mut MediaPlayer, c_int, *const c_char, bool) -> c_int,
    player_release: unsafe extern "C" fn(*mut MediaPlayer),
    play: unsafe extern "C" fn(*mut MediaPlayer) -> c_int,
    set_pause: unsafe extern "C" fn(*mut MediaPlayer, c_int),
    is_playing: unsafe extern "C" fn(*mut MediaPlayer) -> u8,
    get_time: unsafe extern "C" fn(*mut MediaPlayer) -> i64,
    set_time: SetTime,
    get_length: unsafe extern "C" fn(*mut MediaPlayer) -> i64,
    audio_set_volume: unsafe extern "C" fn(*mut MediaPlayer, c_int) -> c_int,
    audio_get_volume: unsafe extern "C" fn(*mut MediaPlayer) -> c_int,
    video_set_callbacks:
        unsafe extern "C" fn(*mut MediaPlayer, LockCb, UnlockCb, DisplayCb, *mut c_void),
    video_set_format_callbacks: unsafe extern "C" fn(*mut MediaPlayer, FormatCb, Option<CleanupCb>),
    stop: Option<unsafe extern "C" fn(*mut MediaPlayer)>,
    stop_async: Option<unsafe extern "C" fn(*mut MediaPlayer) -> c_int>,
    get_state: Option<unsafe extern "C" fn(*mut MediaPlayer) -> c_int>,
    video_get_size:
        unsafe extern "C" fn(*mut MediaPlayer, c_uint, *mut c_uint, *mut c_uint) -> c_int,
    major: u32,
    time_scale: f64,
}

unsafe impl Send for VlcApi {}
unsafe impl Sync for VlcApi {}

impl VlcApi {
    fn load() -> Result<Self> {
        let mut last_error = None;
        for path in library_candidates() {
            let library = match open_library(&path) {
                Ok(library) => library,
                Err(err) => {
                    last_error = Some(format!("{}: {err}", path.display()));
                    continue;
                }
            };
            match unsafe { Self::from_library(library, &path) } {
                Ok(api) => return Ok(api),
                Err(err) => last_error = Some(err.to_string()),
            }
        }
        bail!(
            "VLC's libvlc.dll could not be loaded. Install VLC to use the built-in player. {}",
            last_error.unwrap_or_default()
        )
    }

    unsafe fn from_library(library: Library, path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            let plugins = parent.join("plugins");
            if plugins.is_dir() && std::env::var_os("VLC_PLUGIN_PATH").is_none() {
                std::env::set_var("VLC_PLUGIN_PATH", &plugins);
            }
        }
        macro_rules! load {
            ($name:literal, $ty:ty) => {{
                let symbol = library
                    .get::<$ty>(concat!($name, "\0").as_bytes())
                    .map_err(|err| anyhow::anyhow!("{}: {err}", $name))?;
                *symbol
            }};
        }
        let get_version: unsafe extern "C" fn() -> *const c_char = load!(
            "libvlc_get_version",
            unsafe extern "C" fn() -> *const c_char
        );
        let version_ptr = get_version();
        if version_ptr.is_null() {
            bail!("VLC did not report its version.");
        }
        let version = std::ffi::CStr::from_ptr(version_ptr).to_string_lossy();
        let major = version
            .split('.')
            .next()
            .and_then(|value| value.parse::<u32>().ok())
            .unwrap_or(3);

        let (media_new_location, player_new_from_media, set_time, time_scale) = if major >= 4 {
            (
                MediaNewLocation::V4(load!(
                    "libvlc_media_new_location",
                    unsafe extern "C" fn(*const c_char) -> *mut Media
                )),
                PlayerNewFromMedia::V4(load!(
                    "libvlc_media_player_new_from_media",
                    unsafe extern "C" fn(
                        *mut Instance,
                        *mut Media,
                        *const c_void,
                        *mut c_void,
                    ) -> *mut MediaPlayer
                )),
                SetTime::V4(load!(
                    "libvlc_media_player_set_time",
                    unsafe extern "C" fn(*mut MediaPlayer, i64, bool) -> c_int
                )),
                0.000_001,
            )
        } else {
            (
                MediaNewLocation::V3(load!(
                    "libvlc_media_new_location",
                    unsafe extern "C" fn(*mut Instance, *const c_char) -> *mut Media
                )),
                PlayerNewFromMedia::V3(load!(
                    "libvlc_media_player_new_from_media",
                    unsafe extern "C" fn(*mut Media) -> *mut MediaPlayer
                )),
                SetTime::V3(load!(
                    "libvlc_media_player_set_time",
                    unsafe extern "C" fn(*mut MediaPlayer, i64) -> c_int
                )),
                0.001,
            )
        };

        Ok(Self {
            new: load!(
                "libvlc_new",
                unsafe extern "C" fn(c_int, *const *const c_char) -> *mut Instance
            ),
            release: load!("libvlc_release", unsafe extern "C" fn(*mut Instance)),
            media_new_location,
            media_release: load!("libvlc_media_release", unsafe extern "C" fn(*mut Media)),
            player_new_from_media,
            player_add_slave: load!(
                "libvlc_media_player_add_slave",
                unsafe extern "C" fn(*mut MediaPlayer, c_int, *const c_char, bool) -> c_int
            ),
            player_release: load!(
                "libvlc_media_player_release",
                unsafe extern "C" fn(*mut MediaPlayer)
            ),
            play: load!(
                "libvlc_media_player_play",
                unsafe extern "C" fn(*mut MediaPlayer) -> c_int
            ),
            set_pause: load!(
                "libvlc_media_player_set_pause",
                unsafe extern "C" fn(*mut MediaPlayer, c_int)
            ),
            is_playing: load!(
                "libvlc_media_player_is_playing",
                unsafe extern "C" fn(*mut MediaPlayer) -> u8
            ),
            get_time: load!(
                "libvlc_media_player_get_time",
                unsafe extern "C" fn(*mut MediaPlayer) -> i64
            ),
            set_time,
            get_length: load!(
                "libvlc_media_player_get_length",
                unsafe extern "C" fn(*mut MediaPlayer) -> i64
            ),
            audio_set_volume: load!(
                "libvlc_audio_set_volume",
                unsafe extern "C" fn(*mut MediaPlayer, c_int) -> c_int
            ),
            audio_get_volume: load!(
                "libvlc_audio_get_volume",
                unsafe extern "C" fn(*mut MediaPlayer) -> c_int
            ),
            video_set_callbacks: load!(
                "libvlc_video_set_callbacks",
                unsafe extern "C" fn(*mut MediaPlayer, LockCb, UnlockCb, DisplayCb, *mut c_void)
            ),
            video_set_format_callbacks: load!(
                "libvlc_video_set_format_callbacks",
                unsafe extern "C" fn(*mut MediaPlayer, FormatCb, Option<CleanupCb>)
            ),
            stop: library
                .get::<unsafe extern "C" fn(*mut MediaPlayer)>(b"libvlc_media_player_stop\0")
                .ok()
                .map(|symbol| *symbol),
            stop_async: library
                .get::<unsafe extern "C" fn(*mut MediaPlayer) -> c_int>(
                    b"libvlc_media_player_stop_async\0",
                )
                .ok()
                .map(|symbol| *symbol),
            get_state: library
                .get::<unsafe extern "C" fn(*mut MediaPlayer) -> c_int>(
                    b"libvlc_media_player_get_state\0",
                )
                .ok()
                .map(|symbol| *symbol),
            video_get_size: load!(
                "libvlc_video_get_size",
                unsafe extern "C" fn(*mut MediaPlayer, c_uint, *mut c_uint, *mut c_uint) -> c_int
            ),
            major,
            time_scale,
            _library: library,
        })
    }
}

fn api() -> Result<&'static VlcApi> {
    static API: OnceLock<std::result::Result<VlcApi, String>> = OnceLock::new();
    match API.get_or_init(|| VlcApi::load().map_err(|err| format!("{err:#}"))) {
        Ok(api) => Ok(api),
        Err(err) => bail!("{err}"),
    }
}

#[cfg(windows)]
fn open_library(path: &Path) -> std::result::Result<Library, libloading::Error> {
    use libloading::os::windows::{Library as WindowsLibrary, LOAD_WITH_ALTERED_SEARCH_PATH};
    unsafe { WindowsLibrary::load_with_flags(path, LOAD_WITH_ALTERED_SEARCH_PATH).map(Into::into) }
}

#[cfg(not(windows))]
fn open_library(path: &Path) -> std::result::Result<Library, libloading::Error> {
    unsafe { Library::new(path) }
}

fn library_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    for variable in ["RUSTTUBE_VLC_DIR", "VLC_LIB_DIR"] {
        if let Some(dir) = std::env::var_os(variable) {
            let dir = PathBuf::from(dir);
            candidates.push(dir.join("libvlc.dll"));
        }
    }
    candidates.push(PathBuf::from(r"C:\Program Files\VideoLAN\VLC\libvlc.dll"));
    candidates.push(PathBuf::from(
        r"C:\Program Files (x86)\VideoLAN\VLC\libvlc.dll",
    ));
    candidates.push(PathBuf::from("libvlc.dll"));
    candidates
}

struct AlignedBuffer {
    ptr: *mut u8,
    len: usize,
}

impl AlignedBuffer {
    fn new(len: usize) -> Self {
        let len = len.max(1);
        let layout = Layout::from_size_align(len, 32).expect("valid video buffer layout");
        let ptr = unsafe { alloc(layout) };
        if ptr.is_null() {
            handle_alloc_error(layout);
        }
        Self { ptr, len }
    }

    fn as_ptr(&self) -> *mut u8 {
        self.ptr
    }

    fn as_slice(&self) -> &[u8] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl Drop for AlignedBuffer {
    fn drop(&mut self) {
        let layout =
            Layout::from_size_align(self.len.max(1), 32).expect("valid video buffer layout");
        unsafe { dealloc(self.ptr, layout) };
    }
}

unsafe impl Send for AlignedBuffer {}

#[derive(Default)]
struct SharedVideo {
    player: usize,
    width: u32,
    height: u32,
    stride: u32,
    back: Option<AlignedBuffer>,
    spare: Option<AlignedBuffer>,
    latest: Option<VideoFrame>,
    displayed: u64,
}

pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub data: Vec<u8>,
}

struct ClockCalibration {
    last_raw: i64,
    last_at: Instant,
    accum_raw: i64,
    accum: Duration,
    calibrated: bool,
}

impl ClockCalibration {
    fn new() -> Self {
        Self {
            last_raw: 0,
            last_at: Instant::now(),
            accum_raw: 0,
            accum: Duration::ZERO,
            calibrated: false,
        }
    }

    fn reset(&mut self, raw: i64, now: Instant) {
        self.last_raw = raw;
        self.last_at = now;
        self.accum_raw = 0;
        self.accum = Duration::ZERO;
    }
}

pub struct VlcPlayer {
    api: &'static VlcApi,
    instance: *mut Instance,
    media: *mut Media,
    player: *mut MediaPlayer,
    shared: Arc<Mutex<SharedVideo>>,
    opaque: *mut c_void,
    time_scale: AtomicU64,
    state_layout: AtomicU8,
    clock: Mutex<ClockCalibration>,
}

unsafe impl Send for VlcPlayer {}
unsafe impl Sync for VlcPlayer {}

impl VlcPlayer {
    pub fn open_with_audio(url: &str, audio: Option<&str>, volume: f32) -> Result<Self> {
        let api = api()?;
        let shared = Arc::new(Mutex::new(SharedVideo::default()));
        let opaque = Arc::into_raw(shared.clone()) as *mut c_void;

        let url = CString::new(url)?;
        let slave = audio
            .filter(|audio| !audio.is_empty())
            .map(CString::new)
            .transpose()?;

        unsafe {
            let hardware = if api.major >= 4 {
                "--no-hw-dec"
            } else {
                "--avcodec-hw=none"
            };
            let options = [
                CString::new("--quiet")?,
                CString::new(hardware)?,
                CString::new("--no-video-title-show")?,
                CString::new("--aout=mmdevice")?,
            ];
            let mut args: Vec<*const c_char> =
                options.iter().map(|option| option.as_ptr()).collect();
            let instance = (api.new)(args.len() as c_int, args.as_mut_ptr());
            if instance.is_null() {
                drop(Arc::from_raw(opaque as *const Mutex<SharedVideo>));
                bail!("VLC failed to initialise.");
            }
            let media = match api.media_new_location {
                MediaNewLocation::V3(new) => new(instance, url.as_ptr()),
                MediaNewLocation::V4(new) => new(url.as_ptr()),
            };
            if media.is_null() {
                (api.release)(instance);
                drop(Arc::from_raw(opaque as *const Mutex<SharedVideo>));
                bail!("VLC could not open the stream.");
            }
            let player = match api.player_new_from_media {
                PlayerNewFromMedia::V3(new) => new(media),
                PlayerNewFromMedia::V4(new) => new(instance, media, ptr::null(), ptr::null_mut()),
            };
            if player.is_null() {
                (api.media_release)(media);
                (api.release)(instance);
                drop(Arc::from_raw(opaque as *const Mutex<SharedVideo>));
                bail!("VLC could not create a media player.");
            }
            if let Some(slave) = slave.as_ref() {
                if (api.player_add_slave)(player, 1, slave.as_ptr(), true) != 0 {
                    eprintln!("libvlc could not attach the separate audio stream.");
                }
            }

            (api.video_set_callbacks)(player, lock_video, unlock_video, display_video, opaque);
            (api.video_set_format_callbacks)(player, setup_video, None);

            let this = Self {
                api,
                instance,
                media,
                player,
                shared,
                opaque,
                time_scale: AtomicU64::new(api.time_scale.to_bits()),
                state_layout: AtomicU8::new(0),
                clock: Mutex::new(ClockCalibration::new()),
            };
            if let Ok(mut shared) = this.shared.lock() {
                shared.player = player as usize;
            }
            if (api.play)(player) != 0 {
                bail!("VLC could not start playback.");
            }
            this.set_volume(volume);
            Ok(this)
        }
    }

    pub fn take_frame(&self) -> Option<VideoFrame> {
        let mut shared = self.shared.lock().ok()?;
        shared.latest.take()
    }

    // Number of frames the video output has shown, used to detect when a seek
    // has produced a frame at the new position.
    pub fn frame_count(&self) -> u64 {
        self.shared
            .lock()
            .map(|shared| shared.displayed)
            .unwrap_or(0)
    }

    pub fn is_playing(&self) -> bool {
        let playing = unsafe { (self.api.is_playing)(self.player) != 0 };
        if playing {
            self.detect_state_layout();
        }
        playing
    }

    fn detect_state_layout(&self) {
        if self.state_layout.load(Ordering::Relaxed) != 0 {
            return;
        }
        let Some(get_state) = self.api.get_state else {
            return;
        };
        let state = unsafe { get_state(self.player) };
        let layout = match state {
            2 => 2,
            3 => 1,
            _ => 0,
        };
        if layout != 0 {
            self.state_layout.store(layout, Ordering::Relaxed);
        }
    }

    pub fn set_paused(&self, paused: bool) {
        unsafe { (self.api.set_pause)(self.player, c_int::from(paused)) };
    }

    fn scale(&self) -> f64 {
        f64::from_bits(self.time_scale.load(Ordering::Relaxed))
    }

    fn observe_clock(&self, raw: i64) {
        let now = Instant::now();
        let Ok(mut clock) = self.clock.lock() else {
            return;
        };
        if clock.calibrated {
            return;
        }
        if raw < 0 || !self.is_playing() {
            clock.reset(raw.max(0), now);
            return;
        }
        let elapsed = now.saturating_duration_since(clock.last_at);
        // wait for a long enough window so delta is meaningful
        if elapsed < Duration::from_millis(40) {
            return;
        }
        let delta = raw - clock.last_raw;
        clock.last_raw = raw;
        clock.last_at = now;
        if delta <= 0 {
            clock.accum_raw = 0;
            clock.accum = Duration::ZERO;
            return;
        }
        let expected = elapsed.as_secs_f64() / self.scale();
        if delta as f64 > expected * 5.0 + 1_000.0 {
            clock.accum_raw = 0;
            clock.accum = Duration::ZERO;
            return;
        }
        clock.accum_raw += delta;
        clock.accum += elapsed;
        if clock.accum < Duration::from_millis(200) {
            return;
        }
        let ratio = clock.accum_raw as f64 / clock.accum.as_secs_f64();
        let scale = if ratio < 32_000.0 { 0.001 } else { 0.000_001 };
        if (ratio / (1.0 / scale) - 1.0).abs() > 0.5 {
            clock.accum_raw = 0;
            clock.accum = Duration::ZERO;
            return;
        }
        self.time_scale.store(scale.to_bits(), Ordering::Relaxed);
        clock.calibrated = true;
    }

    pub fn time(&self) -> f64 {
        let raw = unsafe { (self.api.get_time)(self.player) };
        if raw < 0 {
            0.0
        } else {
            self.observe_clock(raw);
            raw as f64 * self.scale()
        }
    }

    pub fn length(&self) -> f64 {
        let raw = unsafe { (self.api.get_length)(self.player) };
        if raw < 0 {
            0.0
        } else {
            raw as f64 * self.scale()
        }
    }

    pub fn set_time(&self, seconds: f64) {
        let raw = (seconds.max(0.0) / self.scale()).round() as i64;
        unsafe {
            match self.api.set_time {
                SetTime::V3(set) => {
                    set(self.player, raw);
                }
                SetTime::V4(set) => {
                    // precise seek so audio and video land on the same timestamp
                    set(self.player, raw, false);
                }
            }
        }
    }

    pub fn set_volume(&self, volume: f32) {
        let value = (volume.clamp(0.0, 1.0) * 100.0).round() as c_int;
        unsafe {
            (self.api.audio_set_volume)(self.player, value);
        }
    }

    pub fn volume(&self) -> f32 {
        let value = unsafe { (self.api.audio_get_volume)(self.player) };
        if value < 0 {
            0.0
        } else {
            value as f32 / 100.0
        }
    }
}

impl Drop for VlcPlayer {
    fn drop(&mut self) {
        unsafe {
            if let Some(stop) = self.api.stop {
                stop(self.player);
            } else if let Some(stop) = self.api.stop_async {
                stop(self.player);
                let layout = self.state_layout.load(Ordering::Relaxed);
                if layout == 0 {
                    std::thread::sleep(Duration::from_millis(200));
                } else if let Some(state) = self.api.get_state {
                    for _ in 0..200 {
                        let state = state(self.player);
                        let terminal = match layout {
                            1 => matches!(state, 0 | 5 | 6 | 7),
                            _ => matches!(state, 0 | 4 | 6),
                        };
                        if terminal {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            }
            (self.api.player_release)(self.player);
            (self.api.media_release)(self.media);
            (self.api.release)(self.instance);
            drop(Arc::from_raw(self.opaque as *const Mutex<SharedVideo>));
        }
    }
}

unsafe extern "C" fn setup_video(
    opaque: *mut *mut c_void,
    chroma: *mut c_char,
    width: *mut c_uint,
    height: *mut c_uint,
    pitches: *mut c_uint,
    lines: *mut c_uint,
) -> c_uint {
    if opaque.is_null() || chroma.is_null() || width.is_null() || height.is_null() {
        return 0;
    }
    let chroma_bytes = *b"BGRA";
    for (index, byte) in chroma_bytes.iter().enumerate() {
        *chroma.add(index) = *byte as c_char;
    }

    let shared = *opaque as *const Mutex<SharedVideo>;
    let Ok(mut shared) = (*shared).lock() else {
        return 0;
    };
    let mut w = *width;
    let mut h = *height;
    if shared.player != 0 {
        if let Ok(api) = api() {
            let mut visible_w = 0u32;
            let mut visible_h = 0u32;
            let ret = (api.video_get_size)(
                shared.player as *mut MediaPlayer,
                0,
                &mut visible_w,
                &mut visible_h,
            );
            if ret == 0 && visible_w > 0 && visible_h > 0 {
                w = visible_w;
                h = visible_h;
            }
        }
    }
    if w == 0 || h == 0 {
        return 0;
    }
    *width = w;
    *height = h;
    let stride = w.saturating_mul(4);
    shared.width = w;
    shared.height = h;
    shared.stride = stride;
    let bytes = stride as usize * h as usize;
    shared.back = Some(AlignedBuffer::new(bytes));
    shared.spare = Some(AlignedBuffer::new(bytes));
    shared.latest = None;
    *pitches = stride;
    *lines = h;
    1
}

unsafe extern "C" fn lock_video(opaque: *mut c_void, planes: *mut *mut c_void) {
    if opaque.is_null() || planes.is_null() {
        return;
    }
    let shared = &*(opaque as *const Mutex<SharedVideo>);
    if let Ok(mut shared) = shared.lock() {
        *planes = shared
            .back
            .as_mut()
            .map_or(ptr::null_mut(), |buffer| buffer.as_ptr() as *mut c_void);
    }
}

unsafe extern "C" fn unlock_video(
    _opaque: *mut c_void,
    _picture: *mut c_void,
    _planes: *const *mut c_void,
) {
}

unsafe extern "C" fn display_video(opaque: *mut c_void, _picture: *mut c_void) {
    if opaque.is_null() {
        return;
    }
    let shared = &*(opaque as *const Mutex<SharedVideo>);
    let Ok(mut locked) = shared.lock() else {
        return;
    };
    let width = locked.width;
    let height = locked.height;
    let stride = locked.stride;
    if width == 0 || height == 0 {
        return;
    }
    let Some(spare) = locked.spare.take() else {
        return;
    };
    let Some(finished) = locked.back.take() else {
        locked.spare = Some(spare);
        return;
    };
    locked.back = Some(spare);
    drop(locked);

    let row_bytes = width as usize * 4;
    let data = if stride as usize == row_bytes {
        finished.as_slice().to_vec()
    } else {
        let mut data = Vec::with_capacity(row_bytes * height as usize);
        for row in 0..height as usize {
            let start = row * stride as usize;
            data.extend_from_slice(&finished.as_slice()[start..start + row_bytes]);
        }
        data
    };

    if let Ok(mut locked) = shared.lock() {
        locked.latest = Some(VideoFrame {
            width,
            height,
            data,
        });
        locked.spare = Some(finished);
        locked.displayed = locked.displayed.wrapping_add(1);
    }
}
