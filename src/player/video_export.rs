use gpui::{KeyDownEvent, TitlebarOptions, WindowBounds, WindowOptions};

use super::{export::ExportJob, *};
use crate::{
    library::file_name,
    media::{ExportFormat, VideoExport},
};

const RESOLUTIONS: [i64; 7] = [0, 2160, 1440, 1080, 720, 480, 360];
const FRAME_RATES: [Option<u32>; 6] = [None, Some(24), Some(25), Some(30), Some(50), Some(60)];
const QUALITIES: [(u8, &str); 3] = [(20, "标准"), (16, "高画质"), (26, "较小体积")];
const TARGET_OVERHEAD: f64 = 8_000_000.0 * 0.98;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Width,
    Height,
    Target,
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
        video.fps = FRAME_RATES[self.frame_rate];
        video.crf = QUALITIES[self.quality].0;
        if !self.keep_audio {
            video.audio_track = None;
        }
        if self.target_mode {
            let mb = self
                .target
                .parse::<f64>()
                .ok()
                .filter(|value| value.is_finite() && *value > 0.0)
                .ok_or("请输入大于 0 的目标大小（MB）")?;
            let bitrate = mb * TARGET_OVERHEAD / video.duration;
            let minimum = if video.audio_track.is_some() {
                96_000.0
            } else {
                64_000.0
            };
            if bitrate < minimum {
                let minimum_mb =
                    (minimum * video.duration / TARGET_OVERHEAD * 100.0).ceil() / 100.0;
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
        }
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
    path: Option<PathBuf>,
    choosing_path: bool,
    job: Option<ExportJob>,
    percent: u8,
    message: Option<String>,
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
            },
        ))
    }

    pub(super) fn can_export_video(&self) -> bool {
        self.video_export_spec().is_some()
    }

    pub(super) fn open_video_export(&mut self, window: &Window, cx: &mut Context<Self>) {
        if let Some(handle) = self.video_export {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
            return;
        }
        let (Some((input, video)), Ok(engine)) = (self.video_export_spec(), &self.engine) else {
            return;
        };
        let input = input.to_owned();
        let engine = engine.clone();
        let source_fps = self.media.as_ref().unwrap().number(c"container-fps");
        let audio_label = self.selected_audio().map(|track| track.label.clone());
        let display_id = window.display(cx).map(|display| display.id());
        let bounds = Bounds::centered(display_id, size(px(680.0), px(580.0)), cx);
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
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
        let (width, height) = video.size;
        VideoExportWindow {
            focus,
            engine,
            input,
            video,
            source_fps,
            audio_label,
            settings: Settings {
                resolution: 0,
                width: (width + width % 2).to_string(),
                height: (height + height % 2).to_string(),
                frame_rate: 0,
                quality: 0,
                target_mode: false,
                target: String::new(),
                keep_audio: video.audio_track.is_some(),
            },
            editing: None,
            path: None,
            choosing_path: false,
            job: None,
            percent: 0,
            message: None,
        }
    }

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
            return path.clone();
        }
        let stem = self.input.file_stem().unwrap_or_default().to_string_lossy();
        let name = match self.settings.dimensions(self.video.size) {
            Ok((width, height)) => format!("{stem} - {width}x{height}.mp4"),
            Err(_) => format!("{stem} - 导出.mp4"),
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
                    Ok(Ok(Some(mut path))) => {
                        path.set_extension("mp4");
                        view.path = Some(path);
                        view.message = None;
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
        match result {
            Ok(job) => {
                self.job = Some(job);
                self.message = None;
                self.percent = 0;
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
            self.message = Some(match result {
                Ok(Some(bytes)) => {
                    self.percent = 100;
                    let size = if bytes < 10_000 {
                        format!("{:.1} KB", bytes as f64 / 1000.0)
                    } else {
                        format!("{:.2} MB", bytes as f64 / 1_000_000.0)
                    };
                    format!("已保存 · {size} · {}", job.output.display())
                }
                Ok(None) => "已取消导出".into(),
                Err(error) => format!("导出失败 · {error}"),
            });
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
                    || field == Field::Target && text == "." && (replace || !value.contains('.')))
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
            self.message = None;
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
            .flex()
            .items_center()
            .rounded_md()
            .border_1()
            .border_color(rgb(if focused { ACCENT } else { BORDER }))
            .bg(rgb(if selected { SELECTED } else { STAGE }))
            .text_color(rgb(if text.is_empty() { MUTED } else { TEXT }))
            .child(value)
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

    fn selector(
        &self,
        id: &'static str,
        label: &str,
        value: String,
        cx: &mut Context<Self>,
        change: impl Fn(&mut Settings, isize) + Copy + 'static,
    ) -> gpui::Div {
        let arrow = |direction, icon, hint, cx: &mut Context<Self>| {
            icon_button((id, u32::from(direction > 0)), icon, hint, self.enabled()).when(
                self.enabled(),
                |this| {
                    this.on_click(cx.listener(move |view, _, _, cx| {
                        view.editing = None;
                        change(&mut view.settings, direction);
                        view.message = None;
                        cx.notify();
                    }))
                },
            )
        };
        row(label)
            .child(arrow(-1, Icon::Left, "上一档", cx))
            .child(div().w(px(156.0)).text_center().child(value))
            .child(arrow(1, Icon::Right, "下一档", cx))
    }
}

impl Render for VideoExportWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = &self.settings;
        let video = self.video;
        let resolution = match RESOLUTIONS.get(settings.resolution) {
            Some(0) => "原始尺寸".into(),
            Some(2160) => "4K".into(),
            Some(edge) => format!("{edge}p"),
            None => "自定义尺寸".into(),
        };
        let source_fps = if self.source_fps > 0.0 {
            format!(" · {:.2} FPS", self.source_fps)
        } else {
            String::new()
        };
        let fps = FRAME_RATES[settings.frame_rate]
            .map_or_else(|| "跟随源视频".into(), |fps| format!("{fps} FPS"));
        let dimensions = settings.dimensions(video.size).ok();
        let (source_width, source_height) = video.size;
        let output = self.output();
        let can_start = self.enabled() && settings.apply(video).is_ok();
        let active = self.job.is_some();
        let cancelling = self.job.as_ref().is_some_and(ExportJob::cancelling);
        let mode_hint = if settings.target_mode {
            "切换到画质模式"
        } else {
            "设置目标文件大小"
        };
        let audio_hint = if settings.keep_audio {
            "导出时静音"
        } else {
            "保留源音轨"
        };
        div()
            .id("video-export-window")
            .track_focus(&self.focus)
            .size_full()
            .on_key_down(cx.listener(|view, event, window, cx| view.key_down(event, window, cx)))
            .flex()
            .flex_col()
            .bg(rgb(SURFACE))
            .text_color(rgb(TEXT))
            .p_5()
            .gap_3()
            .child(
                card()
                    .child(div().text_xs().text_color(rgb(MUTED)).child("源视频"))
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(file_name(&self.input)),
                    )
                    .child(div().text_sm().text_color(rgb(MUTED)).child(format!(
                        "{source_width} × {source_height}{source_fps} · {}",
                        clock(video.duration)
                    ))),
            )
            .child(
                div()
                    .id("video-export-settings")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        card()
                            .text_sm()
                            .gap_1()
                            .child(
                                self.selector(
                                    "resolution",
                                    "分辨率",
                                    resolution,
                                    cx,
                                    |settings, direction| {
                                        settings.resolution = cycle(
                                            settings.resolution,
                                            direction,
                                            RESOLUTIONS.len() + 1,
                                        );
                                    },
                                )
                                .when_some(
                                    dimensions,
                                    |this, (width, height)| {
                                        this.child(
                                            div()
                                                .text_color(rgb(MUTED))
                                                .child(format!("{width} × {height}")),
                                        )
                                    },
                                ),
                            )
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
                            .child(self.selector(
                                "frame-rate",
                                "帧率",
                                fps,
                                cx,
                                |settings, direction| {
                                    settings.frame_rate =
                                        cycle(settings.frame_rate, direction, FRAME_RATES.len());
                                },
                            ))
                            .child(row("编码").child("MP4 · H.264").child(
                                div().text_color(rgb(MUTED)).child(if settings.keep_audio {
                                    "AAC"
                                } else {
                                    "无音轨"
                                }),
                            ))
                            .child(
                                row("音轨")
                                    .child(self.control_button(
                                        "audio",
                                        if settings.keep_audio {
                                            Icon::Volume
                                        } else {
                                            Icon::Muted
                                        },
                                        audio_hint,
                                        if self.enabled() && self.audio_label.is_some() {
                                            ButtonState::selected(settings.keep_audio)
                                        } else {
                                            ButtonState::Disabled
                                        },
                                        cx,
                                        |view, _, _| {
                                            view.settings.keep_audio = !view.settings.keep_audio;
                                            view.message = None;
                                        },
                                    ))
                                    .child(div().min_w_0().truncate().child(
                                        if settings.keep_audio {
                                            self.audio_label.clone().unwrap_or_default()
                                        } else if self.audio_label.is_some() {
                                            "静音".into()
                                        } else {
                                            "无音轨".into()
                                        },
                                    )),
                            )
                            .child(
                                row("体积模式")
                                    .child(self.control_button(
                                        "size-mode",
                                        Icon::Settings,
                                        mode_hint,
                                        if self.enabled() {
                                            ButtonState::selected(settings.target_mode)
                                        } else {
                                            ButtonState::Disabled
                                        },
                                        cx,
                                        |view, _, _| {
                                            view.settings.target_mode = !view.settings.target_mode;
                                            view.message = None;
                                        },
                                    ))
                                    .child(if settings.target_mode {
                                        "目标大小"
                                    } else {
                                        "画质优先"
                                    }),
                            )
                            .when(settings.target_mode, |this| {
                                this.child(
                                    row("目标大小")
                                        .child(self.numeric(
                                            Field::Target,
                                            &settings.target,
                                            "目标 MB",
                                            cx,
                                        ))
                                        .child(div().text_color(rgb(MUTED)).child("MB · 估算值")),
                                )
                            })
                            .when(!settings.target_mode, |this| {
                                this.child(self.selector(
                                    "quality",
                                    "画质",
                                    QUALITIES[settings.quality].1.to_owned(),
                                    cx,
                                    |settings, direction| {
                                        settings.quality =
                                            cycle(settings.quality, direction, QUALITIES.len())
                                    },
                                ))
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
                            } else {
                                self.message
                                    .clone()
                                    .or_else(|| settings.apply(video).err())
                                    .unwrap_or_default()
                            }),
                    )
                    .when(active, |this| {
                        this.child(self.control_button(
                            "cancel",
                            Icon::Close,
                            "取消导出",
                            !cancelling,
                            cx,
                            |view, _, _| view.job.as_ref().expect("running video export").cancel(),
                        ))
                    })
                    .when(!active, |this| {
                        this.child(self.control_button(
                            "export",
                            Icon::ExportVideo,
                            "开始导出 · Enter",
                            ButtonState::primary(can_start),
                            cx,
                            |view, window, cx| view.start(window, cx),
                        ))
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

fn cycle(index: usize, direction: isize, count: usize) -> usize {
    (index as isize + direction).rem_euclid(count as isize) as usize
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
