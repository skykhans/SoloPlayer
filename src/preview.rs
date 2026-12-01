use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use crate::media::{Media, Mpv, VideoFrame};

#[derive(Clone, Copy, PartialEq)]
pub struct PreviewTime {
    pub seconds: f64,
    pub rotation: i64,
}

pub struct PreviewDecoder {
    pending: Arc<Mutex<Option<PreviewTime>>>,
    wake: mpsc::SyncSender<()>,
    pub frames: mpsc::Receiver<(PreviewTime, VideoFrame)>,
}

impl PreviewDecoder {
    pub fn start(engine: Arc<Mpv>, path: PathBuf) -> Self {
        let pending = Arc::new(Mutex::new(None));
        let latest = pending.clone();
        let (wake, requests) = mpsc::sync_channel(1);
        let (finished, frames) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let _ = decode_previews(engine, path, latest, requests, finished);
        });
        Self {
            pending,
            wake,
            frames,
        }
    }

    pub fn request(&self, time: PreviewTime) {
        *self.pending.lock().unwrap() = Some(time);
        let _ = self.wake.try_send(());
    }
}

fn decode_previews(
    engine: Arc<Mpv>,
    path: PathBuf,
    pending: Arc<Mutex<Option<PreviewTime>>>,
    requests: mpsc::Receiver<()>,
    finished: mpsc::SyncSender<(PreviewTime, VideoFrame)>,
) -> Result<(), String> {
    let mut media = Media::open_preview(engine, &path)?;
    let Some((state, _)) = wait_for_frame(&mut media, 0)? else {
        return Ok(());
    };
    while requests.recv().is_ok() {
        let Some(request) = pending.lock().unwrap().take() else {
            continue;
        };
        let rotation = request.rotation - media.rotation_offset();
        if rotation != 0 {
            media.rotate(Some(rotation))?;
        }
        let restart = media.restart_count;
        media.seek(request.seconds.min((state.duration - 0.001).max(0.0)))?;
        if let Some((_, frame)) = wait_for_frame(&mut media, restart)? {
            let current = pending.lock().unwrap().is_none_or(|next| next == request);
            if current && finished.send((request, frame)).is_err() {
                break;
            }
        }
    }
    Ok(())
}

fn wait_for_frame(
    media: &mut Media,
    restart: u64,
) -> Result<Option<(crate::media::Playback, VideoFrame)>, String> {
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut frame = None;
    while std::time::Instant::now() < deadline {
        let state = media.playback()?;
        if let Some(current) = media.frame(320.0, 180.0)? {
            frame = Some(current);
        }
        if state.ready
            && !media.seeking()
            && media.restart_count != restart
            && let Some(frame) = frame
        {
            return Ok(Some((state, frame)));
        }
        thread::sleep(Duration::from_millis(6));
    }
    Ok(None)
}
