//! Main `eframe::App` shell orchestrating the 3-pane layout, viewers, async `fbcore` tasks,
//! file operation dialogs, and keyboard shortcuts.

use std::collections::HashMap;
use std::sync::mpsc;

use egui::{ColorImage, Context, Key, RichText, ViewportCommand};

use crate::backend::Backend;
use crate::panels::inspector::{show_inspector, InspectorAction, InspectorState};
use crate::panels::settings::{show_settings_modal, SettingsAction, SettingsModal};
use crate::panels::sidebar::{show_sidebar, SidebarAction, SidebarState};
use crate::panels::toc::{show_toc_panel, TocEntry, TocTarget};
use crate::theme::ThemeMode;
use crate::thumbs::{decode_color_image, ThumbCache};
use crate::types::{
    format_duration, AiSummaryResult, AnnotatedItem, Annotation, ArchiveItem, CacheStats, ComicInfo,
    EpubBook, FileEntry, FileKind, LogEntry, PanelDetection, SearchHit, VideoInfo,
};
use crate::viewers::archive::{ArchiveAction, ArchivePreview, ArchiveViewer};
use crate::viewers::comic::{ComicAction, ComicViewer};
use crate::viewers::epub::{EpubAction, EpubViewer};
use crate::viewers::image::{ImageAction, ImageViewer};
use crate::theme::Palette;
use crate::viewers::library::{show_library_grid, LibraryAction};
use crate::viewers::media::{MediaAction, MediaViewer};
use crate::viewers::model3d::{parse_obj, parse_stl, Mesh3d, Model3dViewer, ModelAction};
use crate::viewers::pdf::{ArchiveOrigin, PdfAction, PdfViewer, TempPdf};
use crate::viewers::text::{TextAction, TextViewer};

enum Viewer {
    Library,
    Image(ImageViewer),
    Comic(ComicViewer),
    Pdf(PdfViewer),
    Epub(EpubViewer),
    Text(TextViewer),
    Archive(ArchiveViewer),
    Media(MediaViewer),
    Model3d(Model3dViewer),
    Unsupported(FileEntry),
}

enum FileDialogOp {
    Rename { entry: FileEntry, new_name: String },
    Move { entry: FileEntry, target_dir: String },
    Delete { entry: FileEntry },
}

fn is_delimited(path: &str) -> bool {
    let l = path.to_ascii_lowercase();
    l.ends_with(".csv") || l.ends_with(".tsv")
}

/// Web-compatible annotation keys: 1-5 stars, colour initials, `s` to clear the colour.
const COLOR_KEYS: &[(Key, &str)] = &[
    (Key::B, "blue"),
    (Key::R, "red"),
    (Key::G, "green"),
    (Key::W, "white"),
    (Key::L, "black"),
    (Key::O, "orange"),
    (Key::P, "purple"),
    (Key::Y, "yellow"),
    (Key::S, ""),
];

const STAR_KEYS: &[Key] = &[Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5];

enum Msg {
    BrowseDone(Result<(String, Vec<FileEntry>), String>),
    SearchDone(Result<(Vec<SearchHit>, bool), String>),
    AnnotationsLoaded(Result<HashMap<String, Annotation>, String>),
    AnnotationSaved(String, Result<Annotation, String>),
    AnnotationDeleted(String, Result<(), String>),
    BookmarksLoaded(Result<Vec<AnnotatedItem>, String>),
    RootSwitched(Result<String, String>),
    FileOpDone(Result<String, String>),
    ImageLoaded(String, Result<ColorImage, String>),
    PairImageLoaded(String, String, Result<ColorImage, String>),
    ComicInfoLoaded(String, Result<ComicInfo, String>),
    ComicPageLoaded(String, usize, Result<(ColorImage, Vec<u8>), String>),
    ComicPanelsLoaded(String, usize, Result<PanelDetection, String>),
    PdfInfoLoaded(String, Result<usize, String>),
    PdfPageLoaded(String, usize, Result<(ColorImage, Vec<u8>), String>),
    PdfPanelsLoaded(String, usize, Result<PanelDetection, String>),
    EpubLoaded(String, Result<EpubBook, String>),
    EpubCoverLoaded(String, Result<ColorImage, String>),
    TextLoaded(String, Result<String, String>),
    SheetsLoaded(String, Result<crate::office::Sheets, String>),
    ArchiveLoaded(String, String, Result<Vec<ArchiveItem>, String>),
    ArchiveEntryImage(String, String, String, Result<(ColorImage, Vec<u8>), String>),
    ArchiveEntryText(String, String, Result<String, String>),
    /// Archive path, entry path, extracted copy and its page count
    ArchivePdfReady(String, String, Result<(TempPdf, usize), String>),
    ArchiveEntryPanels(String, String, Result<PanelDetection, String>),
    VideoInfoLoaded(String, VideoInfo),
    VideoFrameLoaded(String, Result<ColorImage, String>),
    VideoSubtitleLoaded(String, String, String),
    ModelMeshLoaded(String, Result<Mesh3d, String>),
    BlendPreviewLoaded(String, Result<ColorImage, String>),
    SummaryLoaded(String, Result<AiSummaryResult, String>),
    CacheStatsLoaded(Result<CacheStats, String>),
    CacheCleared(Result<(), String>),
    ReadmeLoaded(String),
    UpdateChecked(Result<Option<String>, String>),
}

pub struct FileBrowserApp {
    backend: Backend,
    theme: ThemeMode,
    theme_applied: bool,
    show_left: bool,
    show_right: bool,
    show_toc: bool,
    is_fullscreen: bool,
    /// `Z` full-page zen fullscreen mode (remembers panel state before hiding chrome)
    zen_zoom: bool,
    /// Set while the file is shown full screen on a second monitor: where that window opens
    second_screen: Option<egui::Pos2>,
    show_help: bool,
    saved_panels: (bool, bool, bool),

    current_dir: String,
    entries: Vec<FileEntry>,
    dir_cache: HashMap<String, Vec<FileEntry>>,
    selected_file: Option<FileEntry>,
    pending_open_path: Option<String>,
    annotations: HashMap<String, Annotation>,

    sidebar: SidebarState,
    inspector: InspectorState,
    settings: SettingsModal,
    thumbs: ThumbCache,
    viewer: Viewer,
    dialog: Option<FileDialogOp>,

    status_msg: String,
    /// Where this program is, read before an update renames it
    exe: Option<std::path::PathBuf>,
    /// Release installed by the updater, running from the next start
    updated_to: Option<String>,
    update_started: bool,
    loading_dir: bool,
    logs: Vec<LogEntry>,

    tx: mpsc::Sender<Msg>,
    rx: mpsc::Receiver<Msg>,
}

impl FileBrowserApp {
    pub fn new(initial_folder: Option<String>) -> Self {
        let backend = Backend::new(initial_folder);
        let root = backend.base_dir();
        let (tx, rx) = mpsc::channel();
        let settings = SettingsModal {
            root_input: root.clone(),
            ..Default::default()
        };

        let mut app = Self {
            backend,
            theme: ThemeMode::Dark,
            theme_applied: false,
            show_left: true,
            show_right: true,
            show_toc: false,
            is_fullscreen: false,
            zen_zoom: false,
            second_screen: None,
            show_help: false,
            saved_panels: (true, true, false),
            current_dir: String::new(),
            entries: Vec::new(),
            dir_cache: HashMap::new(),
            selected_file: None,
            pending_open_path: None,
            annotations: HashMap::new(),
            sidebar: SidebarState::new(),
            inspector: InspectorState::default(),
            settings,
            thumbs: ThumbCache::default(),
            viewer: Viewer::Library,
            dialog: None,
            status_msg: format!("Serving {}", root),
            exe: std::env::current_exe().ok(),
            updated_to: None,
            update_started: false,
            loading_dir: false,
            logs: Vec::new(),
            tx,
            rx,
        };
        app.log("INFO", format!("Started native GUI on {}", root));
        app.load_annotations();
        app.navigate_dir(String::new(), None);
        app
    }

    fn log(&mut self, level: &'static str, msg: impl Into<String>) {
        let message = msg.into();
        let time = chrono::Local::now().format("%H:%M:%S").to_string();
        self.logs.push(LogEntry { time, level, message });
        if self.logs.len() > 300 {
            self.logs.drain(0..self.logs.len() - 300);
        }
    }

    fn spawn<F>(&self, ctx: Option<&Context>, fut: F)
    where
        F: std::future::Future<Output = ()> + Send + 'static,
    {
        let ctx = ctx.cloned();
        self.backend.rt.clone().spawn(async move {
            fut.await;
            if let Some(c) = ctx {
                c.request_repaint();
            }
        });
    }

    fn load_annotations(&self) {
        let b = self.backend.clone();
        let tx = self.tx.clone();
        self.spawn(None, async move {
            let _ = tx.send(Msg::AnnotationsLoaded(b.load_all_annotations().await));
        });
    }

    fn navigate_dir(&mut self, dir: String, ctx: Option<&Context>) {
        self.navigate_dir_opts(dir, ctx, false);
    }

    fn navigate_dir_opts(&mut self, dir: String, ctx: Option<&Context>, force_refresh: bool) {
        self.sidebar.recursive_results = None;
        if !force_refresh {
            if let Some(cached) = self.dir_cache.get(&dir).cloned() {
                self.loading_dir = false;
                self.current_dir = dir.clone();
                self.entries = cached;
                self.status_msg = format!("/{} — {} items (cached)", self.current_dir, self.entries.len());
                if let Some(c) = ctx {
                    self.thumbs.request_folder(&self.backend, c, &dir, &self.entries);
                }
                if let Some(target) = self.pending_open_path.take() {
                    if let (Some(c), Some(found)) = (ctx, self.entries.iter().find(|e| e.rel_path == target).cloned()) {
                        self.open_file(found, c);
                    }
                }
                return;
            }
        }
        self.loading_dir = true;
        self.status_msg = format!("Loading /{}...", dir);
        let b = self.backend.clone();
        let tx = self.tx.clone();
        self.spawn(ctx, async move {
            let _ = tx.send(Msg::BrowseDone(b.browse(&dir).await));
        });
    }

    fn navigate_parent(&mut self, ctx: &Context) {
        if self.current_dir.is_empty() {
            return;
        }
        let parent = self
            .current_dir
            .rsplit_once('/')
            .map(|(p, _)| p.to_string())
            .unwrap_or_default();
        self.viewer = Viewer::Library;
        self.selected_file = None;
        self.navigate_dir(parent, Some(ctx));
    }

    fn open_file(&mut self, entry: FileEntry, ctx: &Context) {
        if entry.is_dir {
            self.viewer = Viewer::Library;
            self.selected_file = None;
            self.navigate_dir(entry.rel_path, Some(ctx));
            return;
        }

        let path = entry.rel_path.clone();
        let kind = entry.kind;
        self.selected_file = Some(entry.clone());
        let ann = self.annotations.get(&path).cloned();
        self.inspector.sync_for_file(&path, ann.as_ref());
        self.status_msg = format!("Viewing {}", path);
        self.log("INFO", format!("Opened {} ({})", path, kind.label()));

        let b = self.backend.clone();
        let tx = self.tx.clone();

        match kind {
            FileKind::Image => {
                self.viewer = Viewer::Image(ImageViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b
                        .read_file_bytes(&path)
                        .await
                        .and_then(|bytes| decode_color_image(&bytes).ok_or_else(|| "Unable to decode image".into()));
                    let _ = tx.send(Msg::ImageLoaded(path, res));
                });
            }
            FileKind::Comic => {
                self.viewer = Viewer::Comic(ComicViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b.comic_info(&path).await;
                    let _ = tx.send(Msg::ComicInfoLoaded(path, res));
                });
            }
            FileKind::Pdf => {
                self.viewer = Viewer::Pdf(PdfViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b.pdf_info(&path).await;
                    let _ = tx.send(Msg::PdfInfoLoaded(path, res));
                });
            }
            FileKind::Epub => {
                self.viewer = Viewer::Epub(EpubViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b.epub_preview(&path).await;
                    let cover = res.as_ref().ok().and_then(|book| book.cover_image.clone());
                    let _ = tx.send(Msg::EpubLoaded(path.clone(), res));
                    if let Ok(bytes) = b.epub_cover(&path, cover.as_deref()).await {
                        if let Some(img) = decode_color_image(&bytes) {
                            let _ = tx.send(Msg::EpubCoverLoaded(path, Ok(img)));
                        }
                    }
                });
            }
            FileKind::Table if !is_delimited(&path) => {
                self.viewer = Viewer::Text(TextViewer::new(path.clone(), kind));
                let full = b.full_path(&path).to_string_lossy().into_owned();
                self.spawn(Some(ctx), async move {
                    let res = tokio::task::spawn_blocking(move || crate::office::read_sheets(&full))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r);
                    let _ = tx.send(Msg::SheetsLoaded(path, res));
                });
            }
            FileKind::Presentation if path.to_ascii_lowercase().ends_with(".pptx") => {
                self.viewer = Viewer::Text(TextViewer::new(path.clone(), kind));
                let full = b.full_path(&path).to_string_lossy().into_owned();
                self.spawn(Some(ctx), async move {
                    let res = tokio::task::spawn_blocking(move || crate::office::pptx_text(&full))
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r);
                    let _ = tx.send(Msg::TextLoaded(path, res));
                });
            }
            FileKind::Code | FileKind::Text | FileKind::Notebook | FileKind::Table | FileKind::Subtitle => {
                self.viewer = Viewer::Text(TextViewer::new(path.clone(), kind));
                let is_docx = path.to_ascii_lowercase().ends_with(".docx");
                self.spawn(Some(ctx), async move {
                    let res = if is_docx {
                        let full = b.full_path(&path).to_string_lossy().into_owned();
                        tokio::task::spawn_blocking(move || -> Result<String, String> {
                            use std::io::Read;
                            let mut z = fbcore::archives::open_zip(&full).map_err(|e| e.to_string())?;
                            let mut f = z.by_name("word/document.xml").map_err(|e| e.to_string())?;
                            let mut buf = Vec::new();
                            f.read_to_end(&mut buf).map_err(|e| e.to_string())?;
                            let txt = fbcore::documents::text_from_document_xml(&String::from_utf8_lossy(&buf));
                            Ok(if txt.is_empty() { "(Empty DOCX document)".into() } else { txt })
                        })
                        .await
                        .map_err(|e| e.to_string())
                        .and_then(|r| r)
                    } else {
                        b.read_file_bytes(&path)
                            .await
                            .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
                    };
                    let _ = tx.send(Msg::TextLoaded(path, res));
                });
            }
            FileKind::Archive => {
                self.viewer = Viewer::Archive(ArchiveViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b.archive_contents(&path, "").await;
                    let _ = tx.send(Msg::ArchiveLoaded(path, String::new(), res));
                });
            }
            FileKind::Video | FileKind::Audio => {
                let full_path = self.backend.full_path(&path);
                self.viewer = Viewer::Media(MediaViewer::new(path.clone(), full_path, kind));
                if kind == FileKind::Video {
                    // Find sibling .srt / .vtt subtitle file with matching stem
                    let stem = entry
                        .name
                        .rsplit_once('.')
                        .map(|(s, _)| s.to_ascii_lowercase())
                        .unwrap_or_else(|| entry.name.to_ascii_lowercase());
                    let matching_sub = self.entries.iter().find(|e| {
                        e.kind == FileKind::Subtitle && {
                            let l = e.name.to_ascii_lowercase();
                            l.starts_with(&stem) && (l.ends_with(".srt") || l.ends_with(".vtt"))
                        }
                    });
                    let sub_info = matching_sub.map(|e| (e.rel_path.clone(), e.name.clone()));

                    self.spawn(Some(ctx), async move {
                        let info = b.video_info(&path).await;
                        let _ = tx.send(Msg::VideoInfoLoaded(path.clone(), info));
                        if let Some((sub_rel, sub_name)) = sub_info {
                            if let Ok(raw) = b.read_file_bytes(&sub_rel).await {
                                let txt = String::from_utf8_lossy(&raw).into_owned();
                                let _ = tx.send(Msg::VideoSubtitleLoaded(path.clone(), sub_name, txt));
                            }
                        }
                        if let Ok(raw) = b.video_thumbnail(&path, None).await {
                            if let Some(img) = decode_color_image(&raw) {
                                let _ = tx.send(Msg::VideoFrameLoaded(path, Ok(img)));
                            }
                        }
                    });
                }
            }
            FileKind::Blend => {
                self.viewer = Viewer::Model3d(Model3dViewer::new(path.clone()));
                self.spawn(Some(ctx), async move {
                    let res = b
                        .blend_preview(&path)
                        .await
                        .and_then(|raw| decode_color_image(&raw).ok_or_else(|| "No preview stored in .blend".into()));
                    let _ = tx.send(Msg::BlendPreviewLoaded(path, res));
                });
            }
            FileKind::Model3d => {
                self.viewer = Viewer::Model3d(Model3dViewer::new(path.clone()));
                let lower = path.to_ascii_lowercase();
                if lower.ends_with(".stl") || lower.ends_with(".obj") {
                    self.spawn(Some(ctx), async move {
                        let res = b.read_file_bytes(&path).await.and_then(|raw| {
                            if lower.ends_with(".stl") {
                                parse_stl(&raw)
                            } else {
                                parse_obj(&raw)
                            }
                        });
                        let _ = tx.send(Msg::ModelMeshLoaded(path, res));
                    });
                } else if let Viewer::Model3d(v) = &mut self.viewer {
                    v.loading = false;
                    v.error = Some("Interactive native 3D preview supports STL, OBJ, and Blender (.blend). Use External for GLB/FBX/DAE/3MF.".into());
                }
            }
            _ => {
                self.viewer = Viewer::Unsupported(entry);
            }
        }
    }

    fn step_sibling_comic(&mut self, delta: isize, ctx: &Context) {
        let Viewer::Comic(comic) = &self.viewer else {
            return;
        };
        let comics: Vec<FileEntry> = self
            .sidebar
            .filtered_sorted(&self.entries)
            .into_iter()
            .filter(|e| e.kind == FileKind::Comic)
            .collect();
        let next = comics
            .iter()
            .position(|e| e.rel_path == comic.path)
            .and_then(|pos| pos.checked_add_signed(delta))
            .and_then(|i| comics.get(i));
        if let Some(entry) = next.cloned() {
            self.open_file(entry, ctx);
        }
    }

    /// Arrow-key selection, Enter to open and annotation keys in the library view.
    /// Returns true when the key press was used up.
    fn library_keys(&mut self, ctx: &Context) -> bool {
        let (step, open, stars, color) = ctx.input(|i| {
            if i.modifiers.ctrl || i.modifiers.alt {
                return (0, false, None, None);
            }
            let step = i.key_pressed(Key::ArrowDown) as isize + i.key_pressed(Key::ArrowRight) as isize
                - i.key_pressed(Key::ArrowUp) as isize
                - i.key_pressed(Key::ArrowLeft) as isize;
            let stars = STAR_KEYS.iter().position(|k| i.key_pressed(*k)).map(|n| n as u8 + 1);
            let color = COLOR_KEYS.iter().find(|(k, _)| i.key_pressed(*k)).map(|(_, c)| *c);
            (step, i.key_pressed(Key::Enter), stars, color)
        });
        let visible = self.sidebar.filtered_sorted(&self.entries);
        let current = self
            .selected_file
            .as_ref()
            .and_then(|s| visible.iter().position(|e| e.rel_path == s.rel_path));
        if step != 0 && !visible.is_empty() {
            let next = current.map_or(0, |p| p.saturating_add_signed(step).min(visible.len() - 1));
            let entry = visible[next].clone();
            let ann = self.annotations.get(&entry.rel_path).cloned();
            self.inspector.sync_for_file(&entry.rel_path, ann.as_ref());
            self.status_msg = format!("Selected {}", entry.name);
            self.selected_file = Some(entry);
            return true;
        }
        let Some(entry) = current.map(|p| visible[p].clone()) else {
            return false;
        };
        if open {
            self.open_file(entry, ctx);
            return true;
        }
        if stars.is_none() && color.is_none() {
            return false;
        }
        let path = entry.rel_path;
        let old = self.annotations.get(&path);
        let comment = old.and_then(|a| a.comment.clone()).unwrap_or_default();
        let stars = stars.or_else(|| old.and_then(|a| a.stars));
        let color = match color {
            Some(c) => (!c.is_empty()).then(|| c.to_string()),
            None => old.and_then(|a| a.color.clone()),
        };
        let b = self.backend.clone();
        let tx = self.tx.clone();
        self.spawn(Some(ctx), async move {
            let res = b.save_annotation(&path, &comment, stars, color.as_deref()).await;
            let _ = tx.send(Msg::AnnotationSaved(path, res));
        });
        true
    }

    fn step_sibling_image(&mut self, delta: isize, ctx: &Context) {
        let visible = self.sidebar.filtered_sorted(&self.entries);
        let imgs: Vec<FileEntry> = visible
            .into_iter()
            .filter(|e| e.kind == FileKind::Image)
            .collect();
        if imgs.is_empty() {
            return;
        }
        let cur_path = match &self.viewer {
            Viewer::Image(v) => v.path.as_str(),
            _ => return,
        };
        let Some(pos) = imgs.iter().position(|e| e.rel_path == cur_path) else {
            return;
        };
        let next = (pos as isize + delta).clamp(0, imgs.len() as isize - 1) as usize;
        if next != pos {
            let was_double = matches!(&self.viewer, Viewer::Image(v) if v.double_mode);
            let target = imgs[next].clone();
            self.open_file(target, ctx);
            if was_double {
                if let Viewer::Image(v) = &mut self.viewer {
                    v.double_mode = true;
                }
                self.load_next_pair_image(ctx);
            }
        }
    }

    fn load_next_pair_image(&self, ctx: &Context) {
        let cur_path = match &self.viewer {
            Viewer::Image(v) => v.path.clone(),
            _ => return,
        };
        let visible = self.sidebar.filtered_sorted(&self.entries);
        let imgs: Vec<FileEntry> = visible
            .into_iter()
            .filter(|e| e.kind == FileKind::Image)
            .collect();
        let Some(pos) = imgs.iter().position(|e| e.rel_path == cur_path) else {
            return;
        };
        let Some(next) = imgs.get(pos + 1) else {
            return;
        };
        let pair_path = next.rel_path.clone();
        let b = self.backend.clone();
        let tx = self.tx.clone();
        self.spawn(Some(ctx), async move {
            let res = b
                .read_file_bytes(&pair_path)
                .await
                .and_then(|bytes| decode_color_image(&bytes).ok_or_else(|| "Unable to decode pair image".into()));
            let _ = tx.send(Msg::PairImageLoaded(cur_path, pair_path, res));
        });
    }

    fn step_sibling_media(&mut self, delta: isize, ctx: &Context) {
        let visible = self.sidebar.filtered_sorted(&self.entries);
        let (cur_path, target_kind) = match &self.viewer {
            Viewer::Media(v) => (v.path.clone(), v.kind),
            _ => return,
        };
        let items: Vec<FileEntry> = visible
            .into_iter()
            .filter(|e| e.kind == target_kind)
            .collect();
        let Some(pos) = items.iter().position(|e| e.rel_path == cur_path) else {
            return;
        };
        let next = (pos as isize + delta).clamp(0, items.len() as isize - 1) as usize;
        if next != pos {
            self.open_file(items[next].clone(), ctx);
        }
    }

    fn open_archive_pdf(&mut self, path: String, entry_path: String, res: Result<(TempPdf, usize), String>) {
        // Ignore an extraction the user has since moved away from
        let wanted = matches!(&self.viewer, Viewer::Archive(v)
            if v.path == path && v.full_preview && v.preview_entry.as_deref() == Some(entry_path.as_str()));
        if !wanted {
            return;
        }
        let Viewer::Archive(mut archive) = std::mem::replace(&mut self.viewer, Viewer::Library) else {
            return;
        };
        match res {
            Ok((file, pages)) => {
                let mut pdf = PdfViewer::new(file.0.to_string_lossy().into_owned());
                pdf.set_total_pages(pages);
                pdf.origin = Some(ArchiveOrigin { viewer: Box::new(archive), entry_path, _file: file });
                self.viewer = Viewer::Pdf(pdf);
            }
            Err(message) => {
                let name = entry_path.rsplit('/').next().unwrap_or(&entry_path).to_string();
                archive.preview = ArchivePreview::Error { name, message };
                self.viewer = Viewer::Archive(archive);
            }
        }
    }

    /// Leave a PDF opened from an archive. Returns false if there is no archive to go back to.
    fn back_to_archive(&mut self) -> bool {
        let Viewer::Pdf(pdf) = &mut self.viewer else {
            return false;
        };
        let Some(origin) = pdf.origin.take() else {
            return false;
        };
        let mut archive = *origin.viewer;
        archive.full_preview = false;
        archive.preview = ArchivePreview::None;
        self.viewer = Viewer::Archive(archive);
        true
    }

    /// `N` / `P`: next or previous PDF, inside the archive or in the current folder.
    fn step_sibling_pdf(&mut self, delta: isize, ctx: &Context) {
        let Viewer::Pdf(pdf) = &self.viewer else {
            return;
        };
        if let Some(origin) = &pdf.origin {
            let Some(item) = origin.viewer.sibling_pdf(&origin.entry_path, delta) else {
                return;
            };
            let entry_path = crate::types::join_rel(&origin.viewer.sub_path, &item.name);
            self.back_to_archive();
            let Viewer::Archive(v) = &mut self.viewer else {
                return;
            };
            v.full_preview = true;
            v.preview_entry = Some(entry_path.clone());
            v.preview = ArchivePreview::Loading(item.name);
            let path = v.path.clone();
            self.dispatch_archive_action(path, ArchiveAction::PreviewEntry { entry_path, kind: FileKind::Pdf }, ctx);
            return;
        }
        let pdfs: Vec<FileEntry> = self
            .sidebar
            .filtered_sorted(&self.entries)
            .into_iter()
            .filter(|e| e.kind == FileKind::Pdf)
            .collect();
        let next = pdfs
            .iter()
            .position(|e| e.rel_path == pdf.path)
            .and_then(|pos| pos.checked_add_signed(delta))
            .and_then(|i| pdfs.get(i));
        if let Some(entry) = next.cloned() {
            self.open_file(entry, ctx);
        }
    }

    fn switch_root(&mut self, folder: String, ctx: &Context) {
        let b = self.backend.clone();
        let tx = self.tx.clone();
        self.status_msg = format!("Switching root to {}...", folder);
        self.spawn(Some(ctx), async move {
            let _ = tx.send(Msg::RootSwitched(b.switch_root(&folder).await));
        });
    }

    fn open_folder_dialog(&mut self, ctx: &Context) {
        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
            let s = folder.to_string_lossy().into_owned();
            self.settings.root_input = s.clone();
            self.switch_root(s, ctx);
        }
    }

    fn build_toc(&self) -> (&'static str, Vec<TocEntry>) {
        match &self.viewer {
            Viewer::Comic(v) => {
                let items = v
                    .info
                    .as_ref()
                    .map(|info| {
                        info.pages
                            .iter()
                            .enumerate()
                            .map(|(i, p)| {
                                let page_num = i + 1;
                                TocEntry {
                                    label: format!("{:>3}. {}", page_num, p.name),
                                    indent: 0,
                                    active: v.current_page == page_num,
                                    target: TocTarget::ComicPage(page_num),
                                }
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                ("Comic Pages", items)
            }
            Viewer::Pdf(v) => {
                let items = (1..=v.total_pages)
                    .map(|p| TocEntry {
                        label: format!("Page {}", p),
                        indent: 0,
                        active: v.current_page == p,
                        target: TocTarget::PdfPage(p),
                    })
                    .collect();
                ("PDF Pages", items)
            }
            Viewer::Epub(v) => {
                let items = v
                    .book
                    .as_ref()
                    .map(|book| {
                        book.chapters
                            .iter()
                            .enumerate()
                            .map(|(i, c)| TocEntry {
                                label: format!("{}. {}", i + 1, c.title),
                                indent: 0,
                                active: v.chapter_idx == i,
                                target: TocTarget::EpubChapter(i),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                ("Chapters", items)
            }
            Viewer::Text(v) => {
                let items = v
                    .headings
                    .iter()
                    .map(|h| TocEntry {
                        label: h.title.clone(),
                        indent: h.level.saturating_sub(1),
                        active: false,
                        target: TocTarget::TextLine(h.line),
                    })
                    .collect();
                ("Outline", items)
            }
            Viewer::Media(v) => {
                let items = v
                    .info
                    .as_ref()
                    .map(|info| {
                        info.chapters
                            .iter()
                            .map(|c| TocEntry {
                                label: format!("{} — {}", format_duration(c.start), c.title),
                                indent: 0,
                                active: false,
                                target: TocTarget::VideoTime(c.start),
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                ("Video Chapters", items)
            }
            _ => ("Table of Contents", Vec::new()),
        }
    }

    fn check_for_update(&mut self, ctx: &Context) {
        self.update_started = true;
        let Some(exe) = self.exe.clone().filter(|_| crate::update::enabled()) else {
            return;
        };
        let tx = self.tx.clone();
        self.spawn(Some(ctx), async move {
            let _ = tx.send(Msg::UpdateChecked(crate::update::update(exe).await));
        });
    }

    /// Starts the updated program on the same folder and closes this one.
    fn restart(&mut self, ctx: &Context) {
        let Some(exe) = &self.exe else { return };
        match std::process::Command::new(exe).arg(self.backend.base_dir()).spawn() {
            Ok(_) => ctx.send_viewport_cmd(ViewportCommand::Close),
            Err(e) => {
                self.status_msg = format!("Restart failed: {}", e);
                self.log("ERROR", e.to_string());
            }
        }
    }

    fn drain_messages(&mut self, ctx: &Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                Msg::UpdateChecked(Ok(Some(tag))) => {
                    self.log("INFO", format!("Updated to {}; restart to use it", tag));
                    self.updated_to = Some(tag);
                }
                Msg::UpdateChecked(Ok(None)) => {}
                Msg::UpdateChecked(Err(e)) => {
                    self.log("WARN", format!("Update check failed: {}", e));
                }
                Msg::BrowseDone(Ok((dir, entries))) => {
                    self.loading_dir = false;
                    self.dir_cache.insert(dir.clone(), entries.clone());
                    self.current_dir = dir.clone();
                    self.entries = entries;
                    self.status_msg = format!(
                        "/{} — {} items",
                        self.current_dir,
                        self.entries.len()
                    );
                    self.thumbs.request_folder(&self.backend, ctx, &dir, &self.entries);
                    if let Some(target) = self.pending_open_path.take() {
                        if let Some(found) = self.entries.iter().find(|e| e.rel_path == target).cloned() {
                            self.open_file(found, ctx);
                        }
                    }
                }
                Msg::BrowseDone(Err(e)) => {
                    self.loading_dir = false;
                    self.status_msg = format!("Browse error: {}", e);
                    self.log("ERROR", format!("Browse failed: {}", e));
                }
                Msg::SearchDone(Ok((hits, truncated))) => {
                    self.sidebar.searching = false;
                    self.sidebar.recursive_results = Some((hits, truncated));
                }
                Msg::SearchDone(Err(e)) => {
                    self.sidebar.searching = false;
                    self.log("ERROR", format!("Search failed: {}", e));
                }
                Msg::AnnotationsLoaded(Ok(map)) => {
                    self.annotations = map;
                }
                Msg::AnnotationsLoaded(Err(e)) => {
                    self.log("WARN", format!("Could not load annotations: {}", e));
                }
                Msg::AnnotationSaved(path, res) => {
                    self.inspector.saving_annotation = false;
                    match res {
                        Ok(ann) => {
                            if ann.is_empty() {
                                self.annotations.remove(&path);
                            } else {
                                self.annotations.insert(path.clone(), ann);
                            }
                            self.status_msg = format!("Saved annotation for {}", path);
                        }
                        Err(e) => {
                            self.status_msg = format!("Save failed: {}", e);
                            self.log("ERROR", e);
                        }
                    }
                }
                Msg::AnnotationDeleted(path, res) => {
                    if res.is_ok() {
                        self.annotations.remove(&path);
                        self.status_msg = format!("Cleared annotation for {}", path);
                    }
                }
                Msg::BookmarksLoaded(Ok(list)) => {
                    self.sidebar.bookmarks = list;
                }
                Msg::BookmarksLoaded(Err(e)) => {
                    self.log("ERROR", format!("Bookmarks load failed: {}", e));
                }
                Msg::RootSwitched(Ok(new_root)) => {
                    self.settings.root_input = new_root.clone();
                    self.dir_cache.clear();
                    self.thumbs.clear();
                    self.viewer = Viewer::Library;
                    self.selected_file = None;
                    self.log("INFO", format!("Switched root to {}", new_root));
                    self.load_annotations();
                    self.navigate_dir_opts(String::new(), Some(ctx), true);
                }
                Msg::RootSwitched(Err(e)) => {
                    self.status_msg = format!("Root switch failed: {}", e);
                    self.log("ERROR", e);
                }
                Msg::FileOpDone(Ok(info)) => {
                    self.status_msg = info.clone();
                    self.log("INFO", info);
                    // A renamed or moved folder leaves stale listings below it
                    let dir = self.current_dir.clone();
                    self.dir_cache.clear();
                    self.load_annotations();
                    self.navigate_dir_opts(dir, Some(ctx), true);
                }
                Msg::FileOpDone(Err(e)) => {
                    self.status_msg = format!("Operation failed: {}", e);
                    self.log("ERROR", e);
                }
                Msg::ImageLoaded(path, res) => {
                    if let Viewer::Image(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(img) => v.set_image(ctx, img),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::PairImageLoaded(main_path, pair_path, Ok(img)) => {
                    if let Viewer::Image(v) = &mut self.viewer {
                        if v.path == main_path {
                            v.set_pair_image(ctx, pair_path, img);
                        }
                    }
                }
                Msg::PairImageLoaded(_, _, Err(_)) => {}
                Msg::ComicInfoLoaded(path, res) => {
                    if let Viewer::Comic(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(info) => v.set_info(info),
                                Err(e) => {
                                    v.loading_info = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::ComicPageLoaded(path, page, res) => {
                    if let Viewer::Comic(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok((img, raw)) => v.insert_page(ctx, page, img, raw),
                                Err(e) => {
                                    v.inflight.remove(&page);
                                    self.log("ERROR", format!("Comic page {}: {}", page, e));
                                }
                            }
                        }
                    }
                }
                Msg::ComicPanelsLoaded(path, page, res) => {
                    if let Viewer::Comic(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(det) => v.set_panels(page, det),
                                Err(e) => {
                                    v.panel_loading.remove(&page);
                                    self.log("WARN", format!("Panel detection failed: {}", e));
                                }
                            }
                        }
                    }
                }
                Msg::PdfInfoLoaded(path, res) => {
                    if let Viewer::Pdf(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(pages) => v.set_total_pages(pages),
                                Err(e) => {
                                    v.loading_info = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::PdfPageLoaded(path, page, res) => {
                    if let Viewer::Pdf(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok((img, raw)) => v.insert_page(ctx, page, img, raw),
                                Err(e) => {
                                    v.inflight.remove(&page);
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::PdfPanelsLoaded(path, page, res) => {
                    if let Viewer::Pdf(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(det) => v.set_panels(page, det),
                                Err(e) => {
                                    v.panel_loading.remove(&page);
                                    self.log("WARN", format!("PDF panel detection failed: {}", e));
                                }
                            }
                        }
                    }
                }
                Msg::EpubLoaded(path, res) => {
                    if let Viewer::Epub(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(book) => v.set_book(book),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::EpubCoverLoaded(path, Ok(img)) => {
                    if let Viewer::Epub(v) = &mut self.viewer {
                        if v.path == path {
                            v.set_cover(ctx, img);
                        }
                    }
                }
                Msg::EpubCoverLoaded(_, Err(_)) => {}
                Msg::TextLoaded(path, res) => {
                    if let Viewer::Text(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(txt) => v.set_content(txt),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::SheetsLoaded(path, res) => {
                    if let Viewer::Text(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(sheets) => v.set_sheets(sheets),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::ArchiveLoaded(path, sub, res) => {
                    if let Viewer::Archive(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(items) => {
                                    self.thumbs
                                        .request_archive_level(&self.backend, ctx, &path, &sub, &items);
                                    v.set_items(sub, items);
                                }
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::ArchiveEntryImage(path, entry_path, name, res) => {
                    if let Viewer::Archive(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok((img, raw)) => v.set_preview_image(ctx, entry_path, name, img, raw),
                                Err(e) => v.preview = ArchivePreview::Error { name, message: e },
                            }
                        }
                    }
                }
                Msg::ArchiveEntryText(path, name, res) => {
                    if let Viewer::Archive(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(content) => v.preview = ArchivePreview::Text { name, content },
                                Err(e) => v.preview = ArchivePreview::Error { name, message: e },
                            }
                        }
                    }
                }
                Msg::ArchivePdfReady(path, entry_path, res) => self.open_archive_pdf(path, entry_path, res),
                Msg::ArchiveEntryPanels(path, entry_path, res) => {
                    if let Viewer::Archive(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(det) => v.set_preview_panels(&entry_path, det),
                                Err(e) => self.log("WARN", format!("Archive panel detection failed: {}", e)),
                            }
                        }
                    }
                }
                Msg::VideoInfoLoaded(path, info) => {
                    if let Viewer::Media(v) = &mut self.viewer {
                        if v.path == path {
                            v.set_info(info, ctx);
                        }
                    }
                }
                Msg::VideoFrameLoaded(path, res) => {
                    if let Viewer::Media(v) = &mut self.viewer {
                        if v.path == path {
                            if let Ok(img) = res {
                                v.set_preview_frame(ctx, img);
                            }
                        }
                    }
                }
                Msg::VideoSubtitleLoaded(path, name, raw) => {
                    if let Viewer::Media(v) = &mut self.viewer {
                        if v.path == path {
                            v.set_subtitles(name, &raw);
                        }
                    }
                }
                Msg::ModelMeshLoaded(path, res) => {
                    if let Viewer::Model3d(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(mesh) => v.set_mesh(mesh),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::BlendPreviewLoaded(path, res) => {
                    if let Viewer::Model3d(v) = &mut self.viewer {
                        if v.path == path {
                            match res {
                                Ok(img) => v.set_blend_preview(ctx, img),
                                Err(e) => {
                                    v.loading = false;
                                    v.error = Some(e);
                                }
                            }
                        }
                    }
                }
                Msg::SummaryLoaded(path, res) => {
                    if self.selected_file.as_ref().map(|f| f.rel_path.as_str()) == Some(path.as_str()) {
                        self.inspector.summary_loading = false;
                        match res {
                            Ok(s) => self.inspector.summary_result = Some(s),
                            Err(e) => self.inspector.summary_error = Some(e),
                        }
                    }
                }
                Msg::CacheStatsLoaded(Ok(stats)) => {
                    self.settings.cache_stats = Some(stats);
                }
                Msg::CacheStatsLoaded(Err(e)) => {
                    self.log("WARN", format!("Cache stats error: {}", e));
                }
                Msg::CacheCleared(Ok(())) => {
                    self.thumbs.clear();
                    self.status_msg = "Disk cache cleared".into();
                    let b = self.backend.clone();
                    let tx = self.tx.clone();
                    self.spawn(Some(ctx), async move {
                        let _ = tx.send(Msg::CacheStatsLoaded(b.cache_stats().await));
                    });
                }
                Msg::CacheCleared(Err(e)) => {
                    self.log("ERROR", format!("Cache clear error: {}", e));
                }
                Msg::ReadmeLoaded(txt) => {
                    self.settings.readme_text = Some(txt);
                }
            }
        }
    }

    fn toggle_zen_zoom(&mut self, ctx: &Context) {
        if self.second_screen.take().is_some() {
            return;
        }
        if self.zen_zoom {
            self.exit_zen_zoom(ctx);
        } else {
            let shows_well = matches!(
                self.viewer,
                Viewer::Image(_) | Viewer::Comic(_) | Viewer::Pdf(_) | Viewer::Media(_)
            );
            if shows_well {
                self.second_screen = second_screen_position(ctx);
                if self.second_screen.is_some() {
                    return;
                }
            }
            self.saved_panels = (self.show_left, self.show_right, self.show_toc);
            self.show_left = false;
            self.show_right = false;
            self.show_toc = false;
            self.zen_zoom = true;
            self.is_fullscreen = true;
            ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            // Reset image/comic/pdf fit to clean full-page fit
            match &mut self.viewer {
                Viewer::Image(v) => v.reset_view(),
                Viewer::Comic(v) => {
                    v.fit = crate::viewers::image::FitMode::FitPage;
                    v.zoom = 1.0;
                    v.pan = egui::Vec2::ZERO;
                }
                Viewer::Pdf(v) => {
                    v.fit = crate::viewers::image::FitMode::FitPage;
                    v.zoom = 1.0;
                    v.pan = egui::Vec2::ZERO;
                }
                _ => {}
            }
        }
    }

    fn exit_zen_zoom(&mut self, ctx: &Context) {
        if !self.zen_zoom {
            return;
        }
        self.zen_zoom = false;
        self.show_left = self.saved_panels.0;
        self.show_right = self.saved_panels.1;
        self.show_toc = self.saved_panels.2;
        self.is_fullscreen = false;
        ctx.send_viewport_cmd(ViewportCommand::Fullscreen(false));
    }

    fn in_panel_mode(&self) -> bool {
        match &self.viewer {
            Viewer::Comic(v) => v.panel_mode,
            Viewer::Pdf(v) => v.panel_mode,
            Viewer::Archive(v) => v.in_panel_mode(),
            _ => false,
        }
    }

    fn handle_shortcuts(&mut self, ctx: &Context) {
        // A rename, move or delete dialog takes the keyboard
        if self.dialog.is_some() {
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.dialog = None;
            }
            return;
        }
        if ctx.wants_keyboard_input() {
            return;
        }
        let mut toggle_fs = false;
        let mut toggle_zen = false;
        let mut exit_zen = false;
        let mut open_folder = false;
        let mut go_parent = false;
        let mut step_prev = false;
        let mut step_next = false;
        let mut page_next = false;
        let mut page_prev = false;
        let mut pdf_step = 0isize;
        let mut leave_pdf = false;

        if !self.settings.open {
            let (rename, delete) = ctx.input(|i| (i.key_pressed(Key::F2), i.key_pressed(Key::Delete)));
            if let Some(entry) = self.selected_file.clone().filter(|_| rename || delete) {
                if rename {
                    self.start_rename(entry);
                } else {
                    self.dialog = Some(FileDialogOp::Delete { entry });
                }
                return;
            }
        }

        let mut toggle_media_pause = false;
        let mut archive_pending: Option<(String, ArchiveAction)> = None;
        if !ctx.wants_keyboard_input()
            && matches!(self.viewer, Viewer::Library)
            && self.dialog.is_none()
            && !self.settings.open
            && self.library_keys(ctx)
        {
            return;
        }
        let mut sibling = 0isize;
        ctx.input(|i| {
            if i.modifiers.ctrl && i.key_pressed(Key::O) {
                open_folder = true;
            }
            if i.key_pressed(Key::L) && !i.modifiers.ctrl {
                self.show_left = !self.show_left;
            }
            if i.key_pressed(Key::R) && !i.modifiers.ctrl {
                self.show_right = !self.show_right;
            }
            if i.key_pressed(Key::T) && !i.modifiers.ctrl {
                self.show_toc = !self.show_toc;
            }
            if i.key_pressed(Key::F) && !i.modifiers.ctrl {
                toggle_fs = true;
            }
            if i.key_pressed(Key::Z) && !i.modifiers.ctrl {
                toggle_zen = true;
            }
            if i.key_pressed(Key::Backspace) {
                if matches!(&self.viewer, Viewer::Pdf(v) if v.origin.is_some()) {
                    leave_pdf = true;
                } else {
                    go_parent = true;
                }
            }
            if !i.modifiers.ctrl {
                let step = i.key_pressed(Key::N) as isize - i.key_pressed(Key::P) as isize;
                match &self.viewer {
                    Viewer::Pdf(_) => pdf_step = step,
                    Viewer::Comic(_) => sibling = step,
                    // P alone still toggles panels on an archive image
                    Viewer::Archive(_) => sibling = i.key_pressed(Key::N) as isize,
                    _ => {}
                }
            }
            if i.key_pressed(Key::Questionmark) {
                self.show_help = !self.show_help;
            }
            if i.key_pressed(Key::Slash) && !i.modifiers.shift {
                self.sidebar.focus_search = true;
                self.show_left = true;
            }
            if i.key_pressed(Key::Escape) {
                if self.show_help {
                    self.show_help = false;
                } else if self.settings.open {
                    self.settings.open = false;
                } else if self.dialog.is_some() {
                    self.dialog = None;
                } else if self.second_screen.is_some() && !self.in_panel_mode() {
                    self.second_screen = None;
                } else if let Viewer::Comic(v) = &mut self.viewer {
                    if v.panel_mode {
                        v.exit_panel_mode();
                    } else if self.zen_zoom {
                        exit_zen = true;
                    } else {
                        self.viewer = Viewer::Library;
                    }
                } else if let Viewer::Pdf(v) = &mut self.viewer {
                    if v.panel_mode {
                        v.exit_panel_mode();
                    } else if self.zen_zoom {
                        exit_zen = true;
                    } else if v.origin.is_some() {
                        leave_pdf = true;
                    } else {
                        self.viewer = Viewer::Library;
                    }
                } else if let Viewer::Archive(v) = &mut self.viewer {
                    if v.in_panel_mode() {
                        v.exit_panel_mode();
                    } else if self.zen_zoom {
                        exit_zen = true;
                    } else if v.full_preview {
                        v.full_preview = false;
                    } else {
                        self.viewer = Viewer::Library;
                    }
                } else if self.zen_zoom {
                    exit_zen = true;
                } else if !matches!(self.viewer, Viewer::Library) {
                    self.viewer = Viewer::Library;
                }
            }
            if i.key_pressed(Key::PageDown) {
                page_next = true;
            }
            if i.key_pressed(Key::PageUp) {
                page_prev = true;
            }
            if i.key_pressed(Key::Space) {
                if matches!(self.viewer, Viewer::Media(_)) {
                    toggle_media_pause = true;
                } else {
                    step_next = true;
                }
            }
            let reading = matches!(self.viewer, Viewer::Comic(_) | Viewer::Pdf(_) | Viewer::Image(_));
            if i.key_pressed(Key::ArrowRight) || i.key_pressed(Key::J) || (reading && i.key_pressed(Key::D)) {
                step_next = true;
            }
            if i.key_pressed(Key::ArrowLeft) || i.key_pressed(Key::K) || (reading && i.key_pressed(Key::A)) {
                step_prev = true;
            }
            if i.key_pressed(Key::M) && !i.modifiers.ctrl {
                if let Viewer::Media(v) = &mut self.viewer {
                    v.toggle_mute();
                }
            }
            if i.key_pressed(Key::S) && !i.modifiers.ctrl {
                if let Viewer::Media(v) = &mut self.viewer {
                    v.toggle_subtitles();
                }
            }
            if i.key_pressed(Key::Period) {
                match &mut self.viewer {
                    Viewer::Comic(v) => v.next_panel(),
                    Viewer::Pdf(v) => v.next_panel(),
                    Viewer::Archive(v) => {
                        if let Some(a) = v.next_panel() {
                            archive_pending = Some((v.path.clone(), a));
                        }
                    }
                    _ => {}
                }
            }
            if i.key_pressed(Key::Comma) {
                match &mut self.viewer {
                    Viewer::Comic(v) => v.prev_panel(),
                    Viewer::Pdf(v) => v.prev_panel(),
                    Viewer::Archive(v) => {
                        if let Some(a) = v.prev_panel() {
                            archive_pending = Some((v.path.clone(), a));
                        }
                    }
                    _ => {}
                }
            }
            if i.key_pressed(Key::Num1) {
                match &mut self.viewer {
                    Viewer::Comic(v) => {
                        v.double_page = !v.double_page;
                        v.panel_mode = false;
                    }
                    Viewer::Pdf(v) => {
                        v.double_page = !v.double_page;
                        v.panel_mode = false;
                    }
                    _ => {}
                }
            }
            if i.key_pressed(Key::Home) {
                match &mut self.viewer {
                    Viewer::Comic(v) => v.go_to_page(1),
                    Viewer::Pdf(v) => v.go_to_page(1),
                    _ => {}
                }
            }
            if i.key_pressed(Key::End) {
                match &mut self.viewer {
                    Viewer::Comic(v) => {
                        let last = v.total_pages();
                        if last > 0 {
                            v.go_to_page(last);
                        }
                    }
                    Viewer::Pdf(v) => {
                        let last = v.total_pages;
                        if last > 0 {
                            v.go_to_page(last);
                        }
                    }
                    _ => {}
                }
            }
            if i.key_pressed(Key::D) {
                if let Viewer::Epub(v) = &mut self.viewer {
                    v.double_chapter = !v.double_chapter;
                }
            }
            if i.key_pressed(Key::C) {
                match &mut self.viewer {
                    Viewer::Comic(v) => v.cover_mode = !v.cover_mode,
                    Viewer::Pdf(v) => v.cover_mode = !v.cover_mode,
                    _ => {}
                }
            }
            if i.key_pressed(Key::P) {
                match &mut self.viewer {
                    Viewer::Comic(v) => v.toggle_zoom(),
                    Viewer::Archive(v) => v.toggle_panel_mode(),
                    _ => {}
                }
            }
            if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                match &mut self.viewer {
                    Viewer::Image(v) => v.zoom_by(1.2),
                    Viewer::Comic(v) => v.zoom = (v.zoom * 1.15).clamp(0.25, 4.0),
                    Viewer::Pdf(v) => v.zoom = (v.zoom * 1.15).clamp(0.25, 4.0),
                    _ => {}
                }
            }
            if i.key_pressed(Key::Minus) {
                match &mut self.viewer {
                    Viewer::Image(v) => v.zoom_by(0.83),
                    Viewer::Comic(v) => v.zoom = (v.zoom * 0.87).clamp(0.25, 4.0),
                    Viewer::Pdf(v) => v.zoom = (v.zoom * 0.87).clamp(0.25, 4.0),
                    _ => {}
                }
            }
            if i.key_pressed(Key::Num0) {
                match &mut self.viewer {
                    Viewer::Image(v) => v.reset_view(),
                    Viewer::Comic(v) => v.first_panel(),
                    Viewer::Pdf(v) => v.first_panel(),
                    Viewer::Archive(v) => v.first_panel(),
                    _ => {}
                }
            }
        });

        if toggle_zen {
            self.toggle_zen_zoom(ctx);
        }
        if exit_zen {
            self.exit_zen_zoom(ctx);
        }
        if toggle_fs {
            self.is_fullscreen = !self.is_fullscreen;
            if !self.is_fullscreen && self.zen_zoom {
                self.exit_zen_zoom(ctx);
            } else {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(self.is_fullscreen));
            }
        }
        if open_folder {
            self.open_folder_dialog(ctx);
        }
        if go_parent {
            self.navigate_parent(ctx);
        }
        if leave_pdf {
            self.back_to_archive();
        }
        if sibling != 0 {
            match &mut self.viewer {
                Viewer::Archive(v) => {
                    if let Some(a) = v.step_sibling(sibling) {
                        archive_pending = Some((v.path.clone(), a));
                    }
                }
                Viewer::Comic(_) => self.step_sibling_comic(sibling, ctx),
                _ => {}
            }
        }
        if pdf_step != 0 {
            self.step_sibling_pdf(pdf_step, ctx);
        }
        if toggle_media_pause {
            if let Viewer::Media(v) = &mut self.viewer {
                v.toggle_pause(ctx);
            }
        }
        // PageDown / PageUp always advance/retreat a whole page or sibling image/movie (staying full-screen in Z mode)
        if page_next {
            match &mut self.viewer {
                Viewer::Comic(v) => v.next_whole_page(),
                Viewer::Pdf(v) => v.next_whole_page(),
                Viewer::Epub(v) => v.next_chapter(),
                Viewer::Image(_) => self.step_sibling_image(1, ctx),
                Viewer::Media(_) => self.step_sibling_media(1, ctx),
                Viewer::Archive(v) => {
                    if let Some(a) = v.step_sibling(1) {
                        archive_pending = Some((v.path.clone(), a));
                    }
                }
                _ => {}
            }
        }
        if page_prev {
            match &mut self.viewer {
                Viewer::Comic(v) => v.prev_whole_page(),
                Viewer::Pdf(v) => v.prev_whole_page(),
                Viewer::Epub(v) => v.prev_chapter(),
                Viewer::Image(_) => self.step_sibling_image(-1, ctx),
                Viewer::Media(_) => self.step_sibling_media(-1, ctx),
                Viewer::Archive(v) => {
                    if let Some(a) = v.step_sibling(-1) {
                        archive_pending = Some((v.path.clone(), a));
                    }
                }
                _ => {}
            }
        }
        if step_next {
            match &mut self.viewer {
                Viewer::Comic(v) => v.next_step(),
                Viewer::Pdf(v) => v.next_page(),
                Viewer::Epub(v) => v.next_chapter(),
                Viewer::Image(_) => self.step_sibling_image(1, ctx),
                Viewer::Media(v) => v.seek_relative(10.0, ctx),
                Viewer::Archive(v) => {
                    let act = if v.in_panel_mode() { v.next_panel() } else { v.step_sibling(1) };
                    if let Some(a) = act {
                        archive_pending = Some((v.path.clone(), a));
                    }
                }
                _ => {}
            }
        }
        if step_prev {
            match &mut self.viewer {
                Viewer::Comic(v) => v.prev_step(),
                Viewer::Pdf(v) => v.prev_page(),
                Viewer::Epub(v) => v.prev_chapter(),
                Viewer::Image(_) => self.step_sibling_image(-1, ctx),
                Viewer::Media(v) => v.seek_relative(-10.0, ctx),
                Viewer::Archive(v) => {
                    let act = if v.in_panel_mode() { v.prev_panel() } else { v.step_sibling(-1) };
                    if let Some(a) = act {
                        archive_pending = Some((v.path.clone(), a));
                    }
                }
                _ => {}
            }
        }
        if let Some((path, act)) = archive_pending {
            self.dispatch_archive_action(path, act, ctx);
        }
    }

    fn dispatch_archive_action(&mut self, path: String, act: ArchiveAction, ctx: &Context) {
        match act {
            ArchiveAction::None => {}
            ArchiveAction::LoadSubPath(sub) => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                self.spawn(Some(ctx), async move {
                    let res = b.archive_contents(&path, &sub).await;
                    let _ = tx.send(Msg::ArchiveLoaded(path, sub, res));
                });
            }
            ArchiveAction::PreviewEntry { entry_path, kind } => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                let name = entry_path.rsplit(['/', '\\']).next().unwrap_or(&entry_path).to_string();
                // A PDF opened full view gets the real PDF viewer; the split pane shows page 1
                let open_pdf = kind == FileKind::Pdf
                    && matches!(&self.viewer, Viewer::Archive(v) if v.full_preview);
                self.spawn(Some(ctx), async move {
                    if open_pdf {
                        let res = async {
                            let raw = b.archive_file(&path, &entry_path).await?;
                            let file = TempPdf(Backend::archive_pdf_dir().join(fbcore::util::unique_name(&name)));
                            std::fs::write(&file.0, &raw).map_err(|e| e.to_string())?;
                            let pages = b.pdf_info(&file.0.to_string_lossy()).await?;
                            Ok((file, pages))
                        }
                        .await;
                        let _ = tx.send(Msg::ArchivePdfReady(path, entry_path, res));
                        return;
                    }
                    match b.archive_file(&path, &entry_path).await {
                        Ok(raw) => {
                            if kind == FileKind::Image {
                                let img = decode_color_image(&raw)
                                    .ok_or_else(|| "Unable to decode image".to_string())
                                    .map(|i| (i, raw));
                                let _ = tx.send(Msg::ArchiveEntryImage(path, entry_path, name, img));
                            } else if kind == FileKind::Pdf {
                                // Render page 1 of the extracted PDF inside the archive
                                let tmp = fbcore::util::temp_dir("filebrowser-arc-pdf")
                                    .join(fbcore::util::unique_name(&name));
                                let rendered = match std::fs::write(&tmp, &raw) {
                                    Ok(()) => {
                                        let p = fbcore::media::pdf::render_page(
                                            &tmp.to_string_lossy(),
                                            1,
                                            150,
                                            -1,
                                            -1,
                                        )
                                        .await;
                                        let _ = std::fs::remove_file(&tmp);
                                        p
                                    }
                                    Err(e) => Err(e.to_string()),
                                };
                                let res = rendered.and_then(|png| {
                                    let img = decode_color_image(&png)
                                        .ok_or_else(|| "Unable to decode PDF page".to_string())?;
                                    Ok((img, png))
                                });
                                let _ = tx.send(Msg::ArchiveEntryImage(path, entry_path, name, res));
                            } else {
                                let txt = String::from_utf8_lossy(&raw).into_owned();
                                let _ = tx.send(Msg::ArchiveEntryText(path, name, Ok(txt)));
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Msg::ArchiveEntryText(path, name, Err(e)));
                        }
                    }
                });
            }
            ArchiveAction::DetectPanels { entry_path, raw } => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                self.spawn(Some(ctx), async move {
                    let res = b.detect_comic_panels(raw).await;
                    let _ = tx.send(Msg::ArchiveEntryPanels(path, entry_path, res));
                });
            }
            ArchiveAction::OpenExternal => {
                let b = self.backend.clone();
                self.spawn(Some(ctx), async move {
                    let _ = b.open_external(&path).await;
                });
            }
        }
    }

    fn show_library(&mut self, ui: &mut egui::Ui, ctx: &Context, palette: &Palette, visible_entries: &[FileEntry]) {
                let act = show_library_grid(
                    ui,
                    palette,
                    &self.current_dir,
                    visible_entries,
                    self.selected_file.as_ref().map(|f| f.rel_path.as_str()),
                    &self.annotations,
                    &self.thumbs,
                    &mut self.settings.card_size,
                );
                match act {
                    LibraryAction::None => {}
                    LibraryAction::OpenDir(dir) => self.navigate_dir(dir, Some(ctx)),
                    LibraryAction::OpenFile(entry) => self.open_file(entry, ctx),
                    LibraryAction::OpenExternal(path) => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                    LibraryAction::SelectFile(entry) => {
                        let ann = self.annotations.get(&entry.rel_path).cloned();
                        self.inspector.sync_for_file(&entry.rel_path, ann.as_ref());
                        self.selected_file = Some(entry);
                    }
                    LibraryAction::StartRename(entry) => self.start_rename(entry),
                    LibraryAction::StartMove(entry) => self.start_move(entry),
                    LibraryAction::RequestDelete(entry) => self.dialog = Some(FileDialogOp::Delete { entry }),
                }
    }

    fn start_rename(&mut self, entry: FileEntry) {
        let new_name = entry.name.clone();
        self.dialog = Some(FileDialogOp::Rename { entry, new_name });
    }

    fn start_move(&mut self, entry: FileEntry) {
        let target_dir = self.current_dir.clone();
        self.dialog = Some(FileDialogOp::Move { entry, target_dir });
    }

    /// Closes the viewer before its file (or a folder holding it) is renamed, moved or deleted,
    /// so that nothing keeps it open.
    fn release_file(&mut self, path: &str) {
        let inside = format!("{}/", path);
        if self.selected_file.as_ref().is_some_and(|f| f.rel_path == path || f.rel_path.starts_with(&inside)) {
            self.selected_file = None;
            self.viewer = Viewer::Library;
        }
    }

    fn show_viewer(
        &mut self,
        ui: &mut egui::Ui,
        ctx: &Context,
        palette: &Palette,
        zen_zoom: bool,
        visible_entries: &[FileEntry],
    ) {
        match &mut self.viewer {
            Viewer::Library => self.show_library(ui, ctx, palette, visible_entries),
            Viewer::Image(v) => {
                let path = v.path.clone();
                match v.show(ui, palette, zen_zoom) {
                    ImageAction::None => {}
                    ImageAction::PrevImage => self.step_sibling_image(-1, ctx),
                    ImageAction::NextImage => self.step_sibling_image(1, ctx),
                    ImageAction::ToggleDouble(on) => {
                        if on {
                            self.load_next_pair_image(ctx);
                        }
                    }
                    ImageAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Comic(v) => {
                let path = v.path.clone();
                match v.show(ui, palette, zen_zoom) {
                    ComicAction::None => {}
                    ComicAction::RequestPage(page) => {
                        let b = self.backend.clone();
                        let tx = self.tx.clone();
                        self.spawn(Some(ctx), async move {
                            let res = b.comic_page(&path, page).await.and_then(|raw| {
                                let img = decode_color_image(&raw).ok_or_else(|| "Unable to decode page".to_string())?;
                                Ok((img, raw))
                            });
                            let _ = tx.send(Msg::ComicPageLoaded(path, page, res));
                        });
                    }
                    ComicAction::DetectPanels { page, raw } => {
                        let b = self.backend.clone();
                        let tx = self.tx.clone();
                        self.spawn(Some(ctx), async move {
                            let res = b.detect_comic_panels(raw).await;
                            let _ = tx.send(Msg::ComicPanelsLoaded(path, page, res));
                        });
                    }
                    ComicAction::ToggleToc => self.show_toc = !self.show_toc,
                    ComicAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Pdf(v) => {
                let path = v.path.clone();
                match v.show(ui, palette, zen_zoom) {
                    PdfAction::None => {}
                    PdfAction::RequestPage { page, dpi } => {
                        let b = self.backend.clone();
                        let tx = self.tx.clone();
                        self.spawn(Some(ctx), async move {
                            let res = b.pdf_page(&path, page, dpi).await.and_then(|raw| {
                                let img = decode_color_image(&raw)
                                    .ok_or_else(|| "Unable to decode PDF page".to_string())?;
                                Ok((img, raw))
                            });
                            let _ = tx.send(Msg::PdfPageLoaded(path, page, res));
                        });
                    }
                    PdfAction::DetectPanels { page, raw } => {
                        let b = self.backend.clone();
                        let tx = self.tx.clone();
                        self.spawn(Some(ctx), async move {
                            let res = b.detect_comic_panels(raw).await;
                            let _ = tx.send(Msg::PdfPanelsLoaded(path, page, res));
                        });
                    }
                    PdfAction::ToggleToc => self.show_toc = !self.show_toc,
                    PdfAction::BackToArchive => {
                        self.back_to_archive();
                    }
                    PdfAction::Sibling(delta) => self.step_sibling_pdf(delta, ctx),
                    PdfAction::OpenExternal => {
                        // For a PDF inside an archive, open the archive rather than the temp copy
                        let path = v.origin.as_ref().map(|o| o.viewer.path.clone()).unwrap_or(path);
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Epub(v) => {
                let path = v.path.clone();
                match v.show(ui, palette) {
                    EpubAction::None => {}
                    EpubAction::ToggleToc => self.show_toc = !self.show_toc,
                    EpubAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Text(v) => {
                let path = v.path.clone();
                match v.show(ui, palette) {
                    TextAction::None => {}
                    TextAction::ToggleToc => self.show_toc = !self.show_toc,
                    TextAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Archive(v) => {
                let path = v.path.clone();
                let act = v.show(ui, palette, &self.thumbs, &mut self.settings.card_size, zen_zoom);
                self.dispatch_archive_action(path, act, ctx);
            }
            Viewer::Media(v) => {
                let path = v.path.clone();
                match v.show(ui, palette, zen_zoom) {
                    MediaAction::None => {}
                    MediaAction::ToggleToc => self.show_toc = !self.show_toc,
                    MediaAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Model3d(v) => {
                let path = v.path.clone();
                match v.show(ui, palette) {
                    ModelAction::None => {}
                    ModelAction::OpenExternal => {
                        let b = self.backend.clone();
                        self.spawn(Some(ctx), async move {
                            let _ = b.open_external(&path).await;
                        });
                    }
                }
            }
            Viewer::Unsupported(entry) => {
                let path = entry.rel_path.clone();
                let name = entry.name.clone();
                let kind_label = entry.kind.label();
                let mut open_ext = false;
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.heading(&name);
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(format!("No built-in preview for {} files.", kind_label))
                                .color(palette.text_muted),
                        );
                        ui.add_space(10.0);
                        if ui.button("Open with Default Application").clicked() {
                            open_ext = true;
                        }
                    });
                });
                if open_ext {
                    let b = self.backend.clone();
                    self.spawn(Some(ctx), async move {
                        let _ = b.open_external(&path).await;
                    });
                }
            }
        }
    }

    /// The file alone, full screen on the other monitor. Keys work in either window.
    fn show_second_screen(&mut self, ctx: &Context, position: egui::Pos2, palette: &Palette, visible_entries: &[FileEntry]) {
        if matches!(self.viewer, Viewer::Library) {
            self.second_screen = None;
            return;
        }
        let builder = egui::ViewportBuilder::default()
            .with_title("File Browser - full screen")
            .with_position(position)
            .with_inner_size([800.0, 600.0]);
        ctx.show_viewport_immediate(egui::ViewportId::from_hash_of("second_screen"), builder, |ctx, _class| {
            // Go full screen only once the window exists on the right monitor
            let opened = egui::Id::new("second_screen_opened");
            let pass = ctx.cumulative_pass_nr();
            let last: Option<u64> = ctx.data(|d| d.get_temp(opened));
            if last.is_none_or(|last| pass > last + 2) {
                ctx.send_viewport_cmd(ViewportCommand::Fullscreen(true));
            }
            ctx.data_mut(|d| d.insert_temp(opened, pass));
            self.handle_shortcuts(ctx);
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE.fill(egui::Color32::BLACK))
                .show(ctx, |ui| self.show_viewer(ui, ctx, palette, true, visible_entries));
            if ctx.input(|i| i.viewport().close_requested()) {
                self.second_screen = None;
            }
        });
    }

    fn show_file_op_dialog(&mut self, ctx: &Context) {
        let Some(mut op) = self.dialog.take() else {
            return;
        };
        let mut keep = true;
        let mut submit = false;

        match &mut op {
            FileDialogOp::Rename { entry, new_name } => {
                egui::Window::new("Rename")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label(format!("Rename \"{}\" to:", entry.name));
                        let resp = ui.text_edit_singleline(new_name);
                        if ui.memory(|m| m.focused().is_none()) {
                            resp.request_focus();
                        }
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            submit = true;
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Rename").clicked() {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
            }
            FileDialogOp::Move { entry, target_dir } => {
                egui::Window::new("Move")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        ui.label(format!("Move \"{}\" to folder (relative to root):", entry.name));
                        let resp = ui.text_edit_singleline(target_dir);
                        if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                            submit = true;
                        }
                        ui.horizontal(|ui| {
                            if ui.button("Move").clicked() {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
            }
            FileDialogOp::Delete { entry } => {
                egui::Window::new("Confirm Delete")
                    .collapsible(false)
                    .resizable(false)
                    .show(ctx, |ui| {
                        let what = if entry.is_dir { "folder and everything in it: " } else { "" };
                        ui.label(format!("Permanently delete {}\"{}\"?", what, entry.name));
                        ui.horizontal(|ui| {
                            if ui
                                .button(RichText::new("Delete").color(self.theme.palette().danger))
                                .clicked()
                            {
                                submit = true;
                            }
                            if ui.button("Cancel").clicked() {
                                keep = false;
                            }
                        });
                    });
            }
        }

        if submit {
            let (FileDialogOp::Rename { entry, .. }
            | FileDialogOp::Move { entry, .. }
            | FileDialogOp::Delete { entry }) = &op;
            self.release_file(&entry.rel_path);
            let b = self.backend.clone();
            let tx = self.tx.clone();
            match op {
                FileDialogOp::Rename { entry, new_name } => {
                    let old = entry.rel_path.clone();
                    self.spawn(Some(ctx), async move {
                        let res = b
                            .rename_file(&old, new_name.trim())
                            .await
                            .map(|p| format!("Renamed to {}", p));
                        let _ = tx.send(Msg::FileOpDone(res));
                    });
                }
                FileDialogOp::Move { entry, target_dir } => {
                    let src = entry.rel_path.clone();
                    self.spawn(Some(ctx), async move {
                        let res = b
                            .move_file(&src, target_dir.trim())
                            .await
                            .map(|p| format!("Moved to {}", p));
                        let _ = tx.send(Msg::FileOpDone(res));
                    });
                }
                FileDialogOp::Delete { entry } => {
                    let path = entry.rel_path.clone();
                    self.spawn(Some(ctx), async move {
                        let res = b
                            .delete_file(&path)
                            .await
                            .map(|()| format!("Deleted {}", path));
                        let _ = tx.send(Msg::FileOpDone(res));
                    });
                }
            }
        } else if keep {
            self.dialog = Some(op);
        }
    }
}

impl eframe::App for FileBrowserApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        if !self.theme_applied {
            self.theme.apply(ctx);
            self.theme_applied = true;
        }

        if !self.update_started {
            self.check_for_update(ctx);
        }
        self.drain_messages(ctx);
        self.thumbs.poll(ctx);
        self.handle_shortcuts(ctx);

        let palette = self.theme.palette();
        let visible_entries = self.sidebar.filtered_sorted(&self.entries);
        let root_dir = self.backend.base_dir();

        // Top navigation bar (hidden in Z zen fullscreen mode)
        if !self.zen_zoom {
            egui::TopBottomPanel::top("top_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("File Browser").strong().size(15.0).color(palette.accent));
                    ui.separator();
                    if ui.button("Open Folder...").on_hover_text("Switch root folder (Ctrl+O)").clicked() {
                        self.open_folder_dialog(ctx);
                    }
                    if ui
                        .selectable_label(matches!(self.viewer, Viewer::Library), "Library")
                        .clicked()
                    {
                        self.viewer = Viewer::Library;
                    }
                    if let Some(sel) = &self.selected_file {
                        ui.separator();
                        ui.label(RichText::new(&sel.name).color(palette.text_primary));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("?").on_hover_text("Keys for this page (?)").clicked() {
                            self.show_help = !self.show_help;
                        }
                        if ui.button("⚙ Settings").clicked() {
                            self.settings.open = true;
                            let b = self.backend.clone();
                            let tx = self.tx.clone();
                            self.spawn(Some(ctx), async move {
                                let _ = tx.send(Msg::CacheStatsLoaded(b.cache_stats().await));
                            });
                        }
                        let theme_lbl = match self.theme {
                            ThemeMode::Dark => "☀ Light",
                            ThemeMode::Light => "☾ Dark",
                        };
                        if ui.button(theme_lbl).clicked() {
                            self.theme = match self.theme {
                                ThemeMode::Dark => ThemeMode::Light,
                                ThemeMode::Light => ThemeMode::Dark,
                            };
                            self.theme.apply(ctx);
                        }
                        ui.separator();
                        if ui.selectable_label(self.show_right, "R").on_hover_text("Toggle Inspector (R)").clicked() {
                            self.show_right = !self.show_right;
                        }
                        if ui.selectable_label(self.show_toc, "T").on_hover_text("Toggle Table of Contents (T)").clicked() {
                            self.show_toc = !self.show_toc;
                        }
                        if ui.selectable_label(self.show_left, "L").on_hover_text("Toggle Explorer (L)").clicked() {
                            self.show_left = !self.show_left;
                        }
                    });
                });
            });
        }

        // Bottom status bar (hidden in Z zen fullscreen mode)
        if !self.zen_zoom {
            egui::TopBottomPanel::bottom("status_bar").show(ctx, |ui| {
                ui.horizontal(|ui| {
                    if self.loading_dir {
                        ui.spinner();
                    }
                    ui.label(RichText::new(&self.status_msg).small().color(palette.text_muted));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            RichText::new("Z Full-Screen • PgDn/PgUp Next/Prev • , / . / P Panels • T TOC")
                                .small()
                                .color(palette.text_muted),
                        );
                        if let Some(tag) = self.updated_to.clone() {
                            if ui.button(format!("Restart to use {}", tag)).clicked() {
                                self.restart(ctx);
                            }
                        }
                    });
                });
            });
        }

        // Left Explorer panel
        if self.show_left {
            egui::SidePanel::left("explorer_panel")
                .default_width(275.0)
                .min_width(210.0)
                .max_width(480.0)
                .show(ctx, |ui| {
                    let act = show_sidebar(
                        ui,
                        &palette,
                        &mut self.sidebar,
                        &self.current_dir,
                        &visible_entries,
                        self.selected_file.as_ref().map(|f| f.rel_path.as_str()),
                        &self.annotations,
                    );
                    match act {
                        SidebarAction::None => {}
                        SidebarAction::NavigateDir(dir) => {
                            self.viewer = Viewer::Library;
                            self.selected_file = None;
                            self.navigate_dir(dir, Some(ctx));
                        }
                        SidebarAction::NavigateParent => self.navigate_parent(ctx),
                        SidebarAction::SelectFile(entry) => self.open_file(entry, ctx),
                        SidebarAction::OpenExternal(path) => {
                            let b = self.backend.clone();
                            self.spawn(Some(ctx), async move {
                                let _ = b.open_external(&path).await;
                            });
                        }
                        SidebarAction::RunRecursiveSearch(q) => {
                            self.sidebar.searching = true;
                            let b = self.backend.clone();
                            let dir = self.current_dir.clone();
                            let tx = self.tx.clone();
                            self.spawn(Some(ctx), async move {
                                let _ = tx.send(Msg::SearchDone(b.search(&q, &dir).await));
                            });
                        }
                        SidebarAction::ClearSearch => {
                            self.sidebar.recursive_results = None;
                        }
                        SidebarAction::OpenSearchHit(hit) => {
                            if hit.is_dir {
                                self.navigate_dir(hit.rel_path, Some(ctx));
                            } else {
                                self.pending_open_path = Some(hit.rel_path.clone());
                                self.navigate_dir(hit.dir, Some(ctx));
                            }
                        }
                        SidebarAction::LoadBookmarks => {
                            let b = self.backend.clone();
                            let tx = self.tx.clone();
                            self.spawn(Some(ctx), async move {
                                let _ = tx.send(Msg::BookmarksLoaded(b.search_annotations("").await));
                            });
                        }
                        SidebarAction::OpenBookmarkPath(fp) => {
                            let (dir, _) = fp.rsplit_once('/').unwrap_or(("", &fp));
                            self.pending_open_path = Some(fp.clone());
                            self.navigate_dir(dir.to_string(), Some(ctx));
                        }
                        SidebarAction::StartRename(entry) => self.start_rename(entry),
                        SidebarAction::StartMove(entry) => self.start_move(entry),
                        SidebarAction::RequestDelete(entry) => {
                            self.dialog = Some(FileDialogOp::Delete { entry });
                        }
                        SidebarAction::OpenLibraryView => {
                            self.viewer = Viewer::Library;
                        }
                        SidebarAction::Refresh => {
                            let d = self.current_dir.clone();
                            self.dir_cache.remove(&d);
                            self.thumbs.clear();
                            self.navigate_dir_opts(d, Some(ctx), true);
                        }
                    }
                });
        }

        // Right Inspector panel
        if self.show_right {
            egui::SidePanel::right("inspector_panel")
                .default_width(275.0)
                .min_width(210.0)
                .max_width(460.0)
                .show(ctx, |ui| {
                    let act = show_inspector(
                        ui,
                        &palette,
                        &mut self.inspector,
                        &root_dir,
                        &self.current_dir,
                        self.selected_file.as_ref(),
                        &self.logs,
                    );
                    match act {
                        InspectorAction::None => {}
                        InspectorAction::SaveAnnotation {
                            path,
                            comment,
                            stars,
                            color,
                        } => {
                            let b = self.backend.clone();
                            let tx = self.tx.clone();
                            self.spawn(Some(ctx), async move {
                                let res = b
                                    .save_annotation(&path, &comment, stars, color.as_deref())
                                    .await;
                                let _ = tx.send(Msg::AnnotationSaved(path, res));
                            });
                        }
                        InspectorAction::DeleteAnnotation(path) => {
                            let b = self.backend.clone();
                            let tx = self.tx.clone();
                            self.spawn(Some(ctx), async move {
                                let res = b.delete_annotation(&path).await;
                                let _ = tx.send(Msg::AnnotationDeleted(path, res));
                            });
                        }
                        InspectorAction::GenerateSummary(path) => {
                            let b = self.backend.clone();
                            let tx = self.tx.clone();
                            let text_override = match &self.viewer {
                                Viewer::Text(v) if v.path == path && !v.raw_text.is_empty() => {
                                    Some(v.raw_text.clone())
                                }
                                _ => None,
                            };
                            self.spawn(Some(ctx), async move {
                                let res = b.summarize_file(&path, text_override.as_deref()).await;
                                let _ = tx.send(Msg::SummaryLoaded(path, res));
                            });
                        }
                        InspectorAction::OpenExternal(path) => {
                            let b = self.backend.clone();
                            self.spawn(Some(ctx), async move {
                                let _ = b.open_external(&path).await;
                            });
                        }
                        InspectorAction::ClearLogs => self.logs.clear(),
                    }
                });
        }

        // Toggleable TOC panel (next to viewer)
        if self.show_toc {
            let (toc_title, toc_items) = self.build_toc();
            let mut picked = None;
            egui::SidePanel::left("toc_panel")
                .default_width(220.0)
                .min_width(160.0)
                .max_width(360.0)
                .show(ctx, |ui| {
                    picked = show_toc_panel(ui, &palette, toc_title, &toc_items);
                });
            if let Some(target) = picked {
                match target {
                    TocTarget::ComicPage(p) => {
                        if let Viewer::Comic(v) = &mut self.viewer {
                            v.go_to_page(p);
                        }
                    }
                    TocTarget::PdfPage(p) => {
                        if let Viewer::Pdf(v) = &mut self.viewer {
                            v.go_to_page(p);
                        }
                    }
                    TocTarget::EpubChapter(i) => {
                        if let Viewer::Epub(v) = &mut self.viewer {
                            v.chapter_idx = i;
                            v.show_cover = false;
                        }
                    }
                    TocTarget::TextLine(line) => {
                        if let Viewer::Text(v) = &mut self.viewer {
                            v.scroll_to_line = Some(line);
                        }
                    }
                    TocTarget::VideoTime(secs) => {
                        if let Viewer::Media(v) = &mut self.viewer {
                            v.seek_to(secs, ctx);
                        }
                    }
                }
            }
        }

        // Central content viewer / library grid
        let central_frame = if self.zen_zoom {
            egui::Frame::NONE.fill(palette.bg_base)
        } else {
            egui::Frame::central_panel(&ctx.style())
        };
        let zen_zoom = self.zen_zoom;
        let show_grid = self.second_screen.is_some();
        egui::CentralPanel::default().frame(central_frame).show(ctx, |ui| {
            if show_grid {
                self.show_library(ui, ctx, &palette, &visible_entries);
            } else {
                self.show_viewer(ui, ctx, &palette, zen_zoom, &visible_entries);
            }
        });
        if let Some(position) = self.second_screen {
            self.show_second_screen(ctx, position, &palette, &visible_entries);
        }

        // Settings modal & file op dialogs
        if self.show_help {
            use crate::panels::help::*;
            let (title, rows) = match &self.viewer {
                Viewer::Library => ("Folder", LIBRARY),
                Viewer::Comic(_) => ("Comic", COMIC),
                Viewer::Pdf(_) => ("PDF", PDF),
                Viewer::Epub(_) => ("E-book", EPUB),
                Viewer::Archive(_) => ("Archive", ARCHIVE),
                Viewer::Image(_) => ("Image", IMAGE),
                Viewer::Media(_) => ("Video / audio", MEDIA),
                Viewer::Text(_) => ("Text", OTHER),
                Viewer::Model3d(_) => ("3D model (drag to rotate, wheel to zoom)", OTHER),
                Viewer::Unsupported(_) => ("File", OTHER),
            };
            show_help(ctx, &mut self.show_help, title, rows);
        }
        match show_settings_modal(ctx, &palette, self.theme, &mut self.settings, &root_dir) {
            SettingsAction::None => {}
            SettingsAction::PickRootFolder => self.open_folder_dialog(ctx),
            SettingsAction::ApplyRootPath(p) => self.switch_root(p, ctx),
            SettingsAction::ToggleTheme(t) => {
                self.theme = t;
                self.theme.apply(ctx);
            }
            SettingsAction::RefreshCache => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                self.spawn(Some(ctx), async move {
                    let _ = tx.send(Msg::CacheStatsLoaded(b.cache_stats().await));
                });
            }
            SettingsAction::ClearCache => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                self.spawn(Some(ctx), async move {
                    let _ = tx.send(Msg::CacheCleared(b.clear_cache().await));
                });
            }
            SettingsAction::LoadReadme => {
                let b = self.backend.clone();
                let tx = self.tx.clone();
                self.spawn(Some(ctx), async move {
                    let _ = tx.send(Msg::ReadmeLoaded(b.readme().await));
                });
            }
        }

        self.show_file_op_dialog(ctx);
    }
}

/// Where to open the full screen window when there is a monitor other than the main window's.
fn second_screen_position(ctx: &Context) -> Option<egui::Pos2> {
    let ppp = ctx.pixels_per_point();
    let center = ctx.input(|i| i.viewport().outer_rect)?.center();
    let areas = crate::monitors::all();
    let area = crate::monitors::other_than(&areas, ((center.x * ppp) as i32, (center.y * ppp) as i32))?;
    let x = area[0] + (area[2] - area[0]) / 4;
    let y = area[1] + (area[3] - area[1]) / 4;
    Some(egui::pos2(x as f32 / ppp, y as f32 / ppp))
}
