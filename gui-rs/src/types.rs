//! Shared domain models for the native File Browser GUI.

use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FileKind {
    Directory,
    Image,
    Video,
    Audio,
    Pdf,
    Comic,
    Epub,
    Code,
    Notebook,
    Text,
    Table,
    Presentation,
    Subtitle,
    Archive,
    Model3d,
    Blend,
    Other,
}

impl FileKind {
    pub fn from_name(name: &str, is_dir: bool) -> Self {
        if is_dir {
            return Self::Directory;
        }
        let lower = name.to_ascii_lowercase();
        if lower.ends_with(".tar.gz") || lower.ends_with(".tar.zst") {
            return Self::Archive;
        }
        let ext = lower.rsplit('.').next().unwrap_or("");
        match ext {
            "jpg" | "jpeg" | "jfif" | "pjpeg" | "pjp" | "png" | "gif" | "webp" | "bmp" | "ico" | "tiff" | "tif" => {
                Self::Image
            }
            "mp4" | "avi" | "mov" | "mkv" | "webm" | "mpg" | "mpeg" | "wmv" | "m4v" | "flv" | "mts" | "m2ts"
            | "ogv" | "3gp" | "vob" | "divx" | "asf" => Self::Video,
            "mp3" | "wav" | "flac" | "ogg" | "oga" | "aac" | "m4a" | "m4b" | "opus" | "wma" | "aif" | "aiff" | "mka"
            | "mp2" | "ac3" | "amr" | "ape" | "wv" | "weba" => Self::Audio,
            "pdf" => Self::Pdf,
            "cbz" | "cbr" => Self::Comic,
            "epub" => Self::Epub,
            "ipynb" => Self::Notebook,
            "srt" | "vtt" | "ass" | "ssa" => Self::Subtitle,
            "zip" | "rar" | "tar" | "tgz" | "7z" | "oar" => Self::Archive,
            "blend" => Self::Blend,
            "stl" | "obj" | "ply" | "glb" | "gltf" | "fbx" | "dae" | "3mf" => Self::Model3d,
            "csv" | "tsv" | "xlsx" | "xls" | "ods" => Self::Table,
            "pptx" | "ppt" | "odp" => Self::Presentation,
            "txt" | "md" | "markdown" | "rtf" | "doc" | "docx" | "odt" | "nfo" | "license" => Self::Text,
            "rs" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "py" | "c" | "h" | "cpp" | "hpp" | "cc"
            | "java" | "go" | "rb" | "php" | "swift" | "kt" | "dart" | "cs" | "fs" | "html" | "htm"
            | "css" | "scss" | "sass" | "less" | "json" | "toml" | "yaml" | "yml" | "xml" | "ini"
            | "conf" | "cfg" | "env" | "sh" | "bash" | "zsh" | "ps1" | "bat" | "cmd" | "sql" | "lua"
            | "r" | "scala" | "clj" | "vue" | "svelte" | "astro" | "log" | "dockerfile" | "makefile" => {
                Self::Code
            }
            _ => Self::Other,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Directory => "Folder",
            Self::Image => "Image",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Pdf => "PDF",
            Self::Comic => "Comic",
            Self::Epub => "E-book",
            Self::Code => "Code",
            Self::Notebook => "Notebook",
            Self::Text => "Text",
            Self::Table => "Table",
            Self::Presentation => "Slides",
            Self::Subtitle => "Subtitle",
            Self::Archive => "Archive",
            Self::Model3d => "3D Model",
            Self::Blend => "Blender",
            Self::Other => "File",
        }
    }

    pub fn badge(self) -> &'static str {
        match self {
            Self::Directory => "DIR",
            Self::Image => "IMG",
            Self::Video => "VID",
            Self::Audio => "AUD",
            Self::Pdf => "PDF",
            Self::Comic => "CBZ",
            Self::Epub => "EPUB",
            Self::Code => "CODE",
            Self::Notebook => "NB",
            Self::Text => "TXT",
            Self::Table => "CSV",
            Self::Presentation => "PPT",
            Self::Subtitle => "SUB",
            Self::Archive => "ARC",
            Self::Model3d => "3D",
            Self::Blend => "BLD",
            Self::Other => "FILE",
        }
    }

    pub fn has_thumbnail(self) -> bool {
        matches!(
            self,
            Self::Image | Self::Pdf | Self::Comic | Self::Epub | Self::Video | Self::Blend | Self::Text
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FilterKind {
    All,
    Kind(FileKind),
}

impl FilterKind {
    pub fn all_options() -> &'static [FilterKind] {
        &[
            FilterKind::All,
            FilterKind::Kind(FileKind::Directory),
            FilterKind::Kind(FileKind::Image),
            FilterKind::Kind(FileKind::Video),
            FilterKind::Kind(FileKind::Audio),
            FilterKind::Kind(FileKind::Pdf),
            FilterKind::Kind(FileKind::Comic),
            FilterKind::Kind(FileKind::Epub),
            FilterKind::Kind(FileKind::Code),
            FilterKind::Kind(FileKind::Notebook),
            FilterKind::Kind(FileKind::Text),
            FilterKind::Kind(FileKind::Table),
            FilterKind::Kind(FileKind::Subtitle),
            FilterKind::Kind(FileKind::Archive),
            FilterKind::Kind(FileKind::Model3d),
            FilterKind::Kind(FileKind::Blend),
            FilterKind::Kind(FileKind::Other),
        ]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All Files",
            Self::Kind(k) => k.label(),
        }
    }

    pub fn matches(self, kind: FileKind) -> bool {
        match self {
            Self::All => true,
            Self::Kind(FileKind::Model3d) => matches!(kind, FileKind::Model3d | FileKind::Blend),
            Self::Kind(target) => kind == target,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SortField {
    Name,
    Date,
    Size,
    Type,
}

impl SortField {
    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::Date => "Date",
            Self::Size => "Size",
            Self::Type => "Type",
        }
    }
}

#[derive(Clone, Debug)]
pub struct FileEntry {
    pub name: String,
    pub rel_path: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub modified: Option<String>,
    pub kind: FileKind,
}

#[derive(Clone, Debug)]
pub struct SearchHit {
    pub name: String,
    pub dir: String,
    pub is_dir: bool,
    pub rel_path: String,
    pub kind: FileKind,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Annotation {
    #[serde(default)]
    pub comment: Option<String>,
    #[serde(default)]
    pub stars: Option<u8>,
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default, rename = "lastModified")]
    pub last_modified: Option<String>,
    #[serde(default)]
    pub bookmarks: Vec<VideoBookmark>,
}

impl Annotation {
    pub fn is_empty(&self) -> bool {
        self.comment.as_deref().map(str::trim).unwrap_or("").is_empty()
            && self.stars.unwrap_or(0) == 0
            && self.color.as_deref().unwrap_or("").is_empty()
            && self.bookmarks.is_empty()
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct VideoBookmark {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub time: f64,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub created: Option<String>,
}

#[derive(Clone, Debug)]
pub struct AnnotatedItem {
    pub file_path: String,
    pub annotation: Annotation,
}

#[derive(Clone, Debug)]
pub struct ComicInfo {
    pub total_pages: usize,
    pub pages: Vec<ComicPageMeta>,
}

#[derive(Clone, Debug)]
pub struct ComicPageMeta {
    pub name: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct PanelBox {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

#[derive(Clone, Debug)]
pub struct PanelDetection {
    pub panels: Vec<PanelBox>,
    pub source: String,
}

#[derive(Clone, Debug)]
pub struct EpubChapter {
    pub title: String,
    pub content: String,
}

#[derive(Clone, Debug)]
pub struct EpubBook {
    pub title: String,
    pub creator: Option<String>,
    pub cover_image: Option<String>,
    pub chapters: Vec<EpubChapter>,
}

#[derive(Clone, Debug)]
pub struct ArchiveItem {
    pub name: String,
    pub is_dir: bool,
    pub size: Option<u64>,
    pub kind: FileKind,
}

#[derive(Clone, Debug, Default)]
pub struct VideoInfo {
    pub codec: String,
    pub compatible: bool,
    pub width: u32,
    pub height: u32,
    pub duration: f64,
    pub bit_rate: u64,
    pub format_name: String,
    pub chapters: Vec<VideoChapter>,
    pub raw_error: Option<String>,
}

#[derive(Clone, Debug)]
pub struct VideoChapter {
    pub title: String,
    pub start: f64,
}

#[derive(Clone, Debug, Default)]
pub struct CacheStats {
    pub files: usize,
    pub total_bytes: u64,
    pub categories: HashMap<String, (usize, u64)>,
}

#[derive(Clone, Debug)]
pub struct AiSummaryResult {
    pub content: String,
    pub stats: Option<String>,
}

#[derive(Clone, Debug)]
pub struct LogEntry {
    pub time: String,
    pub level: &'static str,
    pub message: String,
}

/// Format bytes in human-readable units.
pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut idx = 0;
    while size >= 1024.0 && idx < UNITS.len() - 1 {
        size /= 1024.0;
        idx += 1;
    }
    if idx == 0 {
        format!("{} B", bytes)
    } else {
        format!("{:.1} {}", size, UNITS[idx])
    }
}

/// Format seconds as HH:MM:SS or MM:SS.
pub fn format_duration(secs: f64) -> String {
    let total = secs.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{:02}:{:02}:{:02}", h, m, s)
    } else {
        format!("{:02}:{:02}", m, s)
    }
}

/// Parse an annotation JSON object safely.
pub fn parse_annotation(v: &Value) -> Annotation {
    let Some(obj) = v.as_object() else {
        return Annotation::default();
    };
    let comment = obj.get("comment").and_then(Value::as_str).map(String::from);
    let stars = obj
        .get("stars")
        .and_then(|s| s.as_u64().or_else(|| s.as_str().and_then(|t| t.parse().ok())))
        .map(|n| (n as u8).clamp(1, 5));
    let color = obj.get("color").and_then(Value::as_str).map(String::from);
    let last_modified = obj.get("lastModified").and_then(Value::as_str).map(String::from);
    let bookmarks = obj
        .get("bookmarks")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .map(|b| VideoBookmark {
                    id: b.get("id").and_then(Value::as_str).unwrap_or("").to_string(),
                    time: b.get("time").and_then(Value::as_f64).unwrap_or(0.0),
                    label: b.get("label").and_then(Value::as_str).unwrap_or("").to_string(),
                    created: b.get("created").and_then(Value::as_str).map(String::from),
                })
                .collect()
        })
        .unwrap_or_default();
    Annotation {
        comment,
        stars,
        color,
        last_modified,
        bookmarks,
    }
}

/// Join relative forward-slash paths cleanly.
pub fn join_rel(dir: &str, name: &str) -> String {
    let d = dir.trim_matches('/');
    let n = name.trim_start_matches('/');
    if d.is_empty() {
        n.to_string()
    } else if n.is_empty() {
        d.to_string()
    } else {
        format!("{}/{}", d, n)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_file_kinds() {
        assert_eq!(FileKind::from_name("foo", true), FileKind::Directory);
        assert_eq!(FileKind::from_name("issue01.CBZ", false), FileKind::Comic);
        assert_eq!(FileKind::from_name("book.epub", false), FileKind::Epub);
        assert_eq!(FileKind::from_name("scene.blend", false), FileKind::Blend);
        assert_eq!(FileKind::from_name("mesh.stl", false), FileKind::Model3d);
        assert_eq!(FileKind::from_name("archive.tar.gz", false), FileKind::Archive);
        assert_eq!(FileKind::from_name("main.rs", false), FileKind::Code);
    }

    #[test]
    fn formats_sizes_and_durations() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(1536), "1.5 KB");
        assert_eq!(format_size(1024 * 1024 * 2), "2.0 MB");
        assert_eq!(format_duration(65.0), "01:05");
        assert_eq!(format_duration(3661.0), "01:01:01");
    }

    #[test]
    fn joins_relative_paths() {
        assert_eq!(join_rel("", "a.txt"), "a.txt");
        assert_eq!(join_rel("docs", "a.txt"), "docs/a.txt");
        assert_eq!(join_rel("/docs/", "/a.txt"), "docs/a.txt");
    }
}

#[cfg(test)]
mod audio_kind_tests {
    use super::FileKind;

    #[test]
    fn common_audio_extensions_are_playable() {
        for name in ["a.wma", "a.M4B", "a.aiff", "a.oga", "a.mka", "a.ac3"] {
            assert!(FileKind::from_name(name, false) == FileKind::Audio, "{name}");
        }
    }
}
