use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak, mpsc},
    thread,
    time::{Duration, Instant},
};

use tokio::sync::Notify;

use crate::media::{Media, Mpv, VideoFrame};

const PREVIEW_SIZE: (f64, f64) = (320.0, 180.0);
const CACHE_SIZE: usize = 48;

#[derive(Clone, Copy, PartialEq)]
pub struct PreviewTime {
    pub seconds: f64,
    pub rotation: i64,
}

#[derive(Default)]
struct PreviewState {
    target: Option<PreviewTime>,
    frames: VecDeque<(PreviewTime, Arc<VideoFrame>)>,
}

pub struct PreviewDecoder {
    state: Arc<Mutex<PreviewState>>,
    wake: mpsc::SyncSender<()>,
}

impl PreviewDecoder {
    pub fn start(engine: Arc<Mpv>, path: PathBuf, render_wakeup: Arc<Notify>) -> Self {
        let state = Arc::new(Mutex::new(PreviewState::default()));
        let shared = Arc::downgrade(&state);
        let (wake, requests) = mpsc::sync_channel(1);
        thread::spawn(move || decode_previews(engine, path, shared, requests, render_wakeup));
        Self { state, wake }
    }

    pub fn request(&self, time: Option<PreviewTime>) {
        let mut state = self.state.lock().unwrap();
        state.target = time;
        if time.is_some_and(|time| !state.frames.iter().any(|(cached, _)| *cached == time)) {
            let _ = self.wake.try_send(());
        }
    }

    pub fn frame(&self, time: PreviewTime) -> Option<Arc<VideoFrame>> {
        let mut state = self.state.lock().unwrap();
        let index = state
            .frames
            .iter()
            .position(|(cached, _)| *cached == time)?;
        let entry = state.frames.remove(index)?;
        let frame = entry.1.clone();
        state.frames.push_back(entry);
        Some(frame)
    }
}

fn decode_previews(
    engine: Arc<Mpv>,
    path: PathBuf,
    shared: Weak<Mutex<PreviewState>>,
    requests: mpsc::Receiver<()>,
    render_wakeup: Arc<Notify>,
) -> Result<(), String> {
    let mut media = Media::open_preview(engine, &path)?;
    let (width, height) = PREVIEW_SIZE;
    let active = || shared.strong_count() != 0;
    if !wait_for_frame(&mut media, active, |media| media.restart_count > 0)? {
        return Ok(());
    }
    media.render_frame(width, height, true)?;
    while requests.recv().is_ok() {
        // Request only the most recent uncached position after mouse movement.
        thread::sleep(Duration::from_millis(32));
        let Some(state) = shared.upgrade() else {
            break;
        };
        let target = {
            let state = state.lock().unwrap();
            state
                .target
                .filter(|time| !state.frames.iter().any(|(cached, _)| cached == time))
        };
        drop(state);
        let Some(time) = target else {
            continue;
        };
        let rotation = time.rotation - media.rotation_offset();
        if rotation != 0 {
            media.rotate(Some(rotation))?;
        }
        if seek_frame(&mut media, time.seconds, active)?
            && let Some(frame) = media.render_frame(width, height, true)?
            && let Some(state) = shared.upgrade()
        {
            let mut state = state.lock().unwrap();
            if state.frames.len() == CACHE_SIZE {
                state.frames.pop_front();
            }
            state.frames.push_back((time, Arc::new(frame)));
            if state.target == Some(time) {
                render_wakeup.notify_one();
            }
        }
    }
    Ok(())
}

pub fn file_thumbnail(engine: Arc<Mpv>, path: &Path) -> Result<Option<VideoFrame>, String> {
    let mut media = Media::open_preview(engine, path)?;
    let (width, height) = PREVIEW_SIZE;
    if !wait_for_frame(&mut media, || true, |media| media.restart_count > 0)? {
        return Ok(None);
    }
    let playback = media.playback();
    if playback.seekable && !media.audio_only() && playback.duration > 0.0 {
        let seconds = (playback.duration * 0.1).min(15.0);
        if !seek_frame(&mut media, seconds, || true)? {
            return Ok(None);
        }
    }
    media.render_frame(width, height, true)
}

fn seek_frame(media: &mut Media, seconds: f64, active: impl Fn() -> bool) -> Result<bool, String> {
    let duration = media.playback().duration;
    media.commit_seek(seconds.min((duration - 0.001).max(0.0)))?;
    let mut result = None;
    wait_for_frame(media, active, |media| {
        result = media.take_seek_result();
        result.is_some()
    })?;
    Ok(result.is_some_and(|result| result.is_ok()))
}

fn wait_for_frame(
    media: &mut Media,
    active: impl Fn() -> bool,
    mut ready: impl FnMut(&mut Media) -> bool,
) -> Result<bool, String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while active() && Instant::now() < deadline {
        media.poll_events(0.01)?;
        if ready(media) {
            return Ok(true);
        }
        media.skip_pending_frame()?;
    }
    Ok(false)
}
