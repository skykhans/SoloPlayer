use std::{
    path::Path,
    sync::atomic::{AtomicBool, AtomicU8, Ordering},
    thread::{self, JoinHandle},
};

use super::{sidebar::panel_button, *};
use crate::media::ExportFormat;

pub(super) enum ExportState {
    ChoosingPath,
    Running(ExportJob),
}

pub(super) struct ExportJob {
    cancelled: Arc<AtomicBool>,
    progress: Arc<AtomicU8>,
    worker: Option<JoinHandle<Result<Option<u64>, String>>>,
    pub output: PathBuf,
}

impl ExportJob {
    pub fn start(
        engine: Arc<Mpv>,
        input: PathBuf,
        output: PathBuf,
        format: ExportFormat,
    ) -> std::io::Result<Self> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let progress = Arc::new(AtomicU8::new(0));
        let worker = thread::Builder::new().spawn({
            let cancelled = cancelled.clone();
            let progress = progress.clone();
            let output = output.clone();
            move || Media::export(engine, &input, &output, format, &cancelled, &progress)
        })?;
        Ok(Self {
            cancelled,
            progress,
            worker: Some(worker),
            output,
        })
    }

    pub fn percent(&self) -> u8 {
        self.progress.load(Ordering::Relaxed)
    }

    pub fn cancelling(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn poll(&mut self) -> Option<Result<Option<u64>, String>> {
        if !self.worker.as_ref().expect("running export").is_finished() {
            return None;
        }
        Some(
            self.worker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("导出任务意外结束".into())),
        )
    }
}

impl Drop for ExportJob {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.cancel();
            let _ = worker.join();
        }
    }
}

impl Player {
    pub(super) fn local_video(&self) -> Option<(&Path, &Media)> {
        if !self.playback.video || self.album_art {
            return None;
        }
        Some((self.path.as_deref()?, self.media.as_ref()?))
    }

    pub(super) fn selected_audio(&self) -> Option<&Track> {
        self.audio_tracks.iter().find(|track| track.selected)
    }

    pub(super) fn audio_export_source(&self) -> Option<(&Path, i64)> {
        Some((self.local_video()?.0, self.selected_audio()?.id))
    }

    pub(super) fn export_audio(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.dialog_open > 0 {
            return;
        }
        let (None, Some((input, track)), Ok(engine)) =
            (&self.export_state, self.audio_export_source(), &self.engine)
        else {
            return;
        };
        let input = input.to_owned();
        let engine = engine.clone();
        let suggested = input.with_extension("wav");
        let target = cx.prompt_for_new_path(
            input.parent().expect("absolute media path"),
            suggested.file_name().and_then(|name| name.to_str()),
        );
        self.dialog_open += 1;
        self.notice = None;
        self.export_state = Some(ExportState::ChoosingPath);
        cx.notify();
        cx.spawn_in(window, async move |view, cx| {
            let target = target.await;
            let _ = view.update_in(cx, |player, _, cx| {
                player.dialog_open = player.dialog_open.saturating_sub(1);
                player.export_state = match target {
                    Ok(Ok(Some(mut output))) => {
                        output.set_extension("wav");
                        match ExportJob::start(engine, input, output, ExportFormat::Audio(track)) {
                            Ok(job) => Some(ExportState::Running(job)),
                            Err(error) => {
                                player.notice = Some(format!("无法启动导出 · {error}"));
                                None
                            }
                        }
                    }
                    Ok(Ok(None)) | Err(_) => None,
                    Ok(Err(error)) => {
                        player.notice = Some(format!("无法打开保存对话框 · {error}"));
                        None
                    }
                };
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn poll_export(&mut self, cx: &mut Context<Self>) {
        if let Some(ExportState::Running(job)) = self.export_state.as_mut()
            && let Some(result) = job.poll()
        {
            let message = match result {
                Ok(Some(_)) => format!("已保存音频 · {}", job.output.display()),
                Ok(None) => "已取消导出".into(),
                Err(error) => format!("导出失败 · {error}"),
            };
            self.export_state = None;
            self.show_toast(message, cx);
        }
    }

    pub(super) fn export_progress(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let Some(ExportState::Running(job)) = &self.export_state else {
            return None;
        };
        let message = if job.cancelling() {
            "正在取消导出…"
        } else {
            "正在提取音频…"
        };
        Some(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_5()
                .text_sm()
                .child(div().text_color(rgb(MUTED)).child(message))
                .child(panel_button(
                    "cancel-export",
                    Icon::Close,
                    "取消导出",
                    !job.cancelling(),
                    cx,
                    |player, _, cx| {
                        if let Some(ExportState::Running(job)) = &player.export_state {
                            job.cancel();
                            cx.notify();
                        }
                    },
                )),
        )
    }
}
