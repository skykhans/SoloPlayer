use std::{
    collections::HashSet,
    ffi::{CStr, CString, c_char, c_int, c_void},
    fs,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    sync::Arc,
};

use tokio::sync::Notify;

mod export;
pub use export::{ExportFormat, VideoExport};

#[cfg(target_os = "windows")]
use libloading::os::windows::{
    LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, Library,
};

#[cfg(target_os = "macos")]
use libloading::os::unix::Library;

type Handle = *mut c_void;
type RenderContext = *mut c_void;
type Result<T> = std::result::Result<T, String>;

const FORMAT_STRING: c_int = 1;
const FORMAT_FLAG: c_int = 3;
const FORMAT_INT64: c_int = 4;
const FORMAT_DOUBLE: c_int = 5;
const EVENT_NONE: c_int = 0;
const EVENT_SHUTDOWN: c_int = 1;
const EVENT_SET_PROPERTY_REPLY: c_int = 4;
const EVENT_COMMAND_REPLY: c_int = 5;
const EVENT_END_FILE: c_int = 7;
const EVENT_FILE_LOADED: c_int = 8;
const EVENT_PLAYBACK_RESTART: c_int = 21;
const EVENT_PROPERTY_CHANGE: c_int = 22;
const END_FILE_EOF: c_int = 0;
const END_FILE_ERROR: c_int = 4;
const ADD_SUBTITLE: u64 = 1;
const RENDER_UPDATE_FRAME: u64 = 1;

#[repr(C)]
struct Event {
    id: c_int,
    error: c_int,
    reply_userdata: u64,
    data: *const c_void,
}

#[repr(C)]
struct EventProperty {
    name: *const c_char,
    format: c_int,
    data: *const c_void,
}

#[repr(C)]
struct RenderParam {
    kind: c_int,
    data: *mut c_void,
}

impl RenderParam {
    fn from_ref<T>(kind: c_int, data: &T) -> Self {
        Self {
            kind,
            data: ptr::from_ref(data).cast_mut().cast(),
        }
    }

    fn string(kind: c_int, data: &CStr) -> Self {
        Self {
            kind,
            data: data.as_ptr().cast_mut().cast(),
        }
    }

    fn end() -> Self {
        Self {
            kind: 0,
            data: ptr::null_mut(),
        }
    }
}

macro_rules! mpv_api {
    ($($name:ident : $ty:ty),+ $(,)?) => {
        pub struct Mpv {
            $($name: $ty,)+
            _library: Library,
        }

        impl Mpv {
            pub fn load(path: &Path) -> Result<Arc<Self>> {
                // The absolute path identifies the DLL beside the executable.
                #[cfg(target_os = "windows")]
                let library = unsafe { Library::load_with_flags(
                    path, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
                ) };
                #[cfg(target_os = "macos")]
                let library = unsafe { Library::new(path) };
                let library = library.map_err(|error| format!("无法加载 {}\n{error}", path.display()))?;
                Ok(Arc::new(Self {
                    $($name: unsafe { *library.get::<$ty>(concat!(stringify!($name), "\0").as_bytes()).map_err(|error| error.to_string())? }
                        ,)+
                    _library: library,
                }))
            }
        }
    };
}

mpv_api! {
    mpv_create: unsafe extern "C" fn() -> Handle,
    mpv_initialize: unsafe extern "C" fn(Handle) -> c_int,
    mpv_terminate_destroy: unsafe extern "C" fn(Handle),
    mpv_error_string: unsafe extern "C" fn(c_int) -> *const c_char,
    mpv_set_option_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    mpv_command: unsafe extern "C" fn(Handle, *const *const c_char) -> c_int,
    mpv_command_async: unsafe extern "C" fn(Handle, u64, *const *const c_char) -> c_int,
    mpv_get_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *mut c_void) -> c_int,
    mpv_get_property_string: unsafe extern "C" fn(Handle, *const c_char) -> *mut c_char,
    mpv_set_property: unsafe extern "C" fn(Handle, *const c_char, c_int, *const c_void) -> c_int,
    mpv_set_property_async: unsafe extern "C" fn(Handle, u64, *const c_char, c_int, *const c_void) -> c_int,
    mpv_set_property_string: unsafe extern "C" fn(Handle, *const c_char, *const c_char) -> c_int,
    mpv_observe_property: unsafe extern "C" fn(Handle, u64, *const c_char, c_int) -> c_int,
    mpv_free: unsafe extern "C" fn(*mut c_void),
    mpv_wait_event: unsafe extern "C" fn(Handle, f64) -> *const Event,
    mpv_render_context_create: unsafe extern "C" fn(*mut RenderContext, Handle, *mut RenderParam) -> c_int,
    mpv_render_context_set_update_callback: unsafe extern "C" fn(RenderContext, Option<unsafe extern "C" fn(*mut c_void)>, *mut c_void),
    mpv_render_context_update: unsafe extern "C" fn(RenderContext) -> u64,
    mpv_render_context_render: unsafe extern "C" fn(RenderContext, *mut RenderParam) -> c_int,
    mpv_render_context_free: unsafe extern "C" fn(RenderContext),
}

impl Mpv {
    fn check(&self, code: c_int) -> Result<()> {
        if code < 0 {
            let message = unsafe { CStr::from_ptr((self.mpv_error_string)(code)) };
            return Err(format!("{} ({code})", message.to_string_lossy()));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Default)]
pub struct Playback {
    pub position: f64,
    pub duration: f64,
    pub ready: bool,
    pub paused: bool,
    pub ended: bool,
    pub video: bool,
    pub buffering: bool,
    pub seekable: bool,
}

#[derive(Clone)]
pub struct VideoFrame {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

pub struct Track {
    pub id: i64,
    pub label: String,
    pub selected: bool,
}

pub struct Chapter {
    pub title: String,
    pub seconds: f64,
}

#[derive(Default)]
pub struct Metadata {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub container: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub resolution: Option<String>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct Picture {
    pub rotation: i64,
    pub flip_horizontal: bool,
    pub flip_vertical: bool,
    pub brightness: i32,
    pub contrast: i32,
    pub saturation: i32,
    pub enhanced: bool,
}

pub struct Media {
    api: Arc<Mpv>,
    handle: NonNull<c_void>,
    render: Option<NonNull<c_void>>,
    render_wakeup: Option<Arc<Notify>>,
    playback: Playback,
    seeking: bool,
    pub restart_count: u64,
    source_rotation: Option<i64>,
    picture: Picture,
    subtitle_result: Option<Result<()>>,
    seek_request: u64,
    seek_restart: u64,
    exact_seek: bool,
    seek_result: Option<Result<()>>,
    surface: Vec<u8>,
}

impl Media {
    pub fn open(
        api: Arc<Mpv>,
        source: &crate::library::Source,
        preferences: &crate::library::Library,
        start: f64,
    ) -> Result<Self> {
        Self::open_with_proxy(api, source, preferences, start, None)
    }

    pub fn open_with_proxy(
        api: Arc<Mpv>,
        source: &crate::library::Source,
        preferences: &crate::library::Library,
        start: f64,
        http_proxy: Option<&str>,
    ) -> Result<Self> {
        match source {
            crate::library::Source::File(path) => Self::load(
                api,
                &Self::file_location(path)?,
                Some(preferences),
                start,
                c"15",
                None,
            ),
            crate::library::Source::Remote(url) => Self::load(
                api,
                url.as_str(),
                Some(preferences),
                start,
                c"10",
                http_proxy,
            ),
            crate::library::Source::Torrent(..) | crate::library::Source::Ed2k(..) => {
                unreachable!("P2P source must resolve before playback")
            }
        }
    }

    pub fn open_torrent(
        api: Arc<Mpv>,
        url: &gpui::http_client::Url,
        preferences: &crate::library::Library,
        start: f64,
    ) -> Result<Self> {
        Self::load(api, url.as_str(), Some(preferences), start, c"60", Some(""))
    }

    pub fn open_preview(api: Arc<Mpv>, path: &Path) -> Result<Self> {
        Self::load(api, &Self::file_location(path)?, None, 0.0, c"15", None)
    }

    fn file_location(path: &Path) -> Result<String> {
        let absolute = std::path::absolute(path).map_err(|error| error.to_string())?;
        absolute
            .into_os_string()
            .into_string()
            .map_err(|_| "文件路径无法转换为 UTF-8".into())
    }

    fn load(
        api: Arc<Mpv>,
        location: &str,
        preferences: Option<&crate::library::Library>,
        start: f64,
        network_timeout: &CStr,
        http_proxy: Option<&str>,
    ) -> Result<Self> {
        let mut media = Self::create(api)?;
        let options = [
            (c"config", c"no"),
            (c"vo", c"libmpv"),
            (c"keep-open", c"yes"),
            (c"hr-seek", c"yes"),
            // The software render API does not rotate the pixels itself.
            (c"video-rotate", c"no"),
            (c"sub-auto", c"fuzzy"),
            (c"sub-auto-exts", c"srt,ass,ssa,vtt,sub,idx,sup,smi,sami,lrc"),
            (c"sub-codepage", c"auto"),
            #[cfg(target_os = "windows")]
            (c"sub-file-paths", c"subs;Subs;subtitles;Subtitles;sub;Sub;字幕"),
            #[cfg(not(target_os = "windows"))]
            (c"sub-file-paths", c"subs:Subs:subtitles:Subtitles:sub:Sub:字幕"),
            (c"tls-verify", c"yes"),
            (c"network-timeout", network_timeout),
            (c"ytdl", c"no"),
            (c"cache", c"yes"),
            (c"demuxer-max-bytes", c"64MiB"),
            (c"user-agent", c"Mozilla/5.0"),
        ];
        let preview_options = [
            (c"pause", c"yes"),
            (c"audio", c"no"),
            (c"sub", c"no"),
            (c"sub-auto", c"no"),
            (c"vd-lavc-threads", c"4"),
            (c"vd-lavc-skiploopfilter", c"all"),
        ];
        for (name, value) in
            options
                .into_iter()
                .chain(preview_options.into_iter().take(if preferences.is_none() {
                    preview_options.len()
                } else {
                    0
                }))
        {
            media.set_option(name, value)?;
        }
        if let Some(proxy) = http_proxy {
            if proxy.is_empty() {
                let _ = media.set_option(c"stream-lavf-o", c"http_proxy=");
            } else if let Ok(proxy) = CString::new(proxy) {
                media.set_option(c"http-proxy", &proxy)?;
            }
        }
        if start > 0.0 {
            media.set_option(c"start", &CString::new(start.to_string()).unwrap())?;
        }
        if let Some(preferences) = preferences {
            media.set_option(
                c"slang",
                &CString::new(preferences.subtitle_language.as_str())
                    .map_err(|error| error.to_string())?,
            )?;
        }
        media.initialize()?;
        for (name, format) in [
            (c"time-pos", FORMAT_DOUBLE),
            (c"duration", FORMAT_DOUBLE),
            (c"pause", FORMAT_FLAG),
            (c"eof-reached", FORMAT_FLAG),
            (c"dwidth", FORMAT_INT64),
            (c"paused-for-cache", FORMAT_FLAG),
            (c"seekable", FORMAT_FLAG),
            (c"seeking", FORMAT_FLAG),
        ] {
            media.api.check(unsafe {
                (media.api.mpv_observe_property)(media.handle.as_ptr(), 0, name.as_ptr(), format)
            })?;
        }

        let mut render = ptr::null_mut();
        let mut params = [RenderParam::string(1, c"sw"), RenderParam::end()];
        // All render API calls are made sequentially on the owning thread.
        media.api.check(unsafe {
            (media.api.mpv_render_context_create)(
                &mut render,
                media.handle.as_ptr(),
                params.as_mut_ptr(),
            )
        })?;
        media.render = Some(NonNull::new(render).expect("libmpv render context"));
        if let Some(preferences) = preferences {
            media.set_volume(preferences.volume)?;
            media.set_muted(preferences.muted)?;
            media.set_speed(preferences.speed)?;
        }
        media.load_file(location)?;
        Ok(media)
    }

    fn create(api: Arc<Mpv>) -> Result<Self> {
        let handle = NonNull::new(unsafe { (api.mpv_create)() }).ok_or("无法创建 libmpv 播放器")?;
        Ok(Self {
            api,
            handle,
            render: None,
            render_wakeup: None,
            playback: Playback::default(),
            seeking: false,
            restart_count: 0,
            source_rotation: None,
            picture: Picture::default(),
            subtitle_result: None,
            seek_request: ADD_SUBTITLE,
            seek_restart: 0,
            exact_seek: true,
            seek_result: None,
            surface: Vec::new(),
        })
    }

    fn initialize(&self) -> Result<()> {
        self.api
            .check(unsafe { (self.api.mpv_initialize)(self.handle.as_ptr()) })
    }

    fn load_file(&self, location: &str) -> Result<()> {
        let path = CString::new(location).map_err(|error| error.to_string())?;
        self.command([c"loadfile".as_ptr(), path.as_ptr(), ptr::null()])
    }

    fn set_option(&self, name: &CStr, value: &CStr) -> Result<()> {
        self.api.check(unsafe {
            (self.api.mpv_set_option_string)(self.handle.as_ptr(), name.as_ptr(), value.as_ptr())
        })
    }

    fn wait_event(&mut self, timeout: f64) -> &Event {
        // Valid until the next wait on this handle.
        unsafe { &*(self.api.mpv_wait_event)(self.handle.as_ptr(), timeout) }
    }

    fn end_reason_data(&self, data: *const c_void) -> Result<c_int> {
        let [reason, error] = unsafe { *data.cast::<[c_int; 2]>() };
        if reason == END_FILE_ERROR {
            self.api.check(error)?;
            return Err("无法打开媒体文件".into());
        }
        Ok(reason)
    }

    pub fn poll_events(&mut self, timeout: f64) -> Result<()> {
        let mut wait = timeout;
        loop {
            let (id, reply_userdata, error, data) = {
                let event = self.wait_event(wait);
                (event.id, event.reply_userdata, event.error, event.data)
            };
            wait = 0.0;
            match id {
                EVENT_NONE => break,
                EVENT_FILE_LOADED => self.playback.ready = true,
                EVENT_PLAYBACK_RESTART => self.restart_count += 1,
                EVENT_PROPERTY_CHANGE => {
                    // mpv owns the name and value until the next wait on this handle.
                    let property = unsafe { &*data.cast::<EventProperty>() };
                    let name = unsafe { CStr::from_ptr(property.name) };
                    let flag = || {
                        property.format == FORMAT_FLAG
                            && unsafe { *property.data.cast::<c_int>() } == 1
                    };
                    let number = || {
                        if property.format == FORMAT_DOUBLE {
                            unsafe { *property.data.cast::<f64>() }
                        } else {
                            0.0
                        }
                    };
                    match name.to_bytes() {
                        b"time-pos" => self.playback.position = number(),
                        b"duration" => self.playback.duration = number(),
                        b"pause" => self.playback.paused = flag(),
                        b"eof-reached" => self.playback.ended = flag(),
                        b"dwidth" => self.playback.video = property.format == FORMAT_INT64,
                        b"paused-for-cache" => self.playback.buffering = flag(),
                        b"seekable" => self.playback.seekable = flag(),
                        b"seeking" => self.seeking = flag(),
                        _ => {}
                    }
                }
                EVENT_COMMAND_REPLY if reply_userdata == ADD_SUBTITLE => {
                    self.subtitle_result = Some(self.api.check(error));
                }
                EVENT_SET_PROPERTY_REPLY if reply_userdata == self.seek_request => {
                    self.seek_result = Some(self.api.check(error));
                }
                EVENT_END_FILE => {
                    self.end_reason_data(data)?;
                }
                _ => {}
            }
        }
        Ok(())
    }

    pub fn playback(&self) -> Playback {
        self.playback
    }

    pub fn set_paused(&self, paused: bool) -> Result<()> {
        self.api.check(unsafe {
            (self.api.mpv_set_property_async)(
                self.handle.as_ptr(),
                0,
                c"pause".as_ptr(),
                FORMAT_FLAG,
                ptr::from_ref(&c_int::from(paused)).cast(),
            )
        })
    }

    pub fn commit_seek(&mut self, position: f64, exact: bool) -> Result<()> {
        if self.exact_seek != exact {
            let mode = if exact { c"yes" } else { c"no" };
            self.set_property(c"options/hr-seek", FORMAT_STRING, mode.as_ptr())?;
            self.exact_seek = exact;
        }
        self.seek_request += 1;
        self.seek_restart = self.restart_count;
        self.seek_result = None;
        // Setting time-pos replaces a seek in progress without the seek command's delay.
        self.api.check(unsafe {
            (self.api.mpv_set_property_async)(
                self.handle.as_ptr(),
                self.seek_request,
                c"time-pos".as_ptr(),
                FORMAT_DOUBLE,
                ptr::from_ref(&position).cast(),
            )
        })
    }

    pub fn step_frame(&self, forward: bool) -> Result<()> {
        let command = if forward {
            c"frame-step"
        } else {
            c"frame-back-step"
        };
        self.command([command.as_ptr(), ptr::null()])
    }

    pub fn take_seek_result(&mut self) -> Option<Result<()>> {
        if self.seek_result.as_ref()?.is_err()
            || (self.restart_count != self.seek_restart && !self.seeking)
        {
            return self.seek_result.take();
        }
        None
    }

    pub fn set_volume(&self, volume: f64) -> Result<()> {
        self.set_property(c"volume", FORMAT_DOUBLE, volume)
    }

    pub fn set_muted(&self, muted: bool) -> Result<()> {
        self.set_property(c"mute", FORMAT_FLAG, c_int::from(muted))
    }

    pub fn set_ab_loop_a(&self, position: Option<f64>) -> Result<()> {
        self.set_ab_loop_point(c"ab-loop-a", position)
    }

    pub fn set_ab_loop_b(&self, position: Option<f64>) -> Result<()> {
        self.set_ab_loop_point(c"ab-loop-b", position)
    }

    fn set_ab_loop_point(&self, property: &CStr, position: Option<f64>) -> Result<()> {
        match position {
            Some(seconds) => {
                let value = CString::new(format!("{:.3}", seconds.max(0.0))).unwrap();
                self.set_string(property, &value)
            }
            None => self.set_string(property, c"no"),
        }
    }

    pub fn set_speed(&self, speed: f64) -> Result<()> {
        self.set_property(c"speed", FORMAT_DOUBLE, speed)
    }

    pub fn rotate(&mut self, offset: Option<i64>) -> Result<()> {
        let rotation = offset.map_or(0, |delta| (self.picture.rotation + delta).rem_euclid(360));
        self.set_picture(Picture {
            rotation,
            ..self.picture
        })
    }

    pub fn set_picture(&mut self, picture: Picture) -> Result<()> {
        if self.picture == picture {
            return Ok(());
        }
        let source = self.source_rotation.ok_or("视频仍在加载")?;
        self.apply_picture(source, picture)?;
        self.picture = picture;
        Ok(())
    }

    pub fn picture(&self) -> Picture {
        self.picture
    }

    pub fn video_rotation(&self) -> Option<i64> {
        Some((self.source_rotation? + self.picture.rotation).rem_euclid(360))
    }

    fn rotation_filters(angle: i64) -> String {
        match angle {
            0 => String::new(),
            90 => "transpose=clock".into(),
            180 => "hflip,vflip".into(),
            270 => "transpose=cclock".into(),
            angle => {
                let radians = format!("{angle}*PI/180");
                format!(
                    "rotate={radians}:ow=ceil(rotw({radians})/2)*2:oh=ceil(roth({radians})/2)*2"
                )
            }
        }
    }

    fn apply_picture(&self, source_rotation: i64, picture: Picture) -> Result<()> {
        let rotation = Self::rotation_filters((source_rotation + picture.rotation).rem_euclid(360));
        let mut filters = Vec::new();
        if !rotation.is_empty() {
            filters.push(rotation);
        }
        if picture.flip_horizontal {
            filters.push("hflip".into());
        }
        if picture.flip_vertical {
            filters.push("vflip".into());
        }
        if picture.brightness != 0
            || picture.contrast != 0
            || picture.saturation != 0
            || picture.enhanced
        {
            let brightness = f64::from(picture.brightness) / 100.0;
            let contrast = (1.0 + f64::from(picture.contrast) / 100.0)
                * if picture.enhanced { 1.12 } else { 1.0 };
            let saturation = (1.0 + f64::from(picture.saturation) / 100.0)
                * if picture.enhanced { 1.15 } else { 1.0 };
            filters.push(format!(
                "eq=brightness={brightness}:contrast={contrast}:saturation={saturation}"
            ));
        }
        if filters.is_empty() {
            self.command([c"vf".as_ptr(), c"clr".as_ptr(), c"".as_ptr(), ptr::null()])
        } else {
            let filter = CString::new(format!("lavfi=[{}]", filters.join(","))).expect("video filters");
            self.command([
                c"vf".as_ptr(),
                c"set".as_ptr(),
                filter.as_ptr(),
                ptr::null(),
            ])
        }
    }

    pub fn add_subtitle(&self, location: &str, title: &str) -> Result<()> {
        let location = CString::new(location).map_err(|error| error.to_string())?;
        let title = CString::new(title).map_err(|error| error.to_string())?;
        let args = [
            c"sub-add".as_ptr(),
            location.as_ptr(),
            c"cached".as_ptr(),
            title.as_ptr(),
            ptr::null(),
        ];
        self.api.check(unsafe {
            (self.api.mpv_command_async)(self.handle.as_ptr(), ADD_SUBTITLE, args.as_ptr())
        })
    }

    pub fn take_subtitle_result(&mut self) -> Option<Result<()>> {
        self.subtitle_result.take()
    }

    /// Scans the video's directory (and common subtitle subfolders) for matching external
    /// subtitles that libmpv's `sub-auto=fuzzy` may not have picked up, deduplicates against
    /// already-loaded external tracks, and selects the highest-ranked local subtitle.
    pub fn sync_local_subtitles(&self, video_path: &Path, preferred_language: &str) {
        let candidates = discover_local_subtitles(video_path, preferred_language);
        if candidates.is_empty() {
            return;
        }
        let existing = self.external_subtitle_tracks();
        let mut loaded_keys: HashSet<String> = existing
            .iter()
            .map(|(_, path, _)| normalized_path_key(Path::new(path)))
            .collect();

        for candidate in &candidates {
            let key = normalized_path_key(&candidate.path);
            if loaded_keys.contains(&key) {
                continue;
            }
            let Ok(location) = Self::file_location(&candidate.path) else {
                continue;
            };
            let title = candidate
                .path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            let Ok(location_c) = CString::new(location) else {
                continue;
            };
            let Ok(title_c) = CString::new(title) else {
                continue;
            };
            let args = [
                c"sub-add".as_ptr(),
                location_c.as_ptr(),
                c"auto".as_ptr(),
                title_c.as_ptr(),
                ptr::null(),
            ];
            if self.command(args).is_ok() {
                loaded_keys.insert(key);
            }
        }

        let best_key = normalized_path_key(&candidates[0].path);
        let updated = self.external_subtitle_tracks();
        let best_id = updated
            .iter()
            .find(|(_, path, _)| normalized_path_key(Path::new(path)) == best_key)
            .map(|(id, _, _)| *id);

        if let Some(best_id) = best_id {
            let selected_external = updated.iter().find(|(_, _, selected)| *selected);
            let should_select = match selected_external {
                // Prefer the best local external subtitle over no subtitle or an embedded track.
                None => true,
                // If an external subtitle is already selected, switch only when it is not the best.
                Some((selected_id, _, _)) => *selected_id != best_id,
            };
            if should_select {
                let _ = self.select_subtitle(best_id);
                let _ = self.show_subtitles(true);
            }
        }
    }

    fn external_subtitle_tracks(&self) -> Vec<(i64, String, bool)> {
        let count = self
            .property::<i64>(c"track-list/count", FORMAT_INT64)
            .unwrap_or(0);
        (0..count)
            .filter_map(|index| {
                let key = |field| CString::new(format!("track-list/{index}/{field}")).unwrap();
                if self.string_property(&key("type")).as_deref() != Some("sub") {
                    return None;
                }
                if self.property::<c_int>(&key("external"), FORMAT_FLAG) != Some(1) {
                    return None;
                }
                let id = self.property(&key("id"), FORMAT_INT64)?;
                let filename = self.string_property(&key("external-filename"))?;
                let selected = self.property::<c_int>(&key("selected"), FORMAT_FLAG) == Some(1);
                Some((id, filename, selected))
            })
            .collect()
    }

    pub fn subtitles(&self) -> Vec<Track> {
        self.tracks("sub", "字幕")
    }

    pub fn audio_tracks(&self) -> Vec<Track> {
        self.tracks("audio", "音轨")
    }

    fn tracks(&self, kind: &str, description: &str) -> Vec<Track> {
        let count = self
            .property::<i64>(c"track-list/count", FORMAT_INT64)
            .unwrap_or(0);
        (0..count)
            .filter_map(|index| {
                let key = |field| CString::new(format!("track-list/{index}/{field}")).unwrap();
                if self.string_property(&key("type")).as_deref() != Some(kind) {
                    return None;
                }
                let id = self.property(&key("id"), FORMAT_INT64)?;
                let label = match (
                    self.string_property(&key("title")),
                    self.string_property(&key("lang")),
                ) {
                    (Some(title), Some(lang)) => format!("{title} · {lang}"),
                    (Some(label), None) | (None, Some(label)) => label,
                    (None, None) => format!("{description} {id}"),
                };
                Some(Track {
                    id,
                    label,
                    selected: self.property::<c_int>(&key("selected"), FORMAT_FLAG) == Some(1),
                })
            })
            .collect()
    }

    pub fn select_subtitle(&self, id: i64) -> Result<()> {
        self.select_track(c"sid", id)
    }

    pub fn show_subtitles(&self, show: bool) -> Result<()> {
        self.set_string(c"sub-visibility", if show { c"yes" } else { c"no" })
    }

    pub fn select_audio(&self, id: i64) -> Result<()> {
        self.select_track(c"aid", id)
    }

    fn select_track(&self, name: &CStr, id: i64) -> Result<()> {
        let value = CString::new(id.to_string()).unwrap();
        self.set_string(name, &value)
    }

    fn set_string(&self, name: &CStr, value: &CStr) -> Result<()> {
        self.api.check(unsafe {
            (self.api.mpv_set_property_string)(self.handle.as_ptr(), name.as_ptr(), value.as_ptr())
        })
    }

    pub fn chapters(&self) -> Vec<Chapter> {
        let count = self
            .property::<i64>(c"chapter-list/count", FORMAT_INT64)
            .unwrap_or(0);
        (0..count)
            .filter_map(|index| {
                let key = |field| CString::new(format!("chapter-list/{index}/{field}")).unwrap();
                Some(Chapter {
                    title: self
                        .string_property(&key("title"))
                        .filter(|title| !title.is_empty())
                        .unwrap_or_else(|| format!("第 {} 章", index + 1)),
                    seconds: self.property(&key("time"), FORMAT_DOUBLE)?,
                })
            })
            .collect()
    }

    pub fn metadata(&self) -> Metadata {
        Metadata {
            title: self.string_property(c"metadata/by-key/title"),
            artist: self.string_property(c"metadata/by-key/artist"),
            album: self.string_property(c"metadata/by-key/album"),
            container: self.string_property(c"file-format"),
            video_codec: self.string_property(c"video-codec"),
            audio_codec: self.string_property(c"audio-codec-name"),
            resolution: self
                .video_size()
                .map(|(width, height)| format!("{width} × {height}")),
        }
    }

    pub fn video_size(&self) -> Option<(i64, i64)> {
        self.property(c"dwidth", FORMAT_INT64)
            .zip(self.property(c"dheight", FORMAT_INT64))
            .filter(|&(width, height)| width > 0 && height > 0)
    }

    pub fn sync_source_rotation(&mut self) -> Result<bool> {
        if self.source_rotation.is_none()
            && let Some(angle) = self.property::<i64>(c"video-dec-params/rotate", FORMAT_INT64)
        {
            let angle = angle.rem_euclid(360);
            if angle != 0 {
                self.apply_picture(angle, self.picture)?;
            }
            self.source_rotation = Some(angle);
            return Ok(angle != 0);
        }
        Ok(false)
    }

    pub fn audio_only(&self) -> bool {
        self.property::<c_int>(c"current-tracks/video/albumart", FORMAT_FLAG) == Some(1)
    }

    pub fn has_video_track(&self) -> bool {
        self.video_track().is_some()
    }

    pub fn video_track(&self) -> Option<i64> {
        self.property(c"current-tracks/video/id", FORMAT_INT64)
    }

    pub fn set_subtitle_language(&self, languages: &str) -> Result<()> {
        let languages = CString::new(languages).map_err(|error| error.to_string())?;
        self.set_string(c"slang", &languages)
    }

    pub fn set_number(&self, property: &CStr, value: f64) -> Result<()> {
        self.set_property(property, FORMAT_DOUBLE, value)
    }

    pub fn number(&self, property: &CStr) -> f64 {
        self.property(property, FORMAT_DOUBLE).unwrap_or(0.0)
    }

    pub fn set_render_wakeup(&mut self, wakeup: Arc<Notify>) {
        unsafe extern "C" fn wake(data: *mut c_void) {
            unsafe { &*data.cast::<Notify>() }.notify_one();
        }

        let render = self.render.expect("libmpv render context").as_ptr();
        // Keep the callback data alive until the render context is freed.
        unsafe {
            (self.api.mpv_render_context_set_update_callback)(
                render,
                Some(wake),
                Arc::as_ptr(&wakeup).cast_mut().cast(),
            );
        }
        self.render_wakeup = Some(wakeup);
    }

    pub fn skip_pending_frame(&self) -> Result<()> {
        let render = self.render.expect("libmpv render context").as_ptr();
        if unsafe { (self.api.mpv_render_context_update)(render) } & RENDER_UPDATE_FRAME != 0 {
            // Keep the video output moving while a seek is still in flight.
            let block_for_target_time: c_int = 0;
            let skip_rendering: c_int = 1;
            let mut params = [
                RenderParam::from_ref(12, &block_for_target_time),
                RenderParam::from_ref(13, &skip_rendering),
                RenderParam::end(),
            ];
            self.api.check(unsafe {
                (self.api.mpv_render_context_render)(render, params.as_mut_ptr())
            })?;
        }
        Ok(())
    }

    pub fn render_frame(
        &mut self,
        max_width: f64,
        max_height: f64,
        redraw: bool,
    ) -> Result<Option<VideoFrame>> {
        let render = self.render.expect("libmpv render context").as_ptr();
        if unsafe { (self.api.mpv_render_context_update)(render) } & RENDER_UPDATE_FRAME == 0
            && !redraw
        {
            return Ok(None);
        }
        self.sync_source_rotation()?;
        let Some((width, height)) = self.video_size() else {
            return Ok(None);
        };
        if !(max_width > 0.0 && max_height > 0.0) {
            return Ok(None);
        }
        let max_dim = 16_384.0;
        let bound_w = max_width.min(max_dim);
        let bound_h = max_height.min(max_dim);
        let scale = (bound_w / width as f64)
            .min(bound_h / height as f64)
            .min(1.0);
        if !scale.is_finite() || scale <= 0.0 {
            return Ok(None);
        }
        // Keep software render target dimensions even so libmpv's YUV420p->BGR0
        // scaler never leaves an unwritten 1px black column/row on odd edges.
        let width = ((width as f64 * scale).round().clamp(2.0, max_dim) as u32) & !1;
        let height = ((height as f64 * scale).round().clamp(2.0, max_dim) as u32) & !1;
        let row_bytes = (width as usize)
            .checked_mul(4)
            .ok_or_else(|| "视频帧尺寸溢出".to_owned())?;
        // libmpv recommends 64-byte pointer and stride alignment for software rendering.
        let stride = row_bytes
            .checked_next_multiple_of(64)
            .ok_or_else(|| "视频帧步长溢出".to_owned())?;
        let size = stride
            .checked_mul(height as usize)
            .ok_or_else(|| "视频帧缓冲区溢出".to_owned())?;
        let alloc = size
            .checked_add(63)
            .ok_or_else(|| "视频帧缓冲区溢出".to_owned())?;
        if self.surface.len() < alloc {
            self.surface.resize(alloc, 0);
        }
        let offset = self.surface.as_ptr().align_offset(64);
        let output = &mut self.surface[offset..offset + size];
        let dimensions = [
            c_int::try_from(width).map_err(|_| "视频帧宽度溢出".to_owned())?,
            c_int::try_from(height).map_err(|_| "视频帧高度溢出".to_owned())?,
        ];
        let block_for_target_time: c_int = 0;
        let mut params = [
            RenderParam::from_ref(12, &block_for_target_time),
            RenderParam::from_ref(17, &dimensions),
            RenderParam::string(18, c"bgr0"),
            RenderParam::from_ref(19, &stride),
            RenderParam {
                kind: 20,
                data: output.as_mut_ptr().cast(),
            },
            RenderParam::end(),
        ];
        self.api
            .check(unsafe { (self.api.mpv_render_context_render)(render, params.as_mut_ptr()) })?;
        let mut bgra = Vec::with_capacity(row_bytes * height as usize);
        for row in output.chunks_exact(stride) {
            bgra.extend_from_slice(&row[..row_bytes]);
        }
        // bgr0 leaves the fourth channel undefined. GPUI uses it as alpha.
        for alpha in bgra.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }
        Ok(Some(VideoFrame {
            width,
            height,
            bgra,
        }))
    }

    fn command<const N: usize>(&self, args: [*const c_char; N]) -> Result<()> {
        self.api
            .check(unsafe { (self.api.mpv_command)(self.handle.as_ptr(), args.as_ptr()) })
    }

    fn property<T: Default>(&self, name: &CStr, format: c_int) -> Option<T> {
        let mut value = T::default();
        let code = unsafe {
            (self.api.mpv_get_property)(
                self.handle.as_ptr(),
                name.as_ptr(),
                format,
                ptr::from_mut(&mut value).cast(),
            )
        };
        (code >= 0).then_some(value)
    }

    fn string_property(&self, name: &CStr) -> Option<String> {
        let value =
            unsafe { (self.api.mpv_get_property_string)(self.handle.as_ptr(), name.as_ptr()) };
        let value = NonNull::new(value)?;
        let text = unsafe { CStr::from_ptr(value.as_ptr()) }
            .to_string_lossy()
            .into_owned();
        unsafe { (self.api.mpv_free)(value.as_ptr().cast()) };
        Some(text)
    }

    pub fn close_in_background(self) {
        #[expect(dead_code)]
        struct Owned(Media);
        // SAFETY: libmpv handles and software render contexts are safe to destroy
        // on another thread once exclusively owned and no longer accessed on the UI thread.
        unsafe impl Send for Owned {}

        let owned = Owned(self);
        let _ = std::thread::Builder::new()
            .name("solo-mpv-close".into())
            .spawn(move || drop(owned));
    }

    fn set_property<T>(&self, name: &CStr, format: c_int, value: T) -> Result<()> {
        self.api.check(unsafe {
            (self.api.mpv_set_property)(
                self.handle.as_ptr(),
                name.as_ptr(),
                format,
                ptr::from_ref(&value).cast(),
            )
        })
    }
}

impl Drop for Media {
    fn drop(&mut self) {
        unsafe {
            if let Some(render) = self.render {
                (self.api.mpv_render_context_set_update_callback)(
                    render.as_ptr(),
                    None,
                    ptr::null_mut(),
                );
                (self.api.mpv_render_context_free)(render.as_ptr());
            }
            (self.api.mpv_terminate_destroy)(self.handle.as_ptr());
        }
    }
}

const LOCAL_SUBTITLE_EXTENSIONS: &[&str] = &[
    "srt", "ass", "ssa", "vtt", "sub", "idx", "sup", "smi", "sami", "lrc",
];
const SUBTITLE_DIR_NAMES: &[&str] = &["subs", "subtitles", "sub", "字幕"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct LocalSubtitle {
    path: PathBuf,
    tier: u8,
    lang_score: u8,
    format_score: u8,
    file_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EpisodeKey {
    season: Option<u32>,
    episode: u32,
}

impl EpisodeKey {
    fn matches(self, other: Self) -> bool {
        if self.episode != other.episode {
            return false;
        }
        match (self.season, other.season) {
            (Some(a), Some(b)) => a == b,
            _ => true,
        }
    }
}

fn discover_local_subtitles(video_path: &Path, preferred_language: &str) -> Vec<LocalSubtitle> {
    let Some(parent) = video_path.parent() else {
        return Vec::new();
    };
    let Some(video_stem) = video_path.file_stem().and_then(|stem| stem.to_str()) else {
        return Vec::new();
    };
    let Ok(entries) = fs::read_dir(parent) else {
        return Vec::new();
    };

    let mut video_count = 0usize;
    let mut scan_dirs: Vec<(PathBuf, bool)> = vec![(parent.to_path_buf(), false)];
    let video_stem_norm = normalize_stem(video_stem);

    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file() {
            if crate::library::is_video(&path) {
                video_count += 1;
            }
        } else if path.is_dir()
            && let Some(name) = path.file_name().and_then(|name| name.to_str())
        {
            let lower = name.to_ascii_lowercase();
            if SUBTITLE_DIR_NAMES.contains(&lower.as_str()) {
                scan_dirs.push((path.clone(), false));
                // Common release layout: Subs/<video_stem>/Chinese.srt
                if let Ok(sub_entries) = fs::read_dir(&path) {
                    for sub_entry in sub_entries.flatten() {
                        let sub_path = sub_entry.path();
                        if sub_path.is_dir()
                            && let Some(sub_name) =
                                sub_path.file_name().and_then(|name| name.to_str())
                            && (sub_name.eq_ignore_ascii_case(video_stem)
                                || (!video_stem_norm.is_empty()
                                    && normalize_stem(sub_name) == video_stem_norm))
                        {
                            scan_dirs.push((sub_path, true));
                        }
                    }
                }
            }
        }
    }

    let single_video_dir = video_count <= 1;
    let video_episode = extract_episode_key(video_stem);
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();

    for (dir, dedicated_video_subdir) in scan_dirs {
        let Ok(dir_entries) = fs::read_dir(&dir) else {
            continue;
        };
        let files: Vec<PathBuf> = dir_entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_file())
            .collect();
        let idx_stems: HashSet<String> = files
            .iter()
            .filter(|path| {
                path.extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("idx"))
            })
            .filter_map(|path| path.file_stem().and_then(|stem| stem.to_str()))
            .map(|stem| stem.to_ascii_lowercase())
            .collect();

        for path in files {
            let Some(ext) = path
                .extension()
                .and_then(|ext| ext.to_str())
                .map(|ext| ext.to_ascii_lowercase())
            else {
                continue;
            };
            if !LOCAL_SUBTITLE_EXTENSIONS.contains(&ext.as_str()) {
                continue;
            }
            let Some(sub_stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
                continue;
            };
            // Skip VobSub binary `.sub` when a matching `.idx` exists in the same folder.
            if ext == "sub" && idx_stems.contains(&sub_stem.to_ascii_lowercase()) {
                continue;
            }
            let Some(tier) = subtitle_match_tier(
                video_stem,
                &video_stem_norm,
                video_episode,
                sub_stem,
                dedicated_video_subdir,
                single_video_dir,
            ) else {
                continue;
            };
            let key = normalized_path_key(&path);
            if !seen.insert(key) {
                continue;
            }
            let file_name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_owned();
            let lang_score = local_language_score(&file_name, preferred_language);
            let format_score = match ext.as_str() {
                "ass" | "ssa" => 3,
                "srt" => 2,
                "vtt" => 1,
                _ => 0,
            };
            candidates.push(LocalSubtitle {
                path,
                tier,
                lang_score,
                format_score,
                file_name,
            });
        }
    }

    candidates.sort_by(|a, b| {
        b.tier
            .cmp(&a.tier)
            .then_with(|| b.lang_score.cmp(&a.lang_score))
            .then_with(|| b.format_score.cmp(&a.format_score))
            .then_with(|| a.file_name.to_ascii_lowercase().cmp(&b.file_name.to_ascii_lowercase()))
    });
    candidates
}

fn subtitle_match_tier(
    video_stem: &str,
    video_stem_norm: &str,
    video_episode: Option<EpisodeKey>,
    sub_stem: &str,
    dedicated_video_subdir: bool,
    single_video_dir: bool,
) -> Option<u8> {
    if sub_stem.eq_ignore_ascii_case(video_stem) {
        return Some(4);
    }
    if dedicated_video_subdir {
        return Some(3);
    }
    let video_lower = video_stem.to_lowercase();
    let sub_lower = sub_stem.to_lowercase();
    if let Some(rest) = sub_lower.strip_prefix(&video_lower)
        && rest
            .chars()
            .next()
            .is_some_and(|ch| matches!(ch, '.' | '_' | '-' | ' ' | '[' | '(' | '【' | '（'))
    {
        return Some(3);
    }
    let sub_norm = normalize_stem(sub_stem);
    if !video_stem_norm.is_empty() && !sub_norm.is_empty() {
        if sub_norm == video_stem_norm {
            return Some(3);
        }
        if video_stem_norm.chars().count() >= 4 && sub_norm.starts_with(video_stem_norm) {
            return Some(3);
        }
    }
    if let (Some(v_ep), Some(s_ep)) = (video_episode, extract_episode_key(sub_stem))
        && v_ep.matches(s_ep)
    {
        return Some(2);
    }
    if single_video_dir {
        return Some(1);
    }
    None
}

fn normalize_stem(stem: &str) -> String {
    stem.chars()
        .filter(|ch| ch.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

fn extract_episode_key(text: &str) -> Option<EpisodeKey> {
    let lower = text.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    // Pattern 1: S01E02 / s1e2
    for i in 0..bytes.len() {
        if bytes[i] == b's' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let (season, next) = read_digits(&bytes[i + 1..]);
            if let Some(season) = season
                && next > 0
                && i + 1 + next < bytes.len()
                && bytes[i + 1 + next] == b'e'
            {
                let (episode, ep_len) = read_digits(&bytes[i + 2 + next..]);
                if let Some(episode) = episode
                    && ep_len > 0
                {
                    let end = i + 2 + next + ep_len;
                    if end == bytes.len() || !bytes[end].is_ascii_alphanumeric() {
                        return Some(EpisodeKey {
                            season: Some(season),
                            episode,
                        });
                    }
                }
            }
        }
    }
    // Pattern 2: 1x02
    for i in 0..bytes.len() {
        if bytes[i] == b'x' && i > 0 {
            let mut start = i;
            while start > 0 && bytes[start - 1].is_ascii_digit() {
                start -= 1;
            }
            if start < i && (start == 0 || !bytes[start - 1].is_ascii_alphanumeric()) {
                let season = std::str::from_utf8(&bytes[start..i]).ok()?.parse::<u32>().ok()?;
                let (episode, ep_len) = read_digits(&bytes[i + 1..]);
                if let Some(episode) = episode
                    && ep_len > 0
                {
                    let end = i + 1 + ep_len;
                    if end == bytes.len() || !bytes[end].is_ascii_alphanumeric() {
                        return Some(EpisodeKey {
                            season: Some(season),
                            episode,
                        });
                    }
                }
            }
        }
    }
    // Pattern 3: EP02 / E02
    for i in 0..bytes.len() {
        if bytes[i] == b'e' && (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) {
            let digits_start = if bytes.get(i + 1) == Some(&b'p') {
                i + 2
            } else {
                i + 1
            };
            let (episode, ep_len) = read_digits(&bytes[digits_start..]);
            if let Some(episode) = episode
                && ep_len > 0
            {
                let end = digits_start + ep_len;
                if end == bytes.len() || !bytes[end].is_ascii_alphanumeric() {
                    return Some(EpisodeKey {
                        season: None,
                        episode,
                    });
                }
            }
        }
    }
    // Pattern 4: 第02集 / 第2话 / 第02話
    let chars: Vec<char> = text.chars().collect();
    for i in 0..chars.len() {
        if chars[i] == '第' {
            let mut j = i + 1;
            let mut num = 0u32;
            let mut has_digit = false;
            while j < chars.len() && chars[j].is_ascii_digit() {
                has_digit = true;
                num = num.saturating_mul(10).saturating_add(chars[j] as u32 - '0' as u32);
                j += 1;
            }
            if has_digit
                && j < chars.len()
                && matches!(chars[j], '集' | '话' | '話' | '回')
            {
                return Some(EpisodeKey {
                    season: None,
                    episode: num,
                });
            }
        }
    }
    None
}

fn read_digits(bytes: &[u8]) -> (Option<u32>, usize) {
    let mut len = 0;
    let mut value = 0u32;
    while len < bytes.len() && bytes[len].is_ascii_digit() {
        value = value
            .saturating_mul(10)
            .saturating_add(u32::from(bytes[len] - b'0'));
        len += 1;
    }
    if len == 0 || len > 4 {
        (None, 0)
    } else {
        (Some(value), len)
    }
}

fn local_language_score(file_name: &str, preferred_language: &str) -> u8 {
    let lower = file_name.to_ascii_lowercase();
    let tokens: Vec<&str> = lower
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '&')
        .filter(|token| !token.is_empty())
        .collect();
    let has = |candidates: &[&str]| tokens.iter().any(|token| candidates.contains(token));

    let is_bilingual = file_name.contains("双语")
        || file_name.contains("中英")
        || file_name.contains("中日")
        || has(&["bilingual", "chs&eng", "cht&eng", "zh-en", "sc&en"]);
    let is_zh_simp = file_name.contains("简")
        || has(&["chs", "sc", "hans", "gb", "zh-cn", "zh-hans", "zh-sg"]);
    let is_zh_trad = file_name.contains("繁")
        || has(&["cht", "tc", "hant", "big5", "zh-tw", "zh-hk", "zh-hant"]);
    let is_zh = is_zh_simp
        || is_zh_trad
        || file_name.contains("中")
        || has(&["zh", "zho", "chi", "cn", "chinese"]);
    let is_en = file_name.contains("英") || has(&["en", "eng", "english"]);
    let is_ja = file_name.contains("日") || has(&["ja", "jp", "jpn", "japanese"]);

    match preferred_language {
        "zh,zho,chi" => {
            if is_bilingual {
                5
            } else if is_zh_simp {
                4
            } else if is_zh {
                3
            } else if is_en {
                1
            } else {
                0
            }
        }
        "en,eng" => {
            if is_en && !is_zh {
                5
            } else if is_bilingual {
                4
            } else if is_en {
                3
            } else {
                0
            }
        }
        "ja,jpn" => {
            if is_ja && !is_zh {
                5
            } else if is_bilingual {
                4
            } else if is_ja {
                3
            } else {
                0
            }
        }
        _ => {
            if is_bilingual {
                4
            } else if is_zh_simp {
                3
            } else if is_zh {
                2
            } else if is_en {
                1
            } else {
                0
            }
        }
    }
}

fn normalized_path_key(path: &Path) -> String {
    let resolved = fs::canonicalize(path)
        .or_else(|_| std::path::absolute(path))
        .unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy();
    let trimmed = text.strip_prefix(r"\\?\").unwrap_or(&text);
    #[cfg(target_os = "windows")]
    {
        trimmed.to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        trimmed.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_and_ranks_same_directory_subtitles() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Inception.2010.1080p.mkv");
        fs::write(&video, b"").unwrap();
        fs::write(dir.path().join("Inception.2010.1080p.en.srt"), b"").unwrap();
        fs::write(dir.path().join("Inception.2010.1080p.chs&eng.ass"), b"").unwrap();
        fs::write(dir.path().join("Inception.2010.1080p.srt"), b"").unwrap();
        fs::write(dir.path().join("盗梦空间.双语特效.ass"), b"").unwrap();

        let subs = discover_local_subtitles(&video, "zh,zho,chi");
        let names: Vec<_> = subs.iter().map(|s| s.file_name.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "Inception.2010.1080p.srt",
                "Inception.2010.1080p.chs&eng.ass",
                "Inception.2010.1080p.en.srt",
                "盗梦空间.双语特效.ass",
            ]
        );
    }

    #[test]
    fn multi_video_folder_only_loads_matching_episode_subtitles() {
        let dir = tempfile::tempdir().unwrap();
        let ep1 = dir.path().join("Show.S01E01.1080p.mkv");
        let ep2 = dir.path().join("Show.S01E02.1080p.mkv");
        fs::write(&ep1, b"").unwrap();
        fs::write(&ep2, b"").unwrap();
        fs::write(dir.path().join("剧名.S01E01.双语.ass"), b"").unwrap();
        fs::write(dir.path().join("剧名.S01E02.双语.ass"), b"").unwrap();
        fs::write(dir.path().join("unrelated.srt"), b"").unwrap();

        let subs = discover_local_subtitles(&ep1, "zh,zho,chi");
        let names: Vec<_> = subs.iter().map(|s| s.file_name.as_str()).collect();
        assert_eq!(names, vec!["剧名.S01E01.双语.ass"]);
    }

    #[test]
    fn discovers_subs_subfolder_and_skips_vobsub_sub_when_idx_exists() {
        let dir = tempfile::tempdir().unwrap();
        let video = dir.path().join("Movie.mkv");
        let subs_dir = dir.path().join("Subs");
        fs::create_dir_all(&subs_dir).unwrap();
        fs::write(&video, b"").unwrap();
        fs::write(subs_dir.join("Chinese.srt"), b"").unwrap();
        fs::write(subs_dir.join("Movie.idx"), b"").unwrap();
        fs::write(subs_dir.join("Movie.sub"), b"").unwrap();

        let subs = discover_local_subtitles(&video, "zh,zho,chi");
        let names: Vec<_> = subs.iter().map(|s| s.file_name.as_str()).collect();
        assert_eq!(names, vec!["Movie.idx", "Chinese.srt"]);
    }
}
