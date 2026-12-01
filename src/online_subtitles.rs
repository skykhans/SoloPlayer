use std::{
    env,
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
    time::Duration,
};

use reqwest::{Client, RequestBuilder, Url, redirect::Policy};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

const API: &str = "https://api.opensubtitles.com/api/v1";
const USER_AGENT: &str = concat!("Solo Player v", env!("CARGO_PKG_VERSION"));
const HASH_BLOCK: usize = 65_536;

#[derive(Deserialize)]
pub struct Match {
    pub release: String,
    pub language: String,
    #[serde(default)]
    pub moviehash_match: bool,
    files: Vec<SubtitleFile>,
}

#[derive(Deserialize)]
struct SubtitleFile {
    file_id: u64,
    file_name: String,
}

impl Match {
    pub fn file(&self) -> Option<(u64, &str)> {
        let file = self.files.first()?;
        (self.files.len() == 1).then_some((file.file_id, file.file_name.as_str()))
    }
}

#[derive(Deserialize)]
struct SearchResponse {
    data: Vec<SearchResult>,
}

#[derive(Deserialize)]
struct SearchResult {
    attributes: Match,
}

#[derive(Serialize)]
struct SearchQuery<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    languages: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moviehash: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    moviehash_match: Option<&'static str>,
}

pub async fn search(
    title: &str,
    preferred: &str,
    path: Option<&Path>,
) -> Result<Vec<Match>, String> {
    let service = Service::new()?;
    let languages = match preferred {
        "zh,zho,chi" => Some("zh-cn,zh-tw"),
        "en,eng" => Some("en"),
        "ja,jpn" => Some("ja"),
        _ => None,
    };
    if let Some(hash) = path.and_then(movie_hash) {
        let results = service
            .search(SearchQuery {
                query: None,
                languages,
                moviehash: Some(hash),
                moviehash_match: Some("only"),
            })
            .await?;
        if !results.is_empty() {
            return Ok(results);
        }
    }
    service
        .search(SearchQuery {
            query: Some(title),
            languages,
            moviehash: None,
            moviehash_match: None,
        })
        .await
}

/// OpenSubtitles hashes the file size and the first and last 64 KiB.
fn movie_hash(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size < 2 * HASH_BLOCK as u64 {
        return None;
    }
    let mut hash = size;
    let mut block = vec![0; HASH_BLOCK];
    for offset in [0, size - HASH_BLOCK as u64] {
        file.seek(SeekFrom::Start(offset)).ok()?;
        file.read_exact(&mut block).ok()?;
        for word in block.chunks_exact(8) {
            hash = hash.wrapping_add(u64::from_le_bytes(word.try_into().unwrap()));
        }
    }
    Some(format!("{hash:016x}"))
}

pub async fn download(id: u64) -> Result<Url, String> {
    #[derive(Serialize)]
    struct Credentials {
        username: String,
        password: String,
    }

    #[derive(Deserialize)]
    struct Login {
        token: String,
        base_url: String,
    }

    #[derive(Deserialize)]
    struct Download {
        link: Url,
    }

    let service = Service::new()?;
    let credentials = Credentials {
        username: setting("SOLO_OPENSUBTITLES_USERNAME")?,
        password: setting("SOLO_OPENSUBTITLES_PASSWORD")?,
    };
    let login: Login = read(
        service
            .request(service.client.post(format!("{API}/login")))
            .json(&credentials),
    )
    .await?;
    let host = match login.base_url.as_str() {
        "api.opensubtitles.com" => "api.opensubtitles.com",
        "vip-api.opensubtitles.com" => "vip-api.opensubtitles.com",
        _ => return Err("OpenSubtitles 返回了未知的下载服务器".into()),
    };
    let download: Download = read(
        service
            .request(
                service
                    .client
                    .post(format!("https://{host}/api/v1/download")),
            )
            .bearer_auth(login.token)
            .json(&serde_json::json!({ "file_id": id })),
    )
    .await?;
    if download.link.scheme() != "https" || !download.link.has_host() {
        return Err("OpenSubtitles 返回了无效的字幕下载链接".into());
    }
    Ok(download.link)
}

struct Service {
    client: Client,
    key: String,
}

impl Service {
    fn new() -> Result<Self, String> {
        Ok(Self {
            key: setting("SOLO_OPENSUBTITLES_API_KEY")?,
            client: Client::builder()
                .user_agent(USER_AGENT)
                .timeout(Duration::from_secs(15))
                .redirect(Policy::none())
                .build()
                .map_err(|error| error.to_string())?,
        })
    }

    fn request(&self, request: RequestBuilder) -> RequestBuilder {
        request
            .header("Api-Key", &self.key)
            .header("Accept", "application/json")
    }

    async fn search(&self, query: SearchQuery<'_>) -> Result<Vec<Match>, String> {
        let response: SearchResponse = read(
            self.request(self.client.get(format!("{API}/subtitles")))
                .query(&query),
        )
        .await?;
        Ok(response
            .data
            .into_iter()
            .map(|result| result.attributes)
            .filter(|result| result.file().is_some())
            .collect())
    }
}

fn setting(name: &str) -> Result<String, String> {
    env::var(name)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| format!("请设置 {name}"))
}

async fn read<T: DeserializeOwned>(request: RequestBuilder) -> Result<T, String> {
    let response = request
        .send()
        .await
        .map_err(|error| format!("无法连接 OpenSubtitles · {}", error.without_url()))?;
    if !response.status().is_success() {
        return Err(format!(
            "OpenSubtitles 请求失败 · HTTP {}",
            response.status()
        ));
    }
    response
        .json()
        .await
        .map_err(|_| "无法读取 OpenSubtitles 响应".into())
}
