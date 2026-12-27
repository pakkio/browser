//! Pure-Rust interactive 3D model viewer: renders STL (binary & ASCII) and OBJ meshes with
//! smooth orbit rotation, zoom, flat directional lighting, and wireframe toggle on `egui::Painter`,
//! plus Blender `.blend` embedded preview rendering via `fbcore::models`.

use egui::{Color32, ColorImage, Context, Pos2, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui};

use crate::theme::Palette;

#[derive(Clone, Copy, Debug)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    fn sub(self, o: Self) -> Self {
        Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
    }
    fn cross(self, o: Self) -> Self {
        Self::new(
            self.y * o.z - self.z * o.y,
            self.z * o.x - self.x * o.z,
            self.x * o.y - self.y * o.x,
        )
    }
    fn dot(self, o: Self) -> f32 {
        self.x * o.x + self.y * o.y + self.z * o.z
    }
    fn normalize(self) -> Self {
        let len = (self.x * self.x + self.y * self.y + self.z * self.z).sqrt().max(1e-6);
        Self::new(self.x / len, self.y / len, self.z / len)
    }
}

#[derive(Clone)]
pub struct Mesh3d {
    pub triangles: Vec<[Vec3; 3]>,
}

impl Mesh3d {
    /// Normalize mesh to fit centered within radius ~1.0.
    pub fn normalize_bounds(&mut self) {
        if self.triangles.is_empty() {
            return;
        }
        let mut min = Vec3::new(f32::INFINITY, f32::INFINITY, f32::INFINITY);
        let mut max = Vec3::new(f32::NEG_INFINITY, f32::NEG_INFINITY, f32::NEG_INFINITY);
        for tri in &self.triangles {
            for v in tri {
                min.x = min.x.min(v.x);
                min.y = min.y.min(v.y);
                min.z = min.z.min(v.z);
                max.x = max.x.max(v.x);
                max.y = max.y.max(v.y);
                max.z = max.z.max(v.z);
            }
        }
        let cx = (min.x + max.x) * 0.5;
        let cy = (min.y + max.y) * 0.5;
        let cz = (min.z + max.z) * 0.5;
        let span = (max.x - min.x).max(max.y - min.y).max(max.z - min.z).max(1e-5);
        let scale = 2.0 / span;
        for tri in &mut self.triangles {
            for v in tri {
                v.x = (v.x - cx) * scale;
                v.y = (v.y - cy) * scale;
                v.z = (v.z - cz) * scale;
            }
        }
    }
}

pub struct Model3dViewer {
    pub path: String,
    pub mesh: Option<Mesh3d>,
    pub blend_preview: Option<TextureHandle>,
    pub loading: bool,
    pub error: Option<String>,
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub wireframe: bool,
    pub solid: bool,
}

pub enum ModelAction {
    None,
    OpenExternal,
}

impl Model3dViewer {
    pub fn new(path: String) -> Self {
        Self {
            path,
            mesh: None,
            blend_preview: None,
            loading: true,
            error: None,
            yaw: 0.65,
            pitch: 0.45,
            zoom: 1.0,
            wireframe: false,
            solid: true,
        }
    }

    pub fn set_mesh(&mut self, mut mesh: Mesh3d) {
        mesh.normalize_bounds();
        self.mesh = Some(mesh);
        self.loading = false;
        self.error = None;
    }

    pub fn set_blend_preview(&mut self, ctx: &Context, img: ColorImage) {
        self.blend_preview = Some(ctx.load_texture(format!("blend:{}", self.path), img, TextureOptions::LINEAR));
        self.loading = false;
        self.error = None;
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> ModelAction {
        let mut action = ModelAction::None;

        ui.horizontal_wrapped(|ui| {
            if let Some(m) = &self.mesh {
                ui.label(
                    RichText::new(format!("{} triangles", m.triangles.len()))
                        .small()
                        .color(palette.text_muted),
                );
                ui.separator();
                ui.checkbox(&mut self.solid, "Shaded");
                ui.checkbox(&mut self.wireframe, "Wireframe");
                if ui.button("Reset Camera").clicked() {
                    self.yaw = 0.65;
                    self.pitch = 0.45;
                    self.zoom = 1.0;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Open Externally").clicked() {
                    action = ModelAction::OpenExternal;
                }
            });
        });
        ui.separator();

        if self.loading {
            ui.centered_and_justified(|ui| {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Loading 3D model...");
                });
            });
            return action;
        }
        if let Some(err) = &self.error {
            ui.centered_and_justified(|ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(err).color(palette.text_muted));
                    ui.add_space(8.0);
                    if ui.button("Open in Default 3D Application").clicked() {
                        action = ModelAction::OpenExternal;
                    }
                });
            });
            return action;
        }

        if let Some(tex) = &self.blend_preview {
            ui.centered_and_justified(|ui| {
                let avail = ui.available_size();
                let sz = tex.size_vec2();
                let scale = (avail.x / sz.x.max(1.0)).min(avail.y / sz.y.max(1.0)).min(4.0);
                ui.image((tex.id(), sz * scale));
            });
            return action;
        }

        let Some(mesh) = &self.mesh else {
            return action;
        };

        let avail = ui.available_size();
        let (rect, resp) = ui.allocate_exact_size(avail, Sense::click_and_drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, palette.bg_base);

        if resp.dragged() {
            let d = resp.drag_delta();
            self.yaw += d.x * 0.01;
            self.pitch = (self.pitch + d.y * 0.01).clamp(-1.5, 1.5);
        }
        if resp.hovered() {
            let dy = ui.input(|i| i.smooth_scroll_delta.y);
            if dy.abs() > 0.1 {
                self.zoom = (self.zoom * if dy > 0.0 { 1.08 } else { 0.92 }).clamp(0.2, 6.0);
            }
        }

        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        let transform = |v: Vec3| -> Vec3 {
            // Rotate Y (yaw), then X (pitch)
            let x1 = v.x * cy - v.z * sy;
            let z1 = v.x * sy + v.z * cy;
            let y2 = v.y * cp - z1 * sp;
            let z2 = v.y * sp + z1 * cp;
            Vec3::new(x1, y2, z2)
        };

        let fov = rect.width().min(rect.height()) * 0.42 * self.zoom;
        let center = rect.center();
        let cam_dist = 3.5f32;
        let light = Vec3::new(0.45, 0.75, 0.6).normalize();

        // Cap rendered triangles for interactive frame rate on massive meshes
        let max_tris = 20_000usize;
        let stride = (mesh.triangles.len() / max_tris).max(1);
        let mut draw_list: Vec<(f32, [Pos2; 3], Color32)> = Vec::with_capacity(mesh.triangles.len() / stride);

        for tri in mesh.triangles.iter().step_by(stride) {
            let a = transform(tri[0]);
            let b = transform(tri[1]);
            let c = transform(tri[2]);
            let n = b.sub(a).cross(c.sub(a)).normalize();
            let avg_z = (a.z + b.z + c.z) / 3.0;
            let project = |p: Vec3| -> Pos2 {
                let d = (cam_dist - p.z).max(0.4);
                Pos2::new(center.x + (p.x / d) * fov, center.y - (p.y / d) * fov)
            };
            let pts = [project(a), project(b), project(c)];
            let intensity = (n.dot(light).abs() * 0.78 + 0.22).clamp(0.15, 1.0);
            let r = (130.0 * intensity) as u8;
            let g = (140.0 * intensity) as u8;
            let bl = (242.0 * intensity) as u8;
            draw_list.push((avg_z, pts, Color32::from_rgb(r, g, bl)));
        }

        // Painter's algorithm (back-to-front)
        draw_list.sort_by(|a, b| a.0.total_cmp(&b.0));

        let wire_stroke = Stroke::new(0.8_f32, Color32::from_rgba_unmultiplied(210, 220, 255, 140));
        for (_, pts, color) in draw_list {
            if self.solid {
                painter.add(egui::Shape::convex_polygon(
                    pts.to_vec(),
                    color,
                    if self.wireframe { wire_stroke } else { Stroke::NONE },
                ));
            } else if self.wireframe {
                painter.add(egui::Shape::closed_line(pts.to_vec(), wire_stroke));
            }
        }

        painter.text(
            Pos2::new(rect.min.x + 10.0, rect.max.y - 10.0),
            egui::Align2::LEFT_BOTTOM,
            "Drag to orbit • Scroll to zoom",
            egui::FontId::proportional(11.0),
            palette.text_muted,
        );

        action
    }
}

/// A still picture of the mesh, `size` pixels square, for thumbnails.
pub fn render_thumbnail(mut mesh: Mesh3d, size: usize) -> ColorImage {
    mesh.normalize_bounds();
    let mut img = ColorImage::new([size, size], Color32::from_rgb(24, 26, 38));
    let mut depth = vec![f32::NEG_INFINITY; size * size];
    let (sy, cy) = 0.65f32.sin_cos();
    let (sp, cp) = 0.45f32.sin_cos();
    let light = Vec3::new(0.45, 0.75, 0.6).normalize();
    let half = size as f32 / 2.0;
    for tri in &mesh.triangles {
        let v = tri.map(|v| {
            let x = v.x * cy - v.z * sy;
            let z = v.x * sy + v.z * cy;
            Vec3::new(x, v.y * cp - z * sp, v.y * sp + z * cp)
        });
        let shade = v[1].sub(v[0]).cross(v[2].sub(v[0])).normalize().dot(light).abs() * 0.78 + 0.22;
        let color = Color32::from_rgb((130.0 * shade) as u8, (140.0 * shade) as u8, (242.0 * shade.min(1.0)) as u8);
        // 0.55 keeps the whole bounding cube inside the picture
        let p = v.map(|v| (half + v.x * half * 0.55, half - v.y * half * 0.55));
        let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
        if area.abs() < 1e-6 {
            continue;
        }
        let low = |a: f32, b: f32, c: f32| a.min(b).min(c).floor().max(0.0) as usize;
        let high = |a: f32, b: f32, c: f32| (a.max(b).max(c).ceil().max(0.0) as usize).min(size - 1);
        for y in low(p[0].1, p[1].1, p[2].1)..=high(p[0].1, p[1].1, p[2].1) {
            for x in low(p[0].0, p[1].0, p[2].0)..=high(p[0].0, p[1].0, p[2].0) {
                let at = (x as f32 + 0.5, y as f32 + 0.5);
                let edge = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0) * (at.1 - a.1) - (at.0 - a.0) * (b.1 - a.1)) / area;
                let w = [edge(p[1], p[2]), edge(p[2], p[0]), edge(p[0], p[1])];
                if w.iter().any(|w| *w < 0.0) {
                    continue;
                }
                let z = w[0] * v[0].z + w[1] * v[1].z + w[2] * v[2].z;
                if z > depth[y * size + x] {
                    depth[y * size + x] = z;
                    img.pixels[y * size + x] = color;
                }
            }
        }
    }
    img
}

/// Parse binary or ASCII STL bytes into a `Mesh3d`.
pub fn parse_stl(bytes: &[u8]) -> Result<Mesh3d, String> {
    if bytes.len() >= 84 {
        let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
        let expected = 84usize.saturating_add(count.saturating_mul(50));
        if count > 0 && expected == bytes.len() {
            let mut triangles = Vec::with_capacity(count);
            let mut off = 84;
            for _ in 0..count {
                // Skip 12-byte normal
                off += 12;
                let mut verts = [Vec3::new(0.0, 0.0, 0.0); 3];
                for v in &mut verts {
                    let x = f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                    let y = f32::from_le_bytes(bytes[off + 4..off + 8].try_into().unwrap());
                    let z = f32::from_le_bytes(bytes[off + 8..off + 12].try_into().unwrap());
                    *v = Vec3::new(x, y, z);
                    off += 12;
                }
                off += 2; // attribute byte count
                triangles.push(verts);
            }
            return Ok(Mesh3d { triangles });
        }
    }

    // ASCII STL fallback
    let text = String::from_utf8_lossy(bytes);
    let mut triangles = Vec::new();
    let mut cur = Vec::with_capacity(3);
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("vertex ") {
            let nums: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if nums.len() >= 3 {
                cur.push(Vec3::new(nums[0], nums[1], nums[2]));
                if cur.len() == 3 {
                    triangles.push([cur[0], cur[1], cur[2]]);
                    cur.clear();
                }
            }
        }
    }
    if triangles.is_empty() {
        Err("Could not parse STL geometry".into())
    } else {
        Ok(Mesh3d { triangles })
    }
}

/// Parse Wavefront OBJ bytes into a `Mesh3d`.
pub fn parse_obj(bytes: &[u8]) -> Result<Mesh3d, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut verts: Vec<Vec3> = Vec::new();
    let mut triangles: Vec<[Vec3; 3]> = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("v ") {
            let nums: Vec<f32> = rest
                .split_whitespace()
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if nums.len() >= 3 {
                verts.push(Vec3::new(nums[0], nums[1], nums[2]));
            }
        } else if let Some(rest) = t.strip_prefix("f ") {
            let idxs: Vec<usize> = rest
                .split_whitespace()
                .filter_map(|tok| tok.split('/').next()?.parse::<isize>().ok())
                .filter_map(|idx| {
                    let i = if idx < 0 {
                        verts.len() as isize + idx
                    } else {
                        idx - 1
                    };
                    (i >= 0 && (i as usize) < verts.len()).then_some(i as usize)
                })
                .collect();
            for w in 1..idxs.len().saturating_sub(1) {
                triangles.push([verts[idxs[0]], verts[idxs[w]], verts[idxs[w + 1]]]);
            }
        }
    }
    if triangles.is_empty() {
        Err("Could not parse OBJ geometry".into())
    } else {
        Ok(Mesh3d { triangles })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnail_draws_the_mesh() {
        let mesh = parse_obj(b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
        let img = render_thumbnail(mesh, 64);
        assert!(img.pixels.iter().any(|p| *p != img.pixels[0]));
    }

    #[test]
    fn parses_ascii_stl_and_obj() {
        let stl = b"solid t\nfacet normal 0 0 1\nouter loop\nvertex 0 0 0\nvertex 1 0 0\nvertex 0 1 0\nendloop\nendfacet\nendsolid t";
        let m = parse_stl(stl).unwrap();
        assert_eq!(m.triangles.len(), 1);

        let obj = b"v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n";
        let m2 = parse_obj(obj).unwrap();
        assert_eq!(m2.triangles.len(), 2);
    }
}
