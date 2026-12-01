use super::*;
use crate::speech::{self, Cue, Generated, Job, Scope, WhisperServer};

#[derive(Default)]
pub(super) struct SmartSubtitles {
    language: usize,
    output: speech::Output,
    translation: speech::Translation,
    whisper: Option<WhisperServer>,
    live: bool,
    loading: Option<Job>,
    stopped: Vec<Job>,
    chunks: Vec<(u64, Vec<Cue>)>,
    tracks: Vec<tempfile::TempPath>,
    error: Option<String>,
}

impl SmartSubtitles {
    pub fn busy(&self) -> bool {
        self.live || self.loading.is_some()
    }

    pub fn cancel(&mut self) {
        self.live = false;
        self.error = None;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        self.chunks.clear();
        if let Some(job) = self.loading.take() {
            job.cancel();
            self.stopped.push(job);
        }
    }

    pub fn reset(&mut self) {
        self.cancel();
        self.tracks.clear();
    }

    pub fn text(&self, position: f64) -> Option<&str> {
        self.chunks
            .iter()
            .flat_map(|(_, cues)| cues)
            .find(|cue| cue.start <= position && position < cue.end)
            .map(|cue| cue.text.as_str())
    }
}

impl Player {
    fn speech_source(&self) -> Option<speech::Source> {
        Some(speech::Source {
            engine: self.engine.as_ref().ok()?.clone(),
            path: self.path.as_ref()?.clone(),
            track: self.selected_audio()?.id,
            duration: self.playback.duration,
            language: speech::LANGUAGES[self.smart.language].0,
            output: self.smart.output,
            translation: self.smart.translation,
            whisper: self.smart.whisper.as_ref()?.endpoint,
        })
        .filter(|source| {
            self.playback.ready && source.duration.is_finite() && source.duration > 0.0
        })
    }

    fn start_smart_subtitles(&mut self, live: bool, cx: &mut Context<Self>) {
        if self.smart.whisper.is_none() {
            match WhisperServer::start() {
                Ok(server) => self.smart.whisper = Some(server),
                Err(error) => {
                    self.smart.error = Some(error);
                    cx.notify();
                    return;
                }
            }
        }
        let Some(source) = self.speech_source() else {
            return;
        };
        self.smart.error = None;
        if live {
            self.select_subtitle(None, cx);
            if !self.subtitles.iter().any(|track| track.selected) {
                self.smart.live = true;
            }
        } else if let Err(error) = self.start_speech_job(source, Scope::Batch) {
            self.smart.error = Some(error);
        }
        cx.notify();
    }

    fn start_speech_job(&mut self, source: speech::Source, scope: Scope) -> Result<(), String> {
        self.smart.loading = Some(Job::start(source, scope).map_err(|error| error.to_string())?);
        Ok(())
    }

    pub(super) fn smart_audio_changed(&mut self) {
        self.smart.invalidate();
        self.smart.error = None;
    }

    pub(super) fn smart_seek(&mut self) {
        if self.smart.live {
            self.smart.invalidate();
        }
    }

    pub(super) fn poll_smart_subtitles(&mut self, cx: &mut Context<Self>) {
        self.smart.stopped.retain(|job| !job.finished());
        if let Some(server) = &mut self.smart.whisper {
            let error = match server.exit_status() {
                Ok(None) => None,
                Ok(Some(status)) => Some(format!("Whisper 识别进程已退出 · {status}")),
                Err(error) => Some(format!("无法读取 Whisper 识别进程状态 · {error}")),
            };
            if let Some(error) = error {
                self.smart.whisper = None;
                if self.smart.busy() {
                    self.smart.cancel();
                    self.smart.error = Some(error);
                    cx.notify();
                }
            }
        }
        if let Some(result) = self.smart.loading.as_mut().and_then(Job::poll) {
            self.smart.loading = None;
            match result {
                Ok(Generated::Batch(path)) => {
                    if let Some(location) = path.to_str() {
                        let label = format!("智能字幕 · {}", self.smart.output.label());
                        self.add_subtitle(location, &label, cx);
                        self.smart.tracks.push(path);
                    } else {
                        self.smart.error = Some("智能字幕文件路径无法转换为 UTF-8".into());
                    }
                }
                Ok(Generated::Live(chunk, cues)) => self.smart.chunks.push((chunk, cues)),
                Err(error) => {
                    self.smart.cancel();
                    self.smart.error = Some(error);
                }
            }
            cx.notify();
        }
        if !self.smart.live
            || self.smart.loading.is_some()
            || !self.smart.stopped.is_empty()
            || self.drag == Some(Slider::Progress)
            || self.seek_target.is_some()
            || self.playback.ended
        {
            return;
        }
        let Some(source) = self.speech_source() else {
            return;
        };
        let current = (self.playback.position / speech::LIVE_SECONDS) as u64;
        self.smart.chunks.retain(|(chunk, _)| *chunk >= current);
        let next = (current..=current + 1)
            .find(|chunk| !self.smart.chunks.iter().any(|(loaded, _)| loaded == chunk))
            .filter(|chunk| *chunk as f64 * speech::LIVE_SECONDS < source.duration);
        if let Some(chunk) = next {
            if let Err(error) = self.start_speech_job(source, Scope::Live(chunk)) {
                self.smart.cancel();
                self.smart.error = Some(error);
            }
            cx.notify();
        }
    }

    pub(super) fn smart_buttons(&self, cx: &mut Context<Self>) -> gpui::Div {
        use sidebar::panel_button;

        let ready = self.playback.ready
            && self.playback.duration > 0.0
            && self.path.is_some()
            && self.selected_audio().is_some();
        let busy = self.smart.busy();
        let enabled = ready
            && !busy
            && !self.online_subtitles.busy()
            && !matches!(self.subtitle_status, SubtitleStatus::Loading);
        let language = speech::LANGUAGES[self.smart.language].1;
        let output = self.smart.output.label();
        let backend = self.smart.translation.label();
        let config = if self.smart.output == speech::Output::Original {
            format!("{language} · {output}")
        } else {
            format!("{language} · {output} · {backend}")
        };
        let status = if let Some(error) = &self.smart.error {
            Some(error.as_str())
        } else if busy && !self.smart.live {
            Some("正在生成字幕…")
        } else if self.smart.live {
            Some(if self.smart.loading.is_some() {
                "正在预读智能字幕…"
            } else {
                "已开启实时智能字幕"
            })
        } else {
            None
        };
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .child(panel_button(
                        "speech-language",
                        Icon::Audio,
                        format!("切换识别语言 · {language}"),
                        !busy,
                        cx,
                        |player, _, cx| {
                            player.smart.language =
                                (player.smart.language + 1) % speech::LANGUAGES.len();
                            cx.notify();
                        },
                    ))
                    .child(panel_button(
                        "speech-output",
                        Icon::Translate,
                        format!("切换字幕输出 · {output}"),
                        !busy,
                        cx,
                        |player, _, cx| {
                            player.smart.output = player.smart.output.next();
                            cx.notify();
                        },
                    ))
                    .when(self.smart.output != speech::Output::Original, |this| {
                        this.child(panel_button(
                            "speech-backend",
                            Icon::Settings,
                            format!("切换翻译引擎 · {backend}"),
                            !busy,
                            cx,
                            |player, _, cx| {
                                player.smart.translation = match player.smart.translation {
                                    speech::Translation::Ollama => speech::Translation::DeepSeek,
                                    speech::Translation::DeepSeek => speech::Translation::Ollama,
                                };
                                cx.notify();
                            },
                        ))
                    })
                    .child(panel_button(
                        "speech-batch",
                        Icon::CaptionFile,
                        "生成并加载整段智能字幕",
                        enabled,
                        cx,
                        |player, _, cx| player.start_smart_subtitles(false, cx),
                    ))
                    .child(panel_button(
                        "speech-live",
                        Icon::Waveform,
                        "开启边播边生成智能字幕",
                        enabled,
                        cx,
                        |player, _, cx| player.start_smart_subtitles(true, cx),
                    ))
                    .when(busy, |this| {
                        this.child(panel_button(
                            "speech-stop",
                            Icon::Stop,
                            "停止智能字幕",
                            true,
                            cx,
                            |player, _, cx| {
                                player.smart.cancel();
                                cx.notify();
                            },
                        ))
                    })
                    .child(div().px_2().text_sm().text_color(rgb(MUTED)).child(config)),
            )
            .when_some(status, |this, status| {
                this.child(
                    div()
                        .px_2()
                        .text_sm()
                        .text_color(rgb(if self.smart.error.is_some() {
                            ACCENT
                        } else {
                            MUTED
                        }))
                        .child(status.to_owned()),
                )
            })
    }

    pub(super) fn smart_caption(&self) -> Option<&str> {
        if self.drag == Some(Slider::Progress) || self.seek_target.is_some() {
            return None;
        }
        self.smart.text(self.playback.position)
    }
}

pub(super) fn caption(text: &str, compact: bool) -> gpui::Div {
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(if compact { 8.0 } else { 20.0 }))
        .flex()
        .justify_center()
        .px_3()
        .child(
            div()
                .max_w_full()
                .rounded_md()
                .bg(gpui::rgba(0x121212db))
                .px_3()
                .py_1()
                .text_center()
                .text_size(px(if compact { 14.0 } else { 20.0 }))
                .text_color(rgb(TEXT))
                .children(text.lines().map(|line| div().child(line.to_owned()))),
        )
}
