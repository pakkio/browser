//! Two-level async thumbnail cache (TINY -> SHARP) backed by `fbcore::thumbs` for both
//! filesystem folders (`/api/thumbnails`) and archive levels (`/api/archive-thumbnails`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use tokio::sync::Semaphore;

use crate::backend::Backend;
use crate::types::{join_rel, ArchiveItem, FileEntry, FileKind};
use crate::viewers::model3d::{parse_obj, parse_stl, render_thumbnail};

const MAX_TEXTURES: usize = 2000;
const UPLOAD_PER_FRAME: usize = 64;

enum ThumbMsg {
    Ready {
        generation: u64,
        key: String,
        sharp: bool,
        image: ColorImage,
    },
    Failed {
        generation: u64,
        key: String,
        corrupted_reason: Option<String>,
    },
    PassFinished {
        generation: u64,
    },
}

pub struct ThumbCache {
    textures: HashMap<String, (TextureHandle, bool)>,
    corrupted: HashMap<String, String>,
    failed: HashSet<String>,
    order: VecDeque<String>,
    pending: HashSet<String>,
    progress_total: usize,
    progress_done: usize,
    generation: Arc<AtomicU64>,
    tx: mpsc::Sender<ThumbMsg>,
    rx: mpsc::Receiver<ThumbMsg>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            textures: HashMap::new(),
            corrupted: HashMap::new(),
            failed: HashSet::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            progress_total: 0,
            progress_done: 0,
            generation: Arc::new(AtomicU64::new(1)),
            tx,
            rx,
        }
    }
}

pub fn archive_thumb_key(archive_rel: &str, entry_rel: &str) -> String {
    format!("arc::{}::{}", archive_rel, entry_rel)
}

impl ThumbCache {
    pub fn get(&self, key: &str) -> Option<&TextureHandle> {
        self.textures.get(key).map(|(h, _)| h)
    }

    pub fn corrupted_reason(&self, key: &str) -> Option<&str> {
        self.corrupted.get(key).map(String::as_str)
    }

    /// `(loaded, total)` for the active thumbnail batch; `None` when idle/complete.
    pub fn progress(&self) -> Option<(usize, usize)> {
        if self.progress_total > 0 && self.progress_done < self.progress_total {
            Some((self.progress_done, self.progress_total))
        } else {
            None
        }
    }

    /// Start a two-pass (TINY then SHARP) streaming fetch for all thumbnailable entries in `dir`.
    pub fn request_folder(&mut self, backend: &Backend, ctx: &Context, dir: &str, entries: &[FileEntry]) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.pending.clear();

        let names: Vec<String> = entries
            .iter()
            .filter(|e| !e.is_dir && (e.kind.has_thumbnail() || e.name.to_ascii_lowercase().ends_with(".docx")))
            .filter(|e| !matches!(self.textures.get(&e.rel_path), Some((_, true))))
            .filter(|e| !self.failed.contains(&e.rel_path))
            .map(|e| e.name.clone())
            .collect();

        self.progress_total = names.len();
        self.progress_done = 0;
        self.request_models(backend, ctx, entries, gen);
        if names.is_empty() {
            return;
        }
        for n in &names {
            self.pending.insert(join_rel(dir, n));
        }

        let backend = backend.clone();
        let dir = dir.to_string();
        let tx = self.tx.clone();
        let gen_ref = self.generation.clone();
        let ctx = ctx.clone();

        backend.rt.clone().spawn(async move {
            let decode_slots = Arc::new(Semaphore::new(8));
            let mut ok_names: Vec<String> = Vec::new();
            let mut handles = Vec::new();

            backend
                .stream_folder_thumbnails(&dir, names, fbcore::thumbs::TINY, || gen_ref.load(Ordering::SeqCst) == gen, |name, res| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    let key = join_rel(&dir, &name);
                    match res {
                        Ok(raw) => {
                            ok_names.push(name);
                            let slots = decode_slots.clone();
                            let tx = tx.clone();
                            let gen_ref = gen_ref.clone();
                            let ctx = ctx.clone();
                            handles.push(tokio::spawn(async move {
                                let Ok(_permit) = slots.acquire_owned().await else {
                                    return;
                                };
                                if gen_ref.load(Ordering::SeqCst) != gen {
                                    return;
                                }
                                let decoded = tokio::task::spawn_blocking(move || decode_color_image(&raw))
                                    .await
                                    .ok()
                                    .flatten();
                                match decoded {
                                    Some(image) => {
                                        let _ = tx.send(ThumbMsg::Ready {
                                            generation: gen,
                                            key,
                                            sharp: false,
                                            image,
                                        });
                                    }
                                    None => {
                                        let _ = tx.send(ThumbMsg::Failed {
                                            generation: gen,
                                            key,
                                            corrupted_reason: None,
                                        });
                                    }
                                }
                                ctx.request_repaint();
                            }));
                        }
                        Err((reason, corrupted)) => {
                            let _ = tx.send(ThumbMsg::Failed {
                                generation: gen,
                                key,
                                corrupted_reason: corrupted.then_some(reason),
                            });
                            ctx.request_repaint();
                        }
                    }
                })
                .await;

            for h in handles {
                let _ = h.await;
            }
            let _ = tx.send(ThumbMsg::PassFinished { generation: gen });
            ctx.request_repaint();

            if gen_ref.load(Ordering::SeqCst) != gen || ok_names.is_empty() {
                return;
            }

            let mut sharp_handles = Vec::new();
            backend
                .stream_folder_thumbnails(&dir, ok_names, fbcore::thumbs::SHARP, || gen_ref.load(Ordering::SeqCst) == gen, |name, res| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Ok(raw) = res {
                        let key = join_rel(&dir, &name);
                        let slots = decode_slots.clone();
                        let tx = tx.clone();
                        let gen_ref = gen_ref.clone();
                        let ctx = ctx.clone();
                        sharp_handles.push(tokio::spawn(async move {
                            let Ok(_permit) = slots.acquire_owned().await else {
                                return;
                            };
                            if gen_ref.load(Ordering::SeqCst) != gen {
                                return;
                            }
                            if let Ok(Some(image)) =
                                tokio::task::spawn_blocking(move || decode_color_image(&raw)).await
                            {
                                let _ = tx.send(ThumbMsg::Ready {
                                    generation: gen,
                                    key,
                                    sharp: true,
                                    image,
                                });
                                ctx.request_repaint();
                            }
                        }));
                    }
                })
                .await;
            for h in sharp_handles {
                let _ = h.await;
            }
        });
    }

    /// STL / OBJ previews are drawn here: fbcore has no mesh renderer.
    fn request_models(&mut self, backend: &Backend, ctx: &Context, entries: &[FileEntry], gen: u64) {
        const MAX_BYTES: u64 = 50 * 1024 * 1024;
        let models: Vec<(String, bool)> = entries
            .iter()
            .filter(|e| !e.is_dir && e.kind == FileKind::Model3d && !self.textures.contains_key(&e.rel_path))
            .filter_map(|e| {
                let name = e.name.to_ascii_lowercase();
                let stl = name.ends_with(".stl");
                (stl || name.ends_with(".obj")).then(|| (e.rel_path.clone(), stl))
            })
            .collect();
        if models.is_empty() {
            return;
        }
        let backend = backend.clone();
        let tx = self.tx.clone();
        let gen_ref = self.generation.clone();
        let ctx = ctx.clone();
        backend.rt.clone().spawn_blocking(move || {
            for (key, stl) in models {
                if gen_ref.load(Ordering::SeqCst) != gen {
                    return;
                }
                let full = backend.full_path(&key);
                if std::fs::metadata(&full).map_or(true, |m| m.len() > MAX_BYTES) {
                    continue;
                }
                let Ok(bytes) = std::fs::read(&full) else {
                    continue;
                };
                let parsed = if stl { parse_stl(&bytes) } else { parse_obj(&bytes) };
                if let Ok(mesh) = parsed {
                    let _ = tx.send(ThumbMsg::Ready {
                        generation: gen,
                        key,
                        sharp: true,
                        image: render_thumbnail(mesh, 320),
                    });
                    ctx.request_repaint();
                }
            }
        });
    }

    /// Start a two-pass (TINY then SHARP) streaming fetch for images & PDFs inside a ZIP/RAR archive.
    pub fn request_archive_level(
        &mut self,
        backend: &Backend,
        ctx: &Context,
        archive_rel: &str,
        sub_path: &str,
        items: &[ArchiveItem],
    ) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.pending.clear();

        let names: Vec<String> = items
            .iter()
            .filter(|i| !i.is_dir && matches!(i.kind, FileKind::Image | FileKind::Pdf))
            .filter(|i| {
                let entry_rel = join_rel(sub_path, &i.name);
                let key = archive_thumb_key(archive_rel, &entry_rel);
                !matches!(self.textures.get(&key), Some((_, true))) && !self.failed.contains(&key)
            })
            .map(|i| i.name.clone())
            .collect();

        self.progress_total = names.len();
        self.progress_done = 0;
        if names.is_empty() {
            return;
        }
        for n in &names {
            let entry_rel = join_rel(sub_path, n);
            self.pending.insert(archive_thumb_key(archive_rel, &entry_rel));
        }

        let backend = backend.clone();
        let archive = archive_rel.to_string();
        let sub = sub_path.to_string();
        let tx = self.tx.clone();
        let gen_ref = self.generation.clone();
        let ctx = ctx.clone();

        backend.rt.clone().spawn(async move {
            let decode_slots = Arc::new(Semaphore::new(8));
            let mut ok_names: Vec<String> = Vec::new();
            let mut handles = Vec::new();

            backend
                .stream_archive_thumbnails(&archive, &sub, names, fbcore::thumbs::TINY, || gen_ref.load(Ordering::SeqCst) == gen, |name, res| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    let key = archive_thumb_key(&archive, &join_rel(&sub, &name));
                    match res {
                        Ok(raw) => {
                            ok_names.push(name);
                            let slots = decode_slots.clone();
                            let tx = tx.clone();
                            let gen_ref = gen_ref.clone();
                            let ctx = ctx.clone();
                            handles.push(tokio::spawn(async move {
                                let Ok(_permit) = slots.acquire_owned().await else {
                                    return;
                                };
                                if gen_ref.load(Ordering::SeqCst) != gen {
                                    return;
                                }
                                let decoded = tokio::task::spawn_blocking(move || decode_color_image(&raw))
                                    .await
                                    .ok()
                                    .flatten();
                                match decoded {
                                    Some(image) => {
                                        let _ = tx.send(ThumbMsg::Ready {
                                            generation: gen,
                                            key,
                                            sharp: false,
                                            image,
                                        });
                                    }
                                    None => {
                                        let _ = tx.send(ThumbMsg::Failed {
                                            generation: gen,
                                            key,
                                            corrupted_reason: None,
                                        });
                                    }
                                }
                                ctx.request_repaint();
                            }));
                        }
                        Err((reason, corrupted)) => {
                            let _ = tx.send(ThumbMsg::Failed {
                                generation: gen,
                                key,
                                corrupted_reason: corrupted.then_some(reason),
                            });
                            ctx.request_repaint();
                        }
                    }
                })
                .await;

            for h in handles {
                let _ = h.await;
            }
            let _ = tx.send(ThumbMsg::PassFinished { generation: gen });
            ctx.request_repaint();

            if gen_ref.load(Ordering::SeqCst) != gen || ok_names.is_empty() {
                return;
            }

            let mut sharp_handles = Vec::new();
            backend
                .stream_archive_thumbnails(&archive, &sub, ok_names, fbcore::thumbs::SHARP, || gen_ref.load(Ordering::SeqCst) == gen, |name, res| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Ok(raw) = res {
                        let key = archive_thumb_key(&archive, &join_rel(&sub, &name));
                        let slots = decode_slots.clone();
                        let tx = tx.clone();
                        let gen_ref = gen_ref.clone();
                        let ctx = ctx.clone();
                        sharp_handles.push(tokio::spawn(async move {
                            let Ok(_permit) = slots.acquire_owned().await else {
                                return;
                            };
                            if gen_ref.load(Ordering::SeqCst) != gen {
                                return;
                            }
                            if let Ok(Some(image)) =
                                tokio::task::spawn_blocking(move || decode_color_image(&raw)).await
                            {
                                let _ = tx.send(ThumbMsg::Ready {
                                    generation: gen,
                                    key,
                                    sharp: true,
                                    image,
                                });
                                ctx.request_repaint();
                            }
                        }));
                    }
                })
                .await;
            for h in sharp_handles {
                let _ = h.await;
            }
        });
    }

    /// Drain newly decoded thumbnails into GPU textures. Schedules another repaint if more
    /// decoded thumbnails remain queued so large disk-cached folders never stall.
    pub fn poll(&mut self, ctx: &Context) {
        let cur_gen = self.generation.load(Ordering::SeqCst);
        let mut uploaded = 0usize;
        while uploaded < UPLOAD_PER_FRAME {
            let Ok(msg) = self.rx.try_recv() else {
                break;
            };
            match msg {
                ThumbMsg::Ready {
                    generation,
                    key,
                    sharp,
                    image,
                } => {
                    if generation != cur_gen {
                        continue;
                    }
                    if !sharp && matches!(self.textures.get(&key), Some((_, true))) {
                        continue;
                    }
                    let tex = ctx.load_texture(format!("thumb:{}", key), image, TextureOptions::LINEAR);
                    let existed = self.textures.contains_key(&key);
                    self.textures.insert(key.clone(), (tex, sharp));
                    self.corrupted.remove(&key);
                    self.failed.remove(&key);
                    if !existed {
                        self.order.push_back(key.clone());
                    }
                    if !sharp {
                        self.progress_done = (self.progress_done + 1).min(self.progress_total);
                    } else {
                        self.pending.remove(&key);
                    }
                    uploaded += 1;
                }
                ThumbMsg::Failed {
                    generation,
                    key,
                    corrupted_reason,
                } => {
                    if generation != cur_gen {
                        continue;
                    }
                    self.pending.remove(&key);
                    self.failed.insert(key.clone());
                    self.progress_done = (self.progress_done + 1).min(self.progress_total);
                    if let Some(reason) = corrupted_reason {
                        self.corrupted.insert(key, reason);
                    }
                }
                ThumbMsg::PassFinished { generation } => {
                    if generation == cur_gen {
                        self.progress_done = self.progress_total;
                    }
                }
            }
        }
        // Keep draining on the next frame if we hit the per-frame budget
        if uploaded >= UPLOAD_PER_FRAME {
            ctx.request_repaint();
        }
        while self.order.len() > MAX_TEXTURES {
            if let Some(old) = self.order.pop_front() {
                self.textures.remove(&old);
            }
        }
    }

    pub fn clear(&mut self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.textures.clear();
        self.corrupted.clear();
        self.failed.clear();
        self.order.clear();
        self.pending.clear();
        self.progress_total = 0;
        self.progress_done = 0;
    }
}

/// Decode JPEG/PNG/WebP/GIF/BMP/TIFF bytes into an `egui::ColorImage`.
pub fn decode_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
