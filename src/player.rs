use std::{
    cell::Cell,
    path::PathBuf,
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    Action, Bounds, Context, DevicePixels, DispatchPhase, ElementId, ExternalPaths, FocusHandle,
    FontWeight, FutureExt, MouseButton, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    MouseUpEvent, ObjectFit, PathPromptOptions, Pixels, Point, RenderImage, SharedString, Size,
    Window, actions, canvas, deferred, div, fill, http_client::Url, img, point, prelude::*, px,
    rgb, size,
};
use image::{Frame, RgbaImage};
use tokio::sync::Notify;

use crate::{
    ed2k,
    icons::Icon,
    library::{AspectRatio, Library, PlayOrder, Queue, Source, is_photo, media_files},
    media::{Chapter, Media, Metadata, Mpv, Playback, Track, VideoFrame},
    preview::{PreviewDecoder, PreviewTime},
    torrent,
};

mod export;
mod links;
mod mini;
mod online_subtitles;
mod sidebar;
mod slideshow;
mod smart_subtitles;
mod tools;
mod torrent_picker;
mod video_export;
use export::ExportState;
use sidebar::Page;
use slideshow::Slide;
use video_export::VideoExportWindow;

actions!(
    solo,
    [
        Open,
        OpenLink,
        OpenAlbum,
        Toggle,
        Back,
        Forward,
        VolumeUp,
        VolumeDown,
        Mute,
        Fullscreen,
        LeaveFullscreen,
        RotateLeft,
        RotateRight,
        ResetRotation,
        ShowSubtitles,
        ShowSidebar,
        Previous,
        Next,
        Stop,
        ToggleTopmost,
        Snapshot,
        ExtractAudio,
        ExportVideo,
        PictureInPicture,
        ActualSize,
        NextChapter,
        PreviousChapter
    ]
);

const TEXT: u32 = 0xf3f1ef;
const MUTED: u32 = 0xa5a3a1;
const ACCENT: u32 = 0xffbc71;
const SURFACE: u32 = 0x181819;
const STAGE: u32 = 0x09090a;
const BORDER: u32 = 0x2c2b2b;
const SELECTED: u32 = 0x35291f;
const OPEN_HINT: &str = if cfg!(target_os = "macos") {
    "打开文件 · ⌘O"
} else {
    "打开文件 · Ctrl+O"
};
const LINK_HINT: &str = if cfg!(target_os = "macos") {
    "打开链接 · ⌘⇧O"
} else {
    "打开链接 · Ctrl+Shift+O"
};
const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const PREVIEW_WIDTH: f32 = 192.0;
const TOOLBAR_HEIGHT: f32 = 50.0;
pub(crate) const MIN_WINDOW_WIDTH: f32 = 540.0;
pub(crate) const MIN_WINDOW_HEIGHT: f32 = 360.0;

#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Progress,
    Volume,
    Speed,
}

enum SubtitleStatus {
    Idle,
    Loading,
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Picker {
    Open,
    Append,
    Folder,
    Album,
    Subtitle,
}

pub struct Player {
    focus: FocusHandle,
    engine: Result<Arc<Mpv>, String>,
    media: Option<Media>,
    torrent: Option<torrent::Worker>,
    torrent_picker: Option<torrent_picker::FilePicker>,
    ed2k_download: Option<(ed2k::Download, f64)>,
    resume_torrent: bool,
    stopped_torrents: Vec<torrent::Worker>,
    slide: Option<Slide>,
    slide_seconds: u64,
    path: Option<PathBuf>,
    name: Option<SharedString>,
    playback: Playback,
    frame: Option<Arc<RenderImage>>,
    error: Option<String>,
    volume: f64,
    muted: bool,
    speed_open: bool,
    seek_preview: Option<f64>,
    drag: Option<Slider>,
    seek_target: Option<f64>,
    render_wakeup: Arc<Notify>,
    hover: Option<(f64, Pixels)>,
    previews: Option<PreviewDecoder>,
    preview_time: Option<PreviewTime>,
    thumbnail: Option<(PreviewTime, Arc<RenderImage>)>,
    media_generation: u64,
    subtitles_open: bool,
    subtitles: Vec<Track>,
    subtitle_status: SubtitleStatus,
    online_subtitles: online_subtitles::Search,
    smart: smart_subtitles::SmartSubtitles,
    queue: Queue,
    sidebar_open: bool,
    #[cfg(target_os = "macos")]
    pointer_inside: bool,
    #[cfg(target_os = "windows")]
    toolbar_drag: Option<Point<Pixels>>,
    fullscreen_controls_until: Option<Instant>,
    links: Option<gpui::Entity<links::LinkInput>>,
    page: Page,
    library: Library,
    saved_library: Library,
    library_path: Option<PathBuf>,
    library_error: Option<String>,
    last_save: Instant,
    track_history: bool,
    source: Option<Source>,
    audio_tracks: Vec<Track>,
    export_state: Option<ExportState>,
    video_export: Option<gpui::WindowHandle<VideoExportWindow>>,
    chapters: Vec<Chapter>,
    metadata: Metadata,
    album_art: bool,
    stage_click: Option<gpui::Task<()>>,
    topmost: bool,
    notice: Option<String>,
    snapshot_notice: Option<(String, Instant)>,
    main_window: gpui::AnyWindowHandle,
    mini: Option<gpui::WindowHandle<mini::MiniPlayer>>,
    actual_size: bool,
    previous_viewport: Option<Size<Pixels>>,
    stage_size: Rc<Cell<Size<Pixels>>>,
    redraw: bool,
}

impl Player {
    pub fn new(
        paths: Vec<PathBuf>,
        library_path: Option<PathBuf>,
        library: Result<Library, String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = std::env::current_exe()
            .map_err(|error| error.to_string())
            .and_then(|exe| {
                #[cfg(target_os = "windows")]
                let library = exe.with_file_name("libmpv-2.dll");
                #[cfg(target_os = "macos")]
                let library = exe.parent().unwrap().join("../Frameworks/libmpv.2.dylib");
                Mpv::load(&library)
            });
        let focus = cx.focus_handle();
        focus.focus(window);
        let library_error = library.as_ref().err().cloned();
        let mut library = library.unwrap_or_default();
        let saved_library = library.clone();
        if !SPEEDS.contains(&library.speed) {
            library.speed = 1.0;
        }
        let mut player = Self {
            focus,
            error: engine.as_ref().err().cloned(),
            engine,
            media: None,
            torrent: None,
            torrent_picker: None,
            ed2k_download: None,
            resume_torrent: false,
            stopped_torrents: Vec::new(),
            slide: None,
            slide_seconds: 5,
            path: None,
            name: None,
            playback: Playback::default(),
            frame: None,
            volume: library.volume.clamp(0.0, 100.0),
            muted: library.muted,
            speed_open: false,
            seek_preview: None,
            drag: None,
            seek_target: None,
            render_wakeup: Arc::new(Notify::new()),
            hover: None,
            previews: None,
            preview_time: None,
            thumbnail: None,
            media_generation: 0,
            subtitles_open: false,
            subtitles: Vec::new(),
            subtitle_status: SubtitleStatus::Idle,
            online_subtitles: online_subtitles::Search::default(),
            smart: smart_subtitles::SmartSubtitles::default(),
            queue: Queue {
                order: library.play_order,
                ..Queue::default()
            },
            sidebar_open: false,
            #[cfg(target_os = "macos")]
            pointer_inside: false,
            #[cfg(target_os = "windows")]
            toolbar_drag: None,
            fullscreen_controls_until: None,
            links: None,
            page: Page::Queue,
            saved_library,
            library,
            library_path,
            library_error,
            last_save: Instant::now(),
            track_history: false,
            source: None,
            audio_tracks: Vec::new(),
            export_state: None,
            video_export: None,
            chapters: Vec::new(),
            metadata: Metadata::default(),
            album_art: false,
            stage_click: None,
            topmost: false,
            notice: None,
            snapshot_notice: None,
            main_window: window.window_handle(),
            mini: None,
            actual_size: false,
            previous_viewport: None,
            stage_size: Rc::new(Cell::new(Size::default())),
            redraw: false,
        };
        if !paths.is_empty() {
            player.add_paths(paths, true, window, cx);
        }
        cx.on_app_quit(|player, _| {
            player.export_state = None;
            player.save_library();
            player.media = None;
            player.smart = smart_subtitles::SmartSubtitles::default();
            player.torrent = None;
            player.ed2k_download = None;
            player.stopped_torrents.clear();
            async {}
        })
        .detach();
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            let _ = view.update(cx, |player, cx| {
                player.capture_window(window);
                player.save_library();
                player.export_state = None;
                player.close_mini(cx);
                player.close_video_export(cx);
            });
            true
        });
        cx.observe_window_bounds(window, |player, window, _| {
            player.capture_window(window);
            if player.media.is_some() {
                player.redraw = true;
                player.render_wakeup.notify_one();
            }
        })
        .detach();
        let render_wakeup = player.render_wakeup.clone();
        cx.spawn_in(window, async move |view, cx| {
            let mut interval = Duration::from_millis(12);
            loop {
                let _ = render_wakeup
                    .notified()
                    .with_timeout(interval, cx.background_executor())
                    .await;
                let Ok(next) = view.update_in(cx, |player, window, cx| player.tick(window, cx))
                else {
                    break;
                };
                interval = next;
            }
        })
        .detach();
        player
    }

    fn capture_window(&mut self, window: &Window) {
        if let gpui::WindowBounds::Windowed(bounds) = window.window_bounds() {
            self.library.window_size =
                Some((f32::from(bounds.size.width), f32::from(bounds.size.height)));
        }
    }

    fn record_position(&mut self) {
        if !self.track_history || !self.playback.ready {
            return;
        }
        if let Some(source) = &self.source {
            if source.is_photo() {
                self.library.record(source, 0.0, 0.0);
            } else if self
                .media
                .as_ref()
                .is_some_and(|media| media.restart_count > 0)
            {
                let seconds = if self.playback.seekable && !self.playback.ended {
                    self.playback.position
                } else {
                    0.0
                };
                self.library.record(source, seconds, self.playback.duration);
            }
        }
    }

    fn save_library(&mut self) {
        self.record_position();
        self.library.volume = self.volume;
        self.library.muted = self.muted;
        self.library.play_order = self.queue.order;
        self.last_save = Instant::now();
        if self.library != self.saved_library
            && let Some(path) = &self.library_path
        {
            match self.library.save(path) {
                Ok(()) => {
                    self.saved_library = self.library.clone();
                    self.library_error = None;
                }
                Err(error) => self.library_error = Some(format!("无法保存播放记录 · {error}")),
            }
        }
    }

    fn set_play_order(&mut self, order: PlayOrder, cx: &mut Context<Self>) {
        self.queue.order = order;
        self.save_library();
        cx.notify();
    }

    pub(crate) fn add_paths(
        &mut self,
        mut paths: Vec<PathBuf>,
        play_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.iter().all(|path| is_photo(path) && path.is_file()) {
            paths.sort();
        }
        self.save_library();
        let mut first = None;
        for path in paths {
            let mut album_photo = None;
            let files = if path.is_dir() {
                match media_files(&path, false) {
                    Ok(files) if !files.is_empty() => {
                        if files.iter().all(|file| is_photo(file)) {
                            album_photo = std::path::absolute(&path).ok().and_then(|folder| {
                                self.library.album_photo(&folder).map(ToOwned::to_owned)
                            });
                        }
                        files
                    }
                    Ok(_) => {
                        self.error = Some(format!("文件夹中没有媒体 · {}", path.display()));
                        continue;
                    }
                    Err(error) => {
                        self.error = Some(format!("无法读取文件夹 · {error}"));
                        continue;
                    }
                }
            } else {
                vec![path]
            };
            let mut folder_first = None;
            let mut folder_resume = None;
            for path in files {
                match std::path::absolute(&path) {
                    Ok(path) => {
                        let is_album_photo = album_photo.as_ref() == Some(&path);
                        let index = self.queue.add(Source::from_path(path));
                        folder_first.get_or_insert(index);
                        if is_album_photo {
                            folder_resume = Some(index);
                        }
                    }
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            first = first.or(folder_resume.or(folder_first));
        }
        if let Some(index) = first
            && (play_now || !self.has_source() && self.queue.current.is_none())
        {
            self.play_item(index, true, window, cx);
        }
        cx.notify();
    }

    fn play_item(
        &mut self,
        index: usize,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.queue.items[index].clone();
        self.play_source(index, source, resume, window, cx);
    }

    fn play_source(
        &mut self,
        index: usize,
        source: Source,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_library();
        let slide_paused = self.slide.is_some()
            && self.playback.paused
            && !self.playback.ended
            && self.error.is_none();
        let path = match &source {
            Source::File(path) => Some(path.clone()),
            _ => None,
        };
        let start = if resume {
            self.library.resume_position(&source)
        } else {
            0.0
        };
        self.reset_media(window, cx);
        self.queue.current = Some(index);
        self.name = Some(source.label().into());
        self.source = Some(source.clone());
        self.track_history = true;
        if let Some(path) = path.as_ref().filter(|_| source.is_photo()) {
            self.close_mini(cx);
            self.open_slide(path.clone(), slide_paused, window, cx);
            return;
        }
        if let Source::Torrent(input, file) = source {
            self.close_mini(cx);
            self.error = match self.engine.as_ref() {
                Err(error) => Some(error.clone()),
                Ok(_) => match torrent::Worker::start(input, file.map(|file| file.id)) {
                    Ok(worker) => {
                        self.torrent = Some(worker);
                        self.resume_torrent = resume;
                        None
                    }
                    Err(error) => Some(format!("无法启动 BT 下载 · {error}")),
                },
            };
            cx.notify();
            return;
        }
        if let Source::Ed2k(link) = source {
            self.close_mini(cx);
            self.error = match self.engine.as_ref() {
                Err(error) => Some(error.clone()),
                Ok(_) => match ed2k::Download::start(link) {
                    Ok(download) => {
                        self.ed2k_download = Some((download, start));
                        None
                    }
                    Err(error) => Some(error),
                },
            };
            cx.notify();
            return;
        }
        let result = self
            .engine
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|engine| Media::open(engine.clone(), &source, &self.library, start));
        self.error = match result {
            Ok(media) => {
                self.media = Some(media);
                self.path = path;
                None
            }
            Err(error) => {
                self.close_mini(cx);
                Some(error)
            }
        };
        cx.notify();
    }

    fn reset_media(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.media_generation += 1;
        self.media = None;
        self.smart.reset();
        self.stop_torrent();
        if self.torrent_picker.take().is_some() && self.links.is_none() {
            self.focus.focus(window);
        }
        self.ed2k_download = None;
        self.slide = None;
        self.path = None;
        self.source = None;
        self.track_history = false;
        self.replace_frame(None, window);
        self.playback = Playback::default();
        self.reset_timeline(window);
        self.speed_open = false;
        self.subtitles.clear();
        self.audio_tracks.clear();
        self.chapters.clear();
        self.metadata = Metadata::default();
        self.album_art = false;
        self.stage_click = None;
        self.notice = None;
        self.snapshot_notice = None;
        self.leave_actual_size(window, cx);
        self.redraw = false;
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles = online_subtitles::Search::default();
    }

    fn stop_torrent(&mut self) {
        if let Some(mut worker) = self.torrent.take() {
            worker.cancel();
            self.stopped_torrents.push(worker);
        }
    }

    fn poll_torrent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stopped_torrents.retain(|worker| !worker.finished());
        let Some(result) =
            self.torrent
                .as_ref()
                .and_then(|worker| match worker.events.try_recv() {
                    Ok(result) => Some(result),
                    Err(std::sync::mpsc::TryRecvError::Empty) => None,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        Some(Err("BT 会话已中断".into()))
                    }
                })
        else {
            return;
        };
        let result = result.and_then(|event| {
            let stream = match event {
                torrent::Event::ChooseFile(files, select) => {
                    let picker = torrent_picker::FilePicker::new(files, select, cx.focus_handle());
                    if self.links.is_none() {
                        picker.focus.focus(window);
                    }
                    self.torrent_picker = Some(picker);
                    return Ok(None);
                }
                torrent::Event::StreamReady(stream) => stream,
            };
            let Some(Source::Torrent(input, file)) = &self.source else {
                unreachable!("active BT source");
            };
            let resolved =
                Source::Torrent(input.clone(), Some(stream.files[stream.selected].clone()));
            self.name = Some(resolved.label().into());
            if let Some(index) = self.queue.current
                && file.is_none()
            {
                let selected = if matches!(self.queue.items[index], Source::Torrent(_, None)) {
                    self.queue.items.splice(
                        index..=index,
                        stream
                            .files
                            .into_iter()
                            .map(|file| Source::Torrent(input.clone(), Some(file))),
                    );
                    index + stream.selected
                } else {
                    self.queue.add(resolved.clone())
                };
                self.queue.current = Some(selected);
            }
            let start = if self.resume_torrent {
                self.library.resume_position(&resolved)
            } else {
                0.0
            };
            self.source = Some(resolved);
            let engine = self.engine.as_ref().map_err(Clone::clone)?;
            Media::open_torrent(engine.clone(), &stream.url, &self.library, start).map(Some)
        });
        match result {
            Ok(Some(media)) => self.media = Some(media),
            Ok(None) => {}
            Err(error) => {
                self.reset_media(window, cx);
                self.error = Some(error);
            }
        }
        cx.notify();
    }

    fn next_item(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.queue.next(direction, false) {
            self.play_item(index, Some(index) != self.queue.current, window, cx);
        }
    }

    fn poll_ed2k(&mut self, cx: &mut Context<Self>) {
        let Some((download, start)) = &self.ed2k_download else {
            return;
        };
        let result = match download.result.try_recv() {
            Ok(result) => result,
            Err(std::sync::mpsc::TryRecvError::Empty) => return,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err("eD2k 下载等待已中断".into()),
        };
        let result = result.and_then(|path| {
            let engine = self.engine.as_ref().map_err(Clone::clone)?;
            let media = Media::open(
                engine.clone(),
                &Source::File(path.clone()),
                &self.library,
                *start,
            )?;
            Ok((media, path))
        });
        self.ed2k_download = None;
        self.error = match result {
            Ok((media, path)) => {
                self.media = Some(media);
                self.path = Some(path);
                None
            }
            Err(error) => Some(error),
        };
        cx.notify();
    }

    fn pick(&mut self, kind: Picker, window: &Window, cx: &mut Context<Self>) {
        let generation = self.media_generation;
        let folder = matches!(kind, Picker::Folder | Picker::Album);
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: matches!(kind, Picker::Open | Picker::Append),
            prompt: Some(
                match kind {
                    Picker::Open => "打开媒体",
                    Picker::Append => "加入播放列表",
                    Picker::Folder => "导入文件夹",
                    Picker::Album => "打开照片文件夹",
                    Picker::Subtitle => "打开字幕",
                }
                .into(),
            ),
        });
        cx.spawn_in(window, async move |view, cx| {
            if let Ok(Ok(Some(paths))) = selected.await {
                let _ = view.update_in(cx, |player, window, cx| {
                    if kind == Picker::Album {
                        if let Some(path) = paths.first() {
                            player.open_album(path, true, window, cx);
                        }
                    } else if kind != Picker::Subtitle {
                        player.add_paths(paths, kind == Picker::Open, window, cx);
                    } else if player.media_generation == generation
                        && let Some(path) = paths.first()
                    {
                        match path.to_str() {
                            Some(location) => player.add_subtitle(location, "", cx),
                            None => {
                                player.subtitle_failed("字幕文件路径无法转换为 UTF-8".into(), cx)
                            }
                        }
                    }
                });
            }
        })
        .detach();
    }

    fn paste_subtitle(&mut self, cx: &mut Context<Self>) {
        let url = cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .and_then(|text| Url::parse(text.trim()).ok())
            .filter(|url| url.scheme() == "https" && url.has_host());
        let Some(url) = url else {
            self.subtitle_failed("请先复制 HTTPS 字幕链接".into(), cx);
            return;
        };
        let title = url
            .path_segments()
            .and_then(|mut segments| segments.next_back())
            .filter(|name| !name.is_empty())
            .unwrap_or("远程字幕");
        self.add_subtitle(url.as_str(), title, cx);
    }

    fn add_subtitle(&mut self, location: &str, title: &str, cx: &mut Context<Self>) {
        if matches!(self.subtitle_status, SubtitleStatus::Loading) {
            return;
        }
        if let Some(media) = &self.media {
            match media.add_subtitle(location, title) {
                Ok(()) => self.subtitle_status = SubtitleStatus::Loading,
                Err(error) => self.subtitle_failed(error, cx),
            }
            cx.notify();
        }
    }

    fn subtitle_failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.subtitle_status = SubtitleStatus::Failed(error);
        cx.notify();
    }

    fn select_subtitle(&mut self, id: Option<i64>, cx: &mut Context<Self>) {
        if let Some(media) = &self.media {
            match media.select_subtitle(id) {
                Ok(()) => {
                    if self.smart.busy() {
                        self.smart.cancel();
                    }
                    self.subtitles = media.subtitles();
                    cx.notify();
                }
                Err(error) => self.subtitle_failed(error, cx),
            }
        }
    }

    fn rotate(&mut self, offset: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide.is_some() {
            self.rotate_slide(offset, window, cx);
            return;
        }
        if self.playback.video
            && !self.album_art
            && let Some(media) = &mut self.media
        {
            self.error = media.rotate(offset).err();
            self.hover_progress(None, cx);
            cx.notify();
        }
    }

    fn rotation_buttons(&self) -> gpui::Div {
        let ready = self.frame.is_some();
        div()
            .flex()
            .items_center()
            .child(action_button(
                "rotate-left",
                Icon::RotateLeft,
                "左转 90° · Shift+R",
                RotateLeft,
                ready,
            ))
            .child(action_button(
                "rotate-right",
                Icon::RotateRight,
                "右转 90° · R",
                RotateRight,
                ready,
            ))
            .child(action_button(
                "reset-rotation",
                Icon::ResetRotation,
                "恢复方向",
                ResetRotation,
                ready,
            ))
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Duration {
        if self
            .fullscreen_controls_until
            .is_some_and(|until| Instant::now() >= until)
        {
            self.fullscreen_controls_until = None;
            cx.notify();
        }
        if self
            .snapshot_notice
            .as_ref()
            .is_some_and(|(_, expires)| Instant::now() >= *expires)
        {
            self.snapshot_notice = None;
            cx.notify();
        }
        self.poll_export(cx);
        self.poll_torrent(window, cx);
        self.poll_ed2k(cx);
        self.poll_smart_subtitles(cx);
        if self.last_save.elapsed() >= Duration::from_secs(5) {
            let had_error = self.library_error.is_some();
            self.save_library();
            if had_error
                || self.library_error.is_some()
                || self.sidebar_open && self.page == Page::History
            {
                cx.notify();
            }
        }
        if let Some(time) = self.preview_time
            && self.thumbnail.as_ref().is_none_or(|(old, _)| *old != time)
            && let Some(frame) = self
                .previews
                .as_ref()
                .and_then(|decoder| decoder.frame(time))
        {
            let image = render_image((*frame).clone());
            if let Some((_, old)) = self.thumbnail.replace((time, image)) {
                let _ = window.drop_image(old);
            }
            cx.notify();
        }
        if self.preview_time.is_none()
            && let Some((_, old)) = self.thumbnail.take()
        {
            let _ = window.drop_image(old);
        }
        if self.slide.is_some() {
            self.advance_slide(window, cx);
            return Duration::from_millis(60);
        }
        let scrubbing = self.drag == Some(Slider::Progress);
        let Some(media) = self.media.as_mut() else {
            return Duration::from_millis(100);
        };
        let result = (|| {
            media.poll_events(0.0)?;
            let seek_result = media.take_seek_result();
            let seek_pending = self.seek_target.is_some() && seek_result.is_none();
            let mut state = media.playback();
            if seek_pending {
                state.position = self.playback.position;
                state.ended = self.playback.ended;
            }
            let viewport = window.viewport_size();
            let scale = window.scale_factor();
            let (width, height) = if self.actual_size {
                (f64::INFINITY, f64::INFINITY)
            } else if self.mini.is_some() {
                (1920.0, 1080.0)
            } else {
                (
                    f64::from((f32::from(viewport.width) * scale).clamp(1.0, 1920.0)),
                    f64::from((f32::from(viewport.height) * scale).clamp(1.0, 1080.0)),
                )
            };
            let frame = if seek_pending {
                media.skip_pending_frame()?;
                None
            } else {
                let redraw = std::mem::take(&mut self.redraw);
                media.render_frame(width, height, redraw || seek_result.is_some())?
            };
            Ok((state, frame, seek_result))
        })();
        match result {
            Ok((state, frame, seek_result)) => {
                let previous = std::mem::replace(&mut self.playback, state);
                let caption_changed =
                    self.smart.text(previous.position) != self.smart.text(state.position);
                let subtitle_result = media.take_subtitle_result();
                if (!previous.ready && state.ready) || matches!(subtitle_result, Some(Ok(()))) {
                    self.subtitles = media.subtitles();
                }
                if let Some(result) = subtitle_result {
                    self.subtitle_status = match result {
                        Ok(()) => SubtitleStatus::Idle,
                        Err(error) => SubtitleStatus::Failed(format!("无法加载字幕 · {error}")),
                    };
                    cx.notify();
                }
                if !previous.ready && state.ready {
                    media.set_render_wakeup(self.render_wakeup.clone());
                    self.chapters = media.chapters();
                    self.audio_tracks = media.audio_tracks();
                    self.metadata = media.metadata();
                    self.album_art = media.audio_only();
                    if self.album_art || !media.has_video_track() {
                        self.close_mini(cx);
                    }
                    self.save_library();
                }
                if let Some(result) = seek_result {
                    self.seek_target = None;
                    if let Err(error) = result {
                        self.error = Some(error);
                    }
                    self.request_preview();
                    cx.notify();
                }
                if !previous.ended && state.ended && !scrubbing && self.seek_target.is_none() {
                    self.save_library();
                    if let Some(index) = self.queue.next(1, true) {
                        let repeat = self.queue.current == Some(index);
                        if repeat && state.seekable {
                            self.toggle(window, cx);
                        } else {
                            self.play_item(index, !repeat, window, cx);
                        }
                        return Duration::from_millis(12);
                    }
                }
                let has_frame = frame.is_some();
                if let Some(frame) = frame {
                    self.replace_frame(Some(render_image(frame)), window);
                }
                if has_frame
                    || caption_changed
                    || previous.ready != state.ready
                    || previous.paused != state.paused
                    || previous.ended != state.ended
                    || previous.video != state.video
                    || previous.buffering != state.buffering
                    || previous.seekable != state.seekable
                    || previous.duration != state.duration
                    || (previous.position * 4.0) as u64 != (state.position * 4.0) as u64
                {
                    cx.notify();
                }
                if self.redraw || !state.ready || self.seek_target.is_some() {
                    return Duration::from_millis(12);
                }
                if state.video && !state.paused && !state.ended {
                    return Duration::from_millis(33);
                }
            }
            Err(error) => {
                self.save_library();
                self.reset_media(window, cx);
                self.close_mini(cx);
                self.error = Some(error);
                cx.notify();
            }
        }
        Duration::from_millis(60)
    }

    fn replace_frame(&mut self, frame: Option<Arc<RenderImage>>, window: &mut Window) {
        if let Some(previous) = std::mem::replace(&mut self.frame, frame) {
            let _ = window.drop_image(previous);
        }
    }

    fn control(
        &mut self,
        cx: &mut Context<Self>,
        apply: impl FnOnce(&Media) -> Result<(), String>,
    ) -> bool {
        if let Some(media) = &self.media
            && let Err(error) = apply(media)
        {
            self.error = Some(error);
            cx.notify();
            return false;
        }
        if self.media.is_some() {
            self.error = None;
        }
        cx.notify();
        true
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide.is_some() {
            self.toggle_slide(window, cx);
            return;
        }
        let playback = self.playback;
        if playback.ready {
            let replay = playback.ended && self.seek_target.is_none();
            let paused = !playback.paused && !replay;
            if self.control(cx, |media| media.set_paused(paused)) {
                self.playback.paused = paused;
                self.render_wakeup.notify_one();
                if replay {
                    self.seek(0.0, cx);
                }
            }
        } else if self.media.is_none()
            && let Some(index) = self.queue.current.or_else(|| self.queue.next(1, false))
        {
            self.play_item(index, true, window, cx);
        }
    }

    fn seek(&mut self, position: f64, cx: &mut Context<Self>) {
        if self.playback.seekable
            && self.playback.duration > 0.0
            && let Some(media) = &mut self.media
        {
            let position = position.clamp(0.0, self.playback.duration);
            match media.commit_seek(position) {
                Ok(()) => {
                    self.seek_target = Some(position);
                    self.error = None;
                    self.smart_seek();
                    self.request_preview();
                    self.render_wakeup.notify_one();
                }
                Err(error) => {
                    self.seek_target = None;
                    self.error = Some(error);
                }
            }
            cx.notify();
        }
    }

    fn timeline_position(&self) -> f64 {
        self.seek_preview
            .or(self.seek_target)
            .unwrap_or(self.playback.position)
    }

    fn change_volume(&mut self, volume: f64, cx: &mut Context<Self>) {
        if self.slide.is_some() || self.muted {
            return;
        }
        let volume = volume.clamp(0.0, 100.0).round();
        if self.volume != volume && self.control(cx, |media| media.set_volume(volume)) {
            self.volume = volume;
        }
    }

    fn displayed_volume(&self) -> f64 {
        if self.muted { 0.0 } else { self.volume }
    }

    fn mute(&mut self, cx: &mut Context<Self>) {
        if self.slide.is_some() {
            return;
        }
        let muted = !self.muted;
        if self.control(cx, |media| media.set_muted(muted)) {
            self.muted = muted;
        }
    }

    fn change_speed(&mut self, speed: usize, cx: &mut Context<Self>) {
        let speed = SPEEDS[speed];
        if self.library.speed != speed && self.control(cx, |media| media.set_speed(speed)) {
            self.library.speed = speed;
        }
    }

    fn speed_index(&self) -> usize {
        SPEEDS
            .iter()
            .position(|&speed| speed == self.library.speed)
            .expect("playback speed preset")
    }

    fn subtitle_panel(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let pending = matches!(self.subtitle_status, SubtitleStatus::Loading)
            || self.smart.busy()
            || self.online_subtitles.busy();
        let status = match &self.subtitle_status {
            SubtitleStatus::Idle => None,
            SubtitleStatus::Loading => Some(("正在加载字幕", MUTED)),
            SubtitleStatus::Failed(error) => Some((error.as_str(), 0xffbc9a)),
        };
        let choices = std::iter::once((
            None,
            "关闭字幕".to_owned(),
            !self.smart.busy() && !self.subtitles.iter().any(|track| track.selected),
        ))
        .chain(
            self.subtitles
                .iter()
                .map(|track| (Some(track.id), track.label.clone(), track.selected)),
        );
        div()
            .rounded_lg()
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(BORDER))
            .p_2()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .child(
                        icon_button("add-subtitle", Icon::Folder, "打开字幕文件", !pending).when(
                            !pending,
                            |this| {
                                this.on_click(cx.listener(|player, _, window, cx| {
                                    player.pick(Picker::Subtitle, window, cx)
                                }))
                            },
                        ),
                    )
                    .child(
                        icon_button(
                            "paste-subtitle",
                            Icon::Link,
                            "粘贴 HTTPS 字幕链接",
                            !pending,
                        )
                        .when(!pending, |this| {
                            this.on_click(cx.listener(|player, _, _, cx| player.paste_subtitle(cx)))
                        }),
                    )
                    .when(self.playback.video && !self.album_art, |this| {
                        this.child(self.search_subtitle_button(!pending, cx))
                    }),
            )
            .child(self.smart_buttons(cx))
            .child(self.online_subtitle_results(!pending, cx))
            .child(
                div()
                    .id("subtitle-tracks")
                    .max_h(px(104.0))
                    .overflow_y_scroll()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(choices.enumerate().map(|(index, (id, label, selected))| {
                        let button = if id.is_none() {
                            icon_button(
                                ("subtitle-track", index),
                                Icon::SubtitlesOff,
                                label,
                                if pending {
                                    ButtonState::Disabled
                                } else {
                                    ButtonState::selected(selected)
                                },
                            )
                        } else {
                            button(
                                ("subtitle-track", index),
                                if pending {
                                    ButtonState::Disabled
                                } else {
                                    ButtonState::selected(selected)
                                },
                            )
                            .child(label)
                        };
                        button
                            .max_w_full()
                            .overflow_hidden()
                            .when(!pending, |this| {
                                this.on_click(cx.listener(move |player, _, _, cx| {
                                    player.select_subtitle(id, cx)
                                }))
                            })
                    })),
            )
            .when_some(status, |this, (text, color)| {
                this.child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(rgb(color))
                        .child(text.to_owned()),
                )
            })
    }

    fn reset_timeline(&mut self, window: &mut Window) {
        self.drag = None;
        self.seek_target = None;
        self.seek_preview = None;
        self.hover = None;
        self.preview_time = None;
        self.previews = None;
        if let Some((_, frame)) = self.thumbnail.take() {
            let _ = window.drop_image(frame);
        }
    }

    fn hover_progress(&mut self, target: Option<(f64, Pixels)>, cx: &mut Context<Self>) {
        if self.hover == target {
            return;
        }
        self.hover = target;
        self.request_preview();
        cx.notify();
    }

    fn request_preview(&mut self) {
        let time = if self.seek_target.is_none()
            && self.playback.video
            && !self.album_art
            && let Some((seconds, _)) = self.hover
            && let (Some(media), Some(path), Ok(engine)) = (&self.media, &self.path, &self.engine)
        {
            self.previews.get_or_insert_with(|| {
                PreviewDecoder::start(engine.clone(), path.clone(), self.render_wakeup.clone())
            });
            Some(PreviewTime {
                seconds: (seconds * 2.0).round() / 2.0,
                rotation: media.rotation_offset(),
            })
        } else {
            None
        };
        if self.preview_time != time
            && let Some(decoder) = &self.previews
        {
            decoder.request(time);
            self.preview_time = time;
            self.render_wakeup.notify_one();
        }
    }

    fn thumbnail(&self) -> Option<&Arc<RenderImage>> {
        let (time, frame) = self.thumbnail.as_ref()?;
        (self.preview_time == Some(*time)).then_some(frame)
    }

    fn scrub_frame(&self) -> Option<&Arc<RenderImage>> {
        (self.drag == Some(Slider::Progress))
            .then(|| self.thumbnail.as_ref().map(|(_, frame)| frame))
            .flatten()
    }

    fn slide(&mut self, slider: Slider, value: f64, cx: &mut Context<Self>) {
        match slider {
            Slider::Progress => {
                let position = value * self.playback.duration;
                if self.seek_preview.replace(position) != Some(position) {
                    cx.notify();
                }
            }
            Slider::Volume => self.change_volume(value * 100.0, cx),
            Slider::Speed => {
                let index = (value * (SPEEDS.len() - 1) as f64).round() as usize;
                self.change_speed(index, cx);
            }
        }
    }

    fn finish_slide(&mut self, cx: &mut Context<Self>) {
        if self.drag.take() == Some(Slider::Progress)
            && let Some(position) = self.seek_preview.take()
        {
            self.seek(position, cx);
        }
    }

    fn slider(&self, slider: Slider, cx: &mut Context<Self>) -> gpui::Div {
        let duration = self.playback.duration;
        let vertical = slider == Slider::Speed;
        let enabled = slider != Slider::Progress || self.playback.seekable && duration > 0.0;
        let value = match slider {
            Slider::Progress if enabled => self.timeline_position() / duration,
            Slider::Progress => 0.0,
            Slider::Volume => self.displayed_volume() / 100.0,
            Slider::Speed => self.speed_index() as f64 / (SPEEDS.len() - 1) as f64,
        };
        let interactive = enabled && (slider != Slider::Volume || !self.muted);
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measured = bounds.clone();
        let motion_bounds = bounds.clone();
        let release_bounds = bounds.clone();
        let moved = cx.listener(move |player, event: &MouseMoveEvent, _, cx| {
            let bounds = motion_bounds.get();
            let value = fraction(bounds, event.position, vertical);
            if player.drag == Some(slider) {
                if event.dragging() {
                    player.slide(slider, value, cx);
                } else {
                    player.finish_slide(cx);
                }
            }
            if slider == Slider::Progress {
                let target = (bounds.contains(&event.position) || player.drag == Some(slider))
                    .then(|| hover_at(bounds, value, duration));
                player.hover_progress(target, cx);
            }
        });
        let released = cx.listener(move |player, event: &MouseUpEvent, _, cx| {
            if event.button == MouseButton::Left && player.drag == Some(slider) {
                let bounds = release_bounds.get();
                let value = fraction(bounds, event.position, vertical);
                player.slide(slider, value, cx);
                player.finish_slide(cx);
                if slider == Slider::Progress {
                    let target = bounds
                        .contains(&event.position)
                        .then(|| hover_at(bounds, value, duration));
                    player.hover_progress(target, cx);
                }
            }
        });
        let exited = cx.listener(move |player, event: &MouseExitEvent, _, cx| {
            if event.pressed_button != Some(MouseButton::Left) && player.drag == Some(slider) {
                player.finish_slide(cx);
            }
            if slider == Slider::Progress && player.drag != Some(slider) {
                player.hover_progress(None, cx);
            }
        });
        div()
            .relative()
            .h(px(if vertical { 100.0 } else { 24.0 }))
            .child(
                canvas(
                    move |bounds, _, _| measured.set(bounds),
                    move |bounds, _, window, _| {
                        let center = bounds.center();
                        let length = if vertical {
                            bounds.size.height
                        } else {
                            bounds.size.width
                        };
                        let filled = length * value.clamp(0.0, 1.0) as f32;
                        let rail_bounds = |length| {
                            if vertical {
                                Bounds::new(
                                    point(center.x - px(2.0), bounds.bottom() - length),
                                    size(px(4.0), length),
                                )
                            } else {
                                Bounds::new(
                                    point(bounds.left(), center.y - px(2.0)),
                                    size(length, px(4.0)),
                                )
                            }
                        };
                        let mut rail = fill(rail_bounds(length), rgb(0x343335));
                        rail.corner_radii = px(2.0).into();
                        window.paint_quad(rail);
                        if enabled {
                            if filled > px(0.0) {
                                let mut fill = fill(rail_bounds(filled), rgb(ACCENT));
                                fill.corner_radii = px(2.0).into();
                                window.paint_quad(fill);
                            }
                            let thumb_center = if vertical {
                                point(center.x, bounds.bottom() - filled)
                            } else {
                                point(bounds.left() + filled, center.y)
                            };
                            let mut thumb = fill(
                                Bounds::centered_at(thumb_center, size(px(10.0), px(10.0))),
                                rgb(ACCENT),
                            );
                            thumb.corner_radii = px(5.0).into();
                            window.paint_quad(thumb);
                            window.on_mouse_event(
                                move |event: &MouseMoveEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        moved(event, window, cx);
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &MouseUpEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        released(event, window, cx);
                                    }
                                },
                            );
                            window.on_mouse_event(
                                move |event: &MouseExitEvent, phase, window, cx| {
                                    if phase == DispatchPhase::Capture {
                                        exited(event, window, cx);
                                    }
                                },
                            );
                        }
                    },
                )
                .absolute()
                .size_full(),
            )
            .when(slider == Slider::Volume && interactive, |this| {
                this.on_scroll_wheel(cx.listener(
                    |player, event: &gpui::ScrollWheelEvent, _, cx| {
                        let dy = f32::from(event.delta.pixel_delta(px(1.0)).y);
                        if dy != 0.0 {
                            player.change_volume(player.volume + f64::from(dy.signum()) * 5.0, cx);
                            cx.stop_propagation();
                        }
                    },
                ))
            })
            .when(interactive, |this| {
                this.cursor_pointer().on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |player, event: &MouseDownEvent, _, cx| {
                        let bounds = bounds.get();
                        let value = fraction(bounds, event.position, vertical);
                        player.drag = Some(slider);
                        if slider == Slider::Progress {
                            player.hover_progress(Some(hover_at(bounds, value, duration)), cx);
                        }
                        player.slide(slider, value, cx);
                    }),
                )
            })
    }

    fn speed_control(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let speed = self.library.speed;
        let control = div()
            .id("speed-control")
            .absolute()
            .bottom_0()
            .left_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .on_scroll_wheel(
                cx.listener(|player, event: &gpui::ScrollWheelEvent, _, cx| {
                    let dy = event.delta.pixel_delta(px(1.0)).y;
                    let index = player.speed_index();
                    if dy > px(0.0) {
                        player.change_speed((index + 1).min(SPEEDS.len() - 1), cx);
                    } else if dy < px(0.0) {
                        player.change_speed(index.saturating_sub(1), cx);
                    } else {
                        return;
                    }
                    cx.stop_propagation();
                }),
            )
            .when(self.speed_open, |this| {
                this.occlude()
                    .on_mouse_down_out(cx.listener(|player, _, _, cx| {
                        player.speed_open = false;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2()
                            .py_2()
                            .rounded_md()
                            .border_1()
                            .border_color(rgb(BORDER))
                            .bg(rgb(SURFACE))
                            .text_xs()
                            .text_color(rgb(MUTED))
                            .child("2×")
                            .child(self.slider(Slider::Speed, cx).w(px(28.0)))
                            .child("0.5×"),
                    )
            })
            .child(
                div()
                    .id("speed")
                    .w_full()
                    .h(px(36.0))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(if self.speed_open || speed != 1.0 {
                        ACCENT
                    } else {
                        TEXT
                    }))
                    .child(format!("{speed}×"))
                    .when(!self.speed_open, |this| {
                        this.tooltip(|_, cx| {
                            cx.new(|_| Tooltip("播放倍速 · 滚轮调节".into())).into()
                        })
                    })
                    .on_click(cx.listener(|player, _, _, cx| {
                        player.speed_open = !player.speed_open;
                        cx.notify();
                    })),
            );
        div()
            .relative()
            .w(px(50.0))
            .h(px(36.0))
            .flex_none()
            .child(if self.speed_open {
                deferred(control).into_any_element()
            } else {
                control.into_any_element()
            })
    }

    fn timeline(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.slider(Slider::Progress, cx)
            .flex_1()
            .min_w_0()
            .when_some(self.hover, |this, (seconds, left)| {
                this.child(
                    div()
                        .absolute()
                        .bottom(px(30.0))
                        .left(left)
                        .w(px(PREVIEW_WIDTH))
                        .rounded_lg()
                        .overflow_hidden()
                        .border_1()
                        .border_color(rgb(BORDER))
                        .bg(rgb(SURFACE))
                        .when(self.previews.is_some(), |this| {
                            this.child(div().relative().h(px(106.0)).bg(rgb(STAGE)).when_some(
                                self.thumbnail(),
                                |this, frame| {
                                    this.child(
                                        img(frame.clone())
                                            .absolute()
                                            .inset_0()
                                            .size_full()
                                            .object_fit(ObjectFit::Contain),
                                    )
                                },
                            ))
                        })
                        .child(
                            div()
                                .py_1()
                                .text_center()
                                .text_color(rgb(TEXT))
                                .child(clock(seconds)),
                        ),
                )
            })
    }

    fn controls(&self, fullscreen: bool, compact: bool, cx: &mut Context<Self>) -> gpui::Div {
        let position = self.timeline_position();
        let slider_width = px(if compact { 64.0 } else { 80.0 });
        let (play_icon, play_label) = if self.playback.ended {
            (Icon::Replay, "重播 · 空格")
        } else if self.playback.ready && !self.playback.paused {
            (Icon::Pause, "暂停 · 空格")
        } else {
            (Icon::Play, "播放 · 空格")
        };
        let photo = self.slide.is_some();
        let play_enabled = self.playback.ready
            || self.error.is_some() && photo
            || !self.has_source() && !self.queue.items.is_empty();
        let (repeat_icon, repeat_label, repeat_active, next_order) = match self.queue.order {
            PlayOrder::RepeatAll => (Icon::Repeat, "列表循环", true, PlayOrder::RepeatOne),
            PlayOrder::RepeatOne => (Icon::RepeatOne, "单项循环", true, PlayOrder::InOrder),
            _ => (Icon::Repeat, "关闭循环", false, PlayOrder::RepeatAll),
        };
        let sources = div()
            .flex()
            .items_center()
            .gap_1()
            .child(action_button("open", Icon::Folder, OPEN_HINT, Open, true))
            .child(action_button(
                "open-url",
                Icon::Link,
                LINK_HINT,
                OpenLink,
                true,
            ))
            .child(
                icon_button(
                    "repeat",
                    repeat_icon,
                    repeat_label,
                    ButtonState::selected(repeat_active),
                )
                .on_click(cx.listener(move |player, _, _, cx| {
                    player.set_play_order(next_order, cx);
                })),
            )
            .when(photo, |this| this.child(self.rotation_buttons()))
            .when(!photo, |this| this.child(self.speed_control(cx)));
        let playback = div()
            .flex()
            .items_center()
            .gap_2()
            .child(action_button(
                "previous",
                Icon::Previous,
                if photo {
                    "上一张 · ←"
                } else {
                    "上一项 · Page Up"
                },
                Previous,
                self.queue.current.is_some_and(|index| index > 0)
                    || self.queue.order.wraps() && !self.queue.items.is_empty(),
            ))
            .when(!photo, |this| {
                this.child(action_button(
                    "back",
                    Icon::Back,
                    "后退 5 秒 · ←",
                    Back,
                    self.playback.duration > 0.0,
                ))
            })
            .child(
                action_button(
                    "play",
                    play_icon,
                    play_label,
                    Toggle,
                    ButtonState::primary(play_enabled),
                )
                .w(px(56.0))
                .h(px(42.0))
                .rounded_full(),
            )
            .child(action_button(
                "stop",
                Icon::Stop,
                "停止 · X",
                Stop,
                self.has_source(),
            ))
            .when(!photo, |this| {
                this.child(action_button(
                    "forward",
                    Icon::Forward,
                    "前进 5 秒 · →",
                    Forward,
                    self.playback.duration > 0.0,
                ))
            })
            .child(action_button(
                "next",
                Icon::Next,
                if photo {
                    "下一张 · →"
                } else {
                    "下一项 · Page Down"
                },
                Next,
                self.queue.current.is_none_or(|index| {
                    index + 1 < self.queue.items.len() || self.queue.order.wraps()
                }) && !self.queue.items.is_empty(),
            ));
        let display = div()
            .flex()
            .items_center()
            .gap_2()
            .when(photo, |this| this.child(self.slide_controls(cx)))
            .when(!photo, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(action_button(
                            "mute",
                            if self.muted {
                                Icon::Muted
                            } else {
                                Icon::Volume
                            },
                            if self.muted {
                                "取消静音 · M"
                            } else {
                                "静音 · M"
                            },
                            Mute,
                            ButtonState::selected(self.muted),
                        ))
                        .child(self.slider(Slider::Volume, cx).w(slider_width))
                        .child(
                            div()
                                .w(px(38.0))
                                .text_right()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(format!("{}%", self.displayed_volume() as u32)),
                        ),
                )
            })
            .child(action_button(
                "fullscreen",
                if fullscreen {
                    Icon::ExitFullscreen
                } else {
                    Icon::Fullscreen
                },
                if fullscreen {
                    "退出全屏 · Esc"
                } else {
                    "全屏 · F"
                },
                Fullscreen,
                ButtonState::selected(fullscreen),
            ));
        let buttons = if compact {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().flex().justify_center().child(playback))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(sources)
                        .child(display),
                )
        } else {
            div()
                .flex()
                .items_center()
                .gap_4()
                .child(div().flex().flex_1().child(sources))
                .child(playback)
                .child(div().flex().flex_1().justify_end().child(display))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_3()
            .px(if compact { px(14.0) } else { px(24.0) })
            .pt_3()
            .pb_4()
            .border_t_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .when(!photo, |this| {
                this.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(div().flex_none().min_w(px(58.0)).child(clock(position)))
                        .child(self.timeline(cx))
                        .child(
                            div()
                                .flex_none()
                                .min_w(px(58.0))
                                .text_right()
                                .child(clock(self.playback.duration)),
                        ),
                )
            })
            .child(buttons)
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fullscreen = window.is_fullscreen();
        let export_available = self.can_export_video();
        #[cfg(not(target_os = "macos"))]
        let pointer_inside = window.is_window_hovered();
        #[cfg(target_os = "macos")]
        let pointer_inside = self.pointer_inside;
        let fullscreen_controls = self.fullscreen_controls_until.is_some()
            || self.drag.is_some()
            || self.playback.ready && (self.playback.paused || self.playback.ended);
        let toolbar_visible = if fullscreen {
            fullscreen_controls
        } else {
            pointer_inside
        };
        let sidebar_toggle_visible = pointer_inside && (!fullscreen || fullscreen_controls);
        let label = self.name.clone().unwrap_or_default();
        let audio = self.playback.ready && (!self.playback.video || self.album_art);
        let title = self
            .metadata
            .title
            .clone()
            .unwrap_or_else(|| label.to_string());
        let audio_detail = [
            self.metadata.artist.as_deref(),
            self.metadata.album.as_deref(),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
        let stage = div()
            .id("video")
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(STAGE));
        let preview = self.scrub_frame();
        let stage = if audio {
            stage
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap_3()
                .p_4()
                .when_some(self.frame.clone(), |this, frame| {
                    this.child(
                        img(frame)
                            .size(px(148.0))
                            .max_h_full()
                            .object_fit(ObjectFit::Contain),
                    )
                })
                .when(self.frame.is_none(), |this| {
                    this.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(56.0))
                            .rounded_full()
                            .bg(rgb(SELECTED))
                            .child(Icon::Audio.element(ACCENT)),
                    )
                })
                .child(
                    div()
                        .max_w_full()
                        .truncate()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .when(!audio_detail.is_empty(), |this| {
                    this.child(
                        div()
                            .max_w_full()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(audio_detail),
                    )
                })
        } else if let Some(frame) = preview.or(self.frame.as_ref()) {
            let image = video_image(
                frame.clone(),
                if self.slide.is_some() {
                    AspectRatio::Original
                } else {
                    self.library.aspect_ratio
                },
                self.actual_size && preview.is_none(),
            );
            stage.child(if self.actual_size && !fullscreen && toolbar_visible {
                div()
                    .absolute()
                    .inset_0()
                    .top(px(TOOLBAR_HEIGHT))
                    .child(image)
                    .into_any_element()
            } else {
                image
            })
        } else if self.error.is_none()
            && self
                .slide
                .as_ref()
                .is_some_and(|slide| slide.loading_notice_at.is_some())
        {
            stage
        } else {
            let (symbol, heading, detail) = if let Some(error) = &self.error {
                ("!", "无法播放", error.clone())
            } else if self.queue.current.is_some() && !self.has_source() {
                ("", "播放已停止", label.to_string())
            } else if self.torrent.is_some() {
                let status = if self.media.is_some() {
                    "正在缓冲 BT 分片"
                } else {
                    "正在获取 BT 文件列表"
                };
                ("▶", status, label.to_string())
            } else if self.ed2k_download.is_some() {
                ("▶", "等待 aMule 下载完成", label.to_string())
            } else if self.has_source() {
                ("▶", "正在载入", label.to_string())
            } else {
                ("", "打开媒体", "将音视频、照片或文件夹拖到这里".into())
            };
            stage
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap_3()
                .p_6()
                .when(symbol.is_empty(), |this| {
                    this.child(
                        action_button("open-stage", Icon::Folder, OPEN_HINT, Open, true)
                            .size(px(64.0))
                            .rounded_full()
                            .bg(rgb(SELECTED))
                            .border_1()
                            .border_color(rgb(0x634a36)),
                    )
                })
                .when(!symbol.is_empty(), |this| {
                    this.child(div().text_xl().text_color(rgb(ACCENT)).child(symbol))
                })
                .child(
                    div()
                        .text_xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(heading),
                )
                .child(
                    div()
                        .max_w(px(490.0))
                        .text_center()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .child(detail),
                )
                .when(self.error.is_some(), |this| {
                    this.child(
                        button("open-other-file", ButtonState::Primary)
                            .px_4()
                            .child("打开其他文件")
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(Open), cx)),
                    )
                })
        };
        let stage = stage
            .when_some(self.smart_caption(), |this, text| {
                this.child(smart_subtitles::caption(text, false))
            })
            .when(audio || preview.is_some() || self.frame.is_some(), |this| {
                this.child(
                    div()
                        .id("toggle-playback")
                        .absolute()
                        .inset_0()
                        .when(toolbar_visible, |this| this.top(px(TOOLBAR_HEIGHT)))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|player, event: &MouseDownEvent, _, _| {
                                if event.click_count == 2 {
                                    player.stage_click = None;
                                }
                            }),
                        )
                        .on_click(cx.listener(|player, click: &gpui::ClickEvent, window, cx| {
                            match click.click_count() {
                                1 => {
                                    let delay = tools::double_click_interval();
                                    player.stage_click =
                                        Some(cx.spawn_in(window, async move |view, cx| {
                                            cx.background_executor().timer(delay).await;
                                            let _ = view.update_in(cx, |player, window, cx| {
                                                player.toggle(window, cx)
                                            });
                                        }));
                                }
                                2 if !window.is_fullscreen() => tools::toggle_maximized(window),
                                _ => {}
                            }
                        })),
                )
            })
            .when(toolbar_visible, |this| {
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .flex()
                        .items_center()
                        .h(px(TOOLBAR_HEIGHT))
                        .px_3()
                        .bg(rgb(SURFACE))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .flex()
                                .items_center()
                                .pr_3()
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .text_color(rgb(MUTED))
                                        .child(label),
                                )
                                .when(!fullscreen, |this| {
                                    #[cfg(target_os = "windows")]
                                    let this = this.on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|player, event: &MouseDownEvent, _, _| {
                                            player.toolbar_drag = Some(event.position);
                                        }),
                                    );
                                    #[cfg(target_os = "macos")]
                                    let this =
                                        this.on_mouse_down(MouseButton::Left, |_, window, _| {
                                            tools::start_window_drag(window);
                                        });
                                    this
                                }),
                        )
                        .child(self.top_toolbar(export_available)),
                )
            })
            .when(sidebar_toggle_visible, |this| {
                let (icon, label) = if self.sidebar_open {
                    (Icon::Right, "收起侧边栏 · P")
                } else {
                    (Icon::Left, "展开侧边栏 · P")
                };
                this.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .child(
                            action_button("side-panel", icon, label, ShowSidebar, true)
                                .w(px(24.0))
                                .h(px(56.0))
                                .px_0()
                                .rounded_none()
                                .rounded_l_md()
                                .bg(rgb(SURFACE))
                                .occlude(),
                        ),
                )
            });
        let player = div()
            .id("player")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(SURFACE))
            .text_color(rgb(TEXT))
            .on_drop(cx.listener(|player, files: &ExternalPaths, window, cx| {
                player.add_paths(files.paths().to_vec(), true, window, cx);
            }))
            .on_action(
                cx.listener(|player, _: &Open, window, cx| player.pick(Picker::Open, window, cx)),
            )
            .on_action(
                cx.listener(|player, _: &OpenLink, window, cx| player.open_links(window, cx)),
            )
            .on_action(cx.listener(|player, _: &OpenAlbum, window, cx| {
                player.pick(Picker::Album, window, cx)
            }))
            .on_action(cx.listener(|player, _: &ShowSidebar, _, cx| {
                player.sidebar_open = !player.sidebar_open;
                cx.notify();
            }))
            .on_action(
                cx.listener(|player, _: &Previous, window, cx| player.next_item(-1, window, cx)),
            )
            .on_action(cx.listener(|player, _: &Next, window, cx| player.next_item(1, window, cx)))
            .on_action(cx.listener(|player, _: &Stop, window, cx| {
                if player.has_source() {
                    player.save_library();
                    player.reset_media(window, cx);
                    player.close_mini(cx);
                    player.error = None;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|player, _: &ToggleTopmost, window, cx| {
                match tools::set_topmost(window, !player.topmost) {
                    Ok(()) => player.topmost = !player.topmost,
                    Err(error) => player.notice = Some(format!("无法切换窗口置顶 · {error}")),
                }
                cx.notify();
            }))
            .on_action(cx.listener(|player, _: &Snapshot, window, cx| player.snapshot(window, cx)))
            .on_action(
                cx.listener(|player, _: &ExtractAudio, window, cx| player.export_audio(window, cx)),
            )
            .on_action(cx.listener(|player, _: &ExportVideo, window, cx| {
                player.open_video_export(window, cx)
            }))
            .on_action(cx.listener(|player, _: &ActualSize, window, cx| {
                player.toggle_actual_size(window, cx);
            }))
            .on_action(cx.listener(|player, _: &PictureInPicture, window, cx| {
                player.picture_in_picture(window, cx)
            }))
            .on_action(
                cx.listener(|player, _: &PreviousChapter, _, cx| player.step_chapter(-1, cx)),
            )
            .on_action(cx.listener(|player, _: &NextChapter, _, cx| player.step_chapter(1, cx)))
            .on_action(cx.listener(|player, _: &RotateLeft, window, cx| {
                player.rotate(Some(-90), window, cx)
            }))
            .on_action(cx.listener(|player, _: &RotateRight, window, cx| {
                player.rotate(Some(90), window, cx)
            }))
            .on_action(
                cx.listener(|player, _: &ResetRotation, window, cx| {
                    player.rotate(None, window, cx)
                }),
            )
            .on_action(cx.listener(|player, _: &ShowSubtitles, _, cx| {
                if player.playback.ready && player.slide.is_none() {
                    player.subtitles_open = !player.subtitles_open;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|player, _: &Toggle, window, cx| player.toggle(window, cx)))
            .on_action(cx.listener(|player, _: &Back, window, cx| {
                if player.slide.is_some() {
                    player.next_item(-1, window, cx)
                } else {
                    player.seek(player.timeline_position() - 5.0, cx)
                }
            }))
            .on_action(cx.listener(|player, _: &Forward, window, cx| {
                if player.slide.is_some() {
                    player.next_item(1, window, cx)
                } else {
                    player.seek(player.timeline_position() + 5.0, cx)
                }
            }))
            .on_action(cx.listener(|player, _: &VolumeUp, _, cx| {
                player.change_volume(player.volume + 5.0, cx)
            }))
            .on_action(cx.listener(|player, _: &VolumeDown, _, cx| {
                player.change_volume(player.volume - 5.0, cx)
            }))
            .on_action(cx.listener(|player, _: &Mute, _, cx| player.mute(cx)))
            .on_action(cx.listener(|player, _: &Fullscreen, window, _| {
                player.fullscreen_controls_until = None;
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|player, _: &LeaveFullscreen, window, cx| {
                if player.speed_open {
                    player.speed_open = false;
                    cx.notify();
                } else if window.is_fullscreen() {
                    player.fullscreen_controls_until = None;
                    window.toggle_fullscreen();
                }
            }))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .when(
                        self.subtitles_open && self.playback.ready && self.slide.is_none(),
                        |this| this.child(self.subtitle_panel(cx)),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(stage)
                            .on_children_prepainted({
                                let stage_size = self.stage_size.clone();
                                move |children, _, _| stage_size.set(children[0].size)
                            })
                            .when(self.sidebar_open, |this| this.child(self.sidebar(cx))),
                    ),
            )
            .when_some(self.export_progress(cx), |this, progress| {
                this.child(progress)
            })
            .when_some(
                self.notice
                    .as_deref()
                    .or_else(|| self.snapshot_notice.as_ref().map(|(text, _)| text.as_str()))
                    .or_else(|| {
                        (self.frame.is_some() || audio)
                            .then_some(self.error.as_deref())
                            .flatten()
                    })
                    .or_else(|| {
                        (self.torrent.is_some() && self.playback.buffering)
                            .then_some("正在缓冲 BT 分片")
                    }),
                |this, message| {
                    this.child(
                        div()
                            .px_5()
                            .py_1()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(message.to_owned()),
                    )
                },
            )
            .when(!fullscreen || fullscreen_controls, |this| {
                let controls =
                    self.controls(fullscreen, window.viewport_size().width < px(850.0), cx);
                this.child(if fullscreen {
                    controls.absolute().bottom_0().left_0().right_0().occlude()
                } else {
                    controls
                })
            })
            .when(fullscreen, |this| {
                let moved = cx.listener(|player, _: &MouseMoveEvent, _, cx| {
                    let until = Instant::now() + Duration::from_secs(2);
                    if player.fullscreen_controls_until.replace(until).is_none() {
                        cx.notify();
                    }
                });
                this.child(
                    canvas(
                        |_, _, _| (),
                        move |_, _, window, _| {
                            window.on_mouse_event(move |event, phase, window, cx| {
                                if phase == DispatchPhase::Capture {
                                    moved(event, window, cx);
                                }
                            });
                        },
                    )
                    .absolute(),
                )
            });
        let root = div().relative().size_full().child(player);
        #[cfg(target_os = "windows")]
        let root = root
            .on_mouse_move(cx.listener(|player, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) {
                    player.toolbar_drag = None;
                } else if let Some(origin) = player.toolbar_drag
                    && ((event.position.x - origin.x).abs() >= px(5.0)
                        || (event.position.y - origin.y).abs() >= px(5.0))
                {
                    player.toolbar_drag = None;
                    if window.is_maximized() {
                        tools::restore_for_drag(
                            window,
                            origin.x / window.viewport_size().width,
                            cx,
                        );
                    } else {
                        tools::start_window_drag(window);
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|player, _: &MouseUpEvent, _, _| player.toolbar_drag = None),
            );
        #[cfg(target_os = "macos")]
        let root = root.child(track_pointer(cx, |player| &mut player.pointer_inside));
        if let Some(input) = &self.links {
            root.child(self.link_panel(input, cx))
        } else {
            root.when_some(self.torrent_picker.as_ref(), |this, picker| {
                this.child(self.torrent_file_panel(picker, cx))
            })
        }
    }
}

#[cfg(target_os = "macos")]
fn track_pointer<T: 'static>(
    cx: &Context<T>,
    pointer_inside: fn(&mut T) -> &mut bool,
) -> impl IntoElement {
    // GPUI reports window activation as hover on macOS.
    let moved = cx.listener(move |view, event: &MouseMoveEvent, window, cx| {
        let inside =
            Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()).contains(&event.position);
        let state = pointer_inside(view);
        if *state != inside {
            *state = inside;
            cx.notify();
        }
    });
    let exited = cx.listener(move |view, _: &MouseExitEvent, _, cx| {
        if std::mem::take(pointer_inside(view)) {
            cx.notify();
        }
    });
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            window.on_mouse_event(move |event, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    moved(event, window, cx);
                }
            });
            window.on_mouse_event(move |event, phase, window, cx| {
                if phase == DispatchPhase::Capture {
                    exited(event, window, cx);
                }
            });
        },
    )
    .absolute()
}

impl Player {
    fn top_toolbar(&self, export_available: bool) -> gpui::Div {
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(action_button(
                "open-album",
                Icon::Album,
                "打开照片文件夹",
                OpenAlbum,
                true,
            ))
            .when(self.playback.ready && self.slide.is_none(), |this| {
                this.child(action_button(
                    "subtitles",
                    Icon::Subtitles,
                    if self.subtitles_open {
                        "收起字幕面板 · S"
                    } else {
                        "展开字幕面板 · S"
                    },
                    ShowSubtitles,
                    ButtonState::selected(self.subtitles_open),
                ))
            })
            .when(
                self.frame.is_some() && self.playback.video && !self.album_art,
                |this| {
                    this.when(self.slide.is_none(), |this| {
                        this.child(self.rotation_buttons().gap_1())
                    })
                    .child(action_button(
                        "snapshot",
                        Icon::Camera,
                        "保存截图 · C",
                        Snapshot,
                        self.frame.is_some(),
                    ))
                    .when(self.audio_export_source().is_some(), |this| {
                        this.child(action_button(
                            "extract-audio",
                            Icon::ExportAudio,
                            "提取当前音轨为 WAV",
                            ExtractAudio,
                            self.export_state.is_none(),
                        ))
                    })
                    .when(export_available, |this| {
                        this.child(action_button(
                            "export-video",
                            Icon::ExportVideo,
                            "导出视频为 MP4",
                            ExportVideo,
                            ButtonState::selected(self.video_export.is_some()),
                        ))
                    })
                    .child(action_button(
                        "actual-size",
                        Icon::ActualSize,
                        if self.actual_size {
                            "适应窗口 · Z"
                        } else {
                            "原始尺寸 · Z"
                        },
                        ActualSize,
                        ButtonState::selected(self.actual_size),
                    ))
                    .when(self.slide.is_none(), |this| {
                        this.child(action_button(
                            "mini-window",
                            Icon::PictureInPicture,
                            if self.mini.is_some() {
                                "关闭画中画 · I"
                            } else {
                                "打开画中画 · I"
                            },
                            PictureInPicture,
                            ButtonState::selected(self.mini.is_some()),
                        ))
                    })
                },
            )
            .child(action_button(
                "pin",
                Icon::Pin,
                if self.topmost {
                    "取消置顶"
                } else {
                    "窗口置顶"
                },
                ToggleTopmost,
                ButtonState::selected(self.topmost),
            ))
    }
}

enum ButtonState {
    Default,
    Selected,
    Primary,
    Disabled,
}

impl ButtonState {
    fn selected(selected: bool) -> Self {
        if selected {
            Self::Selected
        } else {
            Self::Default
        }
    }

    fn primary(enabled: bool) -> Self {
        if enabled {
            Self::Primary
        } else {
            Self::Disabled
        }
    }

    fn color(&self) -> u32 {
        match self {
            Self::Default => TEXT,
            Self::Selected => ACCENT,
            Self::Primary => STAGE,
            Self::Disabled => 0x757271,
        }
    }
}

impl From<bool> for ButtonState {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Default
        } else {
            Self::Disabled
        }
    }
}

fn video_image(
    frame: Arc<RenderImage>,
    aspect_ratio: AspectRatio,
    actual_size: bool,
) -> gpui::AnyElement {
    if !actual_size && let Some((width, height)) = aspect_ratio.dimensions() {
        let dimensions = size(DevicePixels(width), DevicePixels(height));
        return canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let bounds = ObjectFit::Contain.get_bounds(bounds, dimensions);
                if let Err(error) = window.paint_image(bounds, Default::default(), frame, 0, false)
                {
                    eprintln!("无法绘制视频画面 · {error}");
                }
            },
        )
        .absolute()
        .inset_0()
        .size_full()
        .into_any_element();
    }

    img(frame)
        .absolute()
        .inset_0()
        .size_full()
        .object_fit(if actual_size {
            ObjectFit::ScaleDown
        } else {
            ObjectFit::Contain
        })
        .into_any_element()
}

fn button(id: impl Into<ElementId>, state: ButtonState) -> gpui::Stateful<gpui::Div> {
    let color = state.color();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .rounded_md()
        .h(px(36.0))
        .px_2()
        .text_sm()
        .font_weight(FontWeight::MEDIUM)
        .text_color(rgb(color))
        .map(|this| match state {
            ButtonState::Default => this.cursor_pointer().hover(|style| style.bg(rgb(0x323032))),
            ButtonState::Selected => this
                .cursor_pointer()
                .bg(rgb(SELECTED))
                .hover(|style| style.bg(rgb(0x493526))),
            ButtonState::Primary => this
                .cursor_pointer()
                .bg(rgb(ACCENT))
                .hover(|style| style.bg(rgb(0xffce95))),
            ButtonState::Disabled => this.cursor_default(),
        })
}

struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded_md()
            .border_1()
            .border_color(rgb(BORDER))
            .bg(rgb(SURFACE))
            .px_2()
            .py_1()
            .text_sm()
            .text_color(rgb(TEXT))
            .child(self.0.clone())
    }
}

fn icon_button(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    state: impl Into<ButtonState>,
) -> gpui::Stateful<gpui::Div> {
    icon_button_with_size(id, icon, label, state, px(20.0))
}

fn icon_button_with_size(
    id: impl Into<ElementId>,
    icon: Icon,
    label: impl Into<SharedString>,
    state: impl Into<ButtonState>,
    icon_size: Pixels,
) -> gpui::Stateful<gpui::Div> {
    let state = state.into();
    let color = state.color();
    let label = label.into();
    button(id, state)
        .w(px(36.0))
        .child(icon.element(color).size(icon_size))
        .tooltip(move |_, cx| cx.new(|_| Tooltip(label.clone())).into())
}

fn action_button(
    id: &'static str,
    icon: Icon,
    label: &str,
    action: impl Action,
    state: impl Into<ButtonState>,
) -> gpui::Stateful<gpui::Div> {
    let state = state.into();
    let enabled = !matches!(state, ButtonState::Disabled);
    icon_button(id, icon, label.to_owned(), state).when(enabled, move |this| {
        this.on_click(move |_, window, cx| window.dispatch_action(action.boxed_clone(), cx))
    })
}

fn render_image(frame: VideoFrame) -> Arc<RenderImage> {
    let rgba =
        RgbaImage::from_raw(frame.width, frame.height, frame.bgra).expect("packed BGRA frame");
    Arc::new(RenderImage::new([Frame::new(rgba)]))
}

fn hover_at(bounds: Bounds<Pixels>, fraction: f64, duration: f64) -> (f64, Pixels) {
    let left = bounds.size.width * fraction as f32 - px(PREVIEW_WIDTH / 2.0);
    (
        fraction * duration,
        left.clamp(
            px(0.0),
            (bounds.size.width - px(PREVIEW_WIDTH)).max(px(0.0)),
        ),
    )
}

fn fraction(bounds: Bounds<Pixels>, position: Point<Pixels>, vertical: bool) -> f64 {
    let (offset, length) = if vertical {
        (bounds.bottom() - position.y, bounds.size.height)
    } else {
        (position.x - bounds.left(), bounds.size.width)
    };
    f64::from((f32::from(offset) / f32::from(length)).clamp(0.0, 1.0))
}

fn clock(seconds: f64) -> String {
    let seconds = seconds as u64;
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}
