//! Two-level async thumbnail cache (TINY -> SHARP) backed by `fbcore::thumbs`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Arc};

use egui::{ColorImage, Context, TextureHandle, TextureOptions};

use crate::backend::Backend;
use crate::types::{join_rel, FileEntry};

const MAX_TEXTURES: usize = 350;

struct DecodedThumb {
    generation: u64,
    rel_path: String,
    sharp: bool,
    image: ColorImage,
}

pub struct ThumbCache {
    textures: HashMap<String, (TextureHandle, bool)>,
    order: VecDeque<String>,
    pending: HashSet<String>,
    generation: Arc<AtomicU64>,
    tx: mpsc::Sender<DecodedThumb>,
    rx: mpsc::Receiver<DecodedThumb>,
}

impl Default for ThumbCache {
    fn default() -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            textures: HashMap::new(),
            order: VecDeque::new(),
            pending: HashSet::new(),
            generation: Arc::new(AtomicU64::new(1)),
            tx,
            rx,
        }
    }
}

impl ThumbCache {
    pub fn get(&self, rel_path: &str) -> Option<&TextureHandle> {
        self.textures.get(rel_path).map(|(h, _)| h)
    }

    /// Start a two-pass (TINY then SHARP) streaming fetch for all thumbnailable entries in `dir`.
    pub fn request_folder(&mut self, backend: &Backend, ctx: &Context, dir: &str, entries: &[FileEntry]) {
        let gen = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.pending.clear();

        let names: Vec<String> = entries
            .iter()
            .filter(|e| !e.is_dir && e.kind.has_thumbnail())
            .filter(|e| !matches!(self.textures.get(&e.rel_path), Some((_, true))))
            .map(|e| e.name.clone())
            .collect();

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
            // Pass 1: tiny 96px previews so the grid populates immediately
            let names_sharp = names.clone();
            backend
                .stream_folder_thumbnails(&dir, names, fbcore::thumbs::TINY, |name, raw| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Some(img) = decode_color_image(&raw) {
                        let _ = tx.send(DecodedThumb {
                            generation: gen,
                            rel_path: join_rel(&dir, &name),
                            sharp: false,
                            image: img,
                        });
                        ctx.request_repaint();
                    }
                })
                .await;

            if gen_ref.load(Ordering::SeqCst) != gen {
                return;
            }

            // Pass 2: sharp 400px thumbnails
            backend
                .stream_folder_thumbnails(&dir, names_sharp, fbcore::thumbs::SHARP, |name, raw| {
                    if gen_ref.load(Ordering::SeqCst) != gen {
                        return;
                    }
                    if let Some(img) = decode_color_image(&raw) {
                        let _ = tx.send(DecodedThumb {
                            generation: gen,
                            rel_path: join_rel(&dir, &name),
                            sharp: true,
                            image: img,
                        });
                        ctx.request_repaint();
                    }
                })
                .await;
        });
    }

    /// Drain newly decoded thumbnails into GPU textures.
    pub fn poll(&mut self, ctx: &Context) {
        let cur_gen = self.generation.load(Ordering::SeqCst);
        let mut uploaded = 0usize;
        while uploaded < 24 {
            let Ok(item) = self.rx.try_recv() else {
                break;
            };
            if item.generation != cur_gen {
                continue;
            }
            if !item.sharp && matches!(self.textures.get(&item.rel_path), Some((_, true))) {
                continue;
            }
            let tex = ctx.load_texture(
                format!("thumb:{}", item.rel_path),
                item.image,
                TextureOptions::LINEAR,
            );
            let existed = self.textures.contains_key(&item.rel_path);
            self.textures.insert(item.rel_path.clone(), (tex, item.sharp));
            if !existed {
                self.order.push_back(item.rel_path.clone());
            }
            if item.sharp {
                self.pending.remove(&item.rel_path);
            }
            uploaded += 1;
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
        self.order.clear();
        self.pending.clear();
    }
}

/// Decode JPEG/PNG/WebP/GIF/BMP bytes into an `egui::ColorImage`.
pub fn decode_color_image(bytes: &[u8]) -> Option<ColorImage> {
    let img = image::load_from_memory(bytes).ok()?;
    let rgba = img.to_rgba8();
    let size = [rgba.width() as usize, rgba.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, rgba.as_raw()))
}
