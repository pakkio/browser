//! 3D models (lib/model-handlers.js): the preview image Blender stores inside .blend files, and
//! .blend → GLB conversion through a local Blender install so the browser can show the model
//! itself. Other formats (glTF/GLB, FBX, Collada, OBJ, STL, PLY, 3MF) are read from /files.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::header;
use axum::response::Response;
use serde_json::json;
use sha1::{Digest, Sha1};
use tokio::sync::broadcast;

use crate::app::{bytes, json_status, log, AppRef, Ctx, Level};
use crate::jsutil;

pub const MODEL_EXTS: &[&str] = &[".glb", ".gltf", ".fbx", ".dae", ".obj", ".stl", ".ply", ".3mf"];
pub const BLEND_EXTS: &[&str] = &[".blend"];

/// Decompressed bytes read before giving up on finding the preview block.
const BLEND_HEAD_LIMIT: usize = 8 * 1024 * 1024;
const CONVERT_TIMEOUT: Duration = Duration::from_secs(5 * 60);

// ---------------------------------------------------------------------------------------------
// .blend preview

pub struct BlendThumb {
    pub width: u32,
    pub height: u32,
    /// Top row first
    pub rgba: Vec<u8>,
}

pub enum Parse {
    Found(BlendThumb),
    Missing,
    NeedMore,
}

/// The preview image in the decompressed start of a .blend file.
/// Header: "BLENDER" then either the legacy form ('_'|'-' pointer size, 'v'|'V' endianness,
/// 3-digit version: 12 bytes) or, since Blender 5.0, "17-01v0500" (header size, file format
/// version, endianness, version). Blocks start with a header: legacy {code, len, old pointer,
/// SDNA index, count}, format 1 {code, SDNA index, old (8), len (8), count (8)}. The "TEST"
/// block holds int width, int height and width*height RGBA pixels, bottom row first.
pub fn parse_blend_thumbnail(buf: &[u8]) -> Parse {
    if buf.len() < 12 {
        return Parse::NeedMore;
    }
    if &buf[..7] != b"BLENDER" {
        return Parse::Missing;
    }
    let (header_size, ptr_size, little, large) = match buf[7] {
        b'_' | b'-' => (12usize, if buf[7] == b'_' { 4usize } else { 8 }, buf[8] == b'v', false),
        b'0'..=b'9' => {
            let Some(hs) = std::str::from_utf8(&buf[7..9]).ok().and_then(|s| s.parse::<usize>().ok()) else {
                return Parse::Missing;
            };
            if buf.len() < hs.max(13) {
                return Parse::NeedMore;
            }
            if &buf[10..12] != b"01" {
                return Parse::Missing;
            }
            (hs, 8, buf[12] == b'v', true)
        }
        _ => return Parse::Missing,
    };
    let i32_at = |o: usize| -> i64 {
        let b = [buf[o], buf[o + 1], buf[o + 2], buf[o + 3]];
        (if little { i32::from_le_bytes(b) } else { i32::from_be_bytes(b) }) as i64
    };
    let i64_at = |o: usize| -> i64 {
        let mut b = [0u8; 8];
        b.copy_from_slice(&buf[o..o + 8]);
        if little { i64::from_le_bytes(b) } else { i64::from_be_bytes(b) }
    };
    let bhead = if large { 32 } else { 16 + ptr_size };

    let mut off = header_size;
    loop {
        if off + bhead > buf.len() {
            return Parse::NeedMore;
        }
        let code = &buf[off..off + 4];
        let len = if large { i64_at(off + 16) } else { i32_at(off + 4) };
        let data = off + bhead;
        if code == b"TEST" {
            if data + 8 > buf.len() {
                return Parse::NeedMore;
            }
            let (w, h) = (i32_at(data), i32_at(data + 4));
            if w <= 0 || h <= 0 || w > 2048 || h > 2048 || len < 8 + w * h * 4 {
                return Parse::Missing;
            }
            let (w, h) = (w as usize, h as usize);
            let end = data + 8 + w * h * 4;
            if end > buf.len() {
                return Parse::NeedMore;
            }
            // Stored bottom row first: flip so the first row is the top
            let src = &buf[data + 8..end];
            let row = w * 4;
            let mut rgba = Vec::with_capacity(src.len());
            for y in (0..h).rev() {
                rgba.extend_from_slice(&src[y * row..(y + 1) * row]);
            }
            return Parse::Found(BlendThumb { width: w as u32, height: h as u32, rgba });
        }
        // The preview comes before the scene data; past these it is not there
        if code == b"ENDB" || code == b"DNA1" || code == b"GLOB" || len < 0 {
            return Parse::Missing;
        }
        off = data + len as usize;
    }
}

/// Preview of a .blend file (see parse_blend_thumbnail), reading only as much as it needs.
/// Plain, gzip (older Blender) and zstd (Blender 3.0+) files.
pub fn read_blend_thumbnail(path: &str) -> Result<Option<BlendThumb>, String> {
    let mut f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let mut magic = [0u8; 4];
    let n = f.read(&mut magic).map_err(|e| e.to_string())?;
    let f = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let file = std::io::BufReader::with_capacity(256 * 1024, f);
    let mut reader: Box<dyn Read> = if n >= 2 && magic[..2] == [0x1f, 0x8b] {
        Box::new(flate2::read::MultiGzDecoder::new(file))
    } else if n == 4 && u32::from_le_bytes(magic) == 0xfd2f_b528 {
        Box::new(ruzstd::decoding::StreamingDecoder::new(file).map_err(|e| e.to_string())?)
    } else {
        Box::new(file)
    };
    let mut buf: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 256 * 1024];
    loop {
        let n = match reader.read(&mut chunk) {
            Ok(0) => return Ok(None),
            Ok(n) => n,
            // A cut-off file: what was read is all there is
            Err(_) if !buf.is_empty() => return Ok(None),
            Err(e) => return Err(e.to_string()),
        };
        buf.extend_from_slice(&chunk[..n]);
        match parse_blend_thumbnail(&buf) {
            Parse::Found(t) => return Ok(Some(t)),
            Parse::Missing => return Ok(None),
            Parse::NeedMore if buf.len() >= BLEND_HEAD_LIMIT => return Ok(None),
            Parse::NeedMore => {}
        }
    }
}

fn crc32(parts: &[&[u8]]) -> u32 {
    static TABLE: OnceLock<[u32; 256]> = OnceLock::new();
    let t = TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (n, slot) in t.iter_mut().enumerate() {
            let mut c = n as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    let mut c = 0xffff_ffffu32;
    for p in parts {
        for &b in *p {
            c = t[((c ^ b as u32) & 0xff) as usize] ^ (c >> 8);
        }
    }
    c ^ 0xffff_ffff
}

fn adler32(buf: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in buf {
        a = (a + x as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// RGBA → PNG with stored (uncompressed) deflate blocks: the previews are small, and the bytes
/// are the same whichever server writes them.
pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row = width as usize * 4;
    let mut raw = Vec::with_capacity(height as usize * (row + 1));
    for y in 0..height as usize {
        raw.push(0); // filter: none
        raw.extend_from_slice(&rgba[y * row..(y + 1) * row]);
    }
    let mut idat = vec![0x78, 0x01];
    let blocks: Vec<&[u8]> = raw.chunks(65535).collect();
    for (i, block) in blocks.iter().enumerate() {
        idat.push(u8::from(i + 1 == blocks.len()));
        let len = block.len() as u16;
        idat.extend_from_slice(&len.to_le_bytes());
        idat.extend_from_slice(&(!len).to_le_bytes());
        idat.extend_from_slice(block);
    }
    idat.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut out = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];
    let mut chunk = |kind: &[u8], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
    };
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA
    chunk(b"IHDR", &ihdr);
    chunk(b"IDAT", &idat);
    chunk(b"IEND", &[]);
    out
}

/// The stored preview as PNG, flattened onto the library's tile colour (thumbnails are JPEG).
pub fn blend_thumbnail_png_opaque(path: &str) -> Result<Vec<u8>, String> {
    let t = read_blend_thumbnail(path)?.ok_or("No preview stored in this file")?;
    let mut rgba = t.rgba;
    for px in rgba.as_chunks_mut::<4>().0 {
        let a = px[3] as u32;
        for (i, bg) in [42u32, 42, 48].into_iter().enumerate() {
            px[i] = ((px[i] as u32 * a + bg * (255 - a)) / 255) as u8;
        }
        px[3] = 255;
    }
    Ok(encode_png(t.width, t.height, &rgba))
}

// ---------------------------------------------------------------------------------------------
// Requests

/// The .blend file a request names, checked to stay inside the served root.
fn blend_file_for(app: &crate::app::App, ctx: &Ctx) -> Result<String, Response> {
    let Some(requested) = ctx.q_nonempty("path") else {
        return Err(json_status(400, &json!({ "error": "File path is required" })));
    };
    let base = app.base_dir();
    let joined = jsutil::join(&[&base, requested]);
    if !joined.starts_with(&base) {
        return Err(json_status(403, &json!({ "error": "Forbidden" })));
    }
    let Ok(full) = jsutil::realpath(&joined) else {
        return Err(json_status(404, &json!({ "error": "File not found" })));
    };
    if !full.starts_with(&app.base_real()) {
        return Err(json_status(403, &json!({ "error": "Forbidden" })));
    }
    if !BLEND_EXTS.contains(&jsutil::ext_lower(&full).as_str()) {
        return Err(json_status(400, &json!({ "error": "Not a Blender file" })));
    }
    Ok(full)
}

// GET /blend-preview?path= : the preview image Blender saved in the file, as PNG
pub async fn blend_preview(State(app): State<AppRef>, ctx: Ctx) -> Response {
    let full = match blend_file_for(&app, &ctx) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let thumb = tokio::task::spawn_blocking(move || read_blend_thumbnail(&full)).await.ok().and_then(|r| r.ok()).flatten();
    let Some(t) = thumb else {
        return json_status(404, &json!({ "error": "No preview stored in this file" }));
    };
    let mut resp = bytes(200, "image/png", encode_png(t.width, t.height, &t.rgba));
    resp.headers_mut().insert(header::CACHE_CONTROL, "public, max-age=86400".parse().unwrap());
    resp
}

/// Blender's executable: BLENDER_PATH, then PATH, then the usual install folders.
pub fn find_blender() -> Option<PathBuf> {
    static FOUND: OnceLock<Option<PathBuf>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let exe = if cfg!(windows) { "blender.exe" } else { "blender" };
            let mut candidates: Vec<PathBuf> = Vec::new();
            if let Some(p) = std::env::var_os("BLENDER_PATH") {
                candidates.push(PathBuf::from(p));
            }
            if let Some(path) = std::env::var_os("PATH") {
                candidates.extend(std::env::split_paths(&path).map(|d| d.join(exe)));
            }
            if cfg!(windows) {
                for var in ["ProgramFiles", "ProgramFiles(x86)"] {
                    let Some(root) = std::env::var_os(var) else { continue };
                    let foundation = PathBuf::from(root).join("Blender Foundation");
                    let mut versions: Vec<String> = std::fs::read_dir(&foundation)
                        .map(|rd| rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
                        .unwrap_or_default();
                    // Newest first: "Blender 5.2" before "Blender 4.5"
                    versions.sort_by(|a, b| natural_cmp(b, a));
                    candidates.extend(versions.into_iter().map(|v| foundation.join(v).join(exe)));
                }
            } else if cfg!(target_os = "macos") {
                candidates.push("/Applications/Blender.app/Contents/MacOS/Blender".into());
            } else {
                candidates.extend(["/usr/bin/blender", "/snap/bin/blender", "/usr/local/bin/blender"].map(PathBuf::from));
            }
            candidates.into_iter().find(|c| c.is_file())
        })
        .clone()
}

/// Compare with runs of digits taken as numbers ("Blender 10.0" after "Blender 9.1").
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let split = |s: &str| -> Vec<Result<u64, String>> {
        let mut out = Vec::new();
        let mut cur = String::new();
        let mut digits = false;
        for ch in s.chars() {
            if ch.is_ascii_digit() != digits && !cur.is_empty() {
                out.push(if digits { cur.parse::<u64>().map_err(|_| cur.clone()) } else { Err(cur.clone()) });
                cur.clear();
            }
            digits = ch.is_ascii_digit();
            cur.push(ch);
        }
        if !cur.is_empty() {
            out.push(if digits { cur.parse::<u64>().map_err(|_| cur.clone()) } else { Err(cur.clone()) });
        }
        out
    };
    split(a).cmp(&split(b))
}

const EXPORT_SCRIPT: &str = "import bpy, sys\n\
out = sys.argv[sys.argv.index(\"--\") + 1]\n\
bpy.ops.export_scene.gltf(filepath=out, export_format=\"GLB\", export_apply=True, export_yup=True)";

type Waiters = HashMap<String, broadcast::Sender<Result<(), String>>>;

fn conversions() -> &'static Mutex<Waiters> {
    static C: OnceLock<Mutex<Waiters>> = OnceLock::new();
    C.get_or_init(Default::default)
}

async fn convert_blend(blender: &Path, source: &str, target: &Path) -> Result<(), String> {
    let tmp = target.with_extension(format!("{}.tmp.glb", std::process::id()));
    let tmp_s = tmp.to_string_lossy().into_owned();
    let exe = blender.to_string_lossy().into_owned();
    // A private settings folder: the user's own Blender preferences and add-ons stay untouched
    let profile = crate::cache::home_dir().join(".browser").join("blender-profile");
    let child = crate::util::command(&exe)
        .args(["-b", source, "--factory-startup", "--python-expr", EXPORT_SCRIPT, "--", &tmp_s])
        .env("BLENDER_USER_RESOURCES", &profile)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("Blender could not be started: {e}"))?;
    let out = match tokio::time::timeout(CONVERT_TIMEOUT, child.wait_with_output()).await {
        Ok(Ok(o)) => crate::util::CmdOutput { status: o.status.code(), stdout: o.stdout, stderr: o.stderr, timed_out: false },
        Ok(Err(e)) => return Err(format!("Blender could not be started: {e}")),
        Err(_) => crate::util::CmdOutput { status: None, stdout: Vec::new(), stderr: Vec::new(), timed_out: true },
    };
    if out.success() && tmp.is_file() {
        return std::fs::rename(&tmp, target).map_err(|e| e.to_string());
    }
    let _ = std::fs::remove_file(&tmp);
    if out.timed_out {
        return Err("Blender took too long to convert the file".into());
    }
    let all = format!("{}{}", out.stderr_str(), out.stdout_str());
    let lines: Vec<&str> = all.trim().split('\n').collect();
    let tail = lines[lines.len().saturating_sub(3)..].join(" ");
    Err(if tail.is_empty() { "Blender could not export the file".into() } else { format!("Blender could not export the file: {tail}") })
}

// GET /model-convert?path=x.blend : the scene as GLB, converted by Blender and cached
pub async fn model_convert(State(app): State<AppRef>, ctx: Ctx) -> Response {
    let full = match blend_file_for(&app, &ctx) {
        Ok(f) => f,
        Err(r) => return r,
    };
    let Some(blender) = find_blender() else {
        return json_status(501, &json!({ "error": "Blender is not installed on the server (set BLENDER_PATH to its executable)" }));
    };
    let Ok(meta) = std::fs::metadata(&full) else {
        return json_status(404, &json!({ "error": "File not found" }));
    };
    let mtime = meta.modified().map(jsutil::epoch_ms).unwrap_or(0);
    let key = hex::encode(Sha1::digest(format!("{}|{}|{}", full, meta.len(), mtime)));
    let dir = crate::cache::home_dir().join(".browser").join("cache").join("models");
    let target = dir.join(format!("{key}.glb"));

    if !target.is_file() {
        let _ = std::fs::create_dir_all(&dir);
        // One conversion per file: later requests wait for the running one
        let (mut rx, leader) = {
            let mut map = conversions().lock().unwrap();
            match map.get(&key) {
                Some(tx) => (tx.subscribe(), false),
                None => {
                    let (tx, rx) = broadcast::channel(1);
                    map.insert(key.clone(), tx);
                    (rx, true)
                }
            }
        };
        let result = if leader {
            log(Level::Info, &format!(" 🧊 Converting {} to GLB with Blender", jsutil::basename(&full)));
            let r = convert_blend(&blender, &full, &target).await;
            if let Some(tx) = conversions().lock().unwrap().remove(&key) {
                let _ = tx.send(r.clone());
            }
            r
        } else {
            rx.recv().await.unwrap_or_else(|_| Err("Conversion was interrupted".into()))
        };
        if let Err(e) = result {
            log(Level::Error, &format!(" ❌ {e}"));
            return json_status(500, &json!({ "error": e }));
        }
    }
    let Ok(file) = tokio::fs::File::open(&target).await else {
        return json_status(500, &json!({ "error": "Converted model is missing" }));
    };
    let len = file.metadata().await.map(|m| m.len()).unwrap_or(0);
    Response::builder()
        .status(200)
        .header(header::CONTENT_TYPE, "model/gltf-binary")
        .header(header::CONTENT_LENGTH, len)
        .header(header::CACHE_CONTROL, "private, max-age=3600")
        .body(Body::from_stream(tokio_util::io::ReaderStream::new(file)))
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn legacy_blend(with_preview: bool) -> Vec<u8> {
        let mut b = b"BLENDER-v280".to_vec();
        let block = |b: &mut Vec<u8>, code: &[u8], data: &[u8]| {
            b.extend_from_slice(code);
            b.extend_from_slice(&(data.len() as i32).to_le_bytes());
            b.extend_from_slice(&[0u8; 8]);
            b.extend_from_slice(&0i32.to_le_bytes());
            b.extend_from_slice(&1i32.to_le_bytes());
            b.extend_from_slice(data);
        };
        block(&mut b, b"REND", &[0u8; 72]);
        if with_preview {
            let mut d = Vec::new();
            d.extend_from_slice(&2i32.to_le_bytes());
            d.extend_from_slice(&2i32.to_le_bytes());
            d.extend_from_slice(&[1, 1, 1, 255, 2, 2, 2, 255, 3, 3, 3, 255, 4, 4, 4, 255]);
            block(&mut b, b"TEST", &d);
        }
        block(&mut b, b"GLOB", &[0u8; 16]);
        block(&mut b, b"ENDB", &[]);
        b
    }

    #[test]
    fn preview_is_found_and_flipped() {
        let Parse::Found(t) = parse_blend_thumbnail(&legacy_blend(true)) else { panic!("no preview") };
        assert_eq!((t.width, t.height), (2, 2));
        assert_eq!(&t.rgba[..4], &[3, 3, 3, 255]);
        assert_eq!(&t.rgba[12..], &[2, 2, 2, 255]);
    }

    #[test]
    fn missing_and_partial() {
        assert!(matches!(parse_blend_thumbnail(&legacy_blend(false)), Parse::Missing));
        assert!(matches!(parse_blend_thumbnail(&legacy_blend(true)[..40]), Parse::NeedMore));
        assert!(matches!(parse_blend_thumbnail(b"NOTABLENDFILE"), Parse::Missing));
    }

    #[test]
    fn png_decodes() {
        let rgba: Vec<u8> = (0..300 * 300 * 4).map(|i| (i % 251) as u8).collect();
        let png = encode_png(300, 300, &rgba);
        let img = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(img.as_raw(), &rgba);
    }

    #[test]
    fn newest_blender_first() {
        let mut v = vec!["Blender 4.5", "Blender 10.0", "Blender 5.2"];
        v.sort_by(|a, b| natural_cmp(b, a));
        assert_eq!(v, ["Blender 10.0", "Blender 5.2", "Blender 4.5"]);
    }
}
