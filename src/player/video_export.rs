use std::{cell::Cell, rc::Rc};

use gpui::{Bounds, KeyDownEvent, Pixels, TitlebarOptions, WindowBounds, WindowOptions, canvas};

use super::{export::ExportJob, *};
use crate::{
    library::file_name,
    media::{ExportFormat, VideoExport},
};

const RESOLUTIONS: [i64; 7] = [0, 2160, 1440, 1080, 720, 480, 360];
const FRAME_RATES: [Option<u32>; 7] = [
    None,
    Some(24),
    Some(25),
    Some(30),
    Some(50),
    Some(60),
    Some(12),
];
const QUALITIES: [(u8, &str); 3] = [(20, "标准"), (16, "高画质"), (26, "较小体积")];
const TARGET_OVERHEAD: f64 = 8_000_000.0 * 0.98;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Width,
    Height,
    Target,
    Start,
    End,
}

struct Settings {
    resolution: usize,
    width: String,
    height: String,
    frame_rate: usize,
    quality: usize,
    target_mode: bool,
    target: String,
    keep_audio: bool,
    gif: bool,
    start: String,
    end: String,
}

impl Settings {
    fn dimensions(&self, source: (i64, i64)) -> Result<(i64, i64), String> {
        let (width, height) = source;
        let Some(&edge) = RESOLUTIONS.get(self.resolution) else {
            let parse = |value: &str| {
                value
                    .parse::<i64>()
                    .ok()
                    .filter(|edge| (2..=8192).contains(edge) && edge % 2 == 0)
                    .ok_or_else(|| "宽和高必须是 2 至 8192 之间的偶数".to_owned())
            };
            return Ok((parse(&self.width)?, parse(&self.height)?));
        };
        let scale = if edge == 0 {
            1.0
        } else {
            ((edge * 16 / 9) as f64 / width.max(height) as f64)
                .min(edge as f64 / width.min(height) as f64)
        };
        let even = |edge| ((edge as f64 * scale / 2.0).round() as i64 * 2).max(2);
        Ok((even(width), even(height)))
    }

    fn apply(&self, mut video: VideoExport) -> Result<VideoExport, String> {
        video.size = self.dimensions(video.size)?;
        let start = self.start.parse::<f64>().map_err(|_| "请输入片段起点")?;
        let end = if self.end.is_empty() {
            video.duration
        } else {
            self.end.parse::<f64>().map_err(|_| "请输入片段终点")?
        };
        if !(0.0 <= start && start < end && end <= video.duration) {
            return Err(format!(
                "片段范围须在 0 至 {:.3} 秒之间，终点须晚于起点",
                video.duration
            ));
        }
        video.start = start;
        video.length = end - start;
        video.gif = self.gif;
        video.fps = FRAME_RATES[self.frame_rate];
        video.crf = QUALITIES[self.quality].0;
        if self.gif || !self.keep_audio {
            video.audio_track = None;
        }
        if self.target_mode && !self.gif {
            let mb = self
                .target
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .ok_or("请输入大于 0 的目标大小（MB）")?;
            let bitrate = mb * TARGET_OVERHEAD / video.length;
            let minimum = if video.audio_track.is_some() {
                96_000.0
            } else {
                64_000.0
            };
            if bitrate < minimum {
                let minimum_mb = (minimum * video.length / TARGET_OVERHEAD * 100.0).ceil() / 100.0;
                return Err(format!("目标大小至少为 {minimum_mb:.2} MB"));
            }
            if bitrate > f64::from(i32::MAX) {
                return Err("目标大小对应的码率过高".into());
            }
            video.bitrate = Some(bitrate as u32);
        }
        Ok(video)
    }

    fn value_mut(&mut self, field: Field) -> &mut String {
        match field {
            Field::Width => &mut self.width,
            Field::Height => &mut self.height,
            Field::Target => &mut self.target,
            Field::Start => &mut self.start,
            Field::End => &mut self.end,
        }
    }

    fn extension(&self) -> &'static str {
        if self.gif { "gif" } else { "mp4" }
    }
}

pub(super) struct VideoExportWindow {
    focus: FocusHandle,
    engine: Arc<Mpv>,
    input: PathBuf,
    video: VideoExport,
    source_fps: f64,
    audio_label: Option<String>,
    settings: Settings,
    editing: Option<(Field, bool)>,
    range_bounds: Rc<Cell<Bounds<Pixels>>>,
    dragging_range: Option<bool>,
    path: Option<PathBuf>,
    choosing_path: bool,
    job: Option<ExportJob>,
    percent: u8,
    message: Option<String>,
    saved: Option<(PathBuf, u64)>,
}

impl Player {
    fn video_export_spec(&self) -> Option<(&std::path::Path, VideoExport)> {
        let (path, media) = self.local_video()?;
        let duration = self.playback.duration;
        let size = media.video_size()?;
        if !duration.is_finite() || duration <= 0.0 || size.0 <= 0 || size.1 <= 0 {
            return None;
        }
        Some((
            path,
            VideoExport {
                size,
                duration,
                rotation: media.video_rotation()?,
                video_track: media.video_track()?,
                audio_track: self.selected_audio().map(|track| track.id),
                bitrate: None,
                fps: None,
                crf: QUALITIES[0].0,
                start: 0.0,
                length: duration,
                gif: false,
            },
        ))
    }

    pub(super) fn can_export_video(&self) -> bool {
        self.video_export_spec().is_some()
    }

    pub(super) fn video_export_is_gif(&self, cx: &gpui::App) -> bool {
        self.video_export
            .and_then(|handle| handle.read_with(cx, |view, _| view.settings.gif).ok())
            .unwrap_or(false)
    }

    pub(super) fn open_video_export(
        &mut self,
        gif: bool,
        trim: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let spec = self.video_export_spec().map(|(input, mut video)| {
            video.gif = gif;
            if gif || trim {
                video.start = self
                    .playback
                    .position
                    .clamp(0.0, (video.duration - 1.0).max(0.0));
                video.length = if gif {
                    5.0_f64.min(video.duration - video.start)
                } else {
                    (video.duration - video.start).max(0.0)
                };
            }
            let source_fps = self.media.as_ref().map_or(0.0, |m| m.number(c"container-fps"));
            let audio_label = self.selected_audio().map(|track| track.label.clone());
            (input.to_owned(), video, source_fps, audio_label)
        });
        if let Some(handle) = self.video_export {
            let _ = handle.update(cx, |view, window, cx| {
                if view.enabled()
                    && let Some((input, video, source_fps, audio_label)) = spec
                {
                    view.reset_source(input, video, source_fps, audio_label);
                    cx.notify();
                }
                window.activate_window();
            });
            cx.notify();
            return;
        }
        let (Some((input, video, source_fps, audio_label)), Ok(engine)) = (spec, &self.engine)
        else {
            return;
        };
        let engine = engine.clone();
        let display_id = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display_id, size(px(680.0), px(580.0)), cx);
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            if let Ok(Some(existing)) = owner.read_with(cx, |player, _| player.video_export) {
                let _ = existing.update(cx, |_, window, _| window.activate_window());
                return;
            }
            let window_owner = owner.clone();
            let window = cx.open_window(
                WindowOptions {
                    titlebar: Some(TitlebarOptions {
                        title: Some("视频导出 · Solo Player".into()),
                        ..Default::default()
                    }),
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(600.0), px(540.0))),
                    display_id,
                    ..Default::default()
                },
                |window, cx| {
                    #[cfg(target_os = "windows")]
                    crate::set_window_icon(window);
                    cx.new(|cx| {
                        let focus = cx.focus_handle();
                        focus.focus(window);
                        let view = cx.weak_entity();
                        window.on_window_should_close(cx, move |_, cx| {
                            if view
                                .update(cx, |view: &mut VideoExportWindow, cx| {
                                    if let Some(job) = &view.job {
                                        job.cancel();
                                        cx.notify();
                                        return true;
                                    }
                                    view.choosing_path
                                })
                                .unwrap_or(false)
                            {
                                return false;
                            }
                            let owner = window_owner.clone();
                            cx.defer(move |cx| {
                                let _ = owner.update(cx, |player, cx| {
                                    player.video_export = None;
                                    cx.notify();
                                });
                            });
                            true
                        });
                        Self::new_window(focus, engine, input, video, source_fps, audio_label)
                    })
                },
            );
            // The export window has a different entity and does not follow playback changes.
            let _ = owner.update(cx, |player, cx| {
                match window {
                    Ok(window) => player.video_export = Some(window),
                    Err(error) => player.notice = Some(format!("无法打开视频导出窗口 · {error}")),
                }
                cx.notify();
            });
        });
    }

    fn new_window(
        focus: FocusHandle,
        engine: Arc<Mpv>,
        input: PathBuf,
        video: VideoExport,
        source_fps: f64,
        audio_label: Option<String>,
    ) -> VideoExportWindow {
        VideoExportWindow {
            focus,
            engine,
            input,
            video,
            source_fps,
            audio_label,
            settings: Settings::from_video(video),
            editing: None,
            range_bounds: Rc::new(Cell::new(Bounds::default())),
            dragging_range: None,
            path: None,
            choosing_path: false,
            job: None,
            percent: 0,
            message: None,
            saved: None,
        }
    }
}

impl Settings {
    fn from_video(video: VideoExport) -> Self {
        let (width, height) = video.size;
        Self {
            resolution: if video.gif { RESOLUTIONS.len() - 1 } else { 0 },
            width: (width + width % 2).to_string(),
            height: (height + height % 2).to_string(),
            frame_rate: if video.gif { FRAME_RATES.len() - 1 } else { 0 },
            quality: 0,
            target_mode: false,
            target: String::new(),
            keep_audio: video.audio_track.is_some(),
            gif: video.gif,
            start: format!("{:.3}", (video.start * 1000.0).floor() / 1000.0),
            end: if video.start + video.length >= video.duration {
                String::new()
            } else {
                format!(
                    "{:.3}",
                    ((video.start + video.length) * 1000.0).floor() / 1000.0
                )
            },
        }
    }
}

impl VideoExportWindow {
    fn reset_source(
        &mut self,
        input: PathBuf,
        video: VideoExport,
        source_fps: f64,
        audio_label: Option<String>,
    ) {
        self.input = input;
        self.video = video;
        self.source_fps = source_fps;
        self.audio_label = audio_label;
        self.settings = Settings::from_video(video);
        self.editing = None;
        self.dragging_range = None;
        self.path = None;
        self.percent = 0;
        self.message = None;
        self.saved = None;
    }

    fn clear_export_status(&mut self) {
        self.saved = None;
        self.percent = 0;
        self.message = None;
    }
}

impl Player {
    pub(super) fn close_video_export(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.video_export.take() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }
}

impl VideoExportWindow {
    fn enabled(&self) -> bool {
        self.job.is_none() && !self.choosing_path
    }

    fn output(&self) -> PathBuf {
        if let Some(path) = &self.path {
            return path.with_extension(self.settings.extension());
        }
        let stem = self.input.file_stem().unwrap_or_default().to_string_lossy();
        let extension = self.settings.extension();
        let name = match self.settings.dimensions(self.video.size) {
            Ok((width, height)) => format!("{stem} - {width}x{height}.{extension}"),
            Err(_) => format!("{stem} - 导出.{extension}"),
        };
        self.input.with_file_name(name)
    }

    fn choose_path(&mut self, window: &Window, cx: &mut Context<Self>) {
        let output = self.output();
        let target = cx.prompt_for_new_path(
            output.parent().expect("absolute output path"),
            output.file_name().and_then(|name| name.to_str()),
        );
        self.choosing_path = true;
        self.editing = None;
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let target = target.await;
            let _ = view.update_in(cx, |view, window, cx| {
                view.choosing_path = false;
                view.focus.focus(window);
                match target {
                    Ok(Ok(Some(path))) => {
                        view.path = Some(path);
                        view.clear_export_status();
                    }
                    Ok(Err(error)) => view.message = Some(format!("无法打开保存对话框 · {error}")),
                    _ => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start(&mut self, window: &Window, cx: &mut Context<Self>) {
        if !self.enabled() {
            return;
        }
        let result = self.settings.apply(self.video).and_then(|video| {
            ExportJob::start(
                self.engine.clone(),
                self.input.clone(),
                self.output(),
                ExportFormat::Video(video),
            )
            .map_err(|error| format!("无法启动导出 · {error}"))
        });
        self.editing = None;
        self.saved = None;
        self.percent = 0;
        match result {
            Ok(job) => {
                self.job = Some(job);
                self.message = None;
                cx.spawn_in(window, async move |view, cx| {
                    loop {
                        cx.background_executor()
                            .timer(Duration::from_millis(110))
                            .await;
                        if !matches!(view.update_in(cx, |view, _, cx| view.poll(cx)), Ok(true)) {
                            break;
                        }
                    }
                })
                .detach();
            }
            Err(error) => self.message = Some(error),
        }
        cx.notify();
    }

    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let job = self.job.as_mut().expect("running video export");
        if let Some(result) = job.poll() {
            self.message = match result {
                Ok(Some(bytes)) => {
                    self.percent = 100;
                    self.saved = Some((job.output.clone(), bytes));
                    None
                }
                Ok(None) => Some("已取消导出".into()),
                Err(error) => Some(format!("导出失败 · {error}")),
            };
            self.job = None;
            cx.notify();
            return false;
        }
        let percent = job.percent();
        if self.percent != percent {
            self.percent = percent;
            cx.notify();
        }
        true
    }

    fn key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.key == "escape" {
            if self.editing.take().is_some() {
                cx.notify();
            } else if let Some(job) = &self.job {
                job.cancel();
                cx.notify();
            }
            return;
        }
        if !self.enabled() {
            return;
        }
        if key.key == "enter" {
            if self.editing.take().is_some() {
                cx.notify();
            } else {
                self.start(window, cx);
            }
            return;
        }
        let Some((field, replace)) = self.editing else {
            return;
        };
        if key.key == "a" && (key.modifiers.control || key.modifiers.platform) {
            self.editing = Some((field, true));
        } else {
            let value = self.settings.value_mut(field);
            if key.key == "backspace" {
                if replace {
                    value.clear();
                } else {
                    value.pop();
                }
            } else if let Some(text) = key.key_char.as_deref()
                && (text.len() == 1 && text.as_bytes()[0].is_ascii_digit()
                    || matches!(field, Field::Target | Field::Start | Field::End)
                        && text == "."
                        && (replace || !value.contains('.')))
                && (replace || value.len() < 10)
            {
                if replace {
                    value.clear();
                }
                value.push_str(text);
            } else {
                return;
            }
            self.editing = Some((field, false));
            self.clear_export_status();
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn numeric(
        &self,
        field: Field,
        text: &str,
        placeholder: &str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let focused = self.editing.is_some_and(|(active, _)| active == field);
        let selected = self.editing == Some((field, true));
        let value = if text.is_empty() {
            placeholder.to_owned()
        } else if focused && !selected {
            format!("{text}▏")
        } else {
            text.to_owned()
        };
        div()
            .id(("export-number", field as u64))
            .h(px(34.0))
            .w(px(94.0))
            .px_2()
            .overflow_hidden()
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { ACCENT } else { BORDER }))
            .bg(rgb(if selected { SELECTED } else { STAGE }))
            .text_color(rgb(if text.is_empty() { MUTED } else { TEXT }))
            .child(div().min_w_0().truncate().child(value))
            .when(self.enabled(), |this| {
                this.cursor_text()
                    .on_click(cx.listener(move |view, _, window, cx| {
                        view.focus.focus(window);
                        view.editing = Some((field, true));
                        cx.notify();
                    }))
            })
    }

    fn control_button(
        &self,
        id: &'static str,
        icon: Icon,
        hint: &str,
        state: impl Into<ButtonState>,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> gpui::Stateful<gpui::Div> {
        let state = state.into();
        let enabled = !matches!(state, ButtonState::Disabled);
        icon_button(id, icon, hint.to_owned(), state).when(enabled, |this| {
            this.on_click(cx.listener(move |view, _, window, cx| {
                view.editing = None;
                on_click(view, window, cx);
                cx.notify();
            }))
        })
    }

    fn options(
        &self,
        id: &'static str,
        label: &str,
        selected: usize,
        labels: impl IntoIterator<Item = impl Into<SharedString>>,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Settings, usize) + Copy + 'static,
    ) -> gpui::Div {
        row(label).items_start().child(
            div()
                .flex()
                .flex_1()
                .flex_wrap()
                .min_w_0()
                .gap_1()
                .children(labels.into_iter().enumerate().map(|(index, text)| {
                    let state = match (self.enabled(), selected == index) {
                        (_, true) => ButtonState::Selected,
                        (true, false) => ButtonState::Default,
                        (false, false) => ButtonState::Disabled,
                    };
                    styled_button((id, index), state)
                        .h(px(32.0))
                        .child(text.into())
                        .when(self.enabled(), |this| {
                            this.on_click(cx.listener(move |view, _, _, cx| {
                                view.editing = None;
                                change(&mut view.settings, index);
                                view.clear_export_status();
                                cx.notify();
                            }))
                        })
                        .when(!self.enabled(), |this| this.cursor_default())
                })),
        )
    }
}

impl VideoExportWindow {
    fn parsed_range(&self) -> (f64, f64) {
        let duration = self.video.duration.max(0.001);
        let start = self
            .settings
            .start
            .parse::<f64>()
            .unwrap_or(0.0)
            .clamp(0.0, (duration - 0.1).max(0.0));
        let end = if self.settings.end.is_empty() {
            duration
        } else {
            self.settings
                .end
                .parse::<f64>()
                .unwrap_or(duration)
                .clamp((start + 0.1).min(duration), duration)
        };
        (start, end)
    }

    fn set_range(&mut self, start: f64, end: f64, cx: &mut Context<Self>) {
        let duration = self.video.duration.max(0.0);
        let start = start.clamp(0.0, (duration - 0.1).max(0.0));
        let end = end.clamp((start + 0.1).min(duration), duration);
        self.settings.start = format!("{:.1}", start);
        self.settings.end = if (end - duration).abs() < 0.05 {
            String::new()
        } else {
            format!("{:.1}", end)
        };
        self.clear_export_status();
        cx.notify();
    }

    fn range_fraction(&self, x: Pixels) -> f32 {
        let bounds = self.range_bounds.get();
        let width = f32::from(bounds.size.width).max(1.0);
        (f32::from(x - bounds.left()) / width).clamp(0.0, 1.0)
    }

    fn update_range_from_x(&mut self, x: Pixels, is_start: bool, cx: &mut Context<Self>) {
        let fraction = f64::from(self.range_fraction(x));
        let time = fraction * self.video.duration;
        let (start, end) = self.parsed_range();
        if is_start {
            self.set_range(time.min((end - 0.5).max(0.0)), end, cx);
        } else {
            self.set_range(start, time.max((start + 0.5).min(self.video.duration)), cx);
        }
    }
}

impl Render for VideoExportWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &self.settings;
        let video = self.video;
        let (range_start, range_end) = self.parsed_range();
        let clip_duration = (range_end - range_start).max(0.0);
        let start_frac = if video.duration > 0.0 {
            (range_start / video.duration).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let end_frac = if video.duration > 0.0 {
            (range_end / video.duration).clamp(start_frac as f64, 1.0) as f32
        } else {
            1.0
        };
        let resolutions = RESOLUTIONS
            .into_iter()
            .map(|edge| match edge {
                0 => "原始尺寸".into(),
                2160 => "4K".into(),
                edge => format!("{edge}p"),
            })
            .chain(std::iter::once("自定义".into()));
        let source_fps = if self.source_fps > 0.0 {
            format!(" · {:.2} FPS", self.source_fps)
        } else {
            String::new()
        };
        let fps = FRAME_RATES
            .map(|fps| fps.map_or_else(|| "跟随源视频".into(), |fps| format!("{fps} FPS")));
        let dimensions = settings.dimensions(video.size).ok();
        let (source_width, source_height) = video.size;
        let output = self.output();
        let can_start = self.enabled() && settings.apply(video).is_ok();
        let active = self.job.is_some();
        let cancelling = self.job.as_ref().is_some_and(ExportJob::cancelling);
        let export_label = if settings.gif {
            "导出 GIF"
        } else {
            "导出视频"
        };
        div()
            .id("video-export-window")
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(|view, event, window, cx| view.key_down(event, window, cx)))
            .on_mouse_move(cx.listener(|view, event: &gpui::MouseMoveEvent, _, cx| {
                if let Some(is_start) = view.dragging_range {
                    if event.pressed_button != Some(MouseButton::Left) {
                        view.dragging_range = None;
                        return;
                    }
                    view.update_range_from_x(event.position.x, is_start, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|view, _: &gpui::MouseUpEvent, _, _| {
                    view.dragging_range = None;
                }),
            )
            .flex()
            .flex_col()
            .bg(rgb(SURFACE))
            .text_color(rgb(TEXT))
            .p_5()
            .gap_3()
            .child(
                card()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(div().text_xs().text_color(rgb(MUTED)).child("源视频"))
                            .child(
                                div()
                                    .text_base()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .truncate()
                                    .child(file_name(&self.input)),
                            ),
                    )
                    .child(div().flex_none().text_xs().text_color(rgb(MUTED)).child(
                        format!(
                            "{source_width} × {source_height}{source_fps} · {}",
                            clock(video.duration)
                        ),
                    )),
            )
            .child(
                div()
                    .id("video-export-settings")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        card()
                            .text_sm()
                            .gap_2()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child("片段范围"),
                                            )
                                            .child(div().text_xs().text_color(rgb(ACCENT)).child(
                                                format!(
                                                    "{} → {} (时长 {})",
                                                    clock(range_start),
                                                    clock(range_end),
                                                    clock(clip_duration)
                                                ),
                                            )),
                                    )
                                    .child({
                                        let enabled = self.enabled();
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                styled_button("range-full", enabled.into())
                                                    .h(px(24.0))
                                                    .px_2()
                                                    .text_xs()
                                                    .child("全片")
                                                    .when(enabled, |this| {
                                                        this.on_click(cx.listener(
                                                            |view, _, _, cx| {
                                                                let dur = view.video.duration;
                                                                view.set_range(0.0, dur, cx);
                                                            },
                                                        ))
                                                    }),
                                            )
                                            .children([15.0, 30.0, 60.0].into_iter().map(|secs| {
                                                styled_button(
                                                    ("range-preset", secs as u64),
                                                    enabled.into(),
                                                )
                                                .h(px(24.0))
                                                .px_2()
                                                .text_xs()
                                                .child(format!("{secs:.0}秒"))
                                                .when(enabled, |this| {
                                                    this.on_click(cx.listener(
                                                        move |view, _, _, cx| {
                                                            let (start, _) = view.parsed_range();
                                                            let end = (start + secs)
                                                                .min(view.video.duration);
                                                            view.set_range(start, end, cx);
                                                        },
                                                    ))
                                                })
                                            }))
                                    }),
                            )
                            .child({
                                let enabled = self.enabled();
                                let bar_left = start_frac.min(0.99);
                                let bar_width = (end_frac - bar_left).max(0.01).min(1.0 - bar_left);
                                div()
                                    .id("range-slider-track")
                                    .relative()
                                    .h(px(26.0))
                                    .w_full()
                                    .overflow_hidden()
                                    .rounded_md()
                                    .bg(rgb(0x1f1f22))
                                    .border_1()
                                    .border_color(rgb(BORDER))
                                    .when(enabled, |this| this.cursor_pointer())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(
                                            move |view, event: &gpui::MouseDownEvent, _, cx| {
                                                if !view.enabled() {
                                                    return;
                                                }
                                                let frac = view.range_fraction(event.position.x);
                                                let is_start = (frac - start_frac).abs()
                                                    <= (frac - end_frac).abs();
                                                view.dragging_range = Some(is_start);
                                                view.update_range_from_x(
                                                    event.position.x,
                                                    is_start,
                                                    cx,
                                                );
                                            },
                                        ),
                                    )
                                    .child(
                                        canvas(
                                            {
                                                let range_bounds = self.range_bounds.clone();
                                                move |bounds, _, _| range_bounds.set(bounds)
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left(gpui::relative(bar_left))
                                            .w(gpui::relative(bar_width))
                                            .rounded_sm()
                                            .bg(gpui::rgba(0xffbc7144))
                                            .border_x_2()
                                            .border_color(rgb(ACCENT)),
                                    )
                            })
                            .child({
                                let enabled = self.enabled();
                                let nudge = |id: &'static str,
                                             label: &'static str,
                                             is_start: bool,
                                             delta: f64,
                                             cx: &mut Context<Self>| {
                                    styled_button(id, enabled.into())
                                        .h(px(26.0))
                                        .px_2()
                                        .text_xs()
                                        .child(label)
                                        .when(enabled, |this| {
                                            this.on_click(cx.listener(move |view, _, _, cx| {
                                                let (s, e) = view.parsed_range();
                                                if is_start {
                                                    view.set_range(s + delta, e, cx);
                                                } else {
                                                    view.set_range(s, e + delta, cx);
                                                }
                                            }))
                                        })
                                };
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_center()
                                    .gap_2()
                                    .child(div().text_xs().text_color(rgb(MUTED)).child("起点"))
                                    .child(nudge("start-minus", "-1s", true, -1.0, cx))
                                    .child(self.numeric(Field::Start, &settings.start, "起点", cx))
                                    .child(nudge("start-plus", "+1s", true, 1.0, cx))
                                    .child(div().mx_1().text_color(rgb(MUTED)).child("→"))
                                    .child(div().text_xs().text_color(rgb(MUTED)).child("终点"))
                                    .child(nudge("end-minus", "-1s", false, -1.0, cx))
                                    .child(self.numeric(Field::End, &settings.end, "到末尾", cx))
                                    .child(nudge("end-plus", "+1s", false, 1.0, cx))
                                    .child(div().text_xs().text_color(rgb(MUTED)).child("秒"))
                            }),
                    )
                    .child(
                        card()
                            .text_sm()
                            .gap_1()
                            .child(self.options(
                                "video-format",
                                "格式",
                                usize::from(settings.gif),
                                ["MP4", "GIF"],
                                cx,
                                |settings, index| settings.gif = index == 1,
                            ))
                            .child(self.options(
                                "resolution",
                                "分辨率",
                                settings.resolution,
                                resolutions,
                                cx,
                                |settings, index| settings.resolution = index,
                            ))
                            .when(settings.resolution == RESOLUTIONS.len(), |this| {
                                this.child(
                                    row("")
                                        .child(self.numeric(
                                            Field::Width,
                                            &settings.width,
                                            "宽度",
                                            cx,
                                        ))
                                        .child("×")
                                        .child(self.numeric(
                                            Field::Height,
                                            &settings.height,
                                            "高度",
                                            cx,
                                        ))
                                        .child(div().text_color(rgb(MUTED)).child("像素")),
                                )
                            })
                            .when_some(
                                dimensions.filter(|_| settings.resolution < RESOLUTIONS.len()),
                                |this, (width, height)| {
                                    this.child(
                                        div()
                                            .pl(px(86.0))
                                            .text_color(rgb(MUTED))
                                            .child(format!("{width} × {height}")),
                                    )
                                },
                            )
                            .child(self.options(
                                "frame-rate",
                                "帧率",
                                settings.frame_rate,
                                fps,
                                cx,
                                |settings, index| settings.frame_rate = index,
                            ))
                            .when(!settings.gif, |this| {
                                this.child(row("编码").child("H.264").child(
                                    div().text_color(rgb(MUTED)).child(if settings.keep_audio {
                                        "AAC"
                                    } else {
                                        "无音轨"
                                    }),
                                ))
                                .child(match &self.audio_label {
                                    Some(audio) => self.options(
                                        "audio",
                                        "音轨",
                                        usize::from(!settings.keep_audio),
                                        [audio.clone(), "静音".into()],
                                        cx,
                                        |settings, index| settings.keep_audio = index == 0,
                                    ),
                                    None => row("音轨").child("无音轨"),
                                })
                                .child(self.options(
                                    "size-mode",
                                    "体积模式",
                                    usize::from(settings.target_mode),
                                    ["画质优先", "目标大小"],
                                    cx,
                                    |settings, index| settings.target_mode = index == 1,
                                ))
                                .when(settings.target_mode, |this| {
                                    this.child(
                                        row("目标大小")
                                            .child(self.numeric(
                                                Field::Target,
                                                &settings.target,
                                                "目标 MB",
                                                cx,
                                            ))
                                            .child(
                                                div().text_color(rgb(MUTED)).child("MB · 估算值"),
                                            ),
                                    )
                                })
                                .when(
                                    !settings.target_mode,
                                    |this| {
                                        this.child(self.options(
                                            "quality",
                                            "画质",
                                            settings.quality,
                                            QUALITIES.map(|(_, label)| label),
                                            cx,
                                            |settings, index| settings.quality = index,
                                        ))
                                    },
                                )
                            }),
                    ),
            )
            .child(
                card().text_sm().child(
                    row("保存位置")
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(output.display().to_string()),
                        )
                        .child(self.control_button(
                            "save-path",
                            Icon::Folder,
                            "选择保存位置",
                            self.enabled(),
                            cx,
                            |view, window, cx| view.choose_path(window, cx),
                        )),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_color(rgb(MUTED))
                            .child(if cancelling {
                                "正在取消导出…".into()
                            } else if active {
                                format!("正在导出 · {}%", self.percent)
                            } else if let Some((path, bytes)) = &self.saved {
                                let size = if *bytes < 10_000 {
                                    format!("{:.1} KB", *bytes as f64 / 1000.0)
                                } else {
                                    format!("{:.2} MB", *bytes as f64 / 1_000_000.0)
                                };
                                format!("已保存 · {size} · {}", path.display())
                            } else {
                                self.message
                                    .clone()
                                    .or_else(|| settings.apply(video).err())
                                    .unwrap_or_default()
                            }),
                    )
                    .when_some(self.saved.as_ref(), |this, (path, _)| {
                        let file = path.clone();
                        let location = path.clone();
                        this.child(
                            button("open-export", ButtonState::Selected)
                                .child("打开文件")
                                .on_click(move |_, _, cx| cx.open_with_system(&file)),
                        )
                        .child(
                            styled_button("reveal-export", ButtonState::Default)
                                .h(px(36.0))
                                .px_4()
                                .child("打开所在文件夹")
                                .on_click(move |_, _, cx| cx.reveal_path(&location)),
                        )
                    })
                    .when(active, |this| {
                        let cancel_state: ButtonState = (!cancelling).into();
                        this.child(
                            styled_button("cancel", cancel_state)
                                .h(px(36.0))
                                .px_4()
                                .gap_1p5()
                                .child(Icon::Close.element(cancel_state.color()).size(px(15.0)))
                                .child("取消导出")
                                .when(!cancelling, |this| {
                                    this.on_click(cx.listener(|view, _, _, cx| {
                                        if let Some(job) = &view.job {
                                            job.cancel();
                                            cx.notify();
                                        }
                                    }))
                                }),
                        )
                    })
                    .when(!active, |this| {
                        this.child(
                            button("export", ButtonState::primary(can_start))
                                .h(px(36.0))
                                .px_4()
                                .gap_1p5()
                                .child(
                                    Icon::ExportVideo
                                        .element(if can_start { STAGE } else { MUTED })
                                        .size(px(16.0)),
                                )
                                .child(export_label)
                                .when(can_start, |this| {
                                    this.on_click(cx.listener(|view, _, window, cx| {
                                        view.start(window, cx)
                                    }))
                                }),
                        )
                    }),
            )
            .when(active || self.percent == 100, |this| {
                this.child(
                    div().h(px(4.0)).rounded_full().bg(rgb(BORDER)).child(
                        div()
                            .h_full()
                            .w(gpui::relative(f32::from(self.percent) / 100.0))
                            .rounded_full()
                            .bg(rgb(ACCENT)),
                    ),
                )
            })
    }
}

fn card() -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .p_3()
        .rounded_lg()
        .border_1()
        .border_color(rgb(BORDER))
        .bg(rgb(STAGE))
}

fn row(label: &str) -> gpui::Div {
    div().flex().min_h(px(34.0)).items_center().gap_2().child(
        div()
            .w(px(78.0))
            .flex_none()
            .text_color(rgb(MUTED))
            .child(label.to_owned()),
    )
}
