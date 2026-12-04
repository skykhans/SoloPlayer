use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use md4::{Digest, Md4};
use percent_encoding::percent_decode_str;
use serde::{Deserialize, Serialize};

const PART_SIZE: usize = 9_728_000;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Link {
    pub url: String,
    pub name: String,
    pub hash: [u8; 16],
    size: u64,
}

impl Link {
    pub fn parse(url: &str) -> Option<Self> {
        let prefix = url.get(..13)?;
        if !prefix.eq_ignore_ascii_case("ed2k://|file|") {
            return None;
        }
        let fields = url.get(13..)?;
        if url.chars().any(|c| c.is_control() || c.is_ascii_whitespace()) {
            return None;
        }
        let mut fields = fields.split('|');
        let name = percent_decode_str(fields.next()?)
            .decode_utf8()
            .ok()?
            .into_owned();
        if name.is_empty()
            || name.ends_with([' ', '.'])
            || name
                .chars()
                .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
            || !crate::library::is_audio_video(Path::new(&name))
        {
            return None;
        }
        let size = fields.next()?.parse().ok().filter(|&size| size > 0)?;
        let hex = fields.next()?;
        if hex.len() != 32 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let mut hash = [0; 16];
        for (index, byte) in hash.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).ok()?;
        }
        let tail = fields.collect::<Vec<_>>();
        if tail.last() != Some(&"/") {
            return None;
        }
        Some(Self {
            url: url.to_owned(),
            name,
            hash,
            size,
        })
    }
}

pub struct Download {
    pub result: Receiver<Result<PathBuf, String>>,
    cancel: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl Download {
    pub fn start(link: Link) -> Result<Self, String> {
        let incoming = std::env::var_os("SOLO_AMULE_INCOMING")
            .map(PathBuf::from)
            .filter(|folder| folder.is_dir())
            .ok_or("请将 SOLO_AMULE_INCOMING 设为 aMule 的已完成下载目录")?;
        let (send, result) = mpsc::channel();
        let (cancel, stopped) = mpsc::channel();
        let thread = thread::Builder::new()
            .name("solo-ed2k".into())
            .spawn(move || match wait_for_file(link, &incoming, &stopped) {
                Ok(Some(path)) => {
                    let _ = send.send(Ok(path));
                }
                Ok(None) => {}
                Err(error) => {
                    let _ = send.send(Err(error));
                }
            })
            .map_err(|error| format!("无法启动 eD2k 下载 · {error}"))?;
        Ok(Self {
            result,
            cancel: Some(cancel),
            thread: Some(thread),
        })
    }

    pub fn cancel(&mut self) {
        self.cancel.take();
    }

    pub fn finished(&self) -> bool {
        self.thread.as_ref().is_some_and(JoinHandle::is_finished)
    }
}

impl Drop for Download {
    fn drop(&mut self) {
        self.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn wait_for_file(
    link: Link,
    incoming: &Path,
    stopped: &Receiver<()>,
) -> Result<Option<PathBuf>, String> {
    let path = incoming.join(&link.name);
    let mut submitted = false;
    let mut last_partial_size: Option<(u64, u8)> = None;
    loop {
        if stopped.try_recv() != Err(TryRecvError::Empty) {
            return Ok(None);
        }
        match File::open(&path) {
            Ok(file) => {
                let size = file.metadata().map_err(|error| error.to_string())?.len();
                if size < link.size && submitted {
                    let stalled = match last_partial_size {
                        Some((prev, count)) if prev == size => count.saturating_add(1),
                        _ => 0,
                    };
                    if stalled < 5 {
                        last_partial_size = Some((size, stalled));
                        if stopped.recv_timeout(Duration::from_secs(1))
                            != Err(RecvTimeoutError::Timeout)
                        {
                            return Ok(None);
                        }
                        continue;
                    }
                }
                if size != link.size {
                    return Err(format!(
                        "aMule 下载目录中的同名文件大小不符 · {}",
                        link.name
                    ));
                }
                match hash_file(file, size, stopped)
                    .map_err(|error| format!("无法校验 eD2k 文件 · {error}"))?
                {
                    Some(hash) if hash == link.hash => return Ok(Some(path)),
                    Some(_) => {
                        return Err(format!(
                            "aMule 下载目录中的同名文件哈希不符 · {}",
                            link.name
                        ));
                    }
                    None => return Ok(None),
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                last_partial_size = None;
            }
            Err(error) => return Err(format!("无法读取 aMule 下载目录 · {error}")),
        }
        if !submitted {
            if !submit(&link, stopped)? {
                return Ok(None);
            }
            submitted = true;
        }
        if stopped.recv_timeout(Duration::from_secs(1)) != Err(RecvTimeoutError::Timeout) {
            return Ok(None);
        }
    }
}

fn submit(link: &Link, stopped: &Receiver<()>) -> Result<bool, String> {
    if stopped.try_recv() != Err(TryRecvError::Empty) {
        return Ok(false);
    }
    let output = tempfile::tempfile().map_err(|error| error.to_string())?;
    let mut command = Command::new("amulecmd");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .args(["-h", "127.0.0.1", "-c", &format!("Add {}", link.url)])
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(output.try_clone().map_err(|error| error.to_string())?)
        .stderr(output.try_clone().map_err(|error| error.to_string())?)
        .spawn()
        .map_err(|error| format!("无法启动 amulecmd · {error}"))?;
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            use std::io::{Seek, SeekFrom};
            let mut output = output;
            output
                .seek(SeekFrom::Start(0))
                .map_err(|error| error.to_string())?;
            let mut bytes = Vec::new();
            output
                .read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            let text = String::from_utf8_lossy(&bytes);
            if status.success()
                && (text.contains("Request succeeded") || text.contains("already on list"))
            {
                return Ok(true);
            }
            return Err(format!("aMule 未接受该链接 · {}", text.trim()));
        }
        let cancelled =
            stopped.recv_timeout(Duration::from_millis(100)) != Err(RecvTimeoutError::Timeout);
        if cancelled || Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return if cancelled {
                Ok(false)
            } else {
                Err("连接本机 aMule 超时".into())
            };
        }
    }
}

fn hash_file(
    mut file: File,
    mut remaining: u64,
    stopped: &Receiver<()>,
) -> io::Result<Option<[u8; 16]>> {
    let single_part = remaining < PART_SIZE as u64;
    let mut buffer = vec![0; remaining.min(PART_SIZE as u64) as usize];
    let mut aggregate = Md4::new();
    loop {
        if stopped.try_recv() != Err(TryRecvError::Empty) {
            return Ok(None);
        }
        let length = remaining.min(PART_SIZE as u64) as usize;
        file.read_exact(&mut buffer[..length])?;
        let part = Md4::digest(&buffer[..length]);
        if single_part {
            return Ok(Some(part.into()));
        }
        aggregate.update(part);
        if length < PART_SIZE {
            return Ok(Some(aggregate.finalize().into()));
        }
        remaining -= length as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_case_insensitive_ed2k_and_rejects_whitespace() {
        let valid = "ED2K://|FILE|movie.mp4|1024|0123456789abcdef0123456789abcdef|/";
        let link = Link::parse(valid).expect("valid uppercase ed2k");
        assert_eq!(link.name, "movie.mp4");

        let with_space = "ed2k://|file|my movie.mp4|1024|0123456789abcdef0123456789abcdef|/";
        assert!(Link::parse(with_space).is_none());
    }
}
