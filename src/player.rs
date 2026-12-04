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
    MouseUpEvent, ObjectFit, PathPromptOptions, Pixels, Point, RenderImage, ScrollHandle,
    SharedString, Size, UniformListScrollHandle, Window, actions, canvas, div, fill,
    http_client::Url, img, point,
    prelude::*, px, rgb, size,
};
use image::{Frame, RgbaImage};
use tokio::sync::Notify;

use crate::{
    ed2k,
    icons::Icon,
    library::{
        AspectRatio, Library, PlayOrder, Queue, Source, discover_local_videos, file_name,
        is_audio_video, is_photo, media_files,
    },
    media::{Chapter, Media, Metadata, Mpv, Picture, Playback, Track, VideoFrame},
    preview::{PreviewDecoder, PreviewTime},
    torrent,
};

mod context_menu;
mod desktop;
mod export;
mod links;
mod menus;
mod mini;
mod online_subtitles;
mod settings;
pub(crate) mod shortcuts;
mod sidebar;
mod slideshow;
mod smart_subtitles;
mod subtitles;
mod tools;
mod torrent_picker;
mod video_export;
use context_menu::{ContextMenu, MediaInfoModal};
use export::ExportState;
use settings::Settings;
use sidebar::{HomePage, Thumbnails};
use slideshow::Slide;
use subtitles::SubtitlePage;
use video_export::VideoExportWindow;

actions!(
    solo,
    [
        Open,
        OpenLink,
        OpenPhotos,
        OpenSettings,
        Toggle,
        Back,
        Forward,
        BackThirty,
        ForwardThirty,
        StepBack,
        StepForward,
        VolumeUp,
        VolumeDown,
        Mute,
        Fullscreen,
        LeaveFullscreen,
        ToggleEnhance,
        RotateLeft,
        RotateRight,
        ResetRotation,
        ShowSubtitles,
        Previous,
        Next,
        Stop,
        ToggleTopmost,
        Snapshot,
        ExtractAudio,
        ExportVideo,
        TrimVideo,
        ExportGif,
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
const SPEEDS: [f64; 6] = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];
const PREVIEW_WIDTH: f32 = 192.0;
const TOOLBAR_HEIGHT: f32 = 50.0;
const WINDOW_BUTTON_SIZE: f32 = 32.0;
const WINDOW_CONTROLS_WIDTH: f32 = WINDOW_BUTTON_SIZE * 4.0 + 12.0 + 24.0;
pub(crate) const MIN_WINDOW_WIDTH: f32 = 900.0;
pub(crate) const MIN_WINDOW_HEIGHT: f32 = 580.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum HoveredCard {
    History(usize),
    Queue(usize),
    Index(usize),
}

#[derive(Clone, Copy, PartialEq)]
enum Slider {
    Progress,
    Volume,
    Brightness,
    Contrast,
    Saturation,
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
    Photos,
    Subtitle,
}

pub struct Player {
    focus: FocusHandle,
    engine: Result<Arc<Mpv>, String>,
    media: Option<Media>,
    torrent: Option<torrent::Worker>,
    torrent_picker: Option<torrent_picker::FilePicker>,
    torrent_sources_unavailable: bool,
    ed2k_download: Option<(ed2k::Download, f64)>,
    stopped_ed2k_downloads: Vec<ed2k::Download>,
    resume_torrent: bool,
    stopped_torrents: Vec<torrent::Worker>,
    slide: Option<Slide>,
    path: Option<PathBuf>,
    name: Option<SharedString>,
    playback: Playback,
    frame: Option<Arc<RenderImage>>,
    error: Option<String>,
    seek_preview: Option<f64>,
    drag: Option<Slider>,
    seek_target: Option<f64>,
    render_wakeup: Arc<Notify>,
    hover: Option<(f64, Pixels)>,
    previews: Option<PreviewDecoder>,
    preview_time: Option<PreviewTime>,
    thumbnail: Option<(PreviewTime, Arc<RenderImage>)>,
    media_generation: u64,
    playback_menu: Option<menus::PlaybackMenu>,
    menu_trigger_hovered: Option<menus::PlaybackMenu>,
    menu_popup_hovered: bool,
    menu_close_task: Option<gpui::Task<()>>,
    subtitles: Vec<Track>,
    subtitle_visible: bool,
    subtitle_page: SubtitlePage,
    subtitle_status: SubtitleStatus,
    online_subtitles: online_subtitles::Search,
    smart: smart_subtitles::SmartSubtitles,
    queue: Queue,
    queue_scroll: UniformListScrollHandle,
    home_recent_scroll: ScrollHandle,
    home_files_scroll: UniformListScrollHandle,
    home_index_scroll: UniformListScrollHandle,
    thumbnails: Thumbnails,
    #[cfg(target_os = "macos")]
    pointer_inside: bool,
    #[cfg(target_os = "windows")]
    toolbar_drag: Option<Point<Pixels>>,
    stage_drag_origin: Option<Point<Pixels>>,
    fullscreen_controls_until: Option<Instant>,
    links: Option<gpui::Entity<links::LinkInput>>,
    last_clipboard_link: Option<String>,
    clipboard_checked_at: Instant,
    home_page: HomePage,
    home_rail_collapsed: bool,
    home_menu_open: bool,
    hovered_card: Option<HoveredCard>,
    last_unhovered_card: Option<HoveredCard>,
    home_search: gpui::Entity<links::LinkInput>,
    media_index_scanning: bool,
    library: Library,
    saved_library: Library,
    library_path: Option<PathBuf>,
    library_error: Option<String>,
    last_save: Instant,
    track_history: bool,
    source: Option<Source>,
    audio_tracks: Vec<Track>,
    export_state: Option<ExportState>,
    settings: Option<Settings>,
    context_menu: Option<ContextMenu>,
    media_info: Option<MediaInfoModal>,
    #[cfg(target_os = "windows")]
    tray: Option<desktop::Tray>,
    video_export: Option<gpui::WindowHandle<VideoExportWindow>>,
    chapters: Vec<Chapter>,
    metadata: Metadata,
    album_art: bool,
    stage_click: Option<gpui::Task<()>>,
    topmost: bool,
    notice: Option<String>,
    snapshot_notice: Option<(String, Instant)>,
    ab_loop_a: Option<f64>,
    ab_loop_b: Option<f64>,
    picture_zoom: f32,
    main_window: gpui::AnyWindowHandle,
    mini: Option<gpui::WindowHandle<mini::MiniPlayer>>,
    actual_size: bool,
    previous_viewport: Option<Size<Pixels>>,
    stage_bounds: Rc<Cell<Bounds<Pixels>>>,
    redraw: bool,
    pub(super) dialog_open: usize,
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
        let home_search =
            cx.new(|cx| links::LinkInput::new(cx.focus_handle(), "搜索文件").embedded());
        cx.observe(&home_search, |_, _, cx| cx.notify()).detach();
        let library_error = library.as_ref().err().cloned();
        let library_path = library_path.filter(|_| library.is_ok());
        let mut library = library.unwrap_or_default();
        let saved_library = library.clone();
        if !(0.25..=2.0).contains(&library.speed) {
            library.speed = 1.0;
        }
        let mut player = Self {
            focus,
            error: engine.as_ref().err().cloned(),
            engine,
            media: None,
            torrent: None,
            torrent_picker: None,
            torrent_sources_unavailable: false,
            ed2k_download: None,
            stopped_ed2k_downloads: Vec::new(),
            resume_torrent: false,
            stopped_torrents: Vec::new(),
            slide: None,
            path: None,
            name: None,
            playback: Playback::default(),
            frame: None,
            seek_preview: None,
            drag: None,
            seek_target: None,
            render_wakeup: Arc::new(Notify::new()),
            hover: None,
            previews: None,
            preview_time: None,
            thumbnail: None,
            media_generation: 0,
            playback_menu: None,
            menu_trigger_hovered: None,
            menu_popup_hovered: false,
            menu_close_task: None,
            subtitles: Vec::new(),
            subtitle_visible: true,
            subtitle_page: SubtitlePage::Tracks,
            subtitle_status: SubtitleStatus::Idle,
            online_subtitles: online_subtitles::Search::default(),
            smart: smart_subtitles::SmartSubtitles::default(),
            queue: Queue {
                order: library.play_order,
                ..Queue::default()
            },
            queue_scroll: UniformListScrollHandle::new(),
            home_recent_scroll: ScrollHandle::new(),
            home_files_scroll: UniformListScrollHandle::new(),
            home_index_scroll: UniformListScrollHandle::new(),
            thumbnails: Thumbnails::default(),
            #[cfg(target_os = "macos")]
            pointer_inside: false,
            #[cfg(target_os = "windows")]
            toolbar_drag: None,
            stage_drag_origin: None,
            fullscreen_controls_until: None,
            links: None,
            last_clipboard_link: None,
            clipboard_checked_at: Instant::now(),
            home_page: HomePage::Overview,
            home_rail_collapsed: false,
            home_menu_open: false,
            hovered_card: None,
            last_unhovered_card: None,
            home_search,
            media_index_scanning: false,
            saved_library,
            library,
            library_path,
            library_error,
            last_save: Instant::now(),
            track_history: false,
            source: None,
            audio_tracks: Vec::new(),
            export_state: None,
            settings: None,
            context_menu: None,
            media_info: None,
            #[cfg(target_os = "windows")]
            tray: None,
            video_export: None,
            chapters: Vec::new(),
            metadata: Metadata::default(),
            album_art: false,
            stage_click: None,
            topmost: false,
            notice: None,
            snapshot_notice: None,
            ab_loop_a: None,
            ab_loop_b: None,
            picture_zoom: 1.0,
            main_window: window.window_handle(),
            mini: None,
            actual_size: false,
            previous_viewport: None,
            stage_bounds: Rc::new(Cell::new(Bounds::default())),
            redraw: false,
            dialog_open: 0,
        };
        if !paths.is_empty() {
            player.add_paths(paths, true, window, cx);
        }
        player.scan_media_index(window, cx);
        cx.on_app_quit(|player, _| {
            player.export_state = None;
            player.save_on_exit();
            player.media = None;
            player.smart = smart_subtitles::SmartSubtitles::default();
            player.torrent = None;
            player.ed2k_download = None;
            player.stopped_ed2k_downloads.clear();
            player.stopped_torrents.clear();
            async {}
        })
        .detach();
        #[cfg(target_os = "windows")]
        desktop::configure_window_frame(window);
        #[cfg(target_os = "macos")]
        tools::hide_window_buttons(window);
        let view = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            view.update(cx, |player, cx| player.request_close(window, cx))
                .unwrap_or(true)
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

    fn update_hovered_card(
        &mut self,
        target: HoveredCard,
        hovered: bool,
        cx: &mut Context<Self>,
    ) {
        let next = if hovered {
            Some(target)
        } else if self.hovered_card == Some(target) {
            None
        } else {
            return;
        };
        if self.hovered_card != next {
            if let Some(prev) = self.hovered_card {
                self.last_unhovered_card = Some(prev);
            }
            self.hovered_card = next;
            cx.notify();
        }
    }

    fn request_close(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        #[cfg(target_os = "windows")]
        if self.library.close_to_tray
            && !self
                .tray
                .as_ref()
                .is_some_and(desktop::Tray::take_exit_request)
        {
            let result = (|| {
                if self.tray.is_none() {
                    self.tray = Some(desktop::Tray::new(window)?);
                }
                self.tray.as_ref().unwrap().hide()
            })();
            match result {
                Ok(()) => {
                    self.capture_window(window);
                    self.save_library();
                }
                Err(error) => {
                    self.notice = Some(format!("无法最小化到系统托盘 · {error}"));
                    cx.notify();
                }
            }
            return false;
        }
        #[cfg(target_os = "macos")]
        if self.library.close_to_tray {
            self.capture_window(window);
            self.save_library();
            cx.hide();
            return false;
        }
        self.capture_window(window);
        self.save_on_exit();
        self.export_state = None;
        self.close_mini(cx);
        self.close_video_export(cx);
        true
    }

    fn save_on_exit(&mut self) {
        if self.library.clear_history_on_exit {
            self.track_history = false;
            self.library.history.clear();
            self.library.pasted_links.clear();
        }
        self.save_library();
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
                let seconds = if self.library.remember_position
                    && self.playback.seekable
                    && !self.playback.ended
                {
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

    pub(super) fn scan_media_index(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.media_index_scanning {
            return;
        }
        self.media_index_scanning = true;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let videos = cx
                .background_executor()
                .spawn(async move { discover_local_videos() })
                .await;
            let _ = view.update_in(cx, |player, _, cx| {
                player.media_index_scanning = false;
                if player.library.media_index != videos {
                    player.library.media_index = videos;
                    player.save_library();
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn add_paths(
        &mut self,
        mut paths: Vec<PathBuf>,
        play_now: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
            return;
        }
        if paths.iter().all(|path| is_photo(path) && path.is_file()) {
            paths.sort();
        }
        self.save_library();

        let needs_background = paths.len() > 64 || paths.iter().any(|path| path.is_dir());
        if !needs_background {
            let mut sources = Vec::with_capacity(paths.len());
            for path in paths {
                match std::path::absolute(&path) {
                    Ok(path) => sources.push(Source::from_path(path)),
                    Err(error) => self.error = Some(error.to_string()),
                }
            }
            let indices = self.queue.add_batch(sources);
            if let Some(&index) = indices.first()
                && play_now
            {
                self.play_item(index, true, window, cx);
            }
            cx.notify();
            return;
        }

        let album_candidates: Vec<(PathBuf, Option<PathBuf>)> = paths
            .iter()
            .filter(|path| path.is_dir())
            .filter_map(|path| {
                let abs = std::path::absolute(path).ok()?;
                let resume = self.library.album_photo(&abs).map(ToOwned::to_owned);
                Some((abs, resume))
            })
            .collect();

        cx.spawn_in(window, async move |view, cx| {
            let (sources, resume_path, first_error) = cx
                .background_executor()
                .spawn(async move {
                    let mut sources = Vec::new();
                    let mut resume_path = None;
                    let mut first_error = None;
                    for path in paths {
                        let mut album_photo = None;
                        let files = if path.is_dir() {
                            match media_files(&path, false) {
                                Ok(files) if !files.is_empty() => {
                                    if files.iter().all(|file| is_photo(file))
                                        && let Ok(abs) = std::path::absolute(&path)
                                    {
                                        album_photo = album_candidates
                                            .iter()
                                            .find(|(dir, _)| *dir == abs)
                                            .and_then(|(_, photo)| photo.clone());
                                    }
                                    files
                                }
                                Ok(_) => {
                                    first_error.get_or_insert_with(|| {
                                        format!("文件夹中没有媒体 · {}", path.display())
                                    });
                                    continue;
                                }
                                Err(error) => {
                                    first_error.get_or_insert_with(|| {
                                        format!("无法读取文件夹 · {error}")
                                    });
                                    continue;
                                }
                            }
                        } else {
                            vec![path]
                        };
                        for file in files {
                            match std::path::absolute(&file) {
                                Ok(abs) => {
                                    if resume_path.is_none() && album_photo.as_ref() == Some(&abs) {
                                        resume_path = Some(abs.clone());
                                    }
                                    sources.push(Source::from_path(abs));
                                }
                                Err(error) => {
                                    first_error.get_or_insert_with(|| error.to_string());
                                }
                            }
                        }
                    }
                    (sources, resume_path, first_error)
                })
                .await;

            let _ = view.update_in(cx, |player, window, cx| {
                if let Some(error) = first_error {
                    player.error = Some(error);
                }
                let indices = player.queue.add_batch(sources);
                let target_index = resume_path
                    .and_then(|path| {
                        let target = Source::from_path(path);
                        player
                            .queue
                            .items
                            .iter()
                            .position(|item| item.same_media(&target))
                    })
                    .or_else(|| indices.first().copied());
                if let Some(index) = target_index
                    && play_now
                {
                    player.play_item(index, true, window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn play_item(
        &mut self,
        index: usize,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let source = self.queue.items[index].clone();
        self.play_source(Some(index), source, resume, window, cx);
    }

    fn play_source(
        &mut self,
        index: Option<usize>,
        source: Source,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.home_menu_open = false;
        if !self.has_source() && self.home_search.read(cx).focus.is_focused(window) {
            self.focus.focus(window);
        }
        self.save_library();
        let slide_paused = self.slide.is_some()
            && self.playback.paused
            && !self.playback.ended
            && self.error.is_none();
        let path = match &source {
            Source::File(path) => Some(path.clone()),
            _ => None,
        };
        let start = if resume && self.library.remember_position {
            self.library.resume_position(&source)
        } else {
            0.0
        };
        self.reset_media(window, cx);
        self.clear_hovered_card();
        self.queue.current = index;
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
                Ok(_) => match torrent::Worker::start(
                    input,
                    file,
                    self.library
                        .cache_directory
                        .clone()
                        .unwrap_or_else(std::env::temp_dir),
                ) {
                    Ok(worker) => {
                        self.torrent = Some(worker);
                        self.resume_torrent = resume && self.library.remember_position;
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
        #[cfg(target_os = "windows")]
        let proxy = desktop::system_http_proxy();
        #[cfg(not(target_os = "windows"))]
        let proxy: Option<String> = None;
        let result = self
            .engine
            .as_ref()
            .map_err(Clone::clone)
            .and_then(|engine| {
                Media::open_with_proxy(
                    engine.clone(),
                    &source,
                    &self.library,
                    start,
                    proxy.as_deref(),
                )
            });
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
        if let Some(media) = self.media.take() {
            media.close_in_background();
        }
        self.smart.reset();
        self.stop_torrent();
        if self.torrent_picker.take().is_some() {
            self.restore_focus(window, cx);
        }
        if let Some((mut download, _)) = self.ed2k_download.take() {
            download.cancel();
            self.stopped_ed2k_downloads.push(download);
        }
        self.slide = None;
        self.path = None;
        self.name = None;
        self.source = None;
        self.track_history = false;
        self.replace_frame(None, window);
        self.playback = Playback::default();
        self.reset_timeline(window);
        self.close_playback_menu(window);
        self.close_context_menu();
        self.media_info = None;
        self.subtitles.clear();
        self.subtitle_visible = true;
        self.subtitle_page = SubtitlePage::Tracks;
        self.audio_tracks.clear();
        self.chapters.clear();
        self.metadata = Metadata::default();
        self.album_art = false;
        self.stage_click = None;
        self.notice = None;
        self.snapshot_notice = None;
        self.ab_loop_a = None;
        self.ab_loop_b = None;
        self.picture_zoom = 1.0;
        self.leave_actual_size(window, cx);
        self.redraw = false;
        self.subtitle_status = SubtitleStatus::Idle;
        self.online_subtitles = online_subtitles::Search::default();
    }

    fn stop_torrent(&mut self) {
        self.torrent_sources_unavailable = false;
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
                    if self.settings.is_none() && self.links.is_none() {
                        picker.focus.focus(window);
                    }
                    self.torrent_picker = Some(picker);
                    return Ok(None);
                }
                torrent::Event::StreamReady(stream) => stream,
                torrent::Event::SourcesUnavailable(unavailable) => {
                    self.torrent_sources_unavailable = unavailable;
                    return Ok(None);
                }
            };
            let Some(Source::Torrent(input, file)) = &self.source else {
                unreachable!("active BT source");
            };
            let resolved =
                Source::Torrent(input.clone(), Some(stream.files[stream.selected].clone()));
            let start = if self.resume_torrent {
                self.library.resume_position(&resolved)
            } else {
                0.0
            };
            let engine = self.engine.as_ref().map_err(Clone::clone)?;
            let media = Media::open_torrent(engine.clone(), &stream.url, &self.library, start)?;
            if file.is_none() {
                self.queue.resolve_torrent(input, stream.files, &resolved);
            } else if let Some(index) = self.queue.current {
                self.queue.items[index] = resolved.clone();
            }
            self.name = Some(resolved.label().into());
            self.source = Some(resolved);
            Ok(Some(media))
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

    fn torrent_buffering_message(&self) -> &'static str {
        if self.torrent_sources_unavailable {
            "暂未连接到可用 BT 种源"
        } else {
            "正在缓冲 BT 分片"
        }
    }

    fn next_item(&mut self, direction: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.queue.next(direction, false) {
            self.play_item(index, Some(index) != self.queue.current, window, cx);
        }
    }

    fn poll_ed2k(&mut self, cx: &mut Context<Self>) {
        self.stopped_ed2k_downloads
            .retain(|download| !download.finished());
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
        if self.dialog_open > 0 {
            return;
        }
        let generation = self.media_generation;
        let folder = kind == Picker::Folder;
        #[cfg(target_os = "windows")]
        if !folder {
            let owner = desktop::window_hwnd(window);
            let multiple = matches!(kind, Picker::Open | Picker::Append | Picker::Photos);
            let (title, filter_name, pattern) = match kind {
                Picker::Open | Picker::Append => {
                    let pattern = crate::library::VIDEO_EXTENSIONS
                        .iter()
                        .chain(crate::library::AUDIO_EXTENSIONS)
                        .chain(std::iter::once(&"torrent"))
                        .map(|ext| format!("*.{ext}"))
                        .collect::<Vec<_>>()
                        .join(";");
                    (
                        if kind == Picker::Open {
                            "打开媒体"
                        } else {
                            "加入播放列表"
                        },
                        "音视频与种子文件",
                        pattern,
                    )
                }
                Picker::Photos => (
                    "打开图片",
                    "图片文件",
                    crate::library::PHOTO_EXTENSIONS
                        .iter()
                        .map(|ext| format!("*.{ext}"))
                        .collect::<Vec<_>>()
                        .join(";"),
                ),
                Picker::Subtitle => (
                    "打开字幕",
                    "字幕文件",
                    "*.srt;*.ass;*.ssa;*.vtt;*.sub;*.idx;*.sup;*.smi;*.sami;*.lrc".to_owned(),
                ),
                Picker::Folder => unreachable!(),
            };
            self.dialog_open += 1;
            cx.spawn_in(window, async move |view, cx| {
                let selected = cx
                    .background_executor()
                    .spawn(async move {
                        desktop::pick_filtered_files(owner, title, filter_name, &pattern, multiple)
                    })
                    .await;
                let _ = view.update_in(cx, |player, window, cx| {
                    player.dialog_open = player.dialog_open.saturating_sub(1);
                    if let Ok(Some(paths)) = selected {
                        player.handle_picked_paths(kind, generation, paths, window, cx);
                    }
                    if player.dialog_open == 0
                        && player.playback_menu.is_some()
                        && player.menu_trigger_hovered.is_none()
                        && !player.menu_popup_hovered
                    {
                        player.schedule_playback_menu_close(window, cx);
                    }
                });
            })
            .detach();
            return;
        }
        let selected = cx.prompt_for_paths(PathPromptOptions {
            files: !folder,
            directories: folder,
            multiple: matches!(kind, Picker::Open | Picker::Append | Picker::Photos),
            prompt: Some(
                match kind {
                    Picker::Open => "打开媒体",
                    Picker::Append => "加入播放列表",
                    Picker::Folder => "导入文件夹",
                    Picker::Photos => "打开图片",
                    Picker::Subtitle => "打开字幕",
                }
                .into(),
            ),
        });
        self.dialog_open += 1;
        cx.spawn_in(window, async move |view, cx| {
            let selected = selected.await;
            let _ = view.update_in(cx, |player, window, cx| {
                player.dialog_open = player.dialog_open.saturating_sub(1);
                if let Ok(Ok(Some(paths))) = selected {
                    player.handle_picked_paths(kind, generation, paths, window, cx);
                }
                if player.dialog_open == 0
                    && player.playback_menu.is_some()
                    && player.menu_trigger_hovered.is_none()
                    && !player.menu_popup_hovered
                {
                    player.schedule_playback_menu_close(window, cx);
                }
            });
        })
        .detach();
    }

    fn handle_picked_paths(
        &mut self,
        kind: Picker,
        generation: u64,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if kind == Picker::Photos {
            let images: Vec<_> = paths.into_iter().filter(|path| is_photo(path)).collect();
            if images.is_empty() {
                self.error = Some("所选文件中没有受支持的图片".into());
                cx.notify();
            } else {
                self.add_paths(images, true, window, cx);
            }
        } else if kind == Picker::Open || kind == Picker::Append {
            let media: Vec<_> = paths
                .into_iter()
                .filter(|path| is_audio_video(path) || crate::library::is_torrent(path))
                .collect();
            if media.is_empty() {
                self.error = Some("所选文件中没有受支持的音视频或种子文件".into());
                cx.notify();
            } else {
                self.add_paths(media, kind == Picker::Open, window, cx);
            }
        } else if kind != Picker::Subtitle {
            self.add_paths(paths, false, window, cx);
        } else if self.media_generation == generation
            && let Some(path) = paths.first()
        {
            match path.to_str() {
                Some(location) => self.add_subtitle(location, "", cx),
                None => self.subtitle_failed("字幕文件路径无法转换为 UTF-8".into(), cx),
            }
        }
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
        if self.playback_menu != Some(menus::PlaybackMenu::Subtitles) {
            self.show_toast(format!("字幕加载失败 · {error}"), cx);
        }
        self.subtitle_status = SubtitleStatus::Failed(error);
        cx.notify();
    }

    fn select_subtitle(&mut self, id: i64, cx: &mut Context<Self>) {
        if let Some(media) = &self.media {
            match media
                .select_subtitle(id)
                .and_then(|()| media.show_subtitles(true))
            {
                Ok(()) => {
                    if self.smart.live() {
                        self.smart.cancel();
                    }
                    self.subtitles = media.subtitles();
                    self.subtitle_visible = true;
                    self.subtitle_status = SubtitleStatus::Idle;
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
            self.redraw = true;
            self.hover_progress(None, cx);
            cx.notify();
        }
    }

    fn rotation_buttons(&self) -> [gpui::Stateful<gpui::Div>; 3] {
        let ready = self.frame.is_some();
        [
            action_button(
                "rotate-left",
                Icon::RotateLeft,
                "左转 90°",
                RotateLeft,
                ready,
            ),
            action_button(
                "rotate-right",
                Icon::RotateRight,
                "右转 90°",
                RotateRight,
                ready,
            ),
            action_button(
                "reset-rotation",
                Icon::ResetRotation,
                "恢复方向",
                ResetRotation,
                ready,
            ),
        ]
    }

    fn tick(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Duration {
        if self.dialog_open == 0 {
            self.detect_clipboard_link(window, cx);
        }
        #[cfg(target_os = "windows")]
        if self.library.pause_when_minimized
            && self.playback.ready
            && !self.playback.paused
            && !self.playback.ended
            && desktop::is_minimized(window)
        {
            self.toggle(window, cx);
        }
        if self
            .fullscreen_controls_until
            .is_some_and(|until| Instant::now() >= until)
            && !(self.playback.ready && (self.playback.paused || self.playback.ended))
            && self.drag.is_none()
            && self.context_menu.is_none()
            && self.playback_menu.is_none()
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
        self.refresh_cache_settings(cx);
        self.poll_ed2k(cx);
        self.poll_smart_subtitles(cx);
        if self.last_save.elapsed() >= Duration::from_secs(5) {
            let had_error = self.library_error.is_some();
            self.save_library();
            if had_error || self.library_error.is_some() {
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
                let caption_changed = self.subtitle_visible
                    && self.smart.text(previous.position) != self.smart.text(state.position);
                let subtitle_result = media.take_subtitle_result();
                if (!previous.ready && state.ready) || matches!(subtitle_result, Some(Ok(()))) {
                    self.subtitles = media.subtitles();
                }
                if let Some(result) = subtitle_result {
                    self.subtitle_status = match result.and_then(|()| media.show_subtitles(true)) {
                        Ok(()) => {
                            self.subtitle_visible = true;
                            self.subtitle_page = SubtitlePage::Tracks;
                            SubtitleStatus::Idle
                        }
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
                    if !self.album_art
                        && media.has_video_track()
                        && let Some(path) = self.path.as_deref()
                    {
                        media.sync_local_subtitles(path, &self.library.subtitle_language);
                        self.subtitles = media.subtitles();
                    }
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
                    self.capture_stream_thumbnail(&frame, window);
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
            if replay && (!playback.seekable || playback.duration <= 0.0) {
                if let Some(source) = self.source.clone() {
                    self.play_source(self.queue.current, source, false, window, cx);
                }
                return;
            }
            let paused = !playback.paused && !replay;
            if self.control(cx, |media| media.set_paused(paused)) {
                self.playback.paused = paused;
                self.render_wakeup.notify_one();
                if replay {
                    self.seek(0.0, cx);
                }
                cx.notify();
            }
        } else if self.media.is_none()
            && self.torrent.is_none()
            && self.ed2k_download.is_none()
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
            match media.commit_seek(position, self.library.exact_seek) {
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
        if self.slide.is_some() {
            return;
        }
        if self.library.muted {
            self.mute(cx);
            if self.library.muted {
                return;
            }
        }
        let volume = volume.clamp(0.0, 100.0).round();
        if self.library.volume != volume && self.control(cx, |media| media.set_volume(volume)) {
            self.library.volume = volume;
        }
    }

    fn displayed_volume(&self) -> f64 {
        if self.library.muted {
            0.0
        } else {
            self.library.volume
        }
    }

    fn mute(&mut self, cx: &mut Context<Self>) {
        if self.slide.is_some() {
            return;
        }
        let muted = !self.library.muted;
        if self.control(cx, |media| media.set_muted(muted)) {
            self.library.muted = muted;
        }
    }

    pub(super) fn show_toast(&mut self, message: impl Into<String>, cx: &mut Context<Self>) {
        self.snapshot_notice = Some((message.into(), Instant::now() + Duration::from_secs(3)));
        cx.notify();
    }

    pub(super) fn is_active_video(&self) -> bool {
        self.media.is_some() && self.frame.is_some() && self.playback.video && !self.album_art
    }

    pub(super) fn has_visual(&self) -> bool {
        self.is_active_video() || (self.slide.is_some() && self.frame.is_some())
    }

    pub(super) fn can_edit_subtitles(&self) -> bool {
        !self.subtitle_loading() && !self.smart.busy() && !self.online_subtitles.busy()
    }

    pub(super) fn clear_hovered_card(&mut self) {
        self.hovered_card = None;
        self.last_unhovered_card = None;
    }

    pub(super) fn restore_focus(&self, window: &mut Window, cx: &gpui::App) {
        if let Some(settings) = &self.settings {
            settings.focus_handle().focus(window);
        } else if let Some(input) = &self.links {
            input.read(cx).focus.focus(window);
        } else if let Some(picker) = &self.torrent_picker {
            picker.focus.focus(window);
        } else {
            self.focus.focus(window);
        }
    }

    pub(super) fn close_overlays(&mut self, window: &Window) {
        self.close_playback_menu(window);
        self.close_context_menu();
        self.home_menu_open = false;
        self.media_info = None;
        self.links = None;
    }

    pub(super) fn reset_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.slide.is_some() {
            self.rotate_slide(None, window, cx);
        } else {
            self.change_picture(cx, |picture| *picture = Picture::default());
            self.set_aspect_ratio(AspectRatio::Original, window, cx);
        }
        self.set_picture_zoom(1.0, cx);
        self.set_window_scale(None, window, cx);
    }

    pub(super) fn stop_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.has_source() {
            self.save_library();
            self.reset_media(window, cx);
            self.close_mini(cx);
            self.error = None;
            if window.is_fullscreen() {
                self.fullscreen_controls_until = None;
                window.toggle_fullscreen();
            }
            cx.notify();
        }
    }

    fn handle_dropped_paths(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if paths.len() == 1
            && self.media.is_some()
            && self.playback.ready
            && self.slide.is_none()
            && crate::library::is_subtitle(&paths[0])
        {
            match paths[0].to_str() {
                Some(location) => self.add_subtitle(location, "", cx),
                None => self.subtitle_failed("字幕文件路径无法转换为 UTF-8".into(), cx),
            }
            return;
        }
        let supported: Vec<_> = paths
            .into_iter()
            .filter(|path| {
                path.is_dir()
                    || is_audio_video(path)
                    || is_photo(path)
                    || crate::library::is_torrent(path)
            })
            .collect();
        if supported.is_empty() {
            self.show_toast("拖入的文件不受支持", cx);
        } else {
            self.add_paths(supported, true, window, cx);
        }
    }

    pub(super) fn can_ab_loop(&self) -> bool {
        self.playback.ready
            && self.slide.is_none()
            && self.playback.seekable
            && self.playback.duration > 0.0
    }

    pub(super) fn set_ab_loop_a(&mut self, cx: &mut Context<Self>) {
        if !self.can_ab_loop() {
            return;
        }
        let position = self.timeline_position().max(0.0);
        if self.control(cx, |media| media.set_ab_loop_a(Some(position))) {
            self.ab_loop_a = Some(position);
            if self.ab_loop_b.is_some_and(|b| b <= position + 0.1)
                && self.control(cx, |media| media.set_ab_loop_b(None))
            {
                self.ab_loop_b = None;
            }
            self.show_toast(format!("已设 A 点 · {}", clock(position)), cx);
        }
    }

    pub(super) fn set_ab_loop_b(&mut self, cx: &mut Context<Self>) {
        if !self.can_ab_loop() {
            return;
        }
        let position = self.timeline_position().max(0.0);
        if let Some(a) = self.ab_loop_a
            && position <= a + 0.1
        {
            self.show_toast("B 点须晚于 A 点", cx);
            return;
        }
        if self.control(cx, |media| media.set_ab_loop_b(Some(position))) {
            self.ab_loop_b = Some(position);
            if let Some(a) = self.ab_loop_a {
                self.show_toast(
                    format!("AB 区间重复 · {} – {}", clock(a), clock(position)),
                    cx,
                );
            } else {
                self.show_toast(format!("已设 B 点 · {}", clock(position)), cx);
            }
        }
    }

    pub(super) fn clear_ab_loop(&mut self, cx: &mut Context<Self>) {
        if self.ab_loop_a.is_none() && self.ab_loop_b.is_none() {
            return;
        }
        let ok_a = self.control(cx, |media| media.set_ab_loop_a(None));
        let ok_b = self.control(cx, |media| media.set_ab_loop_b(None));
        if ok_a && ok_b {
            self.ab_loop_a = None;
            self.ab_loop_b = None;
            self.show_toast("已取消 AB 重复", cx);
        }
    }

    pub(super) fn set_picture_zoom(&mut self, zoom: f32, cx: &mut Context<Self>) {
        let zoom = (zoom * 100.0).round().clamp(50.0, 200.0) / 100.0;
        if (self.picture_zoom - zoom).abs() > 0.001 {
            self.picture_zoom = zoom;
            self.show_toast(format!("画面缩放 {:.0}%", zoom * 100.0), cx);
        }
    }

    fn change_speed(&mut self, speed: f64, cx: &mut Context<Self>) {
        if self.library.speed != speed && self.control(cx, |media| media.set_speed(speed)) {
            self.library.speed = speed;
            self.save_library();
        }
    }

    fn has_modal_overlay(&self) -> bool {
        self.settings.is_some()
            || self.links.is_some()
            || self.torrent_picker.is_some()
            || self.media_info.is_some()
            || self.context_menu.is_some()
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
                picture: media.picture(),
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

    fn slide(&mut self, slider: Slider, value: f64, cx: &mut Context<Self>) {
        match slider {
            Slider::Progress => {
                let position = value * self.playback.duration;
                if self.seek_preview.replace(position) != Some(position) {
                    cx.notify();
                }
            }
            Slider::Volume => self.change_volume(value * 100.0, cx),
            slider => {
                let value = (value * 200.0 - 100.0).round() as i32;
                self.change_picture(cx, |picture| match slider {
                    Slider::Brightness => picture.brightness = value,
                    Slider::Contrast => picture.contrast = value,
                    Slider::Saturation => picture.saturation = value,
                    _ => unreachable!(),
                });
            }
        }
    }

    fn finish_slide(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.drag.take() == Some(Slider::Progress)
            && let Some(position) = self.seek_preview.take()
        {
            self.seek(position, cx);
        }
        if self.playback_menu.is_some()
            && self.menu_trigger_hovered.is_none()
            && !self.menu_popup_hovered
        {
            self.schedule_playback_menu_close(window, cx);
        }
    }

    fn slider(&self, slider: Slider, cx: &mut Context<Self>) -> gpui::Div {
        let vertical = slider == Slider::Volume;
        let duration = self.playback.duration;
        let enabled = slider != Slider::Progress || self.playback.seekable && duration > 0.0;
        let value = match slider {
            Slider::Progress if enabled => self.timeline_position() / duration,
            Slider::Progress => 0.0,
            Slider::Volume => self.displayed_volume() / 100.0,
            slider => {
                let picture = self.picture();
                let value = match slider {
                    Slider::Brightness => picture.brightness,
                    Slider::Contrast => picture.contrast,
                    Slider::Saturation => picture.saturation,
                    _ => unreachable!(),
                };
                f64::from(value + 100) / 200.0
            }
        };
        let interactive = enabled;
        let chapter_fractions: Vec<f32> = if slider == Slider::Progress && enabled {
            self.chapters
                .iter()
                .filter_map(|chapter| {
                    let frac = (chapter.seconds / duration) as f32;
                    (0.005..0.995).contains(&frac).then_some(frac)
                })
                .collect()
        } else {
            Vec::new()
        };
        let ab_a = if slider == Slider::Progress && enabled {
            self.ab_loop_a
                .map(|t| (t / duration).clamp(0.0, 1.0) as f32)
        } else {
            None
        };
        let ab_b = if slider == Slider::Progress && enabled {
            self.ab_loop_b
                .map(|t| (t / duration).clamp(0.0, 1.0) as f32)
        } else {
            None
        };
        let bounds = Rc::new(Cell::new(Bounds::default()));
        let measured = bounds.clone();
        let motion_bounds = bounds.clone();
        let release_bounds = bounds.clone();
        let moved = cx.listener(move |player, event: &MouseMoveEvent, window, cx| {
            let bounds = motion_bounds.get();
            let value = slider_fraction(bounds, event.position, vertical);
            if player.drag == Some(slider) {
                if event.dragging() {
                    player.slide(slider, value, cx);
                } else {
                    player.finish_slide(window, cx);
                }
            }
            if slider == Slider::Progress {
                let target = (!player.has_modal_overlay()
                    && player.playback_menu.is_none()
                    && (bounds.contains(&event.position) || player.drag == Some(slider)))
                    .then(|| hover_at(bounds, value, duration));
                player.hover_progress(target, cx);
            }
        });
        let released = cx.listener(move |player, event: &MouseUpEvent, window, cx| {
            if event.button == MouseButton::Left && player.drag == Some(slider) {
                let bounds = release_bounds.get();
                let value = slider_fraction(bounds, event.position, vertical);
                player.slide(slider, value, cx);
                player.finish_slide(window, cx);
                if slider == Slider::Progress {
                    let target = bounds
                        .contains(&event.position)
                        .then(|| hover_at(bounds, value, duration));
                    player.hover_progress(target, cx);
                }
            }
        });
        let exited = cx.listener(move |player, event: &MouseExitEvent, window, cx| {
            if event.pressed_button != Some(MouseButton::Left) && player.drag == Some(slider) {
                player.finish_slide(window, cx);
            }
            if slider == Slider::Progress && player.drag != Some(slider) {
                player.hover_progress(None, cx);
            }
        });
        div()
            .relative()
            .when(vertical, |this| this.w(px(24.0)).h(px(108.0)))
            .when(!vertical, |this| this.h(px(24.0)))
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
                            if !vertical
                                && let (Some(a), Some(b)) = (ab_a, ab_b)
                                && b > a
                            {
                                let start = length * a;
                                let span = length * (b - a);
                                let mut segment = fill(
                                    Bounds::new(
                                        point(bounds.left() + start, center.y - px(2.0)),
                                        size(span, px(4.0)),
                                    ),
                                    rgb(0x6c4c28),
                                );
                                segment.corner_radii = px(2.0).into();
                                window.paint_quad(segment);
                            }
                            if filled > px(0.0) {
                                let mut fill = fill(rail_bounds(filled), rgb(ACCENT));
                                fill.corner_radii = px(2.0).into();
                                window.paint_quad(fill);
                            }
                            if !vertical {
                                for &frac in &chapter_fractions {
                                    let x = bounds.left() + length * frac;
                                    window.paint_quad(fill(
                                        Bounds::centered_at(
                                            point(x, center.y),
                                            size(px(2.0), px(6.0)),
                                        ),
                                        rgb(0x8e8c89),
                                    ));
                                }
                                for marker in [ab_a, ab_b].into_iter().flatten() {
                                    let x = bounds.left() + length * marker;
                                    let mut quad = fill(
                                        Bounds::centered_at(
                                            point(x, center.y),
                                            size(px(3.0), px(10.0)),
                                        ),
                                        rgb(TEXT),
                                    );
                                    quad.corner_radii = px(1.5).into();
                                    window.paint_quad(quad);
                                }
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
                            player.change_volume(
                                player.library.volume + f64::from(dy.signum()) * 5.0,
                                cx,
                            );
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
                        let value = slider_fraction(bounds, event.position, vertical);
                        player.drag = Some(slider);
                        if slider == Slider::Progress {
                            player.hover_progress(Some(hover_at(bounds, value, duration)), cx);
                        }
                        player.slide(slider, value, cx);
                    }),
                )
            })
    }

    fn timeline(&self, cx: &mut Context<Self>) -> impl IntoElement {
        self.slider(Slider::Progress, cx)
            .flex_none()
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
                                .px_2()
                                .truncate()
                                .text_center()
                                .text_color(rgb(TEXT))
                                .child({
                                    let chapter = self
                                        .chapters
                                        .iter()
                                        .rfind(|chapter| chapter.seconds <= seconds + 0.1);
                                    match chapter {
                                        Some(chapter) => {
                                            format!("{} · {}", clock(seconds), chapter.title)
                                        }
                                        None => clock(seconds),
                                    }
                                }),
                        ),
                )
            })
    }

    fn controls(&self, fullscreen: bool, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let (play_icon, play_label) = if self.playback.ended {
            (Icon::Replay, "重播")
        } else if self.playback.ready && !self.playback.paused {
            (Icon::Pause, "暂停")
        } else {
            (Icon::Play, "播放")
        };
        let photo = self.slide.is_some();
        let timeline_top = Rc::new(Cell::new(px(0.0)));
        let play_enabled = self.playback.ready
            || self.error.is_some() && photo
            || !self.has_source() && !self.queue.items.is_empty();
        let transport = div()
            .flex()
            .items_center()
            .gap_1()
            .child(action_button(
                "previous",
                Icon::Previous,
                if photo { "上一张" } else { "上一项" },
                Previous,
                self.queue.next(-1, false).is_some(),
            ))
            .when(!photo, |this| {
                this.child(action_button(
                    "back",
                    Icon::Back,
                    &format!("后退 {} 秒", self.library.seek_backward),
                    Back,
                    self.playback.seekable && self.playback.duration > 0.0,
                ))
            })
            .child(action_button(
                "play",
                play_icon,
                play_label,
                Toggle,
                play_enabled,
            ))
            .when(!photo, |this| {
                this.child(action_button(
                    "forward",
                    Icon::Forward,
                    &format!("前进 {} 秒", self.library.seek_forward),
                    Forward,
                    self.playback.seekable && self.playback.duration > 0.0,
                ))
            })
            .child(action_button(
                "next",
                Icon::Next,
                if photo { "下一张" } else { "下一项" },
                Next,
                self.queue.next(1, false).is_some(),
            ))
            .child(action_button(
                "stop",
                Icon::Stop,
                "停止",
                Stop,
                self.has_source(),
            ))
            .child(
                div()
                    .ml_2()
                    .whitespace_nowrap()
                    .text_sm()
                    .text_color(rgb(TEXT))
                    .when(photo, |this| {
                        this.flex()
                            .items_center()
                            .gap_1()
                            .children(self.slide_position())
                    })
                    .when(!photo, |this| {
                        this.child(format!(
                            "{} / {}",
                            clock(self.timeline_position()),
                            clock(self.playback.duration)
                        ))
                    }),
            );
        let menu_button = |menu, cx: &mut Context<Self>| {
            self.playback_menu_button(menu, &timeline_top, window, cx)
        };
        let menu_buttons = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .when(photo, |this| this.children(self.rotation_buttons()))
            .when(!photo, |this| {
                let order = self.queue.order;
                let order_icon = match order {
                    PlayOrder::InOrder => Icon::PlayInOrder,
                    PlayOrder::RepeatAll => Icon::RepeatAll,
                    PlayOrder::RepeatOne => Icon::RepeatOne,
                    PlayOrder::Shuffle => Icon::Shuffle,
                    PlayOrder::Single => Icon::PlaySingle,
                };
                let next_order = order.next_cycle();
                this.child(
                    icon_button(
                        "play-order",
                        order_icon,
                        order.label(),
                        ButtonState::Transparent,
                    )
                    .on_click(cx.listener(move |player, _, _, cx| {
                        player.set_play_order(next_order, cx);
                    })),
                )
                .child(menu_button(menus::PlaybackMenu::Speed, cx))
                .child(menu_button(menus::PlaybackMenu::Picture, cx))
                .child(menu_button(menus::PlaybackMenu::Subtitles, cx))
            })
            .child(menu_button(menus::PlaybackMenu::Queue, cx))
            .when(!photo, |this| {
                this.child(menu_button(menus::PlaybackMenu::Volume, cx))
            });
        let controls = div()
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .ml_auto()
            .gap_x_1()
            .child(menu_buttons)
            .child(
                icon_button(
                    "playback-settings",
                    Icon::Settings,
                    "设置",
                    ButtonState::Transparent,
                )
                .on_click(cx.listener(|player, _, window, cx| {
                    player.open_settings(window, cx);
                })),
            )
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
                    "全屏"
                },
                Fullscreen,
                ButtonState::selected(fullscreen),
            ))
            .children(self.right_aligned_playback_menu(&timeline_top, window, cx));
        div()
            .flex()
            .flex_col()
            .flex_none()
            .px_4()
            .pt_2()
            .pb_2()
            .bg(gpui::linear_gradient(
                180.0,
                gpui::linear_color_stop(gpui::rgba(0x09090a00), 0.0),
                gpui::linear_color_stop(gpui::rgba(0x09090aed), 1.0),
            ))
            .child(
                canvas(
                    move |bounds, _, _| timeline_top.set(bounds.top()),
                    |_, (), _, _| {},
                )
                .h_0()
                .flex_none(),
            )
            .when(!photo, |this| this.child(self.timeline(cx)))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_x_2()
                    .child(transport)
                    .child(controls),
            )
    }
}

impl Render for Player {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let fullscreen = window.is_fullscreen();
        let export_available = self.can_export_video();
        let compact_tools = window.viewport_size().height < px(460.0);
        #[cfg(not(target_os = "macos"))]
        let pointer_inside = window.is_window_hovered();
        #[cfg(target_os = "macos")]
        let pointer_inside = self.pointer_inside;
        let window_controls_visible = !fullscreen && (pointer_inside || !self.has_source());
        let pointer_on_stage =
            pointer_inside && self.stage_bounds.get().contains(&window.mouse_position());
        let stage_hovered = pointer_on_stage && !self.has_modal_overlay();
        let paused_or_ended =
            self.playback.ready && (self.playback.paused || self.playback.ended);
        let toolbar_visible = self.has_source()
            && (self.drag.is_some()
                || self.playback_menu.is_some()
                || stage_hovered
                    && (!fullscreen
                        || self.fullscreen_controls_until.is_some()
                        || paused_or_ended));
        if !pointer_on_stage {
            self.fullscreen_controls_until = None;
        }
        if !toolbar_visible && self.hover.take().is_some() {
            self.request_preview();
        }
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
        } else if let Some(frame) = self.frame.as_ref() {
            let source_size = self.media.as_ref().and_then(Media::video_size);
            let image = video_image(
                frame.clone(),
                source_size,
                if self.slide.is_some() {
                    AspectRatio::Original
                } else {
                    self.library.aspect_ratio
                },
                self.actual_size,
                self.picture_zoom,
            );
            stage.child(image)
        } else if self.error.is_none() && !self.has_source() {
            stage.child(self.home(window, cx))
        } else if self.error.is_none()
            && self
                .slide
                .as_ref()
                .is_some_and(|slide| slide.loading_notice_at.is_some())
        {
            stage
        } else {
            let (heading, detail) = if let Some(error) = &self.error {
                ("无法播放", error.clone())
            } else if self.torrent.is_some() {
                let status = if self.media.is_some() {
                    self.torrent_buffering_message()
                } else {
                    "正在获取 BT 文件列表"
                };
                (status, label.to_string())
            } else if self.ed2k_download.is_some() {
                ("等待 aMule 下载完成", label.to_string())
            } else {
                ("正在载入", label.to_string())
            };
            stage
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap_3()
                .p_6()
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
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                button("open-other-file", ButtonState::Primary)
                                    .px_4()
                                    .child("打开其他媒体")
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(Open), cx)
                                    }),
                            )
                            .child(
                                styled_button("error-back-home", ButtonState::Default)
                                    .h(px(36.0))
                                    .px_4()
                                    .child("返回首页")
                                    .on_click(cx.listener(|player, _, window, cx| {
                                        player.reset_media(window, cx);
                                        player.error = None;
                                        cx.notify();
                                    })),
                            ),
                    )
                })
        };
        let caption = self.smart_caption();
        let stage = stage
            .when(audio || self.frame.is_some(), |this| {
                this.child(
                    div()
                        .id("toggle-playback")
                        .absolute()
                        .inset_0()
                        .when(toolbar_visible && !fullscreen, |this| {
                            this.top(px(TOOLBAR_HEIGHT))
                        })
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|player, event: &MouseDownEvent, _, _| {
                                player.stage_drag_origin = Some(event.position);
                                if event.click_count == 2 {
                                    player.stage_click = None;
                                }
                            }),
                        )
                        .on_mouse_move(cx.listener(|player, event: &MouseMoveEvent, window, cx| {
                            if event.pressed_button != Some(MouseButton::Left) {
                                player.stage_drag_origin = None;
                            } else if let Some(origin) = player.stage_drag_origin
                                && !window.is_fullscreen()
                                && player.drag.is_none()
                                && ((event.position.x - origin.x).abs() >= px(5.0)
                                    || (event.position.y - origin.y).abs() >= px(5.0))
                            {
                                player.stage_drag_origin = None;
                                player.stage_click = None;
                                #[cfg(target_os = "windows")]
                                if window.is_maximized() {
                                    tools::restore_for_drag(
                                        window,
                                        origin.x / window.viewport_size().width,
                                        cx,
                                    );
                                    return;
                                }
                                tools::start_window_drag(window);
                            }
                        }))
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(|player, _: &MouseUpEvent, _, _| {
                                player.stage_drag_origin = None;
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(|player, event: &MouseDownEvent, window, cx| {
                                player.open_context_menu(event.position, window, cx);
                            }),
                        )
                        .on_scroll_wheel(cx.listener(
                            |player, event: &gpui::ScrollWheelEvent, _, cx| {
                                if player.playback.ready
                                    && player.context_menu.is_none()
                                    && player.playback_menu.is_none()
                                {
                                    let dy = f32::from(event.delta.pixel_delta(px(1.0)).y);
                                    if dy != 0.0 {
                                        if event.modifiers.control {
                                            if player.has_visual() {
                                                player.set_picture_zoom(
                                                    player.picture_zoom + dy.signum() * 0.1,
                                                    cx,
                                                );
                                                cx.stop_propagation();
                                            }
                                        } else if player.slide.is_none() {
                                            player.change_volume(
                                                player.library.volume
                                                    + f64::from(dy.signum()) * 5.0,
                                                cx,
                                            );
                                            player.show_toast(
                                                format!("音量 {:.0}%", player.displayed_volume()),
                                                cx,
                                            );
                                            cx.stop_propagation();
                                        }
                                    }
                                }
                            },
                        ))
                        .on_click(cx.listener(|player, click: &gpui::ClickEvent, window, cx| {
                            if player.close_playback_menu(window) {
                                cx.notify();
                                return;
                            }
                            match click.click_count() {
                                1 => {
                                    let delay = tools::double_click_interval()
                                        .min(Duration::from_millis(150));
                                    player.stage_click =
                                        Some(cx.spawn_in(window, async move |view, cx| {
                                            cx.background_executor().timer(delay).await;
                                            let _ = view.update_in(cx, |player, window, cx| {
                                                player.toggle(window, cx)
                                            });
                                        }));
                                }
                                2 => {
                                    player.stage_click = None;
                                    if window.is_fullscreen() {
                                        player.fullscreen_controls_until = None;
                                    }
                                    window.toggle_fullscreen();
                                }
                                _ => {}
                            }
                        })),
                )
            })
            .when(
                self.has_source() && (stage_hovered || toolbar_visible) && !fullscreen,
                |this| {
                let drag_area = div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(TOOLBAR_HEIGHT));
                #[cfg(target_os = "windows")]
                let drag_area = drag_area.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|player, event: &MouseDownEvent, _, _| {
                        player.toolbar_drag = Some(event.position);
                    }),
                );
                #[cfg(target_os = "macos")]
                let drag_area = drag_area.on_mouse_down(MouseButton::Left, |_, window, _| {
                    tools::start_window_drag(window);
                });
                this.child(drag_area).child(
                    action_button(
                        "return-home",
                        Icon::Home,
                        "回到首页",
                        Stop,
                        ButtonState::Transparent,
                    )
                    .absolute()
                    .left(px(12.0))
                    .top(px((TOOLBAR_HEIGHT - 36.0) / 2.0))
                    .occlude(),
                )
            })
            .when(toolbar_visible || caption.is_some(), |this| {
                this.child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .flex_col()
                        .child({
                            let can_prev = self.queue.next(-1, false).is_some();
                            let can_next = self.queue.next(1, false).is_some();
                            fn nav_arrow(
                                id: &'static str,
                                icon: Icon,
                                label: &'static str,
                                action: impl Action,
                                enabled: bool,
                            ) -> gpui::Div {
                                div()
                                    .p_1()
                                    .rounded_lg()
                                    .bg(gpui::rgba(0x141416b0))
                                    .occlude()
                                    .child(action_button(id, icon, label, action, enabled))
                            }
                            div()
                                .flex()
                                .flex_1()
                                .min_h_0()
                                .items_center()
                                .justify_between()
                                .px_3()
                                .when(compact_tools && !fullscreen, |this| {
                                    this.pt(px(TOOLBAR_HEIGHT))
                                })
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(toolbar_visible && self.has_visual(), |this| {
                                            this.child(
                                                self.playback_tools(
                                                    export_available,
                                                    compact_tools,
                                                    cx,
                                                )
                                                .max_h_full(),
                                            )
                                        })
                                        .when(toolbar_visible && self.slide.is_some(), |this| {
                                            this.child(nav_arrow(
                                                "slide-prev-arrow",
                                                Icon::Left,
                                                "上一张",
                                                Previous,
                                                can_prev,
                                            ))
                                        }),
                                )
                                .when(toolbar_visible && self.slide.is_some(), |this| {
                                    this.child(nav_arrow(
                                        "slide-next-arrow",
                                        Icon::Right,
                                        "下一张",
                                        Next,
                                        can_next,
                                    ))
                                })
                        })
                        .child(
                            div()
                                .flex_none()
                                .when_some(caption, |this, text| {
                                    this.child(
                                        smart_subtitles::caption(text, false)
                                            .relative()
                                            .bottom_0()
                                            .mb_5(),
                                    )
                                })
                                .when(toolbar_visible, |this| {
                                    this.child(self.controls(fullscreen, window, cx).occlude())
                                }),
                        ),
                )
            });
        let player = div()
            .id("player")
            .key_context("Player")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(STAGE))
            .text_color(rgb(TEXT))
            .on_drop(cx.listener(|player, files: &ExternalPaths, window, cx| {
                player.handle_dropped_paths(files.paths().to_vec(), window, cx);
            }))
            .on_action(
                cx.listener(|player, _: &Open, window, cx| player.pick(Picker::Open, window, cx)),
            )
            .on_action(
                cx.listener(|player, _: &OpenLink, window, cx| player.open_links(window, cx)),
            )
            .on_action(cx.listener(|player, _: &OpenPhotos, window, cx| {
                player.pick(Picker::Photos, window, cx)
            }))
            .on_action(
                cx.listener(|player, _: &OpenSettings, window, cx| {
                    player.open_settings(window, cx)
                }),
            )
            .on_action(
                cx.listener(|player, _: &Previous, window, cx| player.next_item(-1, window, cx)),
            )
            .on_action(cx.listener(|player, _: &Next, window, cx| player.next_item(1, window, cx)))
            .on_action(cx.listener(|player, _: &Stop, window, cx| {
                player.stop_playback(window, cx);
            }))
            .on_action(cx.listener(|player, _: &ToggleTopmost, window, cx| {
                player.toggle_topmost(window, cx);
            }))
            .on_action(cx.listener(|player, _: &Snapshot, window, cx| player.snapshot(window, cx)))
            .on_action(
                cx.listener(|player, _: &ExtractAudio, window, cx| player.export_audio(window, cx)),
            )
            .on_action(cx.listener(|player, _: &ExportVideo, window, cx| {
                player.open_video_export(false, false, window, cx)
            }))
            .on_action(cx.listener(|player, _: &TrimVideo, window, cx| {
                player.open_video_export(false, true, window, cx)
            }))
            .on_action(cx.listener(|player, _: &ExportGif, window, cx| {
                player.open_video_export(true, true, window, cx)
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
            .on_action(cx.listener(|player, _: &ShowSubtitles, window, cx| {
                if player.playback.ready && player.slide.is_none() {
                    player.toggle_playback_menu(menus::PlaybackMenu::Subtitles, window, cx);
                }
            }))
            .on_action(cx.listener(|player, _: &Toggle, window, cx| player.toggle(window, cx)))
            .on_action(cx.listener(|player, _: &Back, window, cx| {
                if player.slide.is_some() {
                    player.next_item(-1, window, cx)
                } else {
                    player.seek(
                        player.timeline_position() - f64::from(player.library.seek_backward),
                        cx,
                    )
                }
            }))
            .on_action(cx.listener(|player, _: &Forward, window, cx| {
                if player.slide.is_some() {
                    player.next_item(1, window, cx)
                } else {
                    player.seek(
                        player.timeline_position() + f64::from(player.library.seek_forward),
                        cx,
                    )
                }
            }))
            .on_action(cx.listener(|player, _: &BackThirty, _, cx| {
                player.seek(player.timeline_position() - 30.0, cx);
            }))
            .on_action(cx.listener(|player, _: &ForwardThirty, _, cx| {
                player.seek(player.timeline_position() + 30.0, cx);
            }))
            .on_action(cx.listener(|player, _: &StepBack, _, cx| {
                if player.playback.video && !player.album_art {
                    player.control(cx, |media| media.step_frame(false));
                }
            }))
            .on_action(cx.listener(|player, _: &StepForward, _, cx| {
                if player.playback.video && !player.album_art {
                    player.control(cx, |media| media.step_frame(true));
                }
            }))
            .on_action(cx.listener(|player, _: &VolumeUp, _, cx| {
                if player.slide.is_none() {
                    player.change_volume(player.library.volume + 5.0, cx);
                    player.show_toast(format!("音量 {:.0}%", player.displayed_volume()), cx);
                }
            }))
            .on_action(cx.listener(|player, _: &VolumeDown, _, cx| {
                if player.slide.is_none() {
                    player.change_volume(player.library.volume - 5.0, cx);
                    player.show_toast(format!("音量 {:.0}%", player.displayed_volume()), cx);
                }
            }))
            .on_action(cx.listener(|player, _: &Mute, _, cx| player.mute(cx)))
            .on_action(cx.listener(|player, _: &Fullscreen, window, _| {
                player.fullscreen_controls_until = None;
                window.toggle_fullscreen();
            }))
            .on_action(cx.listener(|player, _: &ToggleEnhance, _, cx| {
                if player.is_active_video() {
                    player.change_picture(cx, |picture| picture.enhanced = !picture.enhanced);
                }
            }))
            .on_action(cx.listener(|player, _: &LeaveFullscreen, window, cx| {
                let active_media = player.playback.ready || player.frame.is_some();
                if player.media_info.take().is_some()
                    || player.close_context_menu()
                    || player.close_playback_menu(window)
                    || std::mem::take(&mut player.home_menu_open)
                {
                    cx.notify();
                } else if window.is_fullscreen() {
                    player.fullscreen_controls_until = None;
                    window.toggle_fullscreen();
                } else if player.error.is_some() {
                    if !active_media {
                        player.reset_media(window, cx);
                    }
                    player.error = None;
                    cx.notify();
                }
            }))
            .child(
                div().flex().flex_col().flex_1().min_h_0().child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .child(stage)
                        .on_children_prepainted({
                            let stage_bounds = self.stage_bounds.clone();
                            move |children, _, _| stage_bounds.set(children[0])
                        }),
                ),
            )
            .when_some(self.export_progress(cx), |this, progress| {
                this.child(progress)
            })
            .when_some(
                self.snapshot_notice
                    .as_ref()
                    .map(|(text, _)| text.as_str())
                    .or(self.notice.as_deref())
                    .or_else(|| {
                        (self.frame.is_some() || audio)
                            .then_some(self.error.as_deref())
                            .flatten()
                    })
                    .or_else(|| {
                        ((self.frame.is_some() || audio)
                            && self.torrent.is_some()
                            && self.playback.buffering)
                            .then(|| self.torrent_buffering_message())
                    }),
                |this, message| {
                    this.child(
                        div()
                            .px_5()
                            .py_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .text_color(rgb(MUTED))
                            .child(message.to_owned()),
                    )
                },
            );
        let moved = cx.listener(move |player, event: &MouseMoveEvent, _, cx| {
            let inside = player.stage_bounds.get().contains(&event.position);
            if inside != stage_hovered {
                cx.notify();
            }
            if fullscreen && inside {
                let until = Instant::now() + Duration::from_secs(2);
                if player.fullscreen_controls_until.replace(until).is_none() {
                    cx.notify();
                }
            }
        });
        let root = div().relative().size_full().child(player).child(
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
        );
        #[cfg(target_os = "windows")]
        let root = root
            .on_mouse_move(cx.listener(|player, event: &MouseMoveEvent, window, cx| {
                if event.pressed_button != Some(MouseButton::Left) || window.is_fullscreen() {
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
        let root = if let Some(input) = &self.links {
            root.child(self.link_panel(input, cx))
        } else {
            root.when_some(self.torrent_picker.as_ref(), |this, picker| {
                this.child(self.torrent_file_panel(picker, cx))
            })
        };
        root.when(window_controls_visible, |this| {
            this.child(self.window_controls(window, cx))
        })
        .when(!self.has_source() && !fullscreen, |this| {
            this.child(self.home_menu(cx))
        })
        .when_some(self.context_menu.as_ref(), |this, menu| {
            this.child(self.render_context_menu(menu, window, cx))
        })
        .when_some(self.media_info.as_ref(), |this, modal| {
            this.child(self.render_media_info_modal(modal, cx))
        })
        .when_some(self.settings.as_ref(), |this, settings| {
            this.child(self.settings_panel(settings, cx))
        })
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
    fn toggle_topmost(&mut self, window: &Window, cx: &mut Context<Self>) {
        match tools::set_topmost(window, !self.topmost) {
            Ok(()) => self.topmost = !self.topmost,
            Err(error) => self.notice = Some(format!("无法切换窗口置顶 · {error}")),
        }
        cx.notify();
    }

    fn window_controls(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let (maximize_icon, maximize_label) = if window.is_maximized() {
            (Icon::RestoreWindow, "还原窗口")
        } else {
            (Icon::MaximizeWindow, "最大化")
        };
        let window_button = |id, icon, label| {
            icon_button_with_size(id, icon, label, ButtonState::Transparent, px(16.0))
                .size(px(WINDOW_BUTTON_SIZE))
        };
        div()
            .absolute()
            .top_0()
            .right_0()
            .w(px(WINDOW_CONTROLS_WIDTH))
            .h(px(TOOLBAR_HEIGHT))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .flex()
                    .gap_1()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        icon_button_with_size(
                            "window-topmost",
                            Icon::Pin,
                            if self.topmost {
                                "取消置顶"
                            } else {
                                "窗口置顶"
                            },
                            if self.topmost {
                                ButtonState::ActiveTransparent
                            } else {
                                ButtonState::Transparent
                            },
                            px(16.0),
                        )
                        .size(px(WINDOW_BUTTON_SIZE))
                        .on_click(cx.listener(|player, _, window, cx| {
                            player.toggle_topmost(window, cx);
                        })),
                    )
                    .child(
                        window_button("window-minimize", Icon::Minus, "最小化")
                            .on_click(|_, window, _| tools::minimize_window(window)),
                    )
                    .child(
                        window_button("window-maximize", maximize_icon, maximize_label).on_click(
                            |_, window, cx| {
                                tools::toggle_maximized(window);
                                cx.refresh_windows();
                            },
                        ),
                    )
                    .child(
                        window_button("window-close", Icon::Close, "关闭窗口").on_click(
                            cx.listener(|player, _, window, cx| {
                                if player.request_close(window, cx) {
                                    window.remove_window();
                                }
                            }),
                        ),
                    ),
            )
    }

    fn playback_tools(
        &self,
        export_available: bool,
        compact: bool,
        cx: &Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let tool =
            |button: gpui::Stateful<gpui::Div>| button.when(compact, |this| this.h(px(24.0)));
        div()
            .id("playback-tools")
            .flex()
            .flex_col()
            .items_center()
            .gap_1()
            .when(compact, |this| this.gap_0p5())
            .p_1()
            .rounded_lg()
            .bg(gpui::rgba(0x141416b0))
            .overflow_y_scroll()
            .occlude()
            .when(self.has_visual(), |this| {
                this.child(tool(action_button(
                    "snapshot",
                    Icon::Camera,
                    "保存截图",
                    Snapshot,
                    true,
                )))
                .when(self.audio_export_source().is_some(), |this| {
                    this.child(tool(action_button(
                        "extract-audio",
                        Icon::ExportAudio,
                        "提取音轨",
                        ExtractAudio,
                        self.export_state.is_none(),
                    )))
                })
                .when(export_available, |this| {
                    let gif_open = self.video_export_is_gif(cx);
                    let video_open = self.video_export.is_some() && !gif_open;
                    this.child(tool(action_button(
                        "export-video",
                        Icon::ExportVideo,
                        "导出视频",
                        ExportVideo,
                        ButtonState::selected(video_open),
                    )))
                    .child(tool(action_button(
                        "export-gif",
                        Icon::Gif,
                        "导出 GIF",
                        ExportGif,
                        ButtonState::selected(gif_open),
                    )))
                })
                    .when(self.slide.is_none(), |this| {
                        this.child(tool(action_button(
                            "mini-window",
                            Icon::PictureInPicture,
                            if self.mini.is_some() {
                                "关闭画中画"
                            } else {
                                "打开画中画"
                            },
                            PictureInPicture,
                            ButtonState::selected(self.mini.is_some()),
                        )))
                    })
                },
            )
    }
}

#[derive(Clone, Copy)]
enum ButtonState {
    Default,
    Transparent,
    ActiveTransparent,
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
            Self::Default | Self::Transparent => TEXT,
            Self::Selected | Self::ActiveTransparent => ACCENT,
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

fn fit_video_bounds(
    bounds: Bounds<Pixels>,
    frame_size: Size<DevicePixels>,
    source_size: Option<(i64, i64)>,
    aspect_ratio: AspectRatio,
    actual_size: bool,
    zoom: f32,
) -> Bounds<Pixels> {
    let zoom = zoom.clamp(0.5, 2.0);
    let fit = match (actual_size, aspect_ratio) {
        (true, _) => ObjectFit::ScaleDown,
        (_, AspectRatio::Fill) => ObjectFit::Cover,
        _ => ObjectFit::Contain,
    };
    let dimensions = if !actual_size {
        if let Some((width, height)) = aspect_ratio.dimensions() {
            size(DevicePixels(width), DevicePixels(height))
        } else if let Some((width, height)) = source_size
            && let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height))
            && w > 0
            && h > 0
        {
            size(DevicePixels(w), DevicePixels(h))
        } else {
            frame_size
        }
    } else {
        frame_size
    };
    let mut painted = fit.get_bounds(bounds, dimensions);
    if !actual_size {
        // Snap sub-2px rounding seams to the exact viewport edge so neither Contain
        // aspect rounding nor integer frame sizing leaves a 1px dark line on right/bottom.
        let gap_x = bounds.size.width - painted.size.width;
        if gap_x >= px(0.0) && gap_x <= px(2.0) {
            painted.origin.x = bounds.origin.x;
            painted.size.width = bounds.size.width;
        }
        let gap_y = bounds.size.height - painted.size.height;
        if gap_y >= px(0.0) && gap_y <= px(2.0) {
            painted.origin.y = bounds.origin.y;
            painted.size.height = bounds.size.height;
        }
    }
    if (zoom - 1.0).abs() > 0.001 {
        Bounds::centered_at(
            painted.center(),
            size(painted.size.width * zoom, painted.size.height * zoom),
        )
    } else {
        painted
    }
}

fn video_image(
    frame: Arc<RenderImage>,
    source_size: Option<(i64, i64)>,
    aspect_ratio: AspectRatio,
    actual_size: bool,
    zoom: f32,
) -> gpui::AnyElement {
    let frame_size = frame.size(0);
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let painted =
                fit_video_bounds(bounds, frame_size, source_size, aspect_ratio, actual_size, zoom);
            if let Err(error) = window.paint_image(painted, Default::default(), frame, 0, false) {
                eprintln!("无法绘制视频画面 · {error}");
            }
        },
    )
    .absolute()
    .inset_0()
    .size_full()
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
            ButtonState::Transparent | ButtonState::ActiveTransparent => this
                .cursor_pointer()
                .hover(|style| style.bg(gpui::rgba(0xffffff14))),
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

fn styled_button(id: impl Into<ElementId>, state: ButtonState) -> gpui::Stateful<gpui::Div> {
    let btn = button(id, state).h(px(30.0)).px_2p5().border_1();
    match state {
        ButtonState::Default => btn
            .border_color(gpui::rgba(0xffffff18))
            .bg(gpui::rgba(0xffffff10))
            .hover(|style| {
                style
                    .bg(gpui::rgba(0xffffff1e))
                    .border_color(gpui::rgba(0xffffff2c))
            }),
        ButtonState::Selected => btn
            .border_color(rgb(ACCENT))
            .bg(gpui::rgba(0xf4a26124))
            .text_color(rgb(ACCENT))
            .hover(|style| style.bg(gpui::rgba(0xf4a26136))),
        ButtonState::Disabled => btn
            .border_color(gpui::rgba(0xffffff10))
            .bg(gpui::rgba(0xffffff05)),
        _ => btn.border_color(gpui::rgba(0x00000000)),
    }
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
    icon_button_with_size(id, icon, label, state, px(22.0))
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
        .w(px(38.0))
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

fn slider_fraction(bounds: Bounds<Pixels>, position: Point<Pixels>, vertical: bool) -> f64 {
    let (offset, length) = if vertical {
        (bounds.bottom() - position.y, bounds.size.height)
    } else {
        (position.x - bounds.left(), bounds.size.width)
    };
    if length <= px(0.0) {
        return 0.0;
    }
    let value = offset / length;
    if value.is_finite() {
        f64::from(value.clamp(0.0, 1.0))
    } else {
        0.0
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slider_fraction_handles_zero_bounds_without_nan() {
        let zero = Bounds::default();
        assert_eq!(slider_fraction(zero, point(px(10.0), px(10.0)), false), 0.0);
        assert_eq!(slider_fraction(zero, point(px(10.0), px(10.0)), true), 0.0);
    }

    #[test]
    fn fit_video_bounds_snaps_sub_2px_edge_seams() {
        // 16:9 video in a 1050x590 viewport leaves a 1.11px rounding gap; must snap flush.
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(1050.0), px(590.0)));
        let painted = fit_video_bounds(
            bounds,
            size(DevicePixels(1049), DevicePixels(590)),
            Some((1920, 1080)),
            AspectRatio::Original,
            false,
            1.0,
        );
        assert_eq!(painted, bounds);

        // 16:9 video in a 1120x631 viewport leaves a 1px bottom gap; must snap flush.
        let tall = Bounds::new(point(px(0.0), px(0.0)), size(px(1120.0), px(631.0)));
        let painted_tall = fit_video_bounds(
            tall,
            size(DevicePixels(1120), DevicePixels(630)),
            Some((1920, 1080)),
            AspectRatio::Original,
            false,
            1.0,
        );
        assert_eq!(painted_tall, tall);

        // Genuine letterboxing (e.g. 16:9 in 1040x680) must NOT be stretched.
        let letterbox = Bounds::new(point(px(0.0), px(0.0)), size(px(1040.0), px(680.0)));
        let painted_lb = fit_video_bounds(
            letterbox,
            size(DevicePixels(1040), DevicePixels(585)),
            Some((1920, 1080)),
            AspectRatio::Original,
            false,
            1.0,
        );
        assert_eq!(painted_lb.size.width, px(1040.0));
        assert!((f32::from(painted_lb.size.height) - 585.0).abs() < 0.5);
    }
}
