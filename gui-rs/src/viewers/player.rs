//! Real-time native video & audio player powered by `ffmpeg` pipes + `rodio` audio output.
//! Supports any codec `ffmpeg` can decode (H.264, H.265/HEVC, VP9, AV1, DivX/Xvid, MKV, AVI,
//! MP4, WebM, MP3, FLAC, OGG, AAC, WAV) with A/V synchronization, instant keyframe seeking,
//! pause/resume, volume/mute, and `.srt`/`.vtt` subtitle parsing.

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{ColorImage, Context};
use rodio::{OutputStream, OutputStreamHandle, Sink, Source};

const AUDIO_RATE: u32 = 48_000;
const AUDIO_CHANNELS: u16 = 2;

#[cfg(windows)]
fn hide_window(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000);
}

#[cfg(not(windows))]
fn hide_window(_cmd: &mut Command) {}

/// Streaming stereo f32 PCM source backed by an `ffmpeg` stdout pipe.
struct PcmStreamSource {
    rx: Receiver<Vec<f32>>,
    buf: Vec<f32>,
    pos: usize,
    frames_played: Arc<AtomicU64>,
    audio_active: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Iterator for PcmStreamSource {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        if self.stop.load(Ordering::Relaxed) {
            return None;
        }
        while self.pos >= self.buf.len() {
            match self.rx.recv_timeout(Duration::from_millis(80)) {
                Ok(chunk) if !chunk.is_empty() => {
                    self.audio_active.store(true, Ordering::Relaxed);
                    self.buf = chunk;
                    self.pos = 0;
                }
                Ok(_) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if self.stop.load(Ordering::Relaxed) {
                        return None;
                    }
                    // Emit silence while buffering instead of closing the stream
                    return Some(0.0);
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => return None,
            }
        }
        let sample = self.buf[self.pos];
        self.pos += 1;
        if self.pos.is_multiple_of(AUDIO_CHANNELS as usize) {
            self.frames_played.fetch_add(1, Ordering::Relaxed);
        }
        Some(sample)
    }
}

impl Source for PcmStreamSource {
    fn current_frame_len(&self) -> Option<usize> {
        None
    }
    fn channels(&self) -> u16 {
        AUDIO_CHANNELS
    }
    fn sample_rate(&self) -> u32 {
        AUDIO_RATE
    }
    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

struct ClockState {
    stop: Arc<AtomicBool>,
    paused: Arc<AtomicBool>,
    audio_active: Arc<AtomicBool>,
    frames_played: Arc<AtomicU64>,
    start_secs: f64,
    wall_start: Instant,
    paused_accum: Mutex<Duration>,
    pause_started: Mutex<Option<Instant>>,
    latest_frame: Arc<Mutex<Option<(u64, ColorImage)>>>,
}

impl ClockState {
    fn current_time(&self) -> f64 {
        if self.audio_active.load(Ordering::Relaxed) {
            let frames = self.frames_played.load(Ordering::Relaxed);
            return self.start_secs + (frames as f64 / AUDIO_RATE as f64);
        }
        let mut paused_dur = *self.paused_accum.lock().unwrap();
        if let Some(ps) = *self.pause_started.lock().unwrap() {
            paused_dur += ps.elapsed();
        }
        let elapsed = self.wall_start.elapsed().saturating_sub(paused_dur);
        self.start_secs + elapsed.as_secs_f64()
    }
}

struct PlaybackSession {
    clock: Arc<ClockState>,
    children: Arc<Mutex<Vec<Child>>>,
    sink: Option<Sink>,
    _stream: Option<OutputStream>,
    _handle: Option<OutputStreamHandle>,
}

impl PlaybackSession {
    fn current_time(&self) -> f64 {
        self.clock.current_time()
    }

    fn set_paused(&self, pause: bool) {
        let was = self.clock.paused.swap(pause, Ordering::SeqCst);
        if was == pause {
            return;
        }
        if pause {
            if let Some(s) = &self.sink {
                s.pause();
            }
            *self.clock.pause_started.lock().unwrap() = Some(Instant::now());
        } else {
            if let Some(ps) = self.clock.pause_started.lock().unwrap().take() {
                *self.clock.paused_accum.lock().unwrap() += ps.elapsed();
            }
            if let Some(s) = &self.sink {
                s.play();
            }
        }
    }

    fn set_volume(&self, vol: f32) {
        if let Some(s) = &self.sink {
            s.set_volume(vol.clamp(0.0, 1.5));
        }
    }

    fn kill_all(&self) {
        self.clock.stop.store(true, Ordering::SeqCst);
        if let Some(s) = &self.sink {
            s.stop();
        }
        if let Ok(mut list) = self.children.lock() {
            for child in list.iter_mut() {
                let _ = child.kill();
                let _ = child.wait();
            }
            list.clear();
        }
    }
}

impl Drop for PlaybackSession {
    fn drop(&mut self) {
        self.kill_all();
    }
}

pub struct NativePlayer {
    file_path: PathBuf,
    is_video: bool,
    width: u32,
    height: u32,
    fps: f64,
    pub duration: f64,
    pub volume: f32,
    pub muted: bool,
    pub playing: bool,
    pub error: Option<String>,
    last_frame_seq: u64,
    session: Option<PlaybackSession>,
    probed: bool,
}

impl NativePlayer {
    pub fn new(file_path: PathBuf, is_video: bool, src_w: u32, src_h: u32, duration: f64) -> Self {
        let (width, height) = scaled_even_dims(src_w, src_h, 1024);
        Self {
            file_path,
            is_video,
            width,
            height,
            fps: 24.0,
            duration,
            volume: 0.85,
            muted: false,
            playing: false,
            error: None,
            last_frame_seq: 0,
            session: None,
            probed: false,
        }
    }

    pub fn update_meta(&mut self, src_w: u32, src_h: u32, duration: f64) {
        if src_w > 0 && src_h > 0 {
            let (w, h) = scaled_even_dims(src_w, src_h, 1024);
            self.width = w;
            self.height = h;
        }
        if duration > 0.0 {
            self.duration = duration;
        }
    }

    pub fn start_at(&mut self, start_secs: f64, ctx: &Context) {
        self.stop();
        // Frames are decoded to a fixed size, so it must match the shape the movie is shown at.
        if self.is_video && !self.probed {
            self.probed = true;
            if let Some((w, h)) = probe_display_dims(&self.file_path) {
                (self.width, self.height) = scaled_even_dims(w, h, 1024);
            }
        }
        let seek = start_secs.max(0.0);
        let stop = Arc::new(AtomicBool::new(false));
        let paused = Arc::new(AtomicBool::new(false));
        let audio_active = Arc::new(AtomicBool::new(false));
        let frames_played = Arc::new(AtomicU64::new(0));
        let latest_frame: Arc<Mutex<Option<(u64, ColorImage)>>> = Arc::new(Mutex::new(None));
        let children: Arc<Mutex<Vec<Child>>> = Arc::new(Mutex::new(Vec::new()));

        // Setup audio output stream & sink (gracefully continues video-only if no audio device)
        let (stream_opt, handle_opt, sink_opt) = match OutputStream::try_default() {
            Ok((stream, handle)) => match Sink::try_new(&handle) {
                Ok(sink) => {
                    sink.set_volume(if self.muted { 0.0 } else { self.volume });
                    (Some(stream), Some(handle), Some(sink))
                }
                Err(_) => (None, None, None),
            },
            Err(_) => (None, None, None),
        };

        // Start audio decoder pipe if audio sink is ready
        if let Some(sink) = &sink_opt {
            let (pcm_tx, pcm_rx) = mpsc::sync_channel::<Vec<f32>>(24);
            let mut acmd = Command::new("ffmpeg");
            hide_window(&mut acmd);
            acmd.args(["-v", "error", "-nostdin"]);
            if seek > 0.1 {
                acmd.args(["-ss", &format!("{:.2}", seek)]);
            }
            acmd.arg("-i")
                .arg(&self.file_path)
                .args([
                    "-vn",
                    "-sn",
                    "-ac",
                    &AUDIO_CHANNELS.to_string(),
                    "-ar",
                    &AUDIO_RATE.to_string(),
                    "-f",
                    "f32le",
                    "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());

            if let Ok(mut child) = acmd.spawn() {
                if let Some(mut stdout) = child.stdout.take() {
                    children.lock().unwrap().push(child);
                    let stop_a = stop.clone();
                    std::thread::Builder::new()
                        .name("fb-audio-dec".into())
                        .spawn(move || {
                            let chunk_bytes = 4096 * 4; // 2048 stereo frames (~42ms)
                            let mut raw = vec![0u8; chunk_bytes];
                            let mut rem = Vec::new();
                            while !stop_a.load(Ordering::Relaxed) {
                                match stdout.read(&mut raw) {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => {
                                        rem.extend_from_slice(&raw[..n]);
                                        let aligned = (rem.len() / 4) * 4;
                                        if aligned > 0 {
                                            let samples: Vec<f32> = rem[..aligned]
                                                .as_chunks::<4>()
                                                .0
                                                .iter()
                                                .map(|b| f32::from_le_bytes(*b))
                                                .collect();
                                            rem.drain(..aligned);
                                            if pcm_tx.send(samples).is_err() {
                                                break;
                                            }
                                        }
                                    }
                                }
                            }
                        })
                        .ok();

                    sink.append(PcmStreamSource {
                        rx: pcm_rx,
                        buf: Vec::new(),
                        pos: 0,
                        frames_played: frames_played.clone(),
                        audio_active: audio_active.clone(),
                        stop: stop.clone(),
                    });
                }
            }
        }

        let clock = Arc::new(ClockState {
            stop: stop.clone(),
            paused: paused.clone(),
            audio_active,
            frames_played,
            start_secs: seek,
            wall_start: Instant::now(),
            paused_accum: Mutex::new(Duration::ZERO),
            pause_started: Mutex::new(None),
            latest_frame: latest_frame.clone(),
        });

        let session = PlaybackSession {
            clock: clock.clone(),
            children: children.clone(),
            sink: sink_opt,
            _stream: stream_opt,
            _handle: handle_opt,
        };

        // Start video decoder pipe
        if self.is_video {
            let (w, h, fps) = (self.width.max(16), self.height.max(16), self.fps);
            let mut vcmd = Command::new("ffmpeg");
            hide_window(&mut vcmd);
            vcmd.args(["-v", "error", "-nostdin"]);
            if seek > 0.1 {
                vcmd.args(["-ss", &format!("{:.2}", seek)]);
            }
            vcmd.arg("-i")
                .arg(&self.file_path)
                .args([
                    "-an",
                    "-sn",
                    "-vf",
                    &fit_filter(w, h),
                    "-r",
                    &format!("{:.2}", fps),
                    "-f",
                    "rawvideo",
                    "-pix_fmt",
                    "rgba",
                    "pipe:1",
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null());

            match vcmd.spawn() {
                Ok(mut child) => {
                    if let Some(mut stdout) = child.stdout.take() {
                        children.lock().unwrap().push(child);
                        let sess = clock.clone();
                        let ctx_v = ctx.clone();
                        std::thread::Builder::new()
                            .name("fb-video-dec".into())
                            .spawn(move || {
                                let frame_bytes = (w as usize) * (h as usize) * 4;
                                let mut buf = vec![0u8; frame_bytes];
                                let mut frame_idx: u64 = 0;
                                while !sess.stop.load(Ordering::Relaxed) {
                                    while sess.paused.load(Ordering::Relaxed)
                                        && !sess.stop.load(Ordering::Relaxed)
                                    {
                                        std::thread::sleep(Duration::from_millis(15));
                                    }
                                    if sess.stop.load(Ordering::Relaxed) {
                                        break;
                                    }
                                    if read_exact_or_stop(&mut stdout, &mut buf, &sess.stop).is_err() {
                                        break;
                                    }
                                    frame_idx += 1;
                                    let frame_pts = sess.start_secs + (frame_idx as f64 / fps);

                                    // Sync video presentation time to audio/wall clock
                                    loop {
                                        if sess.stop.load(Ordering::Relaxed) {
                                            return;
                                        }
                                        if sess.paused.load(Ordering::Relaxed) {
                                            std::thread::sleep(Duration::from_millis(15));
                                            continue;
                                        }
                                        let now = sess.current_time();
                                        let lead = frame_pts - now;
                                        if lead <= 0.005 {
                                            // If we fell far behind (> 120ms), drop this frame to catch up
                                            if lead < -0.12 {
                                                break;
                                            }
                                            let img = ColorImage::from_rgba_unmultiplied(
                                                [w as usize, h as usize],
                                                &buf,
                                            );
                                            if let Ok(mut slot) = sess.latest_frame.lock() {
                                                *slot = Some((frame_idx, img));
                                            }
                                            ctx_v.request_repaint();
                                            break;
                                        }
                                        let sleep_ms = ((lead * 1000.0) as u64).clamp(2, 15);
                                        std::thread::sleep(Duration::from_millis(sleep_ms));
                                    }
                                }
                            })
                            .ok();
                    }
                }
                Err(e) => {
                    self.error = Some(format!("Could not start ffmpeg for playback: {}", e));
                    return;
                }
            }
        }

        self.error = None;
        self.playing = true;
        self.last_frame_seq = 0;
        self.session = Some(session);
    }

    pub fn stop(&mut self) {
        if let Some(sess) = self.session.take() {
            sess.kill_all();
        }
        self.playing = false;
    }

    pub fn toggle_pause(&mut self, ctx: &Context) {
        if let Some(sess) = &self.session {
            self.playing = !self.playing;
            sess.set_paused(!self.playing);
        } else {
            self.start_at(0.0, ctx);
        }
    }

    pub fn current_time(&self) -> f64 {
        let t = self.session.as_ref().map(|s| s.current_time()).unwrap_or(0.0);
        if self.duration > 0.0 {
            t.min(self.duration)
        } else {
            t
        }
    }

    pub fn apply_volume(&self) {
        if let Some(sess) = &self.session {
            sess.set_volume(if self.muted { 0.0 } else { self.volume });
        }
    }

    pub fn take_new_frame(&mut self) -> Option<ColorImage> {
        let sess = self.session.as_ref()?;
        let mut slot = sess.clock.latest_frame.lock().ok()?;
        let (seq, _) = slot.as_ref()?;
        if *seq != self.last_frame_seq {
            let (s, img) = slot.take()?;
            self.last_frame_seq = s;
            Some(img)
        } else {
            None
        }
    }
}

impl Drop for NativePlayer {
    fn drop(&mut self) {
        self.stop();
    }
}

fn read_exact_or_stop<R: Read>(r: &mut R, mut buf: &mut [u8], stop: &AtomicBool) -> std::io::Result<()> {
    while !buf.is_empty() {
        if stop.load(Ordering::Relaxed) {
            return Err(std::io::Error::new(std::io::ErrorKind::Interrupted, "stopped"));
        }
        match r.read(buf) {
            Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "eof")),
            Ok(n) => buf = &mut buf[n..],
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

fn scaled_even_dims(w: u32, h: u32, max_w: u32) -> (u32, u32) {
    if w == 0 || h == 0 {
        return (960, 540);
    }
    let (sw, sh) = if w > max_w {
        let ratio = max_w as f64 / w as f64;
        (max_w, ((h as f64 * ratio).round() as u32).max(16))
    } else {
        (w, h)
    };
    ((sw & !1).max(16), (sh & !1).max(16))
}

/// Scale into `w`x`h` without stretching: square the pixels first, then pad any leftover.
fn fit_filter(w: u32, h: u32) -> String {
    format!(
        "scale=trunc(iw*sar/2)*2:ih,setsar=1,scale={w}:{h}:force_original_aspect_ratio=decrease,pad={w}:{h}:(ow-iw)/2:(oh-ih)/2"
    )
}

fn probe_display_dims(path: &std::path::Path) -> Option<(u32, u32)> {
    let mut cmd = Command::new("ffprobe");
    hide_window(&mut cmd);
    cmd.args([
        "-v",
        "error",
        "-select_streams",
        "v:0",
        "-show_entries",
        "stream=width,height,sample_aspect_ratio:stream_side_data=rotation",
        "-of",
        "default=noprint_wrappers=1",
    ])
    .arg(path)
    .stdin(Stdio::null());
    let out = cmd.output().ok()?;
    parse_display_dims(&String::from_utf8_lossy(&out.stdout))
}

/// Size the picture is meant to be seen at, from `ffprobe` `key=value` lines:
/// non-square pixels widen it, a quarter-turn rotation (phone videos) swaps the sides.
fn parse_display_dims(probe: &str) -> Option<(u32, u32)> {
    let value = |key: &str| {
        probe
            .lines()
            .find_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
    };
    let mut w: f64 = value("width")?.parse().ok()?;
    let mut h: f64 = value("height")?.parse().ok()?;
    if let Some((num, den)) = value("sample_aspect_ratio").and_then(|s| s.split_once(':')) {
        if let (Ok(n), Ok(d)) = (num.parse::<f64>(), den.parse::<f64>()) {
            if n > 0.0 && d > 0.0 {
                w *= n / d;
            }
        }
    }
    let rotation: f64 = value("rotation").and_then(|s| s.parse().ok()).unwrap_or(0.0);
    if (rotation.abs() % 180.0 - 90.0).abs() < 1.0 {
        std::mem::swap(&mut w, &mut h);
    }
    (w >= 1.0 && h >= 1.0).then(|| (w.round() as u32, h.round() as u32))
}

// ---------------------------------------------------------------------------------------------
// SRT / VTT subtitle parser

#[derive(Clone, Debug)]
pub struct SubtitleCue {
    pub start: f64,
    pub end: f64,
    pub text: String,
}

pub fn parse_subtitles(raw: &str) -> Vec<SubtitleCue> {
    let mut cues = Vec::new();
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        let Some(ts_idx) = lines.iter().position(|l| l.contains("-->")) else {
            continue;
        };
        let Some((a, b)) = lines[ts_idx].split_once("-->") else {
            continue;
        };
        let (Some(start), Some(end)) = (parse_ts(a), parse_ts(b.split_whitespace().next().unwrap_or(""))) else {
            continue;
        };
        let text = lines[ts_idx + 1..].join("\n");
        let text = strip_html_tags(&text);
        if !text.is_empty() {
            cues.push(SubtitleCue { start, end, text });
        }
    }
    cues
}

pub fn active_subtitle(cues: &[SubtitleCue], t: f64) -> Option<&str> {
    cues.iter()
        .find(|c| t >= c.start && t <= c.end)
        .map(|c| c.text.as_str())
}

fn parse_ts(s: &str) -> Option<f64> {
    let clean = s.trim().replace(',', ".");
    let parts: Vec<&str> = clean.split(':').collect();
    match parts.len() {
        3 => {
            let h: f64 = parts[0].parse().ok()?;
            let m: f64 = parts[1].parse().ok()?;
            let s: f64 = parts[2].parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        2 => {
            let m: f64 = parts[0].parse().ok()?;
            let s: f64 = parts[1].parse().ok()?;
            Some(m * 60.0 + s)
        }
        _ => None,
    }
}

fn strip_html_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut inside = false;
    for ch in s.chars() {
        if ch == '<' {
            inside = true;
        } else if ch == '>' {
            inside = false;
        } else if !inside {
            out.push(ch);
        }
    }
    out.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_vtt_cues() {
        let srt = "1\n00:00:01,500 --> 00:00:04,000\n<i>Hello</i> world\n\n2\n00:01:05,000 --> 00:01:08,500\nLine two";
        let cues = parse_subtitles(srt);
        assert_eq!(cues.len(), 2);
        assert_eq!(active_subtitle(&cues, 2.0), Some("Hello world"));
        assert_eq!(active_subtitle(&cues, 5.0), None);
        assert_eq!(active_subtitle(&cues, 66.0), Some("Line two"));
    }

    #[test]
    fn display_dims_follow_pixel_shape_and_rotation() {
        let dvd = "width=720\nheight=576\nsample_aspect_ratio=64:45\n";
        assert_eq!(parse_display_dims(dvd), Some((1024, 576)));
        let phone = "width=1920\nheight=1080\nsample_aspect_ratio=1:1\nrotation=-90\n";
        assert_eq!(parse_display_dims(phone), Some((1080, 1920)));
        assert_eq!(parse_display_dims("width=640\nheight=480\nsample_aspect_ratio=N/A"), Some((640, 480)));
        assert_eq!(parse_display_dims(""), None);
    }

    #[test]
    fn scales_to_even_dimensions() {
        assert_eq!(scaled_even_dims(1920, 1080, 1024), (1024, 576));
        assert_eq!(scaled_even_dims(641, 481, 1024), (640, 480));
    }
}
