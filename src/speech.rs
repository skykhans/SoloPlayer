use std::{
    env, fs, io,
    net::{Ipv4Addr, TcpListener},
    path::PathBuf,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use reqwest::{Client, multipart};
use serde::Deserialize;
use serde_json::json;
use tempfile::TempPath;
use tokio::sync::Notify;

use crate::media::{ExportFormat, Media, Mpv};

pub const LIVE_SECONDS: f64 = 12.0;
pub const LANGUAGES: [(&str, &str); 4] = [
    ("auto", "自动"),
    ("ja", "日语"),
    ("ko", "韩语"),
    ("en", "英语"),
];

pub struct WhisperServer {
    child: Child,
    pub endpoint: WhisperEndpoint,
}

#[derive(Clone, Copy)]
pub struct WhisperEndpoint {
    port: u16,
}

impl WhisperServer {
    pub fn start() -> Result<Self, String> {
        #[cfg(target_os = "windows")]
        let folder = env::current_exe()
            .map_err(|error| error.to_string())?
            .with_file_name("whisper");
        #[cfg(target_os = "macos")]
        let folder = crate::library::Library::data_path()
            .ok_or("无法确定 Whisper 安装目录")?
            .with_file_name("whisper");

        let binary = folder.join(if cfg!(windows) {
            "whisper-server.exe"
        } else {
            "whisper-server"
        });
        let model = folder.join("ggml-base.bin");
        if !binary.is_file() || !model.is_file() {
            return Err(format!(
                "缺少 {}。{}",
                if !binary.is_file() {
                    "Whisper 识别组件"
                } else {
                    "Whisper 多语言模型"
                },
                if cfg!(windows) {
                    "请运行 scripts/install-whisper.ps1"
                } else {
                    "请按 README 的 macOS 步骤安装智能字幕组件"
                },
            ));
        }

        let address = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .and_then(|listener| listener.local_addr())
            .map_err(|error| format!("无法分配 Whisper 本地端口 · {error}"))?;
        let port = address.port();
        let mut command = Command::new(binary);
        command
            .current_dir(folder)
            .args([
                "--host",
                "127.0.0.1",
                "--port",
                &port.to_string(),
                "--model",
            ])
            .arg(model)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let child = command
            .spawn()
            .map_err(|error| format!("无法启动 Whisper 识别进程 · {error}"))?;
        Ok(Self {
            child,
            endpoint: WhisperEndpoint { port },
        })
    }

    pub fn exit_status(&mut self) -> io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

impl Drop for WhisperServer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Output {
    #[default]
    Original,
    Chinese,
    Bilingual,
}

impl Output {
    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "原文",
            Self::Chinese => "简体中文",
            Self::Bilingual => "中外双语",
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Translation {
    #[default]
    Ollama,
    DeepSeek,
}

impl Translation {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ollama => "本地 Ollama",
            Self::DeepSeek => "在线 DeepSeek",
        }
    }
}

#[derive(Deserialize)]
pub struct Cue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

#[derive(Clone)]
pub struct Source {
    pub engine: Arc<Mpv>,
    pub path: PathBuf,
    pub track: i64,
    pub duration: f64,
    pub language: &'static str,
    pub output: Output,
    pub translation: Translation,
    pub whisper: WhisperEndpoint,
}

pub enum Scope {
    Batch,
    Live(u64),
}

pub enum Generated {
    Batch(TempPath),
    Live(u64, Vec<Cue>),
}

pub struct Job {
    cancelled: Arc<AtomicBool>,
    wake: Arc<Notify>,
    worker: Option<JoinHandle<Result<Generated, String>>>,
}

impl Job {
    pub fn start(source: Source, scope: Scope) -> io::Result<Self> {
        let cancelled = Arc::new(AtomicBool::new(false));
        let wake = Arc::new(Notify::new());
        let worker = thread::Builder::new().name("solo-speech".into()).spawn({
            let cancelled = cancelled.clone();
            let wake = wake.clone();
            move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map_err(|error| error.to_string())?;
                runtime.block_on(async {
                    tokio::select! {
                        biased;
                        _ = wake.notified() => Err("已取消智能字幕".into()),
                        result = generate(&source, scope, &cancelled) => result,
                    }
                })
            }
        })?;
        Ok(Self {
            cancelled,
            wake,
            worker: Some(worker),
        })
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.wake.notify_one();
    }

    pub fn finished(&self) -> bool {
        self.worker.as_ref().is_some_and(JoinHandle::is_finished)
    }

    pub fn poll(&mut self) -> Option<Result<Generated, String>> {
        self.finished().then(|| {
            self.worker
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("智能字幕任务意外结束".into()))
        })
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.cancel();
            let _ = worker.join();
        }
    }
}

async fn generate(
    source: &Source,
    scope: Scope,
    cancelled: &AtomicBool,
) -> Result<Generated, String> {
    let loopback = Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(3))
        .timeout(Duration::from_secs(180))
        .build()
        .map_err(|error| error.to_string())?;
    let translation = if source.output != Output::Original {
        Some(Translator::new(&loopback, source.translation)?)
    } else {
        None
    };
    let files = tempfile::Builder::new()
        .prefix("solo-speech-")
        .tempdir()
        .map_err(|error| error.to_string())?;
    let wav = files.path().join("audio.wav");
    let (mut start, end, step) = match scope {
        Scope::Batch => (0.0, source.duration, 30.0),
        Scope::Live(chunk) => {
            let start = chunk as f64 * LIVE_SECONDS;
            (
                start,
                (start + LIVE_SECONDS).min(source.duration),
                LIVE_SECONDS,
            )
        }
    };
    let mut cues = Vec::new();
    while start < end {
        let length = (end - start).min(step);
        if length < 0.05 {
            break;
        }
        let exported = match Media::export(
            source.engine.clone(),
            &source.path,
            &wav,
            ExportFormat::Speech {
                track: source.track,
                start,
                length,
            },
            cancelled,
            &AtomicU8::new(0),
        ) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return Err("已取消智能字幕".into()),
            Err(error) if start > 0.0 && error == "未生成媒体数据" => break,
            Err(error) => return Err(format!("无法提取识别音频 · {error}")),
        };
        if exported == 0 {
            break;
        }
        let audio = fs::read(&wav).map_err(|error| error.to_string())?;
        fs::remove_file(&wav).map_err(|error| error.to_string())?;
        let mut segment = recognize(&loopback, audio, source).await?;
        segment.retain_mut(|cue| {
            cue.start = start + cue.start.clamp(0.0, length);
            cue.end = start + cue.end.clamp(0.0, length);
            cue.text = cue.text.trim().replace(['\r', '\n'], " ");
            cue.end > cue.start && !cue.text.is_empty()
        });
        if let Some(translation) = &translation
            && !segment.is_empty()
        {
            translation.apply(&mut segment, source.output).await?;
        }
        cues.append(&mut segment);
        start += length;
    }
    match scope {
        Scope::Live(chunk) => Ok(Generated::Live(chunk, cues)),
        Scope::Batch => write_srt(cues).map(Generated::Batch),
    }
}

async fn recognize(client: &Client, audio: Vec<u8>, source: &Source) -> Result<Vec<Cue>, String> {
    #[derive(Deserialize)]
    struct Transcript {
        segments: Vec<Cue>,
    }

    let endpoint = format!("http://127.0.0.1:{}", source.whisper.port);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let within_deadline = Instant::now() < deadline;
        match client
            .get(&endpoint)
            .timeout(Duration::from_secs(1))
            .send()
            .await
        {
            Ok(response) if response.status().is_success() => break,
            Ok(response)
                if response.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
                    && within_deadline =>
            {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            Err(error) if (error.is_connect() || error.is_timeout()) && within_deadline => {
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            _ => return Err("Whisper 识别进程未就绪，请检查本地模型和组件".into()),
        }
    }
    client
        .post(format!("{endpoint}/inference"))
        .multipart(
            multipart::Form::new()
                .part("file", multipart::Part::bytes(audio).file_name("audio.wav"))
                .text("language", source.language.to_owned())
                .text("response_format", "verbose_json")
                .text("token_timestamps", "false"),
        )
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("Whisper 识别请求失败 · {error}"))?
        .json::<Transcript>()
        .await
        .map(|response| response.segments)
        .map_err(|error| format!("Whisper 字幕格式无效 · {error}"))
}

enum Translator {
    Ollama(Client),
    DeepSeek {
        client: Client,
        key: String,
        model: String,
    },
}

impl Translator {
    fn new(loopback: &Client, backend: Translation) -> Result<Self, String> {
        match backend {
            Translation::Ollama => Ok(Self::Ollama(loopback.clone())),
            Translation::DeepSeek => {
                let key = env::var("DEEPSEEK_API_KEY")
                    .ok()
                    .filter(|key| !key.trim().is_empty())
                    .ok_or("请先设置 DEEPSEEK_API_KEY")?;
                let model =
                    env::var("SOLO_DEEPSEEK_MODEL").unwrap_or_else(|_| "deepseek-v4-flash".into());
                let client = Client::builder()
                    .redirect(reqwest::redirect::Policy::none())
                    .timeout(Duration::from_secs(90))
                    .build()
                    .map_err(|error| error.to_string())?;
                Ok(Self::DeepSeek { client, key, model })
            }
        }
    }

    async fn apply(&self, cues: &mut [Cue], output: Output) -> Result<(), String> {
        #[derive(Deserialize)]
        struct Translations {
            translations: Vec<String>,
        }

        let lines: Vec<&str> = cues.iter().map(|cue| cue.text.as_str()).collect();
        let messages = json!([
            {"role": "system", "content": "将用户 JSON 数组中的每条字幕独立翻译成简体中文。只输出 JSON 对象，格式为 {\"translations\":[\"译文\"]}。数组长度和顺序必须和输入一致，不得合并、拆分或遗漏。"},
            {"role": "user", "content": json!(lines).to_string()}
        ]);
        let (backend, request) = match self {
            Self::Ollama(client) => (
                "Ollama",
                client.post("http://127.0.0.1:11434/api/chat").json(&json!({
                    "model": "qwen2.5:7b", "messages": messages, "stream": false,
                    "format": {
                        "type": "object",
                        "properties": {"translations": {"type": "array", "items": {"type": "string"}}},
                        "required": ["translations"]
                    },
                    "options": {"temperature": 0}
                })),
            ),
            Self::DeepSeek { client, key, model } => (
                "DeepSeek",
                client.post("https://api.deepseek.com/chat/completions").bearer_auth(key).json(&json!({
                    "model": model, "messages": messages, "stream": false, "temperature": 0,
                    "thinking": {"type": "disabled"},
                    "response_format": {"type": "json_object"}
                })),
            ),
        };
        let response = request
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
            .map_err(|error| format!("{backend} 翻译请求失败 · {error}"))?
            .json::<serde_json::Value>()
            .await
            .map_err(|error| format!("{backend} 响应格式无效 · {error}"))?;
        let content = match self {
            Self::Ollama(_) => &response["message"]["content"],
            Self::DeepSeek { .. } => &response["choices"][0]["message"]["content"],
        };
        let translations: Translations = serde_json::from_str(
            content
                .as_str()
                .ok_or_else(|| format!("{backend} 未返回译文"))?,
        )
        .map_err(|error| format!("{backend} 译文格式无效 · {error}"))?;
        if translations.translations.len() != cues.len()
            || translations
                .translations
                .iter()
                .any(|text| text.trim().is_empty())
        {
            return Err(format!("{backend} 返回的译文与原字幕无法对齐"));
        }
        for (cue, translated) in cues.iter_mut().zip(translations.translations) {
            let translated = translated.trim().replace(['\r', '\n'], " ");
            cue.text = if output == Output::Bilingual {
                format!("{translated}\n{}", cue.text)
            } else {
                translated
            };
        }
        Ok(())
    }
}

fn write_srt(cues: Vec<Cue>) -> Result<TempPath, String> {
    use std::io::{BufWriter, Write};

    fn timestamp(seconds: f64) -> String {
        let ms = (seconds * 1000.0).round() as u64;
        format!(
            "{:02}:{:02}:{:02},{:03}",
            ms / 3_600_000,
            ms / 60_000 % 60,
            ms / 1_000 % 60,
            ms % 1_000
        )
    }

    if cues.is_empty() {
        return Err("所选音轨没有识别出字幕".into());
    }
    let mut file = tempfile::Builder::new()
        .prefix("solo-subtitles-")
        .suffix(".srt")
        .tempfile()
        .map_err(|error| error.to_string())?;
    let mut writer = BufWriter::new(file.as_file_mut());
    for (index, cue) in cues.into_iter().enumerate() {
        writeln!(
            writer,
            "{}\n{} --> {}\n{}\n",
            index + 1,
            timestamp(cue.start),
            timestamp(cue.end),
            cue.text
        )
        .map_err(|error| error.to_string())?;
    }
    writer.flush().map_err(|error| error.to_string())?;
    drop(writer);
    Ok(file.into_temp_path())
}
