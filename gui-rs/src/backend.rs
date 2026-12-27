//! In-process bridge to `fbcore`: invokes `fbcore`'s Axum handlers directly via
//! `tower::ServiceExt::oneshot` without binding a network port, bypassing web auth/rate-limits
//! while preserving 100% of `fbcore`'s caching, thumbnailing, comic/PDF/EPUB/archive/AI/annotation
//! capabilities.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{header, Method, Request};
use axum::routing::{delete, get, post};
use axum::Router;
use http_body_util::BodyExt;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde_json::{json, Value};
use tower::ServiceExt;

use fbcore::app::{App, AppRef};
use fbcore::{
    ai, annotations, archives, browse, cache, comics, config, documents, media, models, panels, routes, thumbs, tools,
};

use crate::types::{
    parse_annotation, AiSummaryResult, AnnotatedItem, Annotation, ArchiveItem, CacheStats, ComicInfo, ComicPageMeta,
    EpubBook, EpubChapter, FileEntry, FileKind, PanelBox, PanelDetection, SearchHit, VideoChapter, VideoInfo,
};

/// Build an internal router exposing all `fbcore` endpoints with no web auth or rate limits.
fn build_local_router(state: AppRef) -> Router {
    Router::new()
        .route("/api/readme", get(routes::readme))
        .route("/api/server-info", get(routes::server_info))
        .route("/api/config/dirs", get(routes::config_dirs))
        .route("/api/config/root", post(routes::config_root))
        .route("/api/browse", get(browse::browse))
        .route("/api/library", get(browse::library))
        .route("/files", get(browse::serve_file))
        .route("/api/current-path", get(browse::get_current_path).post(browse::post_current_path))
        .route("/api/search", get(browse::search))
        .route("/api/open-file", post(browse::open_file))
        .route("/docx-preview", get(documents::docx_preview))
        .route("/blend-preview", get(models::blend_preview))
        .route("/api/file", delete(browse::delete_file))
        .route("/api/file/rename", post(browse::rename_file))
        .route("/api/file/move", post(browse::move_file))
        .route("/api/pdf-info", get(media::pdf::info))
        .route("/api/validate-pdf", get(media::pdf::validate))
        .route("/pdf-preview", get(media::pdf::preview))
        .route("/epub-cover", get(documents::epub_cover))
        .route("/epub-preview", get(documents::epub_preview))
        .route("/archive-contents", get(archives::contents))
        .route("/api/archive-progress", get(archives::progress))
        .route("/archive-file", get(archives::file))
        .route("/api/comic-info", get(comics::info))
        .route("/comic-preview", get(comics::preview))
        .route("/api/comic-panels", post(panels::detect))
        .route("/api/video-chapters", get(media::video::chapters))
        .route("/api/video-codec-check", get(media::video::codec_check))
        .route("/video-thumbnail", get(media::video::thumbnail))
        .route("/subtitle", get(media::video::subtitle))
        .route(
            "/api/annotations",
            get(annotations::get_annotations)
                .post(annotations::post_annotations)
                .delete(annotations::delete_annotations),
        )
        .route("/api/search-annotations", get(annotations::search_annotations))
        .route(
            "/bookmarks",
            get(annotations::get_bookmarks_api)
                .post(annotations::post_bookmark_api)
                .put(annotations::rename_bookmark_api)
                .delete(annotations::delete_bookmark_api),
        )
        .route("/api/summarize-file", post(ai::summarize_file))
        .route("/api/analyze-files", post(ai::analyze_files))
        .route("/api/thumbnail", get(thumbs::one))
        .route("/api/thumbnails", post(thumbs::batch))
        .route("/api/archive-thumbnails", post(thumbs::archive_batch))
        .route("/api/cache/stats", get(cache::routes::stats))
        .route("/api/cache/clear", post(cache::routes::clear))
        .with_state(state)
}

pub fn encode_q(s: &str) -> String {
    utf8_percent_encode(s, NON_ALPHANUMERIC).to_string()
}

#[derive(Clone)]
pub struct Backend {
    pub app: AppRef,
    pub router: Router,
    pub rt: Arc<tokio::runtime::Runtime>,
}

impl Backend {
    pub fn new(initial_folder: Option<String>) -> Self {
        let app_dir = config::find_app_dir();
        config::load_env(&app_dir);
        let _ = tools::setup(&app_dir);

        let folder = initial_folder.unwrap_or_else(|| {
            if cfg!(windows) && std::path::Path::new("Z:\\").exists() {
                "Z:\\".to_string()
            } else if std::path::Path::new("test-files").is_dir() {
                "test-files".to_string()
            } else {
                ".".to_string()
            }
        });
        let base_dir = config::resolve_base_dir(&folder);
        let app = Arc::new(App::new(base_dir, app_dir, false));
        let router = build_local_router(app.clone());
        let rt = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .thread_name("fb-gui-worker")
                .build()
                .expect("tokio runtime"),
        );
        Self { app, router, rt }
    }

    pub fn base_dir(&self) -> String {
        self.app.base_dir()
    }

    pub fn full_path(&self, rel: &str) -> PathBuf {
        let base = self.app.base_dir();
        let trimmed = rel.trim_start_matches('/');
        PathBuf::from(fbcore::jsutil::join(&[&base, trimmed]))
    }

    pub async fn call(&self, method: Method, uri: &str, json_body: Option<Value>) -> Result<(u16, Vec<u8>), String> {
        let mut builder = Request::builder().method(method).uri(uri);
        let body = if let Some(v) = json_body {
            builder = builder.header(header::CONTENT_TYPE, "application/json");
            Body::from(serde_json::to_vec(&v).map_err(|e| e.to_string())?)
        } else {
            Body::empty()
        };
        let mut req = builder.body(body).map_err(|e| e.to_string())?;
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        let Ok(resp) = self.router.clone().oneshot(req).await;
        let status = resp.status().as_u16();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| e.to_string())?
            .to_bytes()
            .to_vec();
        Ok((status, bytes))
    }

    pub async fn call_raw(
        &self,
        method: Method,
        uri: &str,
        content_type: &str,
        raw: Vec<u8>,
    ) -> Result<(u16, Vec<u8>), String> {
        let mut req = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, content_type)
            .body(Body::from(raw))
            .map_err(|e| e.to_string())?;
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        let Ok(resp) = self.router.clone().oneshot(req).await;
        let status = resp.status().as_u16();
        let bytes = resp
            .into_body()
            .collect()
            .await
            .map_err(|e| e.to_string())?
            .to_bytes()
            .to_vec();
        Ok((status, bytes))
    }

    pub async fn call_json(&self, method: Method, uri: &str, body: Option<Value>) -> Result<Value, String> {
        let (status, bytes) = self.call(method, uri, body).await?;
        let parsed: Result<Value, _> = serde_json::from_slice(&bytes);
        if status >= 400 {
            if let Ok(v) = &parsed {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    return Err(err.to_string());
                }
            }
            let txt = String::from_utf8_lossy(&bytes).trim().to_string();
            return Err(if txt.is_empty() { format!("HTTP {}", status) } else { txt });
        }
        parsed.map_err(|e| format!("Invalid JSON response: {}", e))
    }

    pub async fn call_bytes(&self, uri: &str) -> Result<Vec<u8>, String> {
        let (status, bytes) = self.call(Method::GET, uri, None).await?;
        if status >= 400 {
            if let Ok(v) = serde_json::from_slice::<Value>(&bytes) {
                if let Some(err) = v.get("error").and_then(Value::as_str) {
                    return Err(err.to_string());
                }
            }
            let txt = String::from_utf8_lossy(&bytes).trim().to_string();
            return Err(if txt.is_empty() { format!("HTTP {}", status) } else { txt });
        }
        Ok(bytes)
    }

    // -----------------------------------------------------------------------------------------
    // High-level typed operations

    pub async fn browse(&self, dir_path: &str) -> Result<(String, Vec<FileEntry>), String> {
        let uri = format!("/api/browse?path={}", encode_q(dir_path));
        let v = self.call_json(Method::GET, &uri, None).await?;
        let current = v["currentPath"].as_str().unwrap_or(dir_path).to_string();
        let files = v["files"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.to_string();
                let is_dir = item.get("isDirectory").and_then(Value::as_bool).unwrap_or(false);
                let size = item.get("size").and_then(Value::as_u64);
                let modified = item.get("modified").and_then(Value::as_str).map(String::from);
                let rel_path = crate::types::join_rel(&current, &name);
                let kind = FileKind::from_name(&name, is_dir);
                Some(FileEntry { name, rel_path, is_dir, size, modified, kind })
            })
            .collect();
        // Save last visited path
        let _ = self
            .call_json(Method::POST, "/api/current-path", Some(json!({ "path": current })))
            .await;
        Ok((current, files))
    }

    pub async fn search(&self, query: &str, dir_path: &str) -> Result<(Vec<SearchHit>, bool), String> {
        let uri = format!("/api/search?q={}&path={}", encode_q(query), encode_q(dir_path));
        let v = self.call_json(Method::GET, &uri, None).await?;
        let truncated = v["truncated"].as_bool().unwrap_or(false);
        let hits = v["results"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.to_string();
                let dir = item.get("dir").and_then(Value::as_str).unwrap_or("").to_string();
                let is_dir = item.get("isDirectory").and_then(Value::as_bool).unwrap_or(false);
                let rel_path = crate::types::join_rel(&dir, &name);
                let kind = FileKind::from_name(&name, is_dir);
                Some(SearchHit { name, dir, is_dir, rel_path, kind })
            })
            .collect();
        Ok((hits, truncated))
    }

    pub async fn switch_root(&self, new_root: &str) -> Result<String, String> {
        let v = self
            .call_json(Method::POST, "/api/config/root", Some(json!({ "path": new_root })))
            .await?;
        Ok(v["rootDir"].as_str().unwrap_or(new_root).to_string())
    }

    pub async fn read_file_bytes(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let uri = format!("/files?path={}", encode_q(rel_path));
        self.call_bytes(&uri).await
    }

    pub async fn open_external(&self, rel_path: &str) -> Result<(), String> {
        let full = self.full_path(rel_path);
        if !full.exists() {
            return Err("File not found".into());
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut cmd = std::process::Command::new("cmd");
            cmd.args(["/C", "start", ""])
                .arg(&full)
                .creation_flags(0x0800_0000)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null());
            cmd.spawn().map_err(|e| e.to_string())?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = self
                .call_json(Method::POST, "/api/open-file", Some(json!({ "filePath": rel_path })))
                .await?;
            Ok(())
        }
    }

    pub async fn rename_file(&self, old_path: &str, new_name: &str) -> Result<String, String> {
        let v = self
            .call_json(
                Method::POST,
                "/api/file/rename",
                Some(json!({ "oldPath": old_path, "newName": new_name })),
            )
            .await?;
        Ok(v["newPath"].as_str().unwrap_or("").to_string())
    }

    pub async fn move_file(&self, source_path: &str, target_dir: &str) -> Result<String, String> {
        let v = self
            .call_json(
                Method::POST,
                "/api/file/move",
                Some(json!({ "sourcePath": source_path, "targetDir": target_dir })),
            )
            .await?;
        Ok(v["newPath"].as_str().unwrap_or("").to_string())
    }

    pub async fn delete_file(&self, rel_path: &str) -> Result<(), String> {
        let _ = self
            .call_json(Method::DELETE, "/api/file", Some(json!({ "path": rel_path })))
            .await?;
        Ok(())
    }

    // -----------------------------------------------------------------------------------------
    // PDF

    /// Folder for PDFs extracted from archives; these are addressed by absolute path.
    pub fn archive_pdf_dir() -> PathBuf {
        fbcore::util::temp_dir("filebrowser-arc-pdf")
    }

    fn extracted_pdf(path: &str) -> bool {
        std::path::Path::new(path).starts_with(Self::archive_pdf_dir())
    }

    fn pdf_file(&self, path: &str) -> String {
        if Self::extracted_pdf(path) {
            path.to_string()
        } else {
            self.full_path(path).to_string_lossy().into_owned()
        }
    }

    pub async fn pdf_info(&self, rel_path: &str) -> Result<usize, String> {
        let full = self.pdf_file(rel_path);
        fbcore::media::pdf::page_count(&full)
            .await
            .map(|n| n as usize)
    }

    pub async fn pdf_page(&self, rel_path: &str, page: usize, dpi: u32) -> Result<Vec<u8>, String> {
        if dpi == 150 && !Self::extracted_pdf(rel_path) {
            let uri = format!("/pdf-preview?path={}&page={}", encode_q(rel_path), page);
            self.call_bytes(&uri).await
        } else {
            let full = self.pdf_file(rel_path);
            fbcore::media::pdf::render_page(&full, page as u32, dpi, -1, -1).await
        }
    }

    // -----------------------------------------------------------------------------------------
    // Comics & panel detection

    pub async fn comic_info(&self, rel_path: &str) -> Result<ComicInfo, String> {
        let uri = format!("/api/comic-info?path={}", encode_q(rel_path));
        let v = self.call_json(Method::GET, &uri, None).await?;
        let names = v["names"].as_array().cloned().unwrap_or_default();
        let total = v["pages"]
            .as_u64()
            .or_else(|| v["totalPages"].as_u64())
            .map(|n| n as usize)
            .unwrap_or(names.len());
        let pages: Vec<ComicPageMeta> = if !names.is_empty() {
            names
                .into_iter()
                .enumerate()
                .map(|(i, p)| ComicPageMeta {
                    name: p
                        .as_str()
                        .map(String::from)
                        .unwrap_or_else(|| format!("Page {}", i + 1)),
                })
                .collect()
        } else {
            (1..=total)
                .map(|i| ComicPageMeta {
                    name: format!("Page {}", i),
                })
                .collect()
        };
        Ok(ComicInfo { total_pages: total, pages })
    }

    pub async fn comic_page(&self, rel_path: &str, page_1based: usize) -> Result<Vec<u8>, String> {
        let uri = format!("/comic-preview?path={}&page={}", encode_q(rel_path), page_1based);
        self.call_bytes(&uri).await
    }

    pub async fn detect_comic_panels(&self, img_bytes: Vec<u8>) -> Result<PanelDetection, String> {
        // fbcore::panels tier-1 gutter detector expects JPEG bytes; transcode PNG/WebP/etc. automatically.
        let jpeg_bytes = if img_bytes.starts_with(&[0xFF, 0xD8]) {
            img_bytes
        } else {
            tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
                let img = image::load_from_memory(&img_bytes).map_err(|e| e.to_string())?.to_rgb8();
                let mut out = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85)
                    .encode_image(&img)
                    .map_err(|e| e.to_string())?;
                Ok(out)
            })
            .await
            .map_err(|e| e.to_string())??
        };
        let (status, bytes) = self
            .call_raw(Method::POST, "/api/comic-panels", "image/jpeg", jpeg_bytes)
            .await?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
        if status >= 400 {
            return Err(v["error"].as_str().unwrap_or("Panel detection failed").to_string());
        }
        let source = v["source"].as_str().unwrap_or("gutters").to_string();
        let panels = v["panels"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| {
                Some(PanelBox {
                    x: p.get("x")?.as_f64()? as f32,
                    y: p.get("y")?.as_f64()? as f32,
                    w: p.get("w")?.as_f64()? as f32,
                    h: p.get("h")?.as_f64()? as f32,
                })
            })
            .collect();
        Ok(PanelDetection { panels, source })
    }

    // -----------------------------------------------------------------------------------------
    // EPUB & DOCX

    pub async fn epub_preview(&self, rel_path: &str) -> Result<EpubBook, String> {
        let uri = format!("/epub-preview?path={}", encode_q(rel_path));
        let v = self.call_json(Method::GET, &uri, None).await?;
        let meta = &v["metadata"];
        let title = meta["title"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("Untitled E-book")
            .to_string();
        let creator = meta["creator"].as_str().map(String::from);
        let cover_image = v["coverImage"].as_str().map(String::from);
        let chapters = v["chapters"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .enumerate()
            .map(|(i, c)| EpubChapter {
                title: c["title"]
                    .as_str()
                    .map(String::from)
                    .unwrap_or_else(|| format!("Chapter {}", i + 1)),
                content: c["content"].as_str().unwrap_or("").to_string(),
            })
            .collect();
        Ok(EpubBook { title, creator, cover_image, chapters })
    }

    pub async fn epub_cover(&self, rel_path: &str, cover_entry: Option<&str>) -> Result<Vec<u8>, String> {
        let mut uri = format!("/epub-cover?path={}", encode_q(rel_path));
        if let Some(c) = cover_entry {
            uri.push_str("&cover=");
            uri.push_str(&encode_q(c));
        }
        self.call_bytes(&uri).await
    }

    // -----------------------------------------------------------------------------------------
    // Archives

    pub async fn archive_contents(&self, rel_path: &str, sub_path: &str) -> Result<Vec<ArchiveItem>, String> {
        let uri = format!(
            "/archive-contents?path={}&subPath={}",
            encode_q(rel_path),
            encode_q(sub_path)
        );
        let v = self.call_json(Method::GET, &uri, None).await?;
        let items = v["files"]
            .as_array()
            .or_else(|| v["items"].as_array())
            .or_else(|| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let name = item.get("name")?.as_str()?.to_string();
                let is_dir = item.get("isDirectory").and_then(Value::as_bool).unwrap_or(false);
                let size = item.get("size").and_then(Value::as_u64);
                let kind = FileKind::from_name(&name, is_dir);
                Some(ArchiveItem { name, is_dir, size, kind })
            })
            .collect();
        Ok(items)
    }

    pub async fn archive_file(&self, rel_path: &str, entry_path: &str) -> Result<Vec<u8>, String> {
        let uri = format!(
            "/archive-file?archive={}&file={}",
            encode_q(rel_path),
            encode_q(entry_path)
        );
        self.call_bytes(&uri).await
    }

    // -----------------------------------------------------------------------------------------
    // Video & 3D

    pub async fn video_info(&self, rel_path: &str) -> VideoInfo {
        let mut out = VideoInfo::default();
        let codec_uri = format!("/api/video-codec-check?path={}", encode_q(rel_path));
        match self.call_json(Method::GET, &codec_uri, None).await {
            Ok(v) => {
                if !v["success"].as_bool().unwrap_or(true) {
                    out.raw_error = v["message"].as_str().or_else(|| v["error"].as_str()).map(String::from);
                }
                out.codec = v["codec"].as_str().unwrap_or("unknown").to_string();
                out.compatible = v["compatible"].as_bool().unwrap_or(false);
                if let Some(vs) = v.get("videoStream") {
                    out.width = vs["width"].as_u64().unwrap_or(0) as u32;
                    out.height = vs["height"].as_u64().unwrap_or(0) as u32;
                }
                if let Some(fmt) = v.get("format") {
                    out.duration = fmt["duration"].as_f64().unwrap_or(0.0);
                    out.bit_rate = fmt["bit_rate"].as_u64().unwrap_or(0);
                    out.format_name = fmt["format_long_name"]
                        .as_str()
                        .or_else(|| fmt["format_name"].as_str())
                        .unwrap_or("")
                        .to_string();
                }
            }
            Err(e) => out.raw_error = Some(e),
        }
        let chap_uri = format!("/api/video-chapters?path={}", encode_q(rel_path));
        if let Ok(v) = self.call_json(Method::GET, &chap_uri, None).await {
            if let Some(arr) = v["chapters"].as_array() {
                out.chapters = arr
                    .iter()
                    .enumerate()
                    .map(|(i, c)| VideoChapter {
                        title: c["title"]
                            .as_str()
                            .map(String::from)
                            .unwrap_or_else(|| format!("Chapter {}", i + 1)),
                        start: c["start"].as_f64().or_else(|| c["startTime"].as_f64()).unwrap_or(0.0),
                    })
                    .collect();
            }
        }
        out
    }

    pub async fn video_thumbnail(&self, rel_path: &str, position_frac: Option<f64>) -> Result<Vec<u8>, String> {
        let mut uri = format!("/video-thumbnail?path={}", encode_q(rel_path));
        if let Some(pos) = position_frac {
            uri.push_str(&format!("&position={:.4}", pos.clamp(0.01, 0.99)));
        }
        self.call_bytes(&uri).await
    }

    pub async fn blend_preview(&self, rel_path: &str) -> Result<Vec<u8>, String> {
        let uri = format!("/blend-preview?path={}", encode_q(rel_path));
        self.call_bytes(&uri).await
    }

    // -----------------------------------------------------------------------------------------
    // Annotations & Bookmarks

    pub async fn load_all_annotations(&self) -> Result<HashMap<String, Annotation>, String> {
        let v = self.call_json(Method::GET, "/api/annotations", None).await?;
        let mut map = HashMap::new();
        if let Some(obj) = v.as_object() {
            for (k, val) in obj {
                let ann = parse_annotation(val);
                if !ann.is_empty() {
                    map.insert(k.clone(), ann);
                }
            }
        }
        Ok(map)
    }

    pub async fn save_annotation(
        &self,
        rel_path: &str,
        comment: &str,
        stars: Option<u8>,
        color: Option<&str>,
    ) -> Result<Annotation, String> {
        let body = json!({
            "filePath": rel_path,
            "comment": comment,
            "stars": stars.unwrap_or(0),
            "color": color.unwrap_or(""),
        });
        let v = self.call_json(Method::POST, "/api/annotations", Some(body)).await?;
        Ok(parse_annotation(&v["annotation"]))
    }

    pub async fn delete_annotation(&self, rel_path: &str) -> Result<(), String> {
        let uri = format!("/api/annotations?path={}", encode_q(rel_path));
        let _ = self.call_json(Method::DELETE, &uri, None).await?;
        Ok(())
    }

    pub async fn search_annotations(&self, query: &str) -> Result<Vec<AnnotatedItem>, String> {
        let mut uri = "/api/search-annotations".to_string();
        if !query.trim().is_empty() {
            uri.push_str(&format!("?query={}", encode_q(query.trim())));
        }
        let v = self.call_json(Method::GET, &uri, None).await?;
        let items = v["results"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|item| {
                let fp = item.get("filePath")?.as_str()?.to_string();
                Some(AnnotatedItem {
                    file_path: fp,
                    annotation: parse_annotation(&item),
                })
            })
            .collect();
        Ok(items)
    }

    // -----------------------------------------------------------------------------------------
    // AI Summary, Cache, README

    pub async fn summarize_file(&self, rel_path: &str, content: Option<&str>) -> Result<AiSummaryResult, String> {
        let mut body = json!({ "path": rel_path });
        if let Some(c) = content {
            body["content"] = Value::String(c.to_string());
        }
        let v = self.call_json(Method::POST, "/api/summarize-file", Some(body)).await?;
        let summary = v["summary"]
            .as_str()
            .or_else(|| v["content"].as_str())
            .unwrap_or("")
            .to_string();
        let stats = v.get("stats").map(|s| s.to_string());
        Ok(AiSummaryResult { content: summary, stats })
    }

    pub async fn cache_stats(&self) -> Result<CacheStats, String> {
        let v = self.call_json(Method::GET, "/api/cache/stats", None).await?;
        let mut stats = CacheStats {
            files: v["totalFiles"].as_u64().unwrap_or(0) as usize,
            total_bytes: v["totalSize"].as_u64().unwrap_or(0),
            categories: HashMap::new(),
        };
        if let Some(arr) = v.get("categories").and_then(Value::as_array) {
            for c in arr {
                if let Some(name) = c.get("name").and_then(Value::as_str) {
                    let count = c["files"].as_u64().or_else(|| c["count"].as_u64()).unwrap_or(0) as usize;
                    let size = c["size"].as_u64().unwrap_or(0);
                    stats.categories.insert(name.to_string(), (count, size));
                }
            }
        }
        Ok(stats)
    }

    pub async fn clear_cache(&self) -> Result<(), String> {
        let _ = self.call_json(Method::POST, "/api/cache/clear", Some(json!({}))).await?;
        Ok(())
    }

    pub async fn readme(&self) -> String {
        match self.call_bytes("/api/readme").await {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(_) => "README not available.".to_string(),
        }
    }

    /// Stream folder thumbnails using `POST /api/thumbnails` (NDJSON).
    /// Callback receives `(name, Ok(image_bytes) | Err((error_msg, is_corrupted)))`.
    pub async fn stream_folder_thumbnails<F, K>(
        &self,
        dir_path: &str,
        names: Vec<String>,
        size: u32,
        wanted: K,
        on_thumb: F,
    ) where
        F: FnMut(String, Result<Vec<u8>, (String, bool)>),
        K: Fn() -> bool,
    {
        if names.is_empty() {
            return;
        }
        let body = json!({ "dir": dir_path, "files": names, "size": size });
        self.stream_ndjson_thumbnails("/api/thumbnails", body, wanted, on_thumb).await;
    }

    /// Stream archive entry thumbnails (images & PDFs inside ZIP/RAR/CBZ/CBR) using
    /// `POST /api/archive-thumbnails` (NDJSON).
    pub async fn stream_archive_thumbnails<F, K>(
        &self,
        archive_path: &str,
        sub_path: &str,
        names: Vec<String>,
        size: u32,
        wanted: K,
        on_thumb: F,
    ) where
        F: FnMut(String, Result<Vec<u8>, (String, bool)>),
        K: Fn() -> bool,
    {
        if names.is_empty() {
            return;
        }
        let body = json!({
            "archive": archive_path,
            "subPath": sub_path,
            "files": names,
            "size": size,
        });
        self.stream_ndjson_thumbnails("/api/archive-thumbnails", body, wanted, on_thumb).await;
    }

    async fn stream_ndjson_thumbnails<F, K>(&self, uri: &str, body: Value, wanted: K, mut on_thumb: F)
    where
        F: FnMut(String, Result<Vec<u8>, (String, bool)>),
        K: Fn() -> bool,
    {
        let Ok(mut req) = Request::builder()
            .method(Method::POST)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(serde_json::to_vec(&body).unwrap_or_default()))
        else {
            return;
        };
        req.extensions_mut()
            .insert(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 0))));
        let Ok(resp) = self.router.clone().oneshot(req).await;
        if !resp.status().is_success() {
            return;
        }
        let mut body = resp.into_body();
        let mut buf = String::new();
        loop {
            // Returning drops the body, which tells the server to skip what it hasn't rendered
            let frame = tokio::select! {
                f = body.frame() => f,
                _ = tokio::time::sleep(std::time::Duration::from_millis(100)) => {
                    if wanted() { continue } else { return }
                }
            };
            let Some(Ok(frame)) = frame else { return };
            if !wanted() {
                return;
            }
            if let Ok(chunk) = frame.into_data() {
                buf.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(pos) = buf.find('\n') {
                    let line = buf[..pos].trim().to_string();
                    buf.drain(..=pos);
                    if line.is_empty() {
                        continue;
                    }
                    if let Ok(v) = serde_json::from_str::<Value>(&line) {
                        let Some(name) = v["name"].as_str() else {
                            continue;
                        };
                        if let Some(data_b64) = v["data"].as_str() {
                            use base64::Engine;
                            if let Ok(raw) = base64::engine::general_purpose::STANDARD.decode(data_b64) {
                                on_thumb(name.to_string(), Ok(raw));
                            }
                        } else {
                            let err = v["error"].as_str().unwrap_or("No thumbnail").to_string();
                            let corrupted = v["corrupted"].as_bool().unwrap_or(false);
                            on_thumb(name.to_string(), Err((err, corrupted)));
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_round_trips_browse_search_annotations_and_file_ops() {
        let dir = std::env::temp_dir().join(format!("fb-gui-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        std::fs::write(dir.join("hello.txt"), "hello rust gui").unwrap();
        std::fs::write(dir.join("sub").join("nested.md"), "# Title\nbody").unwrap();

        let backend = Backend::new(Some(dir.to_string_lossy().into_owned()));
        let rt = backend.rt.clone();
        rt.block_on(async {
            let (cur, entries) = backend.browse("").await.expect("browse root");
            assert_eq!(cur, "");
            assert!(entries.iter().any(|e| e.name == "hello.txt" && !e.is_dir));
            assert!(entries.iter().any(|e| e.name == "sub" && e.is_dir));

            let bytes = backend.read_file_bytes("hello.txt").await.expect("read file");
            assert_eq!(bytes, b"hello rust gui");

            let (hits, truncated) = backend.search("nested", "").await.expect("search");
            assert!(!truncated);
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].rel_path, "sub/nested.md");

            let saved = backend
                .save_annotation("hello.txt", "great note", Some(4), Some("blue"))
                .await
                .expect("save annotation");
            assert_eq!(saved.stars, Some(4));
            assert_eq!(saved.color.as_deref(), Some("blue"));

            let all = backend.load_all_annotations().await.expect("load annotations");
            assert!(all.contains_key("hello.txt"));

            backend.delete_annotation("hello.txt").await.expect("delete annotation");

            let renamed = backend
                .rename_file("hello.txt", "renamed.txt")
                .await
                .expect("rename");
            assert_eq!(renamed, "renamed.txt");

            backend.delete_file("renamed.txt").await.expect("delete");
            let (_, after) = backend.browse("").await.expect("browse after delete");
            assert!(!after.iter().any(|e| e.name == "renamed.txt"));
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn backend_streams_thumbnails_and_reads_comics_and_archives() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("fb-gui-media-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Create a real 32x32 PNG image
        let img = image::RgbImage::from_fn(32, 32, |x, y| image::Rgb([(x * 8) as u8, (y * 8) as u8, 180]));
        let mut png_bytes = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png_bytes), image::ImageFormat::Png).unwrap();
        std::fs::write(dir.join("cover.png"), &png_bytes).unwrap();

        // Create a real CBZ comic containing two pages
        {
            let f = std::fs::File::create(dir.join("issue1.cbz")).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("001.png", opts).unwrap();
            z.write_all(&png_bytes).unwrap();
            z.start_file("002.png", opts).unwrap();
            z.write_all(&png_bytes).unwrap();
            z.finish().unwrap();
        }

        // Create a real ZIP archive containing a text file
        {
            let f = std::fs::File::create(dir.join("bundle.zip")).unwrap();
            let mut z = zip::ZipWriter::new(f);
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("notes.txt", opts).unwrap();
            z.write_all(b"inside archive").unwrap();
            z.finish().unwrap();
        }

        let backend = Backend::new(Some(dir.to_string_lossy().into_owned()));
        let rt = backend.rt.clone();
        rt.block_on(async {
            // 1. Streaming thumbnails for PNG + CBZ
            let mut got = Vec::new();
            backend
                .stream_folder_thumbnails(
                    "",
                    vec!["cover.png".into(), "issue1.cbz".into()],
                    fbcore::thumbs::TINY,
                    || true,
                    |name, res| {
                        let raw = res.expect("thumb ok");
                        assert!(crate::thumbs::decode_color_image(&raw).is_some(), "thumb {} decodes", name);
                        got.push(name);
                    },
                )
                .await;
            got.sort();
            assert_eq!(got, vec!["cover.png", "issue1.cbz"]);

            // 1b. Streaming archive entry thumbnails from CBZ/ZIP
            let mut arc_got = Vec::new();
            backend
                .stream_archive_thumbnails(
                    "issue1.cbz",
                    "",
                    vec!["001.png".into(), "002.png".into()],
                    fbcore::thumbs::TINY,
                    || true,
                    |name, res| {
                        let raw = res.expect("archive thumb ok");
                        assert!(crate::thumbs::decode_color_image(&raw).is_some());
                        arc_got.push(name);
                    },
                )
                .await;
            arc_got.sort();
            assert_eq!(arc_got, vec!["001.png", "002.png"]);

            // 2. Comic info & page image extraction
            let info = backend.comic_info("issue1.cbz").await.expect("comic info");
            assert_eq!(info.total_pages, 2);
            assert_eq!(info.pages.len(), 2);
            let p1 = backend.comic_page("issue1.cbz", 1).await.expect("comic page 1");
            assert!(crate::thumbs::decode_color_image(&p1).is_some());

            // 3. Archive contents & file extraction
            let items = backend.archive_contents("bundle.zip", "").await.expect("archive contents");
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].name, "notes.txt");
            let extracted = backend.archive_file("bundle.zip", "notes.txt").await.expect("archive file");
            assert_eq!(extracted, b"inside archive");

            // 4. Cache stats
            let _ = backend.cache_stats().await.expect("cache stats");

            // 5. Panel detection on a 2x2 synthetic PNG page (verifies PNG -> JPEG transcoding + gutter detection)
            let grid = image::RgbImage::from_fn(400, 500, |x, y| {
                let in_x = (25..185).contains(&x) || (215..375).contains(&x);
                let in_y = (25..230).contains(&y) || (270..475).contains(&y);
                if in_x && in_y {
                    image::Rgb([20, 30, 60])
                } else {
                    image::Rgb([255, 255, 255])
                }
            });
            let mut grid_png = Vec::new();
            grid.write_to(&mut std::io::Cursor::new(&mut grid_png), image::ImageFormat::Png).unwrap();
            let det = backend.detect_comic_panels(grid_png).await.expect("panel detection");
            assert_eq!(det.panels.len(), 4, "expected 4 panels, got {:?}", det.panels);
        });

        let _ = std::fs::remove_dir_all(&dir);
    }
}
