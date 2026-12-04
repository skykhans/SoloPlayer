use std::{
    borrow::Cow,
    collections::{BTreeMap, HashMap, HashSet},
    fs::{self, File},
    io::{self, BufReader, BufWriter, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use percent_encoding::percent_decode_str;
use rand::Rng;
use serde::{Deserialize, Serialize};
use url::Url;

pub const HISTORY_LIMIT: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    File(PathBuf),
    Remote(Url),
    Torrent(crate::torrent::Input, Option<crate::torrent::File>),
    Ed2k(crate::ed2k::Link),
}

impl Source {
    pub fn from_path(path: PathBuf) -> Self {
        if is_torrent(&path) {
            Self::Torrent(crate::torrent::Input::File(path), None)
        } else {
            Self::File(path)
        }
    }

    pub fn from_link(text: &str) -> Option<Self> {
        Self::parse_link(text, true)
    }

    fn parse_link(text: &str, allow_thunder: bool) -> Option<Self> {
        let text = text.trim();
        if text
            .get(..5)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("ed2k:"))
        {
            return crate::ed2k::Link::parse(text).map(Self::Ed2k);
        }
        if allow_thunder
            && text
                .get(..10)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("thunder://"))
            && let Some(rest) = text.get(10..)
            && let Some(decoded) = decode_thunder_link(rest)
        {
            return Self::parse_link(&decoded, false);
        }
        let text = if text
            .get(..20)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("magnet:?xt=urn:btih:"))
            && !text.contains('&')
        {
            text.trim_end_matches(['，', '。', '；', '、'])
        } else {
            text
        };
        let url = Url::parse(text).ok()?;
        match url.scheme() {
            "magnet" => {
                url.query_pairs()
                    .filter(|(key, _)| key == "xt")
                    .find_map(|(_, value)| {
                        value
                            .strip_prefix("urn:btih:")
                            .or_else(|| value.strip_prefix("URN:BTIH:"))?
                            .parse::<librqbit::dht::Id20>()
                            .ok()
                    })?;
                Some(Self::Torrent(crate::torrent::Input::Url(url), None))
            }
            "http" | "https" | "ftp" if url.has_host() => {
                let torrent = url.scheme() != "ftp"
                    && url_file_name(&url).is_some_and(|name| {
                        name.rsplit_once('.').is_some_and(|(stem, extension)| {
                            !stem.is_empty() && extension.eq_ignore_ascii_case("torrent")
                        })
                    });
                if torrent {
                    Some(Self::Torrent(crate::torrent::Input::Url(url), None))
                } else {
                    Some(Self::Remote(url))
                }
            }
            _ => None,
        }
    }

    pub fn is_photo(&self) -> bool {
        matches!(self, Self::File(path) if is_photo(path))
    }

    pub fn local_path(&self) -> Option<&Path> {
        match self {
            Self::File(path) | Self::Torrent(crate::torrent::Input::File(path), _) => {
                Some(path.as_path())
            }
            _ => None,
        }
    }

    pub fn same_media(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(left), Self::File(right)) => same_path(left, right),
            (Self::Torrent(_, Some(left)), Self::Torrent(_, Some(right))) => {
                left.info_hash == right.info_hash && left.id == right.id
            }
            (
                Self::Torrent(crate::torrent::Input::File(left), None),
                Self::Torrent(crate::torrent::Input::File(right), None),
            ) => same_path(left, right),
            (Self::Ed2k(left), Self::Ed2k(right)) => left.hash == right.hash,
            _ => self == other,
        }
    }

    pub fn same_history_entry(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::File(left), Self::File(right)) if self.is_photo() && other.is_photo() => {
                match (left.parent(), right.parent()) {
                    (Some(left), Some(right)) => same_path(left, right),
                    (None, None) => true,
                    _ => false,
                }
            }
            _ => self.same_media(other),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::File(path) => file_name(path),
            Self::Remote(url) => url_label(url),
            Self::Ed2k(link) => link.name.clone(),
            Self::Torrent(input, file) => file.as_ref().map_or_else(
                || match input {
                    crate::torrent::Input::File(path) => file_name(path),
                    crate::torrent::Input::Url(url) if url.scheme() == "magnet" => url
                        .query_pairs()
                        .find_map(|(key, value)| (key == "dn").then(|| value.into_owned()))
                        .unwrap_or_else(|| "磁力链接".into()),
                    crate::torrent::Input::Url(url) => url_label(url),
                },
                |file| file.name.clone(),
            ),
        }
    }
}

fn decode_thunder_link(encoded: &str) -> Option<String> {
    let bytes = decode_base64(encoded.trim())?;
    let text = String::from_utf8(bytes).ok()?;
    let inner = text.strip_prefix("AA")?.strip_suffix("ZZ")?;
    (!inner.is_empty()).then(|| inner.to_owned())
}

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut clean: Vec<u8> = input
        .bytes()
        .filter(|byte| !byte.is_ascii_whitespace())
        .collect();
    if clean.is_empty() || clean.len() % 4 == 1 {
        return None;
    }
    while !clean.len().is_multiple_of(4) {
        clean.push(b'=');
    }
    let val = |byte: u8| -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    };
    let mut out = Vec::with_capacity(clean.len() / 4 * 3);
    let chunks = clean.as_chunks::<4>().0;
    for (index, chunk) in chunks.iter().enumerate() {
        let is_last = index + 1 == chunks.len();
        let a = val(chunk[0])?;
        let b = val(chunk[1])?;
        out.push((a << 2) | (b >> 4));
        if chunk[2] != b'=' {
            let c = val(chunk[2])?;
            out.push((b << 4) | (c >> 2));
            if chunk[3] != b'=' {
                let d = val(chunk[3])?;
                out.push((c << 6) | d);
            } else if !is_last {
                return None;
            }
        } else if chunk[3] != b'=' || !is_last {
            return None;
        }
    }
    Some(out)
}

fn url_file_name(url: &Url) -> Option<Cow<'_, str>> {
    let name = url.path_segments()?.rfind(|part| !part.is_empty())?;
    Some(percent_decode_str(name).decode_utf8_lossy())
}

fn url_label(url: &Url) -> String {
    url_file_name(url)
        .unwrap_or_else(|| Cow::Borrowed(url.host_str().unwrap_or_default()))
        .into_owned()
}

pub fn is_torrent(path: &Path) -> bool {
    path.extension()
        .and_then(|suffix| suffix.to_str())
        .is_some_and(|suffix| suffix.eq_ignore_ascii_case("torrent"))
}

pub fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

pub const PHOTO_EXTENSIONS: &[&str] = &["jpg", "jpeg", "png", "webp", "bmp", "tif", "tiff"];
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub"];
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "mov", "webm", "avi", "mpeg", "mpg", "ts", "m2ts", "wmv", "rmvb", "flv",
    "ogv", "y4m",
];
pub const AUDIO_EXTENSIONS: &[&str] = &[
    "mp3", "aac", "m4a", "flac", "wav", "ogg", "opus", "aiff", "alac", "wma", "ape", "ac3", "dts",
];

fn has_extension(path: &Path, allowed: &[&str]) -> bool {
    path.extension()
        .and_then(|suffix| suffix.to_str())
        .is_some_and(|suffix| allowed.contains(&suffix.to_ascii_lowercase().as_str()))
}

pub fn is_photo(path: &Path) -> bool {
    has_extension(path, PHOTO_EXTENSIONS)
}

pub fn is_subtitle(path: &Path) -> bool {
    has_extension(path, SUBTITLE_EXTENSIONS)
}

pub fn is_video(path: &Path) -> bool {
    has_extension(path, VIDEO_EXTENSIONS)
}

pub fn is_audio(path: &Path) -> bool {
    has_extension(path, AUDIO_EXTENSIONS)
}

pub fn is_audio_video(path: &Path) -> bool {
    is_video(path) || is_audio(path)
}

fn normalized_path_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    #[cfg(target_os = "windows")]
    {
        raw.strip_prefix(r"\\?\")
            .unwrap_or(&raw)
            .replace('/', "\\")
            .to_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        raw.into_owned()
    }
}

fn same_path(left: &Path, right: &Path) -> bool {
    #[cfg(target_os = "windows")]
    {
        normalized_path_key(left) == normalized_path_key(right)
    }
    #[cfg(not(target_os = "windows"))]
    {
        left == right
    }
}

pub fn media_files(folder: &Path, photos_only: bool) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        let supported =
            is_photo(&path) || !photos_only && (is_audio_video(&path) || is_torrent(&path));
        if supported && path.is_file() {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}

const MAX_INDEX_DEPTH: usize = 8;
const MAX_INDEX_FILES: usize = 10_000;

fn should_skip_index_dir(name: &str) -> bool {
    if name.starts_with('.') || name.starts_with('$') {
        return true;
    }
    matches!(
        name.to_ascii_lowercase().as_str(),
        "windows"
            | "program files"
            | "program files (x86)"
            | "programdata"
            | "appdata"
            | "recovery"
            | "system volume information"
            | "$recycle.bin"
            | "node_modules"
            | "target"
            | "build"
            | "dist"
            | "venv"
            | "__pycache__"
            | "windowsapps"
            | "msocache"
            | "perflogs"
            | "library"
    )
}

fn collect_videos_in(
    dir: &Path,
    depth: usize,
    seen: &mut HashSet<String>,
    out: &mut Vec<PathBuf>,
) {
    if depth > MAX_INDEX_DEPTH || out.len() >= MAX_INDEX_FILES {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        if out.len() >= MAX_INDEX_FILES {
            break;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if let Ok(meta) = entry.metadata() {
                let attrs = meta.file_attributes();
                if attrs & (FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT) != 0 {
                    continue;
                }
            }
        }
        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && !should_skip_index_dir(name)
            {
                subdirs.push(path);
            }
        } else if file_type.is_file() && is_video(&path) {
            let key = path.to_string_lossy().to_ascii_lowercase();
            if seen.insert(key) {
                out.push(path);
            }
        }
    }
    for subdir in subdirs {
        if out.len() >= MAX_INDEX_FILES {
            break;
        }
        collect_videos_in(&subdir, depth + 1, seen, out);
    }
}

fn default_video_search_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows::{
            Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives},
            core::PCWSTR,
        };
        const DRIVE_FIXED: u32 = 3;

        if let Some(profile) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
            for sub in ["Videos", "Downloads", "Desktop", "Documents"] {
                let path = profile.join(sub);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
        if let Some(public) = std::env::var_os("PUBLIC").map(PathBuf::from) {
            let path = public.join("Videos");
            if path.is_dir() {
                roots.push(path);
            }
        }
        if let Some(onedrive) = std::env::var_os("OneDrive").map(PathBuf::from) {
            for sub in ["Videos", "Desktop", "Documents", "视频", "桌面"] {
                let path = onedrive.join(sub);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }

        let system_drive = std::env::var_os("SystemDrive")
            .and_then(|value| value.to_str().map(|s| s.to_ascii_uppercase()));
        let mask = unsafe { GetLogicalDrives() };
        for i in 0..26_u32 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = (b'A' + i as u8) as char;
            let drive_tag = format!("{letter}:");
            if system_drive.as_deref() == Some(drive_tag.as_str()) {
                continue;
            }
            let root_str = format!("{letter}:\\");
            let wide: Vec<u16> = std::ffi::OsStr::new(&root_str)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            if unsafe { GetDriveTypeW(PCWSTR(wide.as_ptr())) } == DRIVE_FIXED {
                let path = PathBuf::from(root_str);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            for sub in ["Movies", "Videos", "Downloads", "Desktop", "Documents"] {
                let path = home.join(sub);
                if path.is_dir() {
                    roots.push(path);
                }
            }
        }
    }
    roots
}

pub fn discover_local_videos() -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut videos = Vec::new();
    for root in default_video_search_roots() {
        collect_videos_in(&root, 0, &mut seen, &mut videos);
        if videos.len() >= MAX_INDEX_FILES {
            break;
        }
    }
    videos.sort_by_key(|a| file_name(a).to_lowercase());
    videos
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayOrder {
    #[default]
    InOrder,
    Single,
    RepeatOne,
    RepeatAll,
    Shuffle,
}

impl PlayOrder {
    pub const ALL: [Self; 5] = [
        Self::InOrder,
        Self::Single,
        Self::RepeatOne,
        Self::RepeatAll,
        Self::Shuffle,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::InOrder => "顺序播放",
            Self::Single => "播完当前停止",
            Self::RepeatOne => "单曲循环",
            Self::RepeatAll => "列表循环",
            Self::Shuffle => "随机播放",
        }
    }

    pub fn next_cycle(self) -> Self {
        match self {
            Self::InOrder => Self::RepeatAll,
            Self::RepeatAll => Self::RepeatOne,
            Self::RepeatOne => Self::Shuffle,
            Self::Shuffle => Self::Single,
            Self::Single => Self::InOrder,
        }
    }
}

#[derive(Default)]
pub struct Queue {
    pub items: Vec<Source>,
    pub current: Option<usize>,
    pub order: PlayOrder,
}

impl Queue {
    pub fn clear(&mut self) {
        self.items.clear();
        self.current = None;
    }

    pub fn add(&mut self, source: Source) -> usize {
        if let Some(index) = self.items.iter().position(|item| item.same_media(&source)) {
            return index;
        }
        self.items.push(source);
        self.items.len() - 1
    }

    /// Appends multiple sources in O(n) time for file paths, returning each item's queue index.
    pub fn add_batch(&mut self, sources: impl IntoIterator<Item = Source>) -> Vec<usize> {
        let mut file_indices: HashMap<String, usize> = self
            .items
            .iter()
            .enumerate()
            .filter_map(|(index, item)| match item {
                Source::File(path) => Some((normalized_path_key(path), index)),
                _ => None,
            })
            .collect();
        let mut indices = Vec::new();
        for source in sources {
            match &source {
                Source::File(path) => {
                    let key = normalized_path_key(path);
                    if let Some(&index) = file_indices.get(&key) {
                        indices.push(index);
                    } else {
                        let index = self.items.len();
                        file_indices.insert(key, index);
                        self.items.push(source);
                        indices.push(index);
                    }
                }
                _ => indices.push(self.add(source)),
            }
        }
        indices
    }

    pub fn resolve_torrent(
        &mut self,
        input: &crate::torrent::Input,
        files: Vec<crate::torrent::File>,
        selected: &Source,
    ) {
        let Some(index) = self.current else {
            return;
        };
        let mut new_items = Vec::new();
        for file in files {
            let item = Source::Torrent(input.clone(), Some(file));
            if let Some(existing) = self
                .items
                .iter_mut()
                .find(|source| source.same_media(&item))
            {
                *existing = item;
            } else {
                new_items.push(item);
            }
        }
        self.items.splice(index..=index, new_items);
        self.current = self.items.iter().position(|item| item.same_media(selected));
    }

    pub fn next(&self, direction: isize, automatic: bool) -> Option<usize> {
        let count = self.items.len();
        let Some(current) = self.current else {
            return (count > 0 && !automatic).then_some(0);
        };
        match self.order {
            PlayOrder::Single if automatic => None,
            PlayOrder::RepeatOne if automatic => Some(current),
            PlayOrder::Shuffle if direction > 0 && count > 1 => {
                let index = rand::rng().random_range(0..count - 1);
                Some(index + usize::from(index >= current))
            }
            PlayOrder::RepeatAll | PlayOrder::Shuffle => {
                Some((current as isize + direction).rem_euclid(count as isize) as usize)
            }
            _ => current
                .checked_add_signed(direction)
                .filter(|&next| next < count),
        }
    }

    #[cfg(test)]
    pub fn move_item(&mut self, from: usize, to: usize) {
        if from == to {
            return;
        }
        let item = self.items.remove(from);
        self.items.insert(to, item);
        self.current = self.current.map(|current| {
            if current == from {
                to
            } else if from < current && current <= to {
                current - 1
            } else if to <= current && current < from {
                current + 1
            } else {
                current
            }
        });
    }

    pub fn remove(&mut self, index: usize) {
        self.items.remove(index);
        self.current = self.current.and_then(|current| match current.cmp(&index) {
            std::cmp::Ordering::Less => Some(current),
            std::cmp::Ordering::Equal => None,
            std::cmp::Ordering::Greater => Some(current - 1),
        });
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
pub struct HistoryEntry {
    #[serde(alias = "path", deserialize_with = "history_source")]
    pub source: Source,
    pub seconds: f64,
    pub duration: f64,
    #[serde(default)]
    pub played_at: u64,
}

fn history_source<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Source, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StoredSource {
        Current(Source),
        Legacy(PathBuf),
    }

    Ok(match StoredSource::deserialize(deserializer)? {
        StoredSource::Current(source) => source,
        StoredSource::Legacy(path) => Source::File(path),
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AspectRatio {
    #[default]
    Original,
    Fill,
    Wide,
    Standard,
    Square,
    Ultrawide,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotMode {
    #[default]
    SaveAs,
    Copy,
    SaveAndCopy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotFormat {
    #[default]
    Png,
    Jpeg,
}

impl SnapshotFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
        }
    }
}

impl AspectRatio {
    pub const ALL: [Self; 6] = [
        Self::Original,
        Self::Fill,
        Self::Wide,
        Self::Standard,
        Self::Ultrawide,
        Self::Square,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Original => "原始",
            Self::Fill => "铺满",
            Self::Wide => "16:9",
            Self::Standard => "4:3",
            Self::Square => "1:1",
            Self::Ultrawide => "21:9",
        }
    }

    pub fn dimensions(self) -> Option<(i32, i32)> {
        match self {
            Self::Original | Self::Fill => None,
            Self::Wide => Some((16, 9)),
            Self::Standard => Some((4, 3)),
            Self::Square => Some((1, 1)),
            Self::Ultrawide => Some((21, 9)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(default)]
pub struct Library {
    pub history: Vec<HistoryEntry>,
    pub pasted_links: Vec<String>,
    pub play_order: PlayOrder,
    pub volume: f64,
    pub muted: bool,
    pub speed: f64,
    pub slide_seconds: u64,
    pub window_size: Option<(f32, f32)>,
    pub subtitle_language: String,
    pub aspect_ratio: AspectRatio,
    pub seek_forward: u32,
    pub seek_backward: u32,
    pub remember_position: bool,
    pub exact_seek: bool,
    pub pause_when_minimized: bool,
    pub cache_directory: Option<PathBuf>,
    pub snapshot_directory: Option<PathBuf>,
    pub snapshot_format: SnapshotFormat,
    pub snapshot_mode: SnapshotMode,
    pub associated_extensions: Vec<String>,
    pub shortcuts: BTreeMap<String, String>,
    pub clear_history_on_exit: bool,
    pub close_to_tray: bool,
    pub detect_clipboard_links: bool,
    pub hide_recent: bool,
    pub incognito: bool,
    pub media_index: Vec<PathBuf>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            history: Vec::new(),
            pasted_links: Vec::new(),
            play_order: PlayOrder::default(),
            volume: 80.0,
            muted: false,
            speed: 1.0,
            slide_seconds: 5,
            window_size: None,
            subtitle_language: String::new(),
            aspect_ratio: AspectRatio::default(),
            seek_forward: 5,
            seek_backward: 5,
            remember_position: true,
            exact_seek: true,
            pause_when_minimized: false,
            cache_directory: None,
            snapshot_directory: None,
            snapshot_format: SnapshotFormat::default(),
            snapshot_mode: SnapshotMode::default(),
            associated_extensions: VIDEO_EXTENSIONS
                .iter()
                .chain(AUDIO_EXTENSIONS)
                .map(|extension| (*extension).to_owned())
                .collect(),
            shortcuts: BTreeMap::new(),
            clear_history_on_exit: false,
            close_to_tray: false,
            detect_clipboard_links: false,
            hide_recent: false,
            incognito: false,
            media_index: Vec::new(),
        }
    }
}

impl Library {
    pub fn data_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        let directory = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        #[cfg(target_os = "macos")]
        let directory = std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support"));
        directory.map(|directory| directory.join("Solo Player").join("library.json"))
    }

    pub fn load(path: &Path) -> io::Result<Self> {
        match File::open(path) {
            Ok(file) => {
                let mut library: Self = serde_json::from_reader(BufReader::new(file))?;
                library.sanitize();
                Ok(library)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error),
        }
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let directory = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "library directory"))?;
        fs::create_dir_all(directory)?;
        let mut sanitized = self.clone();
        sanitized.sanitize();
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        {
            let mut writer = BufWriter::new(file.as_file_mut());
            serde_json::to_writer(&mut writer, &sanitized)?;
            writer.flush()?;
        }
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    fn sanitize(&mut self) {
        if !self.volume.is_finite() {
            self.volume = 80.0;
        }
        self.volume = self.volume.clamp(0.0, 100.0);
        if !self.speed.is_finite() || self.speed <= 0.0 {
            self.speed = 1.0;
        }
        if self.slide_seconds == 0 {
            self.slide_seconds = 5;
        }
        if let Some((w, h)) = self.window_size
            && (!w.is_finite() || !h.is_finite() || w <= 0.0 || h <= 0.0)
        {
            self.window_size = None;
        }
        for entry in &mut self.history {
            if !entry.seconds.is_finite() || entry.seconds < 0.0 {
                entry.seconds = 0.0;
            }
            if !entry.duration.is_finite() || entry.duration < 0.0 {
                entry.duration = 0.0;
            }
        }
    }

    pub fn resume_position(&self, source: &Source) -> f64 {
        self.history
            .iter()
            .find(|entry| {
                entry.source.same_media(source)
                    && entry.seconds.is_finite()
                    && entry.seconds > 0.0
                    && (entry.duration == 0.0 || entry.seconds < entry.duration)
            })
            .map_or(0.0, |entry| entry.seconds)
    }

    pub fn album_photo(&self, folder: &Path) -> Option<&Path> {
        self.history.iter().find_map(|entry| match &entry.source {
            Source::File(path)
                if entry.source.is_photo()
                    && path.parent().is_some_and(|parent| same_path(parent, folder)) =>
            {
                Some(path.as_path())
            }
            _ => None,
        })
    }

    pub fn remove_history(&mut self, source: &Source) {
        self.history
            .retain(|entry| !entry.source.same_history_entry(source));
    }

    pub fn record(&mut self, source: &Source, seconds: f64, duration: f64) {
        if self.incognito {
            return;
        }
        let seconds = if seconds.is_finite() && seconds > 0.0 {
            seconds
        } else {
            0.0
        };
        let duration = if duration.is_finite() && duration > 0.0 {
            duration
        } else {
            0.0
        };
        self.remove_history(source);
        let played_at = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        self.history.insert(
            0,
            HistoryEntry {
                source: source.clone(),
                seconds,
                duration,
                played_at,
            },
        );
        self.history.truncate(HISTORY_LIMIT);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn moving_items_preserves_the_current_media_and_updates_playback_order() {
        let mut queue = Queue {
            items: ["a.mp3", "b.mp4", "c.png", "d.flac"]
                .map(|name| Source::File(name.into()))
                .into(),
            current: Some(1),
            ..Queue::default()
        };

        queue.move_item(0, 3);
        assert_eq!(queue.current, Some(0));
        assert_eq!(queue.items[0].label(), "b.mp4");
        assert_eq!(queue.items[3].label(), "a.mp3");

        queue.move_item(3, 0);
        assert_eq!(queue.current, Some(1));
        assert_eq!(queue.items[1].label(), "b.mp4");

        queue.move_item(1, 2);
        assert_eq!(queue.current, Some(2));
        assert_eq!(queue.items[2].label(), "b.mp4");
        assert_eq!(queue.items[queue.next(1, true).unwrap()].label(), "d.flac");
    }

    #[test]
    fn reopening_torrent_preserves_queue_order_and_merges_existing_files() {
        let input = crate::torrent::Input::File("episodes.torrent".into());
        let seed = Source::Torrent(input.clone(), None);
        let first = Source::File("before.mp3".into());
        let last = Source::File("after.mp3".into());
        let torrent_files = |info_hash: &str| {
            [0, 2].map(|id| crate::torrent::File {
                info_hash: info_hash.into(),
                id,
                name: format!("episode-{id}.mp4"),
            })
        };
        let sources = |files: [crate::torrent::File; 2]| {
            files.map(|file| Source::Torrent(input.clone(), Some(file)))
        };
        let files = torrent_files("old");
        let [episode_a, episode_b] = sources(files.clone());
        let mut queue = Queue::default();
        queue.add(first.clone());
        queue.current = Some(queue.add(seed.clone()));
        queue.add(last.clone());

        queue.resolve_torrent(&input, files.to_vec(), &episode_b);
        let expected = vec![first, episode_a.clone(), episode_b, last];
        assert_eq!(queue.items, expected);
        assert_eq!(queue.current, Some(2));

        queue.current = Some(queue.add(seed.clone()));
        queue.resolve_torrent(&input, files.to_vec(), &episode_a);
        assert_eq!(queue.items, expected);
        assert_eq!(queue.current, Some(1));

        let replaced = torrent_files("new");
        let [episode_c, episode_d] = sources(replaced.clone());
        queue.current = Some(queue.add(seed.clone()));
        queue.resolve_torrent(&input, replaced.to_vec(), &episode_d);
        let expected = [expected, vec![episode_c, episode_d.clone()]].concat();
        assert_eq!(queue.items, expected);
        assert_eq!(queue.current, Some(5));

        let pending = queue.add(seed);
        queue.current = Some(pending);
        queue.remove(pending);
        queue.resolve_torrent(&input, replaced.to_vec(), &episode_d);
        assert_eq!(queue.items, expected);
        assert_eq!(queue.current, None);
    }

    #[test]
    fn playback_modes_distinguish_end_of_media_from_manual_navigation() {
        let mut queue = Queue {
            items: ["first.mp3", "second.mp4", "third.flac"]
                .map(|name| Source::File(name.into()))
                .into(),
            current: Some(1),
            ..Queue::default()
        };
        for (order, automatic) in [
            (PlayOrder::InOrder, Some(2)),
            (PlayOrder::Single, None),
            (PlayOrder::RepeatOne, Some(1)),
            (PlayOrder::RepeatAll, Some(2)),
        ] {
            queue.order = order;
            assert_eq!(queue.next(1, true), automatic);
            assert_eq!(queue.next(1, false), Some(2));
            assert_eq!(queue.next(-1, false), Some(0));
        }

        queue.current = Some(2);
        queue.order = PlayOrder::InOrder;
        assert_eq!(queue.next(1, true), None);
        queue.order = PlayOrder::RepeatAll;
        assert_eq!(queue.next(1, true), Some(0));
        queue.order = PlayOrder::Shuffle;
        assert!(matches!(queue.next(1, true), Some(0 | 1)));
    }

    #[test]
    fn existing_history_and_playback_mode_survive_persistence() {
        let mut library: Library = serde_json::from_str(
            r#"{"history":[{"path":"episode.mkv","seconds":32.0,"duration":80.0}]}"#,
        )
        .unwrap();
        let episode = Source::File("episode.mkv".into());
        assert_eq!(library.resume_position(&episode), 32.0);
        assert_eq!(library.play_order, PlayOrder::InOrder);
        library.play_order = PlayOrder::Single;

        let entry = Source::from_link("https://example.com/audio.flac").unwrap();
        let unknown_duration = Source::from_link("https://example.com/stream").unwrap();
        library
            .pasted_links
            .push("https://example.com/audio.flac".into());
        library.record(&unknown_duration, 36.0, 0.0);
        library.record(&entry, 52.0, 120.0);
        library.record(&episode, 0.0, 80.0);
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("library.json");
        library.save(&path).unwrap();
        let restored = Library::load(&path).unwrap();
        assert_eq!(restored, library);
        assert_eq!(restored.resume_position(&episode), 0.0);
        assert_eq!(restored.resume_position(&entry), 52.0);
        assert_eq!(restored.resume_position(&unknown_duration), 36.0);
    }

    #[test]
    fn validates_magnet_hash_and_accepts_sentence_punctuation() {
        let magnet = "magnet:?xt=urn:btih:9AB41166132FEB97CFF0154E0D7A8530D9379936";
        let source = Source::from_link(magnet).unwrap();
        assert!(matches!(source, Source::Torrent(_, None)));
        assert_eq!(Source::from_link(&format!(" {magnet}， ")), Some(source));
        assert!(Source::from_link("magnet:?xt=urn:btih:invalid").is_none());
    }

    #[test]
    fn remote_links_use_the_decoded_final_url_segment() {
        let source = Source::from_link(
            "https://example.com/videos/%E7%94%B5%E5%BD%B1%20a%2Fb%5Cc.mp4?token=ignored",
        )
        .unwrap();
        assert_eq!(source.label(), "电影 a/b\\c.mp4");

        let seed_url = "http://example.com/videos/season%2Fepisode%2E%74oRrEnT/?token=ignored";
        let seed = Source::from_link(seed_url).unwrap();
        assert_eq!(seed.label(), "season/episode.toRrEnT");
        assert_eq!(
            seed,
            Source::Torrent(
                crate::torrent::Input::Url(Url::parse(seed_url).unwrap()),
                None
            )
        );
        assert!(matches!(
            Source::from_link("https://example.com/episode.torrent%2F"),
            Some(Source::Remote(_))
        ));
        assert!(matches!(
            Source::from_link("ftp://example.com/episode%2Etorrent"),
            Some(Source::Remote(_))
        ));
        assert!(Source::from_link("smb://example.com/episode.mp4").is_none());
    }

    #[test]
    fn realmedia_video_is_eligible_for_torrent_playback() {
        assert!(is_audio_video(Path::new("video.RMVB")));
    }

    #[test]
    fn resume_uses_torrent_identity_and_latest_photo_in_each_folder() {
        let mut library = Library::default();
        let torrent = crate::torrent::File {
            info_hash: "info-hash".into(),
            id: 3,
            name: "video.mp4".into(),
        };
        let magnet = Source::Torrent(
            crate::torrent::Input::Url(Url::parse("magnet:?xt=urn:btih:info-hash").unwrap()),
            Some(torrent.clone()),
        );
        let seed = Source::Torrent(
            crate::torrent::Input::File("source.torrent".into()),
            Some(torrent),
        );
        library.record(&magnet, 18.0, 60.0);
        assert_eq!(library.resume_position(&seed), 18.0);

        library.record(&Source::File("album/a.png".into()), 0.0, 0.0);
        library.record(&Source::File("album/b.png".into()), 0.0, 0.0);
        assert_eq!(library.history.len(), 2);
        assert_eq!(
            library.album_photo(Path::new("album")),
            Some(Path::new("album/b.png"))
        );
    }

    #[test]
    fn incognito_skips_recording_history() {
        let mut library = Library {
            incognito: true,
            ..Library::default()
        };
        library.record(&Source::File("movie.mp4".into()), 42.0, 120.0);
        assert!(library.history.is_empty());
    }

    #[test]
    fn parses_ftp_and_thunder_links() {
        assert!(matches!(
            Source::from_link("ftp://example.com/media/sample.mp4"),
            Some(Source::Remote(url)) if url.scheme() == "ftp"
        ));
        // "AAhttp://example.com/video.mp4ZZ" in base64:
        let thunder = "thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vdmlkZW8ubXA0Wlo=";
        assert!(matches!(
            Source::from_link(thunder),
            Some(Source::Remote(url)) if url.as_str() == "http://example.com/video.mp4"
        ));
        // Unpadded base64 thunder link must also decode cleanly.
        let unpadded = "thunder://QUFodHRwOi8vZXhhbXBsZS5jb20vdmlkZW8ubXA0Wlo";
        assert!(matches!(
            Source::from_link(unpadded),
            Some(Source::Remote(url)) if url.as_str() == "http://example.com/video.mp4"
        ));
        assert!(Source::from_link("thunder://invalid!!").is_none());
        // Multi-byte UTF-8 input must never panic on prefix checks.
        assert!(Source::from_link("中文测试链接不会崩溃").is_none());
        assert!(Source::from_link("🎬🎬🎬测试").is_none());
    }

    #[test]
    fn sanitizes_non_finite_floats_and_persists_slide_seconds() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("library.json");
        let mut library = Library {
            volume: f64::NAN,
            speed: f64::INFINITY,
            slide_seconds: 10,
            ..Library::default()
        };
        library.record(&Source::File("clip.mp4".into()), f64::NAN, f64::INFINITY);
        library.save(&path).unwrap();
        let loaded = Library::load(&path).unwrap();
        assert_eq!(loaded.volume, 80.0);
        assert_eq!(loaded.speed, 1.0);
        assert_eq!(loaded.slide_seconds, 10);
        assert_eq!(loaded.history[0].seconds, 0.0);
        assert_eq!(loaded.history[0].duration, 0.0);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_paths_deduplicate_case_insensitively() {
        let mut queue = Queue::default();
        let first = Source::File(PathBuf::from(r"C:\Videos\Movie.MP4"));
        let second = Source::File(PathBuf::from(r"c:\videos\movie.mp4"));
        let indices = queue.add_batch([first.clone(), second.clone()]);
        assert_eq!(indices, vec![0, 0]);
        assert_eq!(queue.items.len(), 1);
        assert!(first.same_media(&second));

        let mut library = Library::default();
        library.record(&first, 25.0, 100.0);
        assert_eq!(library.resume_position(&second), 25.0);
    }
}
