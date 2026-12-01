use std::{
    path::PathBuf,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};

use crate::media::{Media, Mpv, VideoFrame};

const PREVIEW_SETTLE: Duration = Duration::from_millis(75);
const PREVIEW_SIZE: (f64, f64) = (640.0, 360.0);

#[derive(Clone, Copy, PartialEq)]
pub struct PreviewTime {
    pub seconds: f64,
    pub rotation: i64,
}

#[derive(Clone, Copy, Default, PartialEq)]
struct PreviewRequest {
    revision: u64,
    time: Option<PreviewTime>,
}

pub struct PreviewDecoder {
    pending: Arc<Mutex<PreviewRequest>>,
    wake: mpsc::SyncSender<()>,
    frame: Arc<Mutex<Option<(PreviewTime, VideoFrame)>>>,
}

impl PreviewDecoder {
    pub fn start(engine: Arc<Mpv>, path: PathBuf) -> Self {
        let pending = Arc::new(Mutex::new(PreviewRequest::default()));
        let target = pending.clone();
        let (wake, requests) = mpsc::sync_channel(1);
        let frame = Arc::new(Mutex::new(None));
        let finished = frame.clone();
        thread::spawn(move || {
            let _ = decode_previews(engine, path, target, requests, finished);
        });
        Self {
            pending,
            wake,
            frame,
        }
    }

    pub fn request(&self, time: Option<PreviewTime>) {
        let mut pending = self.pending.lock().unwrap();
        pending.revision += 1;
        pending.time = time;
        let _ = self.wake.try_send(());
    }

    pub fn take_frame(&self) -> Option<(PreviewTime, VideoFrame)> {
        self.frame.lock().unwrap().take()
    }
}

fn decode_previews(
    engine: Arc<Mpv>,
    path: PathBuf,
    target: Arc<Mutex<PreviewRequest>>,
    requests: mpsc::Receiver<()>,
    finished: Arc<Mutex<Option<(PreviewTime, VideoFrame)>>>,
) -> Result<(), String> {
    let mut media = Media::open_preview(engine, &path)?;
    if !wait_for_seek(&mut media, 0, || true)? {
        return Ok(());
    }
    let duration = media.number(c"duration");
    let (width, height) = PREVIEW_SIZE;
    media.render_frame(width, height, true)?;
    let mut request = PreviewRequest::default();
    let mut refine = false;
    loop {
        let exact = if refine {
            match requests.recv_timeout(PREVIEW_SETTLE) {
                Ok(()) => false,
                Err(mpsc::RecvTimeoutError::Timeout) => true,
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        } else if requests.recv().is_ok() {
            false
        } else {
            break;
        };
        let next = *target.lock().unwrap();
        let exact = exact && next == request;
        if !exact && next == request {
            continue;
        }
        request = next;
        refine = false;
        let Some(time) = request.time else {
            continue;
        };
        let rotation = time.rotation - media.rotation_offset();
        if rotation != 0 {
            media.rotate(Some(rotation))?;
        }
        let restart = media.restart_count;
        let seconds = time.seconds.min((duration - 0.001).max(0.0));
        if exact {
            media.seek(seconds)?;
        } else {
            media.preview_seek(seconds)?;
        }
        let active = || {
            let next = *target.lock().unwrap();
            next.time.is_some_and(|next| next.rotation == time.rotation)
                && (!exact || next == request)
        };
        if wait_for_seek(&mut media, restart, active)? {
            let position = media.number(c"time-pos");
            refine = !exact && (position - seconds).abs() > 0.05;
            if active()
                && let Some(frame) = media.render_frame(width, height, true)?
            {
                let actual = PreviewTime {
                    seconds: position,
                    rotation: time.rotation,
                };
                *finished.lock().unwrap() = Some((actual, frame));
            }
        }
    }
    Ok(())
}

fn wait_for_seek(
    media: &mut Media,
    restart: u64,
    active: impl Fn() -> bool,
) -> Result<bool, String> {
    let deadline = Instant::now() + Duration::from_secs(3);
    while active() && Instant::now() < deadline {
        media.poll_events(0.004)?;
        if media.restart_count != restart && !media.seeking() {
            return Ok(true);
        }
    }
    Ok(false)
}
