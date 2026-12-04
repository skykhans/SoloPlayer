use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use gpui::http_client::Url;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, Api, DhtSessionConfig, Session,
    SessionOptions, ValidatedTorrentMetaV1Info,
    http_api::{HttpApi, HttpApiOptions},
};
use librqbit_dualstack_sockets::{BindOpts, TcpListener};
use serde::{Deserialize, Serialize};
use tokio::sync::oneshot;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Input {
    File(PathBuf),
    Url(Url),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct File {
    pub info_hash: String,
    pub id: usize,
    pub name: String,
}

pub struct Stream {
    pub url: Url,
    pub files: Vec<File>,
    pub selected: usize,
}

pub enum Event {
    ChooseFile(Vec<File>, oneshot::Sender<usize>),
    StreamReady(Stream),
    SourcesUnavailable(bool),
}

pub struct Worker {
    pub events: Receiver<Result<Event, String>>,
    cancel: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
    cached_bytes: Arc<AtomicU64>,
}

impl Worker {
    pub fn start(
        input: Input,
        requested_file: Option<File>,
        cache_directory: PathBuf,
    ) -> std::io::Result<Self> {
        let (send, events) = mpsc::channel();
        let (cancel, stopped) = oneshot::channel();
        let cached_bytes = Arc::new(AtomicU64::new(0));
        let stats = cached_bytes.clone();
        let thread = thread::Builder::new()
            .name("solo-bt".into())
            .spawn(move || {
                let run = || -> Result<(), String> {
                    let cache = tempfile::Builder::new()
                        .prefix("solo-player-bt-")
                        .tempdir_in(&cache_directory)
                        .map_err(|error| format!("无法创建 BT 缓存 · {error}"))?;
                    let runtime = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(|error| format!("无法启动 BT 引擎 · {error}"))?;
                    runtime.block_on(async {
                        let session = match Session::new_with_opts(
                            cache.path().to_owned(),
                            SessionOptions {
                                dht: Some(DhtSessionConfig {
                                    persistence: None,
                                    ..Default::default()
                                }),
                                ..Default::default()
                            },
                        )
                        .await
                        {
                            Ok(session) => session,
                            Err(error) => return Err(format!("无法启动 BT 会话 · {error:#}")),
                        };
                        let result = tokio::select! {
                            biased;
                            _ = stopped => Ok(()),
                            result = serve(session.clone(), input, requested_file, &send, &stats) => result,
                        };
                        let _ = tokio::time::timeout(Duration::from_secs(2), session.stop()).await;
                        result
                    })
                };
                if let Err(error) = run() {
                    let _ = send.send(Err(error));
                }
            })?;
        Ok(Self {
            events,
            cancel: Some(cancel),
            thread: Some(thread),
            cached_bytes,
        })
    }

    pub fn cancel(&mut self) {
        self.cancel.take();
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }

    pub fn cached_bytes(&self) -> u64 {
        self.cached_bytes.load(Ordering::Relaxed)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn playable_files(
    info: &ValidatedTorrentMetaV1Info<impl AsRef<[u8]>>,
    info_hash: &str,
    only_files: Option<&HashSet<usize>>,
) -> Vec<File> {
    info.iter_file_details()
        .enumerate()
        .filter(|(id, details)| {
            details.len > 0
                && !details.attrs().padding
                && only_files.is_none_or(|files| files.contains(id))
        })
        .filter_map(|(id, details)| {
            let name = details.filename.to_string();
            crate::library::is_audio_video(Path::new(&name)).then(|| File {
                info_hash: info_hash.to_owned(),
                id,
                name,
            })
        })
        .collect()
}

async fn serve(
    session: Arc<Session>,
    input: Input,
    requested_file: Option<File>,
    send: &mpsc::Sender<Result<Event, String>>,
    cached_bytes: &AtomicU64,
) -> Result<(), String> {
    let source = match input {
        Input::File(path) => AddTorrent::from_bytes(
            std::fs::read(path).map_err(|error| format!("无法读取种子 · {error}"))?,
        ),
        Input::Url(url) => AddTorrent::from_url(url.to_string()),
    };
    let list = tokio::time::timeout(
        Duration::from_secs(60),
        session.add_torrent(
            source,
            Some(AddTorrentOptions {
                list_only: true,
                ..Default::default()
            }),
        ),
    )
    .await
    .map_err(|_| "等待 BT 元数据超时，请检查链接和可用种源".to_owned())?
    .map_err(|error| format!("无法解析种子 · {error:#}"))?;
    let AddTorrentResponse::ListOnly(list) = list else {
        return Err("BT 引擎未返回种子文件列表".into());
    };
    let info_hash = list.info_hash.as_string();
    if let Some(file) = &requested_file
        && file.info_hash != info_hash
    {
        return Err("种子已更换，请重新打开种子文件或链接".into());
    }
    let only_files = list
        .only_files
        .filter(|_| requested_file.is_none())
        .map(|files| files.into_iter().collect::<HashSet<_>>());
    let files = playable_files(&list.info, &info_hash, only_files.as_ref());
    let file_id = match (requested_file, files.as_slice()) {
        (Some(file), _) => file.id,
        (None, []) if only_files.is_some() => {
            return Err("磁力链接所选文件中没有可播放的音视频".into());
        }
        (None, []) => return Err("种子中没有可播放的音视频".into()),
        (None, [file]) => file.id,
        (None, _) => {
            let (select, selected) = oneshot::channel();
            if send
                .send(Ok(Event::ChooseFile(files.clone(), select)))
                .is_err()
            {
                return Ok(());
            }
            let Ok(id) = selected.await else {
                return Ok(());
            };
            id
        }
    };
    let selected = files
        .iter()
        .position(|file| file.id == file_id)
        .ok_or("种子中找不到所选音视频")?;
    let AddTorrentResponse::Added(torrent_id, handle) = session
        .add_torrent(
            AddTorrent::from_bytes(list.torrent_bytes),
            Some(AddTorrentOptions {
                only_files: Some(vec![file_id]),
                initial_peers: Some(list.seen_peers),
                ..Default::default()
            }),
        )
        .await
        .map_err(|error| format!("无法启动分片下载 · {error:#}"))?
    else {
        return Err("BT 引擎未启动分片下载".into());
    };
    handle
        .wait_until_initialized()
        .await
        .map_err(|error| format!("无法初始化 BT 缓存 · {error:#}"))?;

    let listener = TcpListener::bind_tcp(
        ([127, 0, 0, 1], 0).into(),
        BindOpts {
            request_dualstack: false,
            reuseport: false,
            device: None,
        },
    )
    .map_err(|error| format!("无法启动 BT 本地串流 · {error}"))?;
    let password = format!("{:032x}", rand::random::<u128>());
    let url = Url::parse(&format!(
        "http://solo:{password}@{}/torrents/{torrent_id}/stream/{file_id}",
        listener.bind_addr()
    ))
    .expect("valid loopback stream URL");
    let server = HttpApi::new(
        Api::new(session, None, None),
        Some(HttpApiOptions {
            read_only: true,
            basic_auth: Some(("solo".into(), password)),
            ..Default::default()
        }),
    );
    if send
        .send(Ok(Event::StreamReady(Stream {
            url,
            files,
            selected,
        })))
        .is_err()
    {
        return Ok(());
    }
    let watch_sources = async {
        let mut interval = tokio::time::interval_at(
            tokio::time::Instant::now() + Duration::from_secs(3),
            Duration::from_secs(1),
        );
        let mut unavailable = false;
        loop {
            interval.tick().await;
            let stats = handle.stats();
            cached_bytes.store(stats.progress_bytes, Ordering::Relaxed);
            let next = !stats.finished
                && stats.live.is_some_and(|live| {
                    let peers = live.snapshot.peer_stats;
                    peers.live == 0 && peers.connecting == 0 && peers.queued == 0
                });
            if next != unavailable {
                unavailable = next;
                if send
                    .send(Ok(Event::SourcesUnavailable(unavailable)))
                    .is_err()
                {
                    break;
                }
            }
        }
    };
    tokio::select! {
        result = server.make_http_api_and_run(listener, None) => {
            result.map_err(|error| format!("BT 本地串流中断 · {error:#}"))
        }
        () = watch_sources => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playable_files_skip_padding_without_renumbering_magnet_selection() {
        let bytes = b"d4:infod5:filesl\
            d4:attr1:p6:lengthi2e4:pathl7:pad.mp4ee\
            d6:lengthi3e4:pathl8:clip.mp4ee\
            d6:lengthi4e4:pathl9:extra.waveee\
            4:name7:fixture12:piece lengthi16384e6:pieces20:00000000000000000000ee";
        let torrent = librqbit::torrent_from_bytes(bytes).unwrap();
        let info_hash = torrent.info_hash.as_string();
        let info = torrent.info.data.validate().unwrap();
        let files = playable_files(&info, &info_hash, None);
        let ids = files.iter().map(|file| file.id).collect::<Vec<_>>();
        assert_eq!(ids, [1, 2]);
        assert_eq!(
            playable_files(&info, &info_hash, Some(&HashSet::from([0, 2]))),
            [files[1].clone()]
        );
    }
}
