use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};

use super::*;

pub enum ExportFormat {
    Audio(i64),
    Speech { track: i64, start: f64, length: f64 },
    Video(VideoExport),
}

#[derive(Clone, Copy)]
pub struct VideoExport {
    pub size: (i64, i64),
    pub rotation: i64,
    pub video_track: i64,
    pub audio_track: Option<i64>,
    pub duration: f64,
    pub bitrate: Option<u32>,
    pub fps: Option<u32>,
    pub crf: u8,
    pub start: f64,
    pub length: f64,
    pub gif: bool,
}

impl Media {
    pub fn export(
        api: Arc<Mpv>,
        input: &Path,
        output: &Path,
        format: ExportFormat,
        cancelled: &AtomicBool,
        progress: &AtomicU8,
    ) -> Result<Option<u64>> {
        if output.try_exists().map_err(|error| error.to_string())? {
            return Err(format!("文件已存在 · {}", output.display()));
        }
        let input = Self::file_location(input)?;
        let directory = output.parent().ok_or("无法确定保存目录")?;
        let temp = tempfile::NamedTempFile::new_in(directory)
            .map_err(|error| error.to_string())?
            .into_temp_path();
        let destination =
            CString::new(Self::file_location(&temp)?).map_err(|error| error.to_string())?;
        let audio = match &format {
            ExportFormat::Audio(track) | ExportFormat::Speech { track, .. } => Some(*track),
            ExportFormat::Video(video) if !video.gif => video.audio_track,
            ExportFormat::Video(_) => None,
        };
        let audio_id =
            CString::new(audio.map_or_else(|| "no".into(), |id| id.to_string())).unwrap();
        let mut media = Self::create(api.clone())?;
        for (name, value) in [
            (c"config", c"no"),
            (c"sub", c"no"),
            (c"sub-auto", c"no"),
            (c"aid", &audio_id),
            (c"o", &destination),
        ] {
            media.set_option(name, value)?;
        }
        match &format {
            ExportFormat::Audio(_) | ExportFormat::Speech { .. } => {
                for (name, value) in [
                    (c"video", c"no"),
                    (c"of", c"wav"),
                    (c"oac", c"pcm_s16le"),
                    (c"ofopts", c"rf64=auto"),
                ] {
                    media.set_option(name, value)?;
                }
            }
            ExportFormat::Video(video) => media.configure_video_export(video)?,
        }
        match &format {
            ExportFormat::Speech { start, length, .. } => {
                media.set_option(c"audio-samplerate", c"16000")?;
                media.set_option(c"audio-channels", c"mono")?;
                media.configure_clip(*start, *length)?;
            }
            ExportFormat::Video(video) if video.start > 0.0 || video.length < video.duration => {
                media.configure_clip(video.start, video.length)?;
            }
            _ => {}
        }
        media.initialize()?;
        media.load_file(&input)?;
        loop {
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
            let (event_id, event_data) = {
                let event = media.wait_event(0.1);
                (event.id, event.data)
            };
            match event_id {
                EVENT_FILE_LOADED => {
                    if media.property(c"current-tracks/audio/id", FORMAT_INT64) != audio {
                        return Err("无法读取所选音轨".into());
                    }
                    if let ExportFormat::Video(video) = &format
                        && media.video_track() != Some(video.video_track)
                    {
                        return Err("无法读取所选视频轨".into());
                    }
                }
                EVENT_NONE => {
                    if let ExportFormat::Video(video) = &format
                        && video.length.is_finite()
                        && video.length > 0.0
                    {
                        let elapsed = media.number(c"time-pos") - video.start;
                        let percent = (elapsed / video.length * 100.0).clamp(0.0, 99.0);
                        progress.fetch_max(percent as u8, Ordering::Relaxed);
                    }
                }
                EVENT_END_FILE => {
                    if media.end_reason_data(event_data)? == END_FILE_EOF {
                        break;
                    }
                    return Err("编码中断".into());
                }
                EVENT_SHUTDOWN => return Err("编码中断".into()),
                _ => {}
            }
        }
        // Finish the container before publishing the file.
        drop(media);
        if cancelled.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let bytes = std::fs::metadata(&temp)
            .map_err(|error| error.to_string())?
            .len();
        if bytes == 0 {
            return Err("未生成媒体数据".into());
        }
        if let ExportFormat::Video(video) = &format
            && !video.gif
        {
            Self::verify_mp4_frame(api, &temp, cancelled)?;
            if cancelled.load(Ordering::Relaxed) {
                return Ok(None);
            }
        }
        temp.persist_noclobber(output).map_err(|error| {
            if error.error.kind() == std::io::ErrorKind::AlreadyExists {
                format!("文件已存在 · {}", output.display())
            } else {
                error.error.to_string()
            }
        })?;
        Ok(Some(bytes))
    }

    fn verify_mp4_frame(api: Arc<Mpv>, path: &Path, cancelled: &AtomicBool) -> Result<()> {
        let mut media = Self::create(api)?;
        for (name, value) in [
            (c"config", c"no"),
            (c"audio", c"no"),
            (c"sub", c"no"),
            (c"sub-auto", c"no"),
            (c"vo", c"null"),
            (c"vd-lavc-threads", c"1"),
            (c"frames", c"1"),
        ] {
            media.set_option(name, value)?;
        }
        media.initialize()?;
        media.load_file(&Self::file_location(path)?)?;
        let mut decoded_frame = false;
        // libmpv can finish encoding a one-frame clip whose MP4 has no playable video.
        while !cancelled.load(Ordering::Relaxed) {
            let (event_id, event_data) = {
                let event = media.wait_event(0.1);
                (event.id, event.data)
            };
            match event_id {
                EVENT_PLAYBACK_RESTART => {
                    if media.video_size().is_some() {
                        decoded_frame = true;
                    }
                }
                EVENT_END_FILE => {
                    if matches!(media.end_reason_data(event_data), Ok(END_FILE_EOF))
                        && (decoded_frame || media.video_size().is_some())
                    {
                        return Ok(());
                    }
                    return Err("导出的 MP4 没有可播放的画面".into());
                }
                EVENT_SHUTDOWN => return Err("导出的 MP4 没有可播放的画面".into()),
                _ => {}
            }
        }
        Ok(())
    }

    fn configure_clip(&self, start: f64, length: f64) -> Result<()> {
        if !start.is_finite() || start < 0.0 || !length.is_finite() || length <= 0.0 {
            return Err("导出时间范围无效".into());
        }
        self.set_option(c"hr-seek", c"yes")?;
        self.set_option(c"start", &CString::new(start.to_string()).unwrap())?;
        self.set_option(c"length", &CString::new(length.to_string()).unwrap())
    }

    fn configure_video_export(&self, video: &VideoExport) -> Result<()> {
        let video_id = CString::new(video.video_track.to_string()).unwrap();
        let (width, height) = video.size;
        if width <= 0 || height <= 0 {
            return Err("导出分辨率无效".into());
        }
        let (width, height) = if video.gif {
            (width, height)
        } else {
            ((width & !1).max(2), (height & !1).max(2))
        };
        let mut filters = Self::rotation_filters(video.rotation.rem_euclid(360));
        if !filters.is_empty() {
            filters.push(',');
        }
        if let Some(fps) = video.fps {
            filters.push_str(&format!("fps={fps},"));
        }
        let pixel_format = if video.gif { "rgb8" } else { "yuv420p" };
        let filter = CString::new(format!(
            "lavfi=[{filters}scale={width}:{height}:flags=lanczos,setsar=1,format={pixel_format}]"
        ))
        .unwrap();
        for (name, value) in [
            (c"vid", video_id.as_c_str()),
            (c"video-rotate", c"no"),
            (c"vf", &filter),
        ] {
            self.set_option(name, value)?;
        }
        if video.gif {
            self.set_option(c"of", c"gif")?;
            return self.set_option(c"ovc", c"gif");
        }
        let audio_bitrate = if video.audio_track.is_some() {
            video
                .bitrate
                .map_or(128_000, |total| (total / 4).min(128_000))
        } else {
            0
        };
        let video_options = video.bitrate.map_or_else(
            || format!("preset=medium,crf={}", video.crf),
            |total| {
                let rate = total - audio_bitrate;
                format!(
                    "preset=medium,b={rate},minrate={rate},maxrate={rate},bufsize={rate},x264-params=filler=1"
                )
            },
        );
        let video_options = CString::new(video_options).unwrap();
        for (name, value) in [
            (c"of", c"mp4"),
            (c"ofopts", c"movflags=+faststart"),
            (c"ovc", c"libx264"),
            (c"ovcopts", &video_options),
        ] {
            self.set_option(name, value)?;
        }
        if video.audio_track.is_some() {
            self.set_option(c"oac", c"aac")?;
            self.set_option(
                c"oacopts",
                &CString::new(format!("b={audio_bitrate}")).unwrap(),
            )?;
        }
        Ok(())
    }
}
