use std::path::Path;

use image::{DynamicImage, ImageDecoder, ImageReader, imageops};

use super::*;

const INTERVALS: [u64; 4] = [3, 5, 10, 15];

pub(super) struct Slide {
    pub(super) loading_notice_at: Option<Instant>,
    remaining: Duration,
    deadline: Option<Instant>,
    rotation: i64,
}

impl Player {
    pub(super) fn has_source(&self) -> bool {
        self.media.is_some()
            || self.slide.is_some()
            || self.torrent.is_some()
            || self.ed2k_download.is_some()
    }

    pub(super) fn open_album(
        &mut self,
        path: &Path,
        resume: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match std::path::absolute(path)
            .and_then(|folder| media_files(&folder, true).map(|files| (folder, files)))
        {
            Ok((folder, paths)) if !paths.is_empty() => {
                self.save_library();
                let start = if resume {
                    self.library
                        .album_photo(&folder)
                        .and_then(|photo| paths.iter().position(|path| path == photo))
                        .unwrap_or(0)
                } else {
                    0
                };
                self.queue.items = paths.into_iter().map(Source::File).collect();
                self.queue.current = None;
                self.play_item(start, resume, window, cx);
            }
            Ok(_) => {
                self.error = Some(format!("文件夹中没有支持的照片 · {}", path.display()));
                cx.notify();
            }
            Err(error) => {
                self.error = Some(format!("无法读取照片文件夹 · {error}"));
                cx.notify();
            }
        }
    }

    pub(super) fn open_slide(
        &mut self,
        path: PathBuf,
        paused: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.path = Some(path.clone());
        self.playback.paused = paused;
        self.slide = Some(Slide {
            loading_notice_at: Some(Instant::now() + Duration::from_secs(3)),
            remaining: Duration::from_secs(self.slide_seconds),
            deadline: None,
            rotation: 0,
        });
        // The old texture has been released. Redraw before waiting for decoding.
        cx.notify();
        let generation = self.media_generation;
        cx.spawn_in(window, async move |view, cx| {
            let result = cx
                .background_executor()
                .spawn(async move { decode(&path) })
                .await;
            let _ = view.update_in(cx, |player, window, cx| {
                if player.media_generation != generation {
                    return;
                }
                let slide = player.slide.as_mut().expect("loading photo");
                slide.loading_notice_at = None;
                match result {
                    Ok(frame) => {
                        if !player.playback.paused {
                            slide.deadline = Some(Instant::now() + slide.remaining);
                        }
                        player.metadata.resolution =
                            Some(format!("{} × {}", frame.width, frame.height));
                        player.replace_frame(Some(render_image(frame)), window);
                        player.playback.ready = true;
                        player.playback.video = true;
                    }
                    Err(error) => player.error = Some(format!("无法读取照片 · {error}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn advance_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let slide = self.slide.as_mut().expect("current photo");
        let now = Instant::now();
        if slide
            .loading_notice_at
            .is_some_and(|deadline| now > deadline)
        {
            slide.loading_notice_at = None;
            cx.notify();
        }
        if slide.deadline.is_some_and(|deadline| now >= deadline) {
            slide.deadline = None;
            if let Some(index) = self.queue.next(1, true) {
                if self.queue.current == Some(index) {
                    slide.remaining = Duration::from_secs(self.slide_seconds);
                    slide.deadline = Some(Instant::now() + slide.remaining);
                } else {
                    self.play_item(index, true, window, cx);
                }
            } else {
                self.playback.ended = true;
                cx.notify();
            }
        }
    }

    pub(super) fn toggle_slide(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.playback.ended
            && let Some(current) = self.queue.current
        {
            let index = if self.queue.order == crate::library::PlayOrder::Single {
                current
            } else {
                self.queue.items[..current]
                    .iter()
                    .rposition(|source| !source.is_photo())
                    .map_or(0, |index| index + 1)
            };
            self.play_item(index, true, window, cx);
            return;
        }
        if !self.playback.ready {
            if self.error.is_some()
                && let Some(index) = self.queue.current
            {
                self.play_item(index, true, window, cx);
            }
            return;
        }
        let slide = self.slide.as_mut().expect("current photo");
        let now = Instant::now();
        if let Some(deadline) = slide.deadline.take() {
            slide.remaining = deadline.saturating_duration_since(now);
            self.playback.paused = true;
        } else {
            if self.playback.ended {
                self.playback.ended = false;
                slide.remaining = Duration::from_secs(self.slide_seconds);
            }
            slide.deadline = Some(now + slide.remaining);
            self.playback.paused = false;
        }
        cx.notify();
    }

    pub(super) fn rotate_slide(
        &mut self,
        offset: Option<i64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(frame) = &self.frame else { return };
        let slide = self.slide.as_mut().expect("current photo");
        let offset = offset.unwrap_or(-slide.rotation).rem_euclid(360);
        if offset == 0 {
            return;
        }
        let dimensions = frame.size(0);
        let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
            dimensions.width.into(),
            dimensions.height.into(),
            frame.as_bytes(0).expect("photo pixels"),
        )
        .expect("packed photo");
        let rotated = match offset {
            90 => imageops::rotate90(&pixels),
            180 => imageops::rotate180(&pixels),
            270 => imageops::rotate270(&pixels),
            _ => unreachable!("rotation in quarter turns"),
        };
        slide.rotation = (slide.rotation + offset).rem_euclid(360);
        self.metadata.resolution = Some(format!("{} × {}", rotated.width(), rotated.height()));
        self.replace_frame(
            Some(Arc::new(RenderImage::new([Frame::new(rotated)]))),
            window,
        );
        cx.notify();
    }

    pub(super) fn slide_controls(&self, cx: &mut Context<Self>) -> gpui::Div {
        let hint = format!("切换照片停留时间 · 当前 {} 秒", self.slide_seconds);
        let total = self
            .queue
            .items
            .iter()
            .filter(|source| source.is_photo())
            .count();
        let position = self.queue.current.map(|index| {
            self.queue.items[..=index]
                .iter()
                .filter(|source| source.is_photo())
                .count()
        });
        div()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(rgb(MUTED))
            .when_some(position, |this, position| {
                this.child(format!("{position} / {total}"))
            })
            .child(
                icon_button("slide-interval", Icon::Clock, hint, true)
                    .text_color(rgb(TEXT))
                    .child(format!("{}s", self.slide_seconds))
                    .w(px(64.0))
                    .gap_1()
                    .on_click(cx.listener(|player, _, _, cx| {
                        let index = INTERVALS
                            .iter()
                            .position(|&seconds| seconds == player.slide_seconds)
                            .expect("slide interval");
                        player.slide_seconds = INTERVALS[(index + 1) % INTERVALS.len()];
                        if let Some(slide) = &mut player.slide {
                            slide.remaining = Duration::from_secs(player.slide_seconds);
                            if slide.deadline.is_some() {
                                slide.deadline = Some(Instant::now() + slide.remaining);
                            }
                        }
                        cx.notify();
                    })),
            )
    }
}

fn decode(path: &Path) -> image::ImageResult<VideoFrame> {
    let mut decoder = ImageReader::open(path)?
        .with_guessed_format()?
        .into_decoder()?;
    let orientation = decoder.orientation()?;
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);
    let pixels = image.into_rgba8();
    let (width, height) = pixels.dimensions();
    let mut bgra = pixels.into_raw();
    for pixel in bgra.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    Ok(VideoFrame {
        width,
        height,
        bgra,
    })
}
