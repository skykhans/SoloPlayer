use std::{
    collections::HashSet,
    fs::{self, File},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::Duration,
};

use reqwest::{Client, Proxy, Url, multipart, redirect::Policy};
use serde::{Deserialize, Deserializer};

const XUNLEI_API: &str = "https://api-shoulei-ssl.xunlei.com/oracle/subtitle";
const SHOOTER_API: &str = "https://www.shooter.cn/api/subapi.php";
const USER_AGENT: &str = concat!("Solo Player/", env!("CARGO_PKG_VERSION"));
const XUNLEI_BLOCK: usize = 0x5000;
const SHOOTER_BLOCK: usize = 4096;
const MAX_SUBTITLE_BYTES: usize = 10 * 1024 * 1024;
const SUPPORTED_EXTS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "smi", "sami", "lrc"];

fn null_as_empty_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubtitleItem {
    pub id: String,
    pub name: String,
    pub language: String,
    pub format: String,
    pub source: &'static str,
    pub exact_match: bool,
    pub url: String,
    score: i64,
}

#[derive(Deserialize)]
struct XunleiResponse {
    #[serde(default)]
    code: i64,
    #[serde(default, deserialize_with = "null_as_default")]
    data: Vec<XunleiEntry>,
}

#[derive(Deserialize)]
struct XunleiEntry {
    #[serde(default, deserialize_with = "null_as_empty_string")]
    cid: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    url: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    ext: String,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    name: String,
    #[serde(default, deserialize_with = "null_as_default")]
    languages: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    score: f64,
    #[serde(default, deserialize_with = "null_as_default")]
    fingerprintf_score: f64,
    #[serde(default, deserialize_with = "null_as_empty_string")]
    extra_name: String,
}

#[derive(Deserialize)]
struct ShooterEntry {
    #[serde(default, rename = "Desc", deserialize_with = "null_as_empty_string")]
    desc: String,
    #[serde(default, rename = "Files", deserialize_with = "null_as_default")]
    files: Vec<ShooterFile>,
}

#[derive(Deserialize)]
struct ShooterFile {
    #[serde(default, rename = "Ext", deserialize_with = "null_as_empty_string")]
    ext: String,
    #[serde(default, rename = "Link", deserialize_with = "null_as_empty_string")]
    link: String,
}

pub async fn search(
    title: &str,
    file_name: &str,
    preferred: &str,
    path: Option<&Path>,
    proxy: Option<&str>,
) -> Result<Vec<SubtitleItem>, String> {
    let client = build_client(proxy)?;
    let (xunlei, shooter) = tokio::join!(
        search_xunlei(&client, title, file_name, path),
        search_shooter(&client, file_name, preferred, path),
    );

    let mut items = Vec::new();
    let mut errors = Vec::new();
    match xunlei {
        Ok(found) => items.extend(found),
        Err(error) => errors.push(format!("迅雷 · {error}")),
    }
    match shooter {
        Ok(found) => items.extend(found),
        Err(error) => errors.push(format!("射手 · {error}")),
    }

    if items.is_empty() && !errors.is_empty() {
        return Err(format!("在线字幕搜索失败（{}）", errors.join("；")));
    }

    Ok(merge_and_rank(items, preferred))
}

pub async fn download(item: &SubtitleItem, proxy: Option<&str>) -> Result<PathBuf, String> {
    let url = Url::parse(&item.url).map_err(|_| "字幕链接格式无效".to_owned())?;
    if !matches!(url.scheme(), "http" | "https") || !url.has_host() {
        return Err("不支持的字幕下载链接协议".into());
    }
    let client = build_client(proxy)?;
    let response = client
        .get(url.clone())
        .send()
        .await
        .map_err(|error| format!("无法下载字幕 · {}", error.without_url()))?;
    if !response.status().is_success() {
        return Err(format!("字幕下载失败 · HTTP {}", response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| format!("读取字幕内容失败 · {}", error.without_url()))?;
    if bytes.is_empty() {
        return Err("下载的字幕内容为空".into());
    }
    if bytes.len() > MAX_SUBTITLE_BYTES {
        return Err("字幕文件过大，已取消加载".into());
    }
    if looks_like_html(&bytes) {
        return Err("字幕链接返回了网页而非字幕文件".into());
    }

    let ext = resolve_extension(&item.format, &url, &bytes);
    let dir = std::env::temp_dir().join("solo-player-subtitles");
    fs::create_dir_all(&dir).map_err(|error| format!("无法创建字幕缓存目录 · {error}"))?;
    let hash = sha1_hex(item.url.as_bytes());
    let file_path = dir.join(format!("{}.{ext}", &hash[..16]));
    fs::write(&file_path, &bytes).map_err(|error| format!("无法写入字幕缓存文件 · {error}"))?;
    Ok(file_path)
}

fn build_client(proxy: Option<&str>) -> Result<Client, String> {
    let mut builder = Client::builder()
        .user_agent(USER_AGENT)
        .timeout(Duration::from_secs(15))
        .redirect(Policy::limited(5));
    if let Some(proxy_url) = proxy.filter(|value| !value.trim().is_empty())
        && let Ok(proxy) = Proxy::all(proxy_url)
    {
        builder = builder.proxy(proxy);
    }
    builder.build().map_err(|error| error.to_string())
}

async fn search_xunlei(
    client: &Client,
    title: &str,
    file_name: &str,
    path: Option<&Path>,
) -> Result<Vec<SubtitleItem>, String> {
    let mut results = Vec::new();
    let cid = path.and_then(xunlei_cid);
    let trimmed_file = file_name.trim();
    let trimmed_title = title.trim();

    if let Some(cid) = &cid {
        let mut query = vec![("cid", cid.as_str())];
        if !trimmed_file.is_empty() {
            query.push(("name", trimmed_file));
        } else if !trimmed_title.is_empty() {
            query.push(("name", trimmed_title));
        }
        let cid_results = query_xunlei(client, &query, true).await?;
        results.extend(cid_results);
    }

    if results.len() < 5 && !trimmed_title.is_empty() {
        let should_query_title =
            cid.is_none() || !trimmed_title.eq_ignore_ascii_case(trimmed_file);
        if should_query_title {
            match query_xunlei(client, &[("name", trimmed_title)], false).await {
                Ok(title_results) => results.extend(title_results),
                Err(error) if results.is_empty() => return Err(error),
                Err(_) => {}
            }
        }
    }

    Ok(results)
}

async fn query_xunlei(
    client: &Client,
    query: &[(&str, &str)],
    from_cid: bool,
) -> Result<Vec<SubtitleItem>, String> {
    let response = client
        .get(XUNLEI_API)
        .query(query)
        .send()
        .await
        .map_err(|error| error.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let payload: XunleiResponse = response
        .json()
        .await
        .map_err(|_| "无法解析响应".to_owned())?;
    if payload.code != 0 && payload.data.is_empty() {
        return Ok(Vec::new());
    }

    Ok(payload
        .data
        .into_iter()
        .filter_map(|entry| convert_xunlei_entry(entry, from_cid))
        .collect())
}

fn convert_xunlei_entry(entry: XunleiEntry, from_cid: bool) -> Option<SubtitleItem> {
    let url = entry.url.trim().to_owned();
    let parsed = Url::parse(&url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
        return None;
    }
    let ext = normalize_ext(&entry.ext)
        .or_else(|| url_extension(&parsed))
        .unwrap_or_else(|| "srt".into());
    if !SUPPORTED_EXTS.contains(&ext.as_str()) {
        return None;
    }
    let base_name = entry.name.trim();
    let extra = entry.extra_name.trim();
    let name = if base_name.is_empty() {
        if !entry.cid.is_empty() {
            format!("{}.{ext}", &entry.cid[..entry.cid.len().min(12)])
        } else {
            format!("在线字幕.{ext}")
        }
    } else if !extra.is_empty() && !base_name.contains(extra) {
        format!("{base_name} {extra}")
    } else {
        base_name.to_owned()
    };
    let language = detect_language(&entry.languages, &name);
    let exact_match = entry.fingerprintf_score > 0.0 || (from_cid && !entry.cid.is_empty());
    let score = (entry.score * 100.0).round() as i64
        + (entry.fingerprintf_score * 100.0).round() as i64;
    Some(SubtitleItem {
        id: url.clone(),
        name,
        language,
        format: ext,
        source: "迅雷",
        exact_match,
        url,
        score,
    })
}

async fn search_shooter(
    client: &Client,
    file_name: &str,
    preferred: &str,
    path: Option<&Path>,
) -> Result<Vec<SubtitleItem>, String> {
    let Some(path) = path else {
        return Ok(Vec::new());
    };
    let Some(filehash) = shooter_hash(path) else {
        return Ok(Vec::new());
    };
    let pathinfo = path
        .file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .unwrap_or(file_name)
        .to_owned();
    let mut form = multipart::Form::new()
        .text("filehash", filehash)
        .text("pathinfo", pathinfo.clone())
        .text("format", "json");
    if let Some(lang) = shooter_lang(preferred) {
        form = form.text("lang", lang);
    }

    let response = client
        .post(SHOOTER_API)
        .multipart(form)
        .send()
        .await
        .map_err(|error| error.without_url().to_string())?;
    if !response.status().is_success() {
        return Err(format!("HTTP {}", response.status()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|error| error.without_url().to_string())?;
    // Shooter returns a single 0xff byte (or empty body) when no subtitles match.
    if bytes.is_empty() || bytes.as_ref() == [0xff] {
        return Ok(Vec::new());
    }
    let trimmed = bytes
        .iter()
        .copied()
        .skip_while(|byte| byte.is_ascii_whitespace())
        .collect::<Vec<_>>();
    if !trimmed.starts_with(b"[") {
        return Ok(Vec::new());
    }
    let entries: Vec<ShooterEntry> =
        serde_json::from_slice(&trimmed).map_err(|_| "无法解析响应".to_owned())?;

    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    let default_lang = match shooter_lang(preferred) {
        Some("Eng") => "英语",
        Some("Chn") => "中文",
        _ => "未知",
    };

    let mut items = Vec::new();
    for (entry_index, entry) in entries.into_iter().enumerate() {
        for file in entry.files {
            let url = file.link.trim().to_owned();
            let Ok(parsed) = Url::parse(&url) else {
                continue;
            };
            if !matches!(parsed.scheme(), "http" | "https") || !parsed.has_host() {
                continue;
            }
            let ext = normalize_ext(&file.ext).unwrap_or_else(|| "srt".into());
            if !SUPPORTED_EXTS.contains(&ext.as_str()) {
                continue;
            }
            let desc = entry.desc.trim();
            let name = if !desc.is_empty() {
                format!("{desc}.{ext}")
            } else if !stem.is_empty() {
                format!("{stem} #{}.{ext}", entry_index + 1)
            } else {
                format!("射手字幕 #{}.{ext}", entry_index + 1)
            };
            let detected = detect_language(&[], &name);
            let language = if detected == "未知" {
                default_lang.to_owned()
            } else {
                detected
            };
            items.push(SubtitleItem {
                id: url.clone(),
                name,
                language,
                format: ext,
                source: "射手",
                exact_match: true,
                url,
                score: 100 - entry_index as i64,
            });
        }
    }
    Ok(items)
}

fn shooter_lang(preferred: &str) -> Option<&'static str> {
    match preferred {
        "en,eng" => Some("Eng"),
        "ja,jpn" => None,
        _ => Some("Chn"),
    }
}

fn merge_and_rank(items: Vec<SubtitleItem>, preferred: &str) -> Vec<SubtitleItem> {
    let mut seen = HashSet::new();
    let mut unique = Vec::new();
    for item in items {
        if seen.insert(item.url.clone()) {
            unique.push(item);
        }
    }
    unique.sort_by(|a, b| {
        b.exact_match
            .cmp(&a.exact_match)
            .then_with(|| {
                language_priority(&b.language, preferred)
                    .cmp(&language_priority(&a.language, preferred))
            })
            .then_with(|| format_priority(&b.format).cmp(&format_priority(&a.format)))
            .then_with(|| b.score.cmp(&a.score))
            .then_with(|| a.name.cmp(&b.name))
    });
    unique.truncate(30);
    unique
}

fn language_priority(label: &str, preferred: &str) -> u8 {
    let lower = label.to_ascii_lowercase();
    match preferred {
        "zh,zho,chi" => {
            if label.contains("双语") {
                3
            } else if label.contains("中") || lower.contains("zh") || lower.contains("ch") {
                2
            } else {
                0
            }
        }
        "en,eng" => {
            if label.contains("英") || lower.contains("en") {
                3
            } else if label.contains("双语") {
                2
            } else {
                0
            }
        }
        "ja,jpn" => {
            if label.contains("日") || lower.contains("ja") || lower.contains("jp") {
                3
            } else if label.contains("双语") {
                2
            } else {
                0
            }
        }
        _ => {
            if label.contains("双语") {
                2
            } else if label.contains("中") {
                1
            } else {
                0
            }
        }
    }
}

fn format_priority(ext: &str) -> u8 {
    match ext {
        "ass" | "ssa" => 3,
        "srt" => 2,
        "vtt" => 1,
        _ => 0,
    }
}

fn normalize_ext(raw: &str) -> Option<String> {
    let cleaned = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    (!cleaned.is_empty()).then_some(cleaned)
}

fn url_extension(url: &Url) -> Option<String> {
    let last = url.path_segments()?.next_back()?;
    let (_, ext) = last.rsplit_once('.')?;
    normalize_ext(ext)
}

fn resolve_extension(declared: &str, url: &Url, bytes: &[u8]) -> String {
    if let Some(ext) = normalize_ext(declared)
        && SUPPORTED_EXTS.contains(&ext.as_str())
    {
        return ext;
    }
    if let Some(ext) = url_extension(url)
        && SUPPORTED_EXTS.contains(&ext.as_str())
    {
        return ext;
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
    let upper = head.to_ascii_uppercase();
    if upper.contains("[SCRIPT INFO]") {
        "ass".into()
    } else if upper.contains("WEBVTT") {
        "vtt".into()
    } else {
        "srt".into()
    }
}

fn looks_like_html(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(512)];
    let trimmed = String::from_utf8_lossy(sample).trim_start().to_ascii_lowercase();
    trimmed.starts_with("<!doctype html")
        || trimmed.starts_with("<html")
        || trimmed.starts_with("<?xml") && trimmed.contains("<html")
}

fn detect_language(languages: &[String], name: &str) -> String {
    let combined = format!("{} {name}", languages.join(" "));
    let lower = combined.to_ascii_lowercase();
    let has_zh = combined.contains("中")
        || combined.contains("简")
        || combined.contains("繁")
        || has_token(&lower, &["zh", "zho", "chi", "chs", "cht", "cn", "sc", "tc", "hans", "hant", "chinese"]);
    let has_en = combined.contains("英")
        || has_token(&lower, &["en", "eng", "english"]);
    let has_ja = combined.contains("日")
        || has_token(&lower, &["ja", "jp", "jpn", "japanese"]);
    let bilingual = combined.contains("双语")
        || combined.contains("中英")
        || combined.contains("中日")
        || has_token(&lower, &["bilingual", "chs&eng", "chs_eng", "zh-en"]);

    if bilingual || (has_zh && has_en) {
        return "中英双语".into();
    }
    if has_zh && has_ja {
        return "中日双语".into();
    }
    if combined.contains("繁") || has_token(&lower, &["cht", "tc", "hant", "big5", "zh-tw", "zh-hk"]) {
        return "繁体中文".into();
    }
    if combined.contains("简") || has_token(&lower, &["chs", "sc", "hans", "gb", "zh-cn"]) {
        return "简体中文".into();
    }
    if has_zh {
        return "中文".into();
    }
    if has_en {
        return "英语".into();
    }
    if has_ja {
        return "日语".into();
    }
    if let Some(first) = languages
        .iter()
        .map(|lang| lang.trim())
        .find(|lang| !lang.is_empty() && *lang != "默认")
    {
        return first.to_owned();
    }
    "未知".into()
}

fn has_token(lower: &str, candidates: &[&str]) -> bool {
    lower
        .split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '-' && ch != '&')
        .any(|token| candidates.contains(&token))
}

/// Xunlei CID is the uppercase SHA-1 of the first 20 KiB, middle 20 KiB (at size/3),
/// and last 20 KiB (or the full file when smaller than 60 KiB).
fn xunlei_cid(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size == 0 {
        return None;
    }
    let mut sha1 = Sha1::new();
    if size < (XUNLEI_BLOCK * 3) as u64 {
        let mut buf = Vec::with_capacity(size as usize);
        file.read_to_end(&mut buf).ok()?;
        sha1.update(&buf);
    } else {
        let mut block = vec![0u8; XUNLEI_BLOCK];
        for offset in [0, size / 3, size - XUNLEI_BLOCK as u64] {
            file.seek(SeekFrom::Start(offset)).ok()?;
            file.read_exact(&mut block).ok()?;
            sha1.update(&block);
        }
    }
    Some(sha1.finalize_hex_upper())
}

/// Shooter hash computes lowercase MD5 of four 4 KiB chunks at
/// [4096, size / 3 * 2, size / 3, size - 8192], joined with `;`.
fn shooter_hash(path: &Path) -> Option<String> {
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    if size < 8192 {
        return None;
    }
    let offsets = [4096, size / 3 * 2, size / 3, size - 8192];
    let mut block = [0u8; SHOOTER_BLOCK];
    let mut hashes = Vec::with_capacity(4);
    for offset in offsets {
        file.seek(SeekFrom::Start(offset)).ok()?;
        let n = read_up_to(&mut file, &mut block).ok()?;
        hashes.push(md5_hex(&block[..n]));
    }
    Some(hashes.join(";"))
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let read = file.read(&mut buf[total..])?;
        if read == 0 {
            break;
        }
        total += read;
    }
    Ok(total)
}

fn sha1_hex(data: &[u8]) -> String {
    let mut hasher = Sha1::new();
    hasher.update(data);
    hasher.finalize_hex_lower()
}

struct Sha1 {
    state: [u32; 5],
    len_bytes: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha1 {
    fn new() -> Self {
        Self {
            state: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0],
            len_bytes: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut input: &[u8]) {
        self.len_bytes = self.len_bytes.wrapping_add(input.len() as u64);
        if self.buf_len > 0 {
            let take = (64 - self.buf_len).min(input.len());
            self.buf[self.buf_len..self.buf_len + take].copy_from_slice(&input[..take]);
            self.buf_len += take;
            input = &input[take..];
            if self.buf_len == 64 {
                let block = self.buf;
                self.compress(&block);
                self.buf_len = 0;
            }
        }
        let (chunks, rem) = input.as_chunks::<64>();
        for block in chunks {
            self.compress(block);
        }
        if !rem.is_empty() {
            self.buf[..rem.len()].copy_from_slice(rem);
            self.buf_len = rem.len();
        }
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 80];
        for (index, chunk) in block.as_chunks::<4>().0.iter().enumerate() {
            w[index] = u32::from_be_bytes(*chunk);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = self.state;
        for (i, &word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDCu32),
                _ => (b ^ c ^ d, 0xCA62C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
    }

    fn finalize(mut self) -> [u8; 20] {
        let total_bits = self.len_bytes.wrapping_mul(8);
        self.update(&[0x80]);
        if self.buf_len > 56 {
            let pad = 64 - self.buf_len;
            self.update(&vec![0u8; pad]);
        }
        let pad = 56 - self.buf_len;
        if pad > 0 {
            self.buf[self.buf_len..56].fill(0);
            self.buf_len = 56;
        }
        self.buf[56..64].copy_from_slice(&total_bits.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 20];
        for (index, word) in self.state.iter().enumerate() {
            out[index * 4..(index + 1) * 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn finalize_hex_upper(self) -> String {
        let digest = self.finalize();
        let mut hex = String::with_capacity(40);
        for byte in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{byte:02X}");
        }
        hex
    }

    fn finalize_hex_lower(self) -> String {
        let digest = self.finalize();
        let mut hex = String::with_capacity(40);
        for byte in digest {
            use std::fmt::Write;
            let _ = write!(&mut hex, "{byte:02x}");
        }
        hex
    }
}

fn md5_hex(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20,
        5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613,
        0xfd469501, 0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193,
        0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d,
        0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
        0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122,
        0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa,
        0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244,
        0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];

    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = Vec::with_capacity((data.len() + 9).next_multiple_of(64));
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_le_bytes());

    let mut a0: u32 = 0x67452301;
    let mut b0: u32 = 0xefcdab89;
    let mut c0: u32 = 0x98badcfe;
    let mut d0: u32 = 0x10325476;

    for chunk in padded.as_chunks::<64>().0 {
        let mut m = [0u32; 16];
        for (index, word) in chunk.as_chunks::<4>().0.iter().enumerate() {
            m[index] = u32::from_le_bytes(*word);
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let sum = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(sum.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }

    let mut out = String::with_capacity(32);
    for word in [a0, b0, c0, d0] {
        for byte in word.to_le_bytes() {
            use std::fmt::Write;
            let _ = write!(&mut out, "{byte:02x}");
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha1_matches_rfc3174_vectors() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn md5_matches_rfc1321_vectors() {
        assert_eq!(md5_hex(b""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex(b"abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(
            md5_hex(b"message digest"),
            "f96b697d7cb7938d525a2f31aaf161d0"
        );
    }

    #[test]
    fn parses_xunlei_response_and_ranks_preferred_language() {
        let payload = r#"{
            "code": 0,
            "data": [
                {
                    "cid": "AAA",
                    "url": "https://subtitle.v.geilijiasu.com/a.srt",
                    "ext": "srt",
                    "name": "Movie.2024.eng.srt",
                    "languages": ["英语"],
                    "score": 50,
                    "fingerprintf_score": 0,
                    "extra_name": null
                },
                {
                    "cid": "BBB",
                    "url": "https://subtitle.v.geilijiasu.com/b.ass",
                    "ext": "ass",
                    "name": "Movie.2024.chs&eng.ass",
                    "languages": ["默认"],
                    "score": 10,
                    "fingerprintf_score": 100,
                    "extra_name": "（网友上传）"
                }
            ]
        }"#;
        let parsed: XunleiResponse = serde_json::from_str(payload).expect("valid xunlei json");
        let items: Vec<_> = parsed
            .data
            .into_iter()
            .filter_map(|entry| convert_xunlei_entry(entry, true))
            .collect();
        let ranked = merge_and_rank(items, "zh,zho,chi");
        assert_eq!(ranked.len(), 2);
        assert_eq!(ranked[0].format, "ass");
        assert_eq!(ranked[0].language, "中英双语");
        assert!(ranked[0].exact_match);
    }

    #[test]
    fn hashes_local_file_for_xunlei_and_shooter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample.mkv");
        let data = vec![0x42u8; 100_000];
        fs::write(&path, &data).unwrap();
        let cid = xunlei_cid(&path).expect("cid");
        assert_eq!(cid.len(), 40);
        let sh = shooter_hash(&path).expect("shooter hash");
        let parts: Vec<_> = sh.split(';').collect();
        assert_eq!(parts.len(), 4);
        assert!(parts.iter().all(|part| part.len() == 32));
    }
}
