const fs = require('fs');
const os = require('os');
const path = require('path');
const { exec, execFile, spawn } = require('child_process');
const pdf2pic = require('pdf2pic');
const yauzl = require('yauzl');
const { extractDocxText, buildDocxTextPreviewSvg } = require('./docx-text-preview');
const { createExtractorFromFile } = require('node-unrar-js');
const { mimeTypes, getImageMimeType } = require('./config');
const config = require('./config');
const logger = require('./logger');
const { checkVideoCodec } = require('./video-codec-checker');
const { planTranscode, streamMime, buildStreamArgs, findStartPoint } = require('./video-transcode');
const { mapWithConcurrency, createLimiter } = require('./worker-pool');
const { MODEL_EXTS, BLEND_EXTS } = require('./model-handlers');

const STAT_CONCURRENCY = 32;
const THUMB_CONCURRENCY = Math.max(2, Math.min(4, os.cpus()?.length || 4));
const runThumbTask = createLimiter(THUMB_CONCURRENCY);
const pendingThumbnails = new Map();

const pendingRequests = new Map();
// The native realpath fails on some virtual network drives (e.g. RaiDrive mounts on Windows)
// where the plain JS implementation works, so fall back to it
function realPath(p) {
    try {
        return fs.realpathSync.native ? fs.realpathSync.native(p) : fs.realpathSync(p);
    } catch (e) {
        return fs.realpathSync(p);
    }
}

// Real path of the served root; recomputed because the root can be switched at runtime
function getBaseReal() {
    try {
        return realPath(config.baseDir);
    } catch {
        // Keep baseDir if it doesn't exist yet (e.g. during tests)
        return config.baseDir;
    }
}
const fsp = fs.promises;

// In-memory PDF page cache (LRU with mtime validation)
const PDF_CACHE_MAX_BYTES = 100 * 1024 * 1024; // 100MB cap
const PDF_CACHE_TTL_MS = 60 * 60 * 1000; // 1 hour TTL
const pdfPageCache = {
    entries: new Map(), // key -> { buffer, mtimeMs, size, lastAccess, createdAt }
    totalBytes: 0,
    get(key, currentMtime) {
        const entry = this.entries.get(key);
        if (!entry) return null;
        const now = Date.now();
        // Invalidate if source changed or TTL expired
        if (entry.mtimeMs !== currentMtime || (now - entry.createdAt) > PDF_CACHE_TTL_MS) {
            this.totalBytes -= entry.size;
            this.entries.delete(key);
            return null;
        }
        entry.lastAccess = now;
        return entry;
    },
    set(key, buffer, mtimeMs) {
        const now = Date.now();
        const size = buffer.length;
        if (size > PDF_CACHE_MAX_BYTES * 0.5) {
            // Avoid caching extremely large single pages (>50% budget)
            return;
        }
        if (this.entries.has(key)) {
            const old = this.entries.get(key);
            this.totalBytes -= old.size;
        }
        this.entries.set(key, { buffer, mtimeMs, size, lastAccess: now, createdAt: now });
        this.totalBytes += size;
        this.evictIfNeeded();
    },
    evictIfNeeded() {
        if (this.totalBytes <= PDF_CACHE_MAX_BYTES) return;
        // Convert map to array and sort by lastAccess (LRU)
        const sorted = Array.from(this.entries.entries()).sort((a, b) => a[1].lastAccess - b[1].lastAccess);
        for (const [key, val] of sorted) {
            if (this.totalBytes <= PDF_CACHE_MAX_BYTES * 0.85) break; // trim to 85%
            this.entries.delete(key);
            this.totalBytes -= val.size;
            logger.info(` 🧹 PDF Cache EVICT: ${key} (${val.size} bytes)`);
        }
    },
    stats() {
        return { count: this.entries.size, totalBytes: this.totalBytes };
    }
};

// Track in-flight PDF conversions to deduplicate concurrent requests
const pendingPdfConversions = new Map();

async function serveBrowseRequest(req, res) {
    let requestedPath = req.query.path;
    
    // If no path specified, try to use last browsed path from session
    if (requestedPath === undefined || requestedPath === '') {
        if (req.session && req.session.lastBrowsedPath) {
            requestedPath = req.session.lastBrowsedPath;
            logger.info(` Resuming from session: "${requestedPath}"`);
        } else {
            requestedPath = '';
        }
    }

    const unsafePath = path.join(config.baseDir, requestedPath);

    // Block obvious path traversal attempts even if target doesn't exist
    if (!unsafePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Forbidden access attempt to: ${unsafePath}`);
        return res.status(403).send('Forbidden');
    }

    let dirPath;
    try {
        dirPath = realPath(unsafePath);
    } catch (e) {
        logger.warn(` ❌ Path resolution error for ${unsafePath}: ${e.message}`);
        return res.status(404).send('Directory not found');
    }

    if (!dirPath.startsWith(getBaseReal())) {
        logger.warn(` ❌ Forbidden (symlink/base escape) to: ${dirPath}`);
        return res.status(403).send('Forbidden');
    }

    
    logger.info(` GET /api/browse - path: "${requestedPath}"`);
    logger.info(` Resolved to: ${dirPath}`);

    if (!dirPath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Forbidden access attempt to: ${dirPath}`);
        return res.status(403).send('Forbidden');
    }

    try {
        const entries = await fsp.readdir(dirPath, { withFileTypes: true });
        
        // Filter out .browser directory (used for sparse annotations storage)
        const filteredEntries = entries.filter(entry => entry.name !== '.browser');
        logger.info(` ✅ Found ${filteredEntries.length} files/directories (${entries.length - filteredEntries.length} hidden)`);
        
        const statsResults = await mapWithConcurrency(filteredEntries, STAT_CONCURRENCY, async entry => {
            const entryPath = path.join(dirPath, entry.name);
            try {
                const stat = await fsp.stat(entryPath);
                return { entry, stat };
            } catch (e) {
                logger.info(` ⚠️  Stat error for ${entry.name}: ${e.message}`);
                return { entry, stat: null };
            }
        });
        const fileList = statsResults.map(({ entry, stat }) => ({
            name: entry.name,
            isDirectory: entry.isDirectory(),
            size: stat && !entry.isDirectory() ? stat.size : null,
            modified: stat ? stat.mtime.toISOString() : null
        }));

        if (req.session) {
            req.session.lastBrowsedPath = requestedPath;
        }

        const response = { files: fileList, currentPath: requestedPath, basePath: config.baseDir };
        logger.info(` 📤 Sending ${fileList.length} items in response`);

        if (req.path === '/files/list') {
            res.json(fileList);
        } else {
            res.json(response);
        }
    } catch (error) {
        logger.error(` ❌ Browse error: ${error.message}`);
        res.status(500).send(error.toString());
    }
}

async function serveFileList(req, res) {
    const requestedPath = req.query.path || '';
    const dirPath = path.join(config.baseDir, requestedPath);

    if (!dirPath.startsWith(config.baseDir)) {
        return res.status(403).send('Forbidden');
    }

    try {
        const files = await fsp.readdir(dirPath, { withFileTypes: true });
        // Filter out .browser directory (used for sparse annotations storage)
        const filteredFiles = files.filter(file => file.name !== '.browser');
        const fileList = await mapWithConcurrency(filteredFiles, STAT_CONCURRENCY, async file => {
            const filePath = path.join(dirPath, file.name);
            let stats = null;
            try {
                stats = await fsp.stat(filePath);
            } catch (e) {}
            return {
                name: file.name,
                isDirectory: file.isDirectory(),
                size: stats && !file.isDirectory() ? stats.size : null,
                modified: stats ? stats.mtime.toISOString() : null
            };
        });
        res.json(fileList);
    } catch (error) {
        res.status(500).send(error.toString());
    }
}

function serveFile(req, res) {
    const requestedFile = req.query.path;
    logger.info(` GET /files - path: "${requestedFile}"`);

    if (!requestedFile) {
        logger.warn(` ❌ File path is required`);
        return res.status(400).send('File path is required');
    }

    // Decode URI component to handle special characters and emojis correctly
    let decodedPath;
    try {
        decodedPath = decodeURIComponent(requestedFile);
    } catch (e) {
        logger.warn(` ❌ Failed to decode path: ${requestedFile}`);
        decodedPath = requestedFile;
    }

    const filePath = path.join(config.baseDir, decodedPath);
    logger.info(` 📁 Resolved path: ${filePath}`);

    if (!filePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Forbidden file access attempt: ${filePath}`);
        return res.status(403).send('Forbidden');
    }

    try {
        const stats = fs.statSync(filePath);
        if (stats.isDirectory()) {
            logger.warn(` ❌ Attempted to serve a directory: ${filePath}`);
            return res.status(400).send('Requested resource is a directory, not a file');
        }

        // Log file size for video files to help diagnose issues
        const ext = path.extname(filePath).toLowerCase();
        if (['.mp4', '.avi', '.mov', '.mkv', '.webm'].includes(ext)) {
            logger.info(` 📹 Video file size: ${(stats.size / 1024 / 1024).toFixed(2)} MB`);
        }
    } catch (error) {
        logger.warn(` ❌ File not found or inaccessible: ${filePath}`);
        logger.warn(` ❌ Error: ${error.message}`);
        return res.status(404).send('File not found');
    }

    const ext = path.extname(filePath).toLowerCase();
    const contentType = mimeTypes[ext] || 'application/octet-stream';
    logger.info(` 📁 Serving file: ${filePath} (${contentType})`);
    
    const stats = fs.statSync(filePath);
    const fileSize = stats.size;
    const range = req.headers.range;

    if (range) {
        const parts = range.replace(/bytes=/, "").split("-");
        const start = parseInt(parts[0], 10);
        const end = parts[1] ? parseInt(parts[1], 10) : fileSize - 1;
        const chunksize = (end - start) + 1;
        
        logger.info(` 📁 Range request: ${start}-${end}/${fileSize}`);
        
        const stream = fs.createReadStream(filePath, { start, end });
        
        res.writeHead(206, {
            'Content-Range': `bytes ${start}-${end}/${fileSize}`,
            'Accept-Ranges': 'bytes',
            'Content-Length': chunksize,
            'Content-Type': contentType,
        });
        
        pipeFileStream(stream, res);
    } else {
        res.writeHead(200, {
            'Content-Length': fileSize,
            'Content-Type': contentType,
            'Accept-Ranges': 'bytes'
        });
        
        const stream = fs.createReadStream(filePath);
        pipeFileStream(stream, res);
    }
}

/**
 * Pipe a file stream to the response and release the file handle as soon as the
 * client goes away (video seeking cancels many range requests; on slow network
 * drives unreleased reads pile up until the server stalls)
 */
function pipeFileStream(stream, res) {
    stream.on('error', (err) => {
        // Cancelled reads are expected when the client aborts
        if (err.code !== 'ECANCELED') {
            console.error(`[${new Date().toISOString()}] ❌ File stream error: ${err.message}`);
        }
        if (res.headersSent) {
            res.destroy();
        } else {
            res.status(500).send(err.message);
        }
    });
    res.on('close', () => stream.destroy());
    stream.pipe(res);
}

function getPdfInfo(req, res) {
    const requestedFile = req.query.path;
    if (!requestedFile) {
        return res.status(400).send('File path is required');
    }
    const filePath = path.join(config.baseDir, requestedFile);
    if (!filePath.startsWith(config.baseDir)) {
        return res.status(403).send('Forbidden');
    }

    exec(`pdfinfo "${filePath}"`, (error, stdout, stderr) => {
        if (error) {
            logger.error(` ❌ PDF info error: ${stderr}`);
            return res.status(500).send('Failed to get PDF info');
        }
        const pagesMatch = stdout.match(/Pages:\s*(\d+)/);
        if (pagesMatch && pagesMatch[1]) {
            res.json({ pages: parseInt(pagesMatch[1], 10) });
        } else {
            res.status(500).send('Could not parse PDF info');
        }
    });
}

/**
 * Render one PDF page to PNG with Poppler's pdftoppm (no Ghostscript/GraphicsMagick needed).
 * Rejects when pdftoppm is missing or fails so the caller can fall back to pdf2pic.
 */
async function renderPdfPageWithPoppler(filePath, page) {
    const dir = await fsp.mkdtemp(path.join(os.tmpdir(), 'pdfpage-'));
    try {
        const outBase = path.join(dir, 'page');
        await new Promise((resolve, reject) => {
            const proc = spawn('pdftoppm', [
                '-png', '-f', String(page), '-l', String(page),
                '-r', '120', '-scale-to-x', '900', '-scale-to-y', '-1',
                '-singlefile', filePath, outBase
            ]);
            let stderr = '';
            proc.stderr.on('data', (d) => { stderr += d; });
            proc.on('error', reject);
            proc.on('close', (code) => {
                if (code === 0) resolve();
                else reject(new Error(`pdftoppm exited with ${code}: ${stderr.trim()}`));
            });
        });
        return await fsp.readFile(`${outBase}.png`);
    } finally {
        fsp.rm(dir, { recursive: true, force: true }).catch(() => {});
    }
}

async function servePdfPreview(req, res) {
    const requestedFile = req.query.path;
    const page = parseInt(req.query.page) || 1;
    logger.info(` GET /pdf-preview - file: "${requestedFile}", page: ${page}`);
    
    if (!requestedFile) {
        logger.warn(` ❌ PDF preview: File path is required`);
        return res.status(400).send('File path is required');
    }
    
    const filePath = path.join(config.baseDir, requestedFile);
    
    if (!filePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ PDF preview: Forbidden access to ${filePath}`);
        return res.status(403).send('Forbidden');
    }
    
    if (path.extname(filePath).toLowerCase() !== '.pdf') {
        logger.warn(` ❌ PDF preview: Not a PDF file: ${filePath}`);
        return res.status(400).send('Not a PDF file');
    }
    
    try {
        const stats = fs.statSync(filePath);
        const mtimeMs = stats.mtime.getTime();
        const cacheKey = `${filePath}:${page}`;

        // Attempt cache hit
        const cached = pdfPageCache.get(cacheKey, mtimeMs);
        if (cached) {
            logger.info(` ⚡ PDF cache HIT page ${page} (${cached.buffer.length} bytes)`);
            res.setHeader('Content-Type', 'image/png');
            res.setHeader('X-PDF-Cache', 'HIT');
            return res.send(cached.buffer);
        }

        // Deduplicate concurrent conversions
        if (pendingPdfConversions.has(cacheKey)) {
            logger.info(` ⏳ Awaiting in-flight conversion for page ${page}`);
            try {
                const buffer = await pendingPdfConversions.get(cacheKey);
                res.setHeader('Content-Type', 'image/png');
                res.setHeader('X-PDF-Cache', 'WAIT-HIT');
                return res.send(buffer);
            } catch (e) {
                logger.warn(` ⚠️ In-flight conversion failed, retrying fresh: ${e.message}`);
            }
        }

        logger.info(` 🔄 Converting PDF page ${page}...`);
        const options = {
            density: 120,
            format: "png",
            width: 900,
            height: 1200
        };

        const conversionPromise = (async () => {
            let buffer;
            try {
                buffer = await renderPdfPageWithPoppler(filePath, page);
            } catch (popplerError) {
                // pdftoppm missing or failed: fall back to pdf2pic (Ghostscript + GraphicsMagick)
                console.log(`[${new Date().toISOString()}] ℹ️ pdftoppm unavailable (${popplerError.message}), using pdf2pic`);
            }
            if (!buffer || buffer.length === 0) {
                const convert = pdf2pic.fromPath(filePath, options);
                const result = await convert(page, { responseType: "base64" });
                if (!result || !result.base64 || result.base64.length === 0) {
                    throw new Error('PDF conversion returned empty result');
                }
                buffer = Buffer.from(result.base64, 'base64');
            }
            pdfPageCache.set(cacheKey, buffer, mtimeMs);
            return buffer;
        })();

        pendingPdfConversions.set(cacheKey, conversionPromise);

        let buffer;
        try {
            buffer = await conversionPromise;
            logger.info(` ✅ PDF conversion successful (${buffer.length} bytes)`);
        } finally {
            pendingPdfConversions.delete(cacheKey);
        }

        res.setHeader('Content-Type', 'image/png');
        res.setHeader('X-PDF-Cache', 'MISS');
        res.send(buffer);
    } catch (error) {
        pendingPdfConversions.delete(`${filePath}:${page}`);
        logger.error(` ❌ PDF conversion error: ${error.message}`);
        res.status(500).send(`PDF conversion error: ${error.message}`);
    }
}

const VIDEO_FORMATS = ['.avi', '.wmv', '.mpg', '.mpeg', '.mp4', '.mov', '.mkv', '.flv', '.m4v'];

/** Validate the requested video path. Returns the file path, or null after answering the request. */
function resolveVideoRequest(req, res) {
    const requestedFile = req.query.path;
    if (!requestedFile) {
        res.status(400).send('File path is required');
        return null;
    }

    // Decode URI component to handle special characters
    let decodedPath;
    try {
        decodedPath = decodeURIComponent(requestedFile);
    } catch (e) {
        logger.warn(` ❌ Failed to decode path: ${requestedFile}`);
        decodedPath = requestedFile;
    }

    const filePath = path.join(config.baseDir, decodedPath);
    if (!filePath.startsWith(config.baseDir)) {
        res.status(403).send('Forbidden');
        return null;
    }

    const ext = path.extname(filePath).toLowerCase();
    if (!VIDEO_FORMATS.includes(ext)) {
        res.status(400).send(`Video format ${ext} not supported for transcoding. Supported: ${VIDEO_FORMATS.join(', ')}`);
        return null;
    }
    if (!fs.existsSync(filePath)) {
        logger.error(` ❌ File not found for transcoding: ${filePath}`);
        res.status(404).send('Video file not found');
        return null;
    }
    return filePath;
}

/**
 * Stream a browser-playable fragmented MP4 of a video, starting at `start` seconds. Nothing is
 * stored: the file is rewrapped (or re-encoded when its codecs need it) as the client reads it.
 * A rewrap that ffmpeg rejects before sending anything falls back to a full re-encode.
 */
function streamVideo(req, res, filePath, mode, start) {
    res.setHeader('Content-Type', 'video/mp4');
    res.setHeader('Cache-Control', 'no-cache');

    const ffmpeg = spawn('ffmpeg', buildStreamArgs(filePath, mode, start));

    let done = false;
    const killTimer = setTimeout(() => {
        logger.warn(` ⏱️ FFmpeg timeout reached, killing process`);
        ffmpeg.kill('SIGKILL');
    }, 4 * 60 * 60 * 1000);
    killTimer.unref();

    let stderrOutput = '';
    ffmpeg.stderr.on('data', (data) => {
        stderrOutput += data.toString();
        if (stderrOutput.length > 4000) stderrOutput = stderrOutput.slice(-2000);
    });

    // The close handler decides when the response ends, so a failed rewrap can still fall back
    ffmpeg.stdout.pipe(res, { end: false });

    ffmpeg.on('close', (code) => {
        clearTimeout(killTimer);
        if (done) return;
        done = true;
        if (code === 0) {
            logger.info(` ✅ Video stream finished`);
            res.end();
            return;
        }
        logger.error(` ❌ FFmpeg failed with code ${code}`);
        logger.error(` FFmpeg stderr: ${stderrOutput.slice(-500)}`);
        if (mode !== 'full' && !res.headersSent) {
            logger.warn(` ↩️ Rewrap failed, falling back to a full re-encode`);
            res.setHeader('X-Video-Start', String(start)); // a re-encode starts exactly where asked
            streamVideo(req, res, filePath, 'full', start);
        } else if (!res.headersSent) {
            res.status(500).send('Video transcoding failed');
        } else {
            res.destroy();
        }
    });

    ffmpeg.on('error', (error) => {
        clearTimeout(killTimer);
        logger.error(` ❌ Transcoding error: ${error.message}`);
        if (done) return;
        done = true;
        if (!res.headersSent) {
            res.status(500).send(`Transcoding error: ${error.message}`);
        }
    });

    // A seek or a closed player abandons the stream: stop ffmpeg so it burns no more CPU
    res.on('close', () => {
        if (res.writableFinished || done) return;
        logger.info(` 🛑 Client closed connection, stopping transcode`);
        done = true;
        clearTimeout(killTimer);
        ffmpeg.kill('SIGKILL');
    });
}

// Whole-file stream for players without Media Source Extensions
async function serveVideoTranscode(req, res) {
    logger.info(` GET /video-transcode - file: "${req.query.path}"`);
    const filePath = resolveVideoRequest(req, res);
    if (!filePath) return;
    try {
        const mode = planTranscode(await checkVideoCodec(filePath));
        logger.info(` 🔄 Playback via ${mode}: ${filePath}`);
        streamVideo(req, res, filePath, mode, 0);
    } catch (error) {
        logger.error(` ❌ Video transcoding error: ${error.message}`);
        res.status(500).send(`Video transcoding error: ${error.message}`);
    }
}

// Same stream from a given second on, for seeking inside the MSE player
async function serveVideoStream(req, res) {
    const start = parseFloat(req.query.start);
    logger.info(` GET /video-stream - file: "${req.query.path}" start: ${start || 0}`);
    const filePath = resolveVideoRequest(req, res);
    if (!filePath) return;
    try {
        const mode = planTranscode(await checkVideoCodec(filePath));
        const at = Number.isFinite(start) && start > 0 ? start : 0;
        res.setHeader('X-Video-Start', String(await findStartPoint(filePath, mode, at)));
        streamVideo(req, res, filePath, mode, at);
    } catch (error) {
        logger.error(` ❌ Video stream error: ${error.message}`);
        res.status(500).send(`Video stream error: ${error.message}`);
    }
}

// What the MSE player needs before it starts: duration and the type of the stream
async function serveVideoStreamInfo(req, res) {
    const filePath = resolveVideoRequest(req, res);
    if (!filePath) return;
    try {
        const info = await checkVideoCodec(filePath);
        const mode = planTranscode(info);
        if (!info.success || !info.format.duration) {
            return res.status(422).json({ error: 'Could not read the video duration' });
        }
        res.json({ duration: info.format.duration, mode, mime: streamMime(info, mode) });
    } catch (error) {
        res.status(500).json({ error: error.message });
    }
}

/**
 * Chapter markers of a video ({title, start, end} in seconds, rounded to the millisecond), from
 * ffprobe. A video without chapters, or no ffprobe, gives an empty list.
 * @param {string} filePath
 * @returns {Promise<Array<{title: string, start: number, end: number}>>}
 */
function readVideoChapters(filePath) {
    return new Promise((resolve) => {
        execFile('ffprobe', ['-v', 'quiet', '-print_format', 'json', '-show_chapters', filePath],
            { timeout: 60000, maxBuffer: 16 * 1024 * 1024, windowsHide: true },
            (error, stdout) => {
                if (error) return resolve([]);
                let parsed;
                try {
                    parsed = JSON.parse(stdout);
                } catch (e) {
                    return resolve([]);
                }
                const seconds = (v) => {
                    const n = parseFloat(v);
                    return Number.isFinite(n) ? Math.round(n * 1000) / 1000 : 0;
                };
                const chapters = (parsed.chapters || []).map((c, i) => {
                    const title = c.tags && typeof c.tags.title === 'string' ? c.tags.title.trim() : '';
                    return { title: title || `Chapter ${i + 1}`, start: seconds(c.start_time), end: seconds(c.end_time) };
                });
                resolve(chapters);
            });
    });
}

// GET /api/video-chapters: the chapter list the player's table of contents shows (T)
async function serveVideoChapters(req, res) {
    const filePath = resolveVideoRequest(req, res);
    if (!filePath) return;
    res.json({ chapters: await readVideoChapters(filePath) });
}

// Convert SRT subtitle format to WebVTT format
function convertSRTtoVTT(srtContent) {
    // Start with WebVTT header
    let vtt = 'WEBVTT\n\n';
    
    // Replace SRT timestamps with VTT format (comma to dot)
    // SRT: 00:00:20,000 --> 00:00:24,400
    // VTT: 00:00:20.000 --> 00:00:24.400
    vtt += srtContent.replace(/(\d{2}:\d{2}:\d{2}),(\d{3})/g, '$1.$2');
    
    return vtt;
}

async function serveSubtitle(req, res) {
    const requestedFileRaw = req.query.path;
    logger.info(` GET /subtitle - path: "${requestedFileRaw}"`);

    if (!requestedFileRaw || typeof requestedFileRaw !== 'string') {
        logger.warn(` ❌ Subtitle path is required`);
        return res.status(400).send('Subtitle path is required');
    }

    // Always resolve against config.baseDir (even if user sends absolute paths)
    const requestedFile = requestedFileRaw.replace(/^[/\\]+/, '');
    const filePath = path.join(config.baseDir, requestedFile);

    if (!filePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Forbidden subtitle access: ${filePath}`);
        return res.status(403).send('Forbidden');
    }

    const ext = path.extname(filePath).toLowerCase();
    if (ext !== '.srt' && ext !== '.vtt') {
        logger.warn(` ❌ Not a subtitle file: ${filePath}`);
        return res.status(400).send('Only SRT and VTT subtitle files are supported');
    }

    try {
        if (!fs.existsSync(filePath)) {
            logger.warn(` ❌ Subtitle file not found: ${filePath}`);
            return res.status(404).send('Subtitle file not found');
        }

        const content = await fsp.readFile(filePath, 'utf8');

        // Convert SRT to VTT if needed
        let subtitleContent = content;
        if (ext === '.srt') {
            logger.info(` 🔄 Converting SRT to WebVTT format`);
            subtitleContent = convertSRTtoVTT(content);
        }

        // Set proper content-type for WebVTT
        res.setHeader('Content-Type', 'text/vtt; charset=utf-8');
        res.setHeader('Cache-Control', 'public, max-age=3600');
        res.send(subtitleContent);

        logger.info(` ✅ Subtitle served successfully`);
    } catch (error) {
        logger.error(` ❌ Subtitle serving error: ${error.message}`);
        res.status(500).send(`Subtitle error: ${error.message}`);
    }
}

// Validate PDF file integrity using ghostscript
async function validatePdf(req, res) {
    const requestedFile = req.query.path;
    logger.info(` GET /api/validate-pdf - path: "${requestedFile}"`);
    
    if (!requestedFile) {
        return res.status(400).json({ error: 'File path is required' });
    }
    
    // Decode URI component to handle special characters
    let decodedPath;
    try {
        decodedPath = decodeURIComponent(requestedFile);
    } catch (e) {
        decodedPath = requestedFile;
    }
    
    const filePath = path.join(config.baseDir, decodedPath);
    
    if (!filePath.startsWith(config.baseDir)) {
        return res.status(403).json({ error: 'Forbidden' });
    }
    
    if (path.extname(filePath).toLowerCase() !== '.pdf') {
        return res.status(400).json({ error: 'Not a PDF file' });
    }
    
    try {
        // Check if file exists
        if (!fs.existsSync(filePath)) {
            return res.status(404).json({ 
                valid: false,
                error: 'File not found',
                diagnosis: 'The PDF file does not exist at the specified path.'
            });
        }
        
        // Get file stats
        const stats = fs.statSync(filePath);
        const fileSizeMB = (stats.size / 1024 / 1024).toFixed(2);
        
        // Run ghostscript validation
        const gsResult = await new Promise((resolve) => {
            const timeout = setTimeout(() => {
                resolve({
                    valid: false,
                    error: 'Validation timeout',
                    diagnosis: 'PDF validation took too long. The file may be extremely large or corrupted.'
                });
            }, 30000); // 30 second timeout
            
            exec(`gs -dNODISPLAY -dBATCH -dNOPAUSE -sDEVICE=nullpage "${filePath}" 2>&1`, 
                { timeout: 25000 },
                (error, stdout, stderr) => {
                    clearTimeout(timeout);
                    const output = stdout + stderr;
                    
                    // Parse ghostscript output for specific errors
                    const issues = [];
                    let severity = 'ok';
                    
                    if (output.includes('Catalog dictionary not located')) {
                        issues.push('Missing catalog dictionary - PDF structure is severely damaged');
                        severity = 'critical';
                    }
                    if (output.includes('no startxref token found')) {
                        issues.push('Missing cross-reference table - file may be truncated or incomplete');
                        severity = 'critical';
                    }
                    if (output.includes('xref table was repaired')) {
                        issues.push('Cross-reference table was corrupted and required repair');
                        if (severity !== 'critical') severity = 'warning';
                    }
                    if (output.includes("Couldn't initialise file")) {
                        issues.push('PDF cannot be initialized - file is unreadable');
                        severity = 'critical';
                    }
                    if (output.includes('Error: Cannot find a \'startxref\'')) {
                        issues.push('Cannot locate PDF start marker - file structure is broken');
                        severity = 'critical';
                    }
                    if (output.includes('This file had errors')) {
                        if (severity !== 'critical') severity = 'warning';
                    }
                    if (output.includes('encrypted') || output.includes('password')) {
                        issues.push('PDF is password protected or encrypted');
                        severity = 'protected';
                    }
                    if (output.includes('No pages will be processed')) {
                        issues.push('No readable pages found in the PDF');
                        severity = 'critical';
                    }
                    
                    // Determine diagnosis message
                    let diagnosis = '';
                    let recommendation = '';
                    
                    if (severity === 'critical') {
                        diagnosis = 'This PDF is severely corrupted and cannot be displayed.';
                        recommendation = 'Re-download the file from the original source. The current file appears to be incomplete or damaged during transfer.';
                    } else if (severity === 'protected') {
                        diagnosis = 'This PDF is password protected.';
                        recommendation = 'You need the password to view this file, or obtain an unprotected version.';
                    } else if (severity === 'warning') {
                        diagnosis = 'This PDF has minor issues but may still be viewable.';
                        recommendation = 'Try opening the file anyway. If it fails, consider re-downloading.';
                    } else {
                        diagnosis = 'PDF structure appears valid.';
                        recommendation = '';
                    }
                    
                    resolve({
                        valid: severity === 'ok' || severity === 'warning',
                        severity: severity,
                        issues: issues,
                        diagnosis: diagnosis,
                        recommendation: recommendation,
                        fileSize: `${fileSizeMB} MB`,
                        gsOutput: output.slice(0, 1000) // First 1000 chars of output for debugging
                    });
                }
            );
        });
        
        logger.info(` PDF validation result: ${gsResult.severity} - ${gsResult.issues.length} issues`);
        res.json(gsResult);
        
    } catch (error) {
        logger.error(` ❌ PDF validation error: ${error.message}`);
        res.status(500).json({ 
            valid: false,
            error: 'Validation failed',
            diagnosis: `Error during validation: ${error.message}`
        });
    }
}

// Disk-based thumbnail cache in .browser/.thumbs/
const crypto = require('crypto');

function getThumbsCacheDir() {
    const thumbsDir = path.join(config.baseDir, '.browser', '.thumbs');
    if (!fs.existsSync(thumbsDir)) {
        fs.mkdirSync(thumbsDir, { recursive: true });
    }
    return thumbsDir;
}

function getThumbnailCachePath(filePath, position) {
    const hash = crypto.createHash('md5').update(`${filePath}:${position}`).digest('hex');
    const ext = '.jpg';
    return path.join(getThumbsCacheDir(), `${hash}${ext}`);
}

function getThumbnailCacheMetaPath(filePath, position) {
    const hash = crypto.createHash('md5').update(`${filePath}:${position}`).digest('hex');
    return path.join(getThumbsCacheDir(), `${hash}.meta`);
}

// Check if cached thumbnail is valid (exists and source file hasn't changed)
function getCachedThumbnail(filePath, position, sourceMtime) {
    try {
        const cachePath = getThumbnailCachePath(filePath, position);
        const metaPath = getThumbnailCacheMetaPath(filePath, position);

        if (fs.existsSync(cachePath) && fs.existsSync(metaPath)) {
            const meta = JSON.parse(fs.readFileSync(metaPath, 'utf8'));
            if (meta.sourceMtime === sourceMtime) {
                return fs.readFileSync(cachePath);
            }
        }
    } catch (e) {
        // Cache miss or error
    }
    return null;
}

// Save thumbnail to disk cache
function saveThumbnailToCache(filePath, position, buffer, sourceMtime) {
    try {
        const cachePath = getThumbnailCachePath(filePath, position);
        const metaPath = getThumbnailCacheMetaPath(filePath, position);

        fs.writeFileSync(cachePath, buffer);
        fs.writeFileSync(metaPath, JSON.stringify({
            sourcePath: filePath,
            position: position,
            sourceMtime: sourceMtime,
            createdAt: Date.now()
        }));

        logger.info(` 💾 Thumbnail cached: ${path.basename(filePath)}`);
    } catch (e) {
        logger.error(` ❌ Failed to cache thumbnail: ${e.message}`);
    }
}

// Generate video thumbnail at specified position (default 50%)
async function serveVideoThumbnail(req, res) {
    const requestedFile = req.query.path;
    const position = parseFloat(req.query.position) || 0.5; // Default to 50%

    logger.info(` GET /video-thumbnail - file: "${requestedFile}", position: ${position * 100}%`);

    if (!requestedFile) {
        return res.status(400).send('File path is required');
    }

    let decodedPath;
    try {
        decodedPath = decodeURIComponent(requestedFile);
    } catch (e) {
        decodedPath = requestedFile;
    }

    const filePath = path.join(config.baseDir, decodedPath);

    if (!filePath.startsWith(config.baseDir)) {
        return res.status(403).send('Forbidden');
    }

    const ext = path.extname(filePath).toLowerCase();
    const videoExtensions = ['.mp4', '.avi', '.mov', '.mkv', '.webm', '.mpg', '.mpeg', '.wmv', '.m4v', '.flv', '.3gp', '.ts', '.mts', '.m2ts'];
    if (!videoExtensions.includes(ext)) {
        return res.status(400).send('Not a video file');
    }

    try {
        const stats = fs.statSync(filePath);
        const mtimeMs = stats.mtime.getTime();

        // Check disk cache first
        const cachedBuffer = getCachedThumbnail(decodedPath, position, mtimeMs);
        if (cachedBuffer) {
            logger.info(` ⚡ Video thumbnail DISK cache HIT`);
            res.setHeader('Content-Type', 'image/jpeg');
            res.setHeader('X-Thumbnail-Cache', 'DISK-HIT');
            res.setHeader('Cache-Control', 'public, max-age=86400');
            return res.send(cachedBuffer);
        }

        const thumbKey = `${filePath}:${position}`;
        if (pendingThumbnails.has(thumbKey)) {
            const buffer = await pendingThumbnails.get(thumbKey);
            res.setHeader('Content-Type', 'image/jpeg');
            res.setHeader('X-Thumbnail-Cache', 'WAIT-HIT');
            res.setHeader('Cache-Control', 'public, max-age=86400');
            return res.send(buffer);
        }

        const genPromise = runThumbTask(async () => {
            // Re-check disk cache once slot is acquired
            const recheck = getCachedThumbnail(decodedPath, position, mtimeMs);
            if (recheck) return recheck;

            // Get video duration using ffprobe
            const { promisify } = require('util');
            const execAsync = promisify(exec);

            let probeResult;
            try {
                probeResult = await execAsync(
                    `ffprobe -v quiet -print_format json -show_format "${filePath}"`
                );
            } catch (probeError) {
                logger.error(` ❌ ffprobe failed for ${path.basename(filePath)}: ${probeError.message}`);
                const err = new Error('Video file is corrupted or incomplete');
                err.statusCode = 422;
                throw err;
            }
            
            let probeInfo;
            try {
                probeInfo = JSON.parse(probeResult.stdout);
            } catch (parseError) {
                const err = new Error('Could not parse video metadata');
                err.statusCode = 422;
                throw err;
            }
            
            const duration = parseFloat(probeInfo.format?.duration) || 0;

            if (duration === 0) {
                const err = new Error('Could not determine video duration - file may be corrupted');
                err.statusCode = 422;
                throw err;
            }

            // Calculate timestamp at specified position
            const seekTime = Math.floor(duration * position);

            logger.info(` 🎬 Generating thumbnail at ${seekTime}s of ${duration}s total`);

            // Generate thumbnail using ffmpeg
            const buffer = await new Promise((resolve, reject) => {
                const chunks = [];
                const ffmpeg = spawn('ffmpeg', [
                    '-ss', seekTime.toString(),
                    '-i', filePath,
                    '-vframes', '1',
                    '-vf', 'scale=320:-1',
                    '-f', 'image2',
                    '-c:v', 'mjpeg',
                    '-q:v', '3',
                    '-'
                ]);

                ffmpeg.stdout.on('data', (chunk) => chunks.push(chunk));
                ffmpeg.stderr.on('data', () => {}); // Ignore stderr

                ffmpeg.on('close', (code) => {
                    if (code === 0 && chunks.length > 0) {
                        resolve(Buffer.concat(chunks));
                    } else {
                        reject(new Error(`FFmpeg exited with code ${code}`));
                    }
                });

                ffmpeg.on('error', reject);

                // Timeout after 30 seconds
                setTimeout(() => {
                    ffmpeg.kill('SIGKILL');
                    reject(new Error('Thumbnail generation timeout'));
                }, 30000).unref?.();
            });

            // Save to disk cache
            saveThumbnailToCache(decodedPath, position, buffer, mtimeMs);
            return buffer;
        });

        pendingThumbnails.set(thumbKey, genPromise);
        let buffer;
        try {
            buffer = await genPromise;
        } finally {
            pendingThumbnails.delete(thumbKey);
        }

        logger.info(` ✅ Thumbnail generated (${buffer.length} bytes)`);

        res.setHeader('Content-Type', 'image/jpeg');
        res.setHeader('X-Thumbnail-Cache', 'MISS');
        res.setHeader('Cache-Control', 'public, max-age=86400');
        res.send(buffer);

    } catch (error) {
        if (error.statusCode === 422) {
            return res.status(422).send(error.message);
        }
        logger.error(` ❌ Video thumbnail error: ${error.message}`);
        res.status(500).send(`Thumbnail generation error: ${error.message}`);
    }
}

// Get directory contents with metadata for library view
async function serveDirectoryLibrary(req, res) {
    const requestedPath = req.query.path || '';

    logger.info(` GET /api/library - path: "${requestedPath}"`);

    const unsafePath = path.join(config.baseDir, requestedPath);

    if (!unsafePath.startsWith(config.baseDir)) {
        return res.status(403).send('Forbidden');
    }

    let dirPath;
    try {
        dirPath = realPath(unsafePath);
    } catch (e) {
        return res.status(404).send('Directory not found');
    }

    if (!dirPath.startsWith(getBaseReal())) {
        return res.status(403).send('Forbidden');
    }

    try {
        const entries = await fsp.readdir(dirPath, { withFileTypes: true });
        const filteredEntries = entries.filter(entry => entry.name !== '.browser');

        const results = await mapWithConcurrency(filteredEntries, STAT_CONCURRENCY, async entry => {
            const entryPath = path.join(dirPath, entry.name);
            try {
                if (entry.isDirectory()) {
                    const stat = await fsp.stat(entryPath);
                    return {
                        name: entry.name,
                        isDirectory: true,
                        size: null,
                        modified: stat.mtime.toISOString(),
                        thumbnailType: 'directory',
                        extension: ''
                    };
                }

                const stat = await fsp.stat(entryPath);
                const ext = path.extname(entry.name).toLowerCase();

                // Determine file type for thumbnail generation
                const videoExts = ['.mp4', '.avi', '.mov', '.mkv', '.webm', '.mpg', '.mpeg', '.wmv', '.m4v', '.flv'];
                const imageExts = ['.jpg', '.jpeg', '.jfif', '.pjpeg', '.pjp', '.png', '.gif', '.webp', '.bmp'];
                const pdfExts = ['.pdf'];
                const comicExts = ['.cbz', '.cbr'];
                const epubExts = ['.epub'];
                const docxExts = ['.docx', '.doc'];

                let thumbnailType = 'generic';
                if (videoExts.includes(ext)) thumbnailType = 'video';
                else if (imageExts.includes(ext)) thumbnailType = 'image';
                else if (pdfExts.includes(ext)) thumbnailType = 'pdf';
                else if (comicExts.includes(ext)) thumbnailType = 'comic';
                else if (epubExts.includes(ext)) thumbnailType = 'epub';
                else if (docxExts.includes(ext)) thumbnailType = 'docx';
                else if (BLEND_EXTS.includes(ext)) thumbnailType = 'blend';
                else if (MODEL_EXTS.includes(ext)) thumbnailType = 'model';

                return {
                    name: entry.name,
                    isDirectory: entry.isDirectory(),
                    size: entry.isDirectory() ? null : stat.size,
                    modified: stat.mtime.toISOString(),
                    thumbnailType: entry.isDirectory() ? 'directory' : thumbnailType,
                    extension: ext.substring(1)
                };
            } catch (e) {
                return null;
            }
        });

        const files = results.filter(f => f !== null);

        res.json({
            path: requestedPath,
            files: files,
            totalFiles: files.length
        });

    } catch (error) {
        logger.error(` ❌ Library error: ${error.message}`);
        res.status(500).send(error.toString());
    }
}

// DOCX thumbnail preview - extracts embedded thumbnail or generates one
async function serveDocxPreview(req, res) {
    const requestedFile = req.query.path;
    logger.info(` GET /docx-preview - file: "${requestedFile}"`);
    
    if (!requestedFile) {
        return res.status(400).json({ error: 'File path is required' });
    }
    
    const filePath = path.join(config.baseDir, requestedFile);
    
    if (!filePath.startsWith(getBaseReal()) && !filePath.startsWith(config.baseDir)) {
        return res.status(403).json({ error: 'Forbidden' });
    }
    
    if (!fs.existsSync(filePath)) {
        return res.status(404).json({ error: 'File not found' });
    }
    
    const ext = path.extname(filePath).toLowerCase();
    if (ext !== '.docx' && ext !== '.doc') {
        return res.status(400).json({ error: 'Not a Word document' });
    }
    
    try {
        // DOCX files are ZIP archives - try to extract embedded thumbnail
        if (ext === '.docx') {
            const thumbnail = await extractDocxThumbnail(filePath);
            if (thumbnail) {
                res.setHeader('Content-Type', thumbnail.mimeType);
                res.setHeader('Cache-Control', 'public, max-age=86400');
                res.send(thumbnail.data);
                return;
            }
        }

        // Fallback: a text card built from the first paragraphs
        const text = ext === '.docx' ? await extractDocxText(filePath) : null;
        if (text) {
            res.setHeader('Content-Type', 'image/svg+xml');
            res.setHeader('Cache-Control', 'public, max-age=86400');
            res.send(buildDocxTextPreviewSvg(text));
            return;
        }

        logger.info(` ⚠️ No thumbnail generated for DOCX: ${requestedFile}`);
        res.status(404).json({ error: 'No thumbnail available' });
        
    } catch (error) {
        logger.error(` ❌ DOCX preview error: ${error.message}`);
        res.status(500).json({ error: error.message });
    }
}

// Extract embedded thumbnail from DOCX file (stored in docProps/thumbnail.*)
async function extractDocxThumbnail(filePath) {
    return new Promise((resolve) => {
        yauzl.open(filePath, { lazyEntries: true }, (err, zipfile) => {
            if (err) {
                logger.info(` ⚠️ Failed to open DOCX as ZIP: ${err.message}`);
                resolve(null);
                return;
            }
            
            let found = false;
            
            zipfile.readEntry();
            zipfile.on('entry', (entry) => {
                if (!entry || !entry.fileName) {
                    zipfile.readEntry();
                    return;
                }
                
                // Look for thumbnail in docProps folder
                const fileName = entry.fileName.toLowerCase();
                if (fileName.startsWith('docprops/thumbnail.') || 
                    fileName === 'thumbnail.jpeg' || 
                    fileName === 'thumbnail.png' ||
                    fileName === 'docprops/thumbnail.jpeg' ||
                    fileName === 'docprops/thumbnail.png' ||
                    fileName === 'docprops/thumbnail.wmf' ||
                    fileName === 'docprops/thumbnail.emf') {
                    
                    found = true;
                    logger.info(` ✅ Found DOCX thumbnail: ${entry.fileName}`);
                    
                    zipfile.openReadStream(entry, (streamErr, readStream) => {
                        if (streamErr) {
                            resolve(null);
                            return;
                        }
                        
                        const chunks = [];
                        readStream.on('data', chunk => chunks.push(chunk));
                        readStream.on('end', () => {
                            const data = Buffer.concat(chunks);
                            let mimeType = 'image/jpeg';
                            if (fileName.endsWith('.png')) mimeType = 'image/png';
                            else if (fileName.endsWith('.wmf')) mimeType = 'image/x-wmf';
                            else if (fileName.endsWith('.emf')) mimeType = 'image/x-emf';
                            
                            resolve({ data, mimeType });
                        });
                        readStream.on('error', () => resolve(null));
                    });
                } else {
                    zipfile.readEntry();
                }
            });
            
            zipfile.on('end', () => {
                if (!found) {
                    logger.info(` ⚠️ No thumbnail found in DOCX`);
                    resolve(null);
                }
            });
            
            zipfile.on('error', () => resolve(null));
        });
    });
}

module.exports = {
    serveBrowseRequest,
    serveFileList,
    serveFile,
    getPdfInfo,
    servePdfPreview,
    serveVideoTranscode,
    serveVideoStream,
    serveVideoStreamInfo,
    serveVideoChapters,
    serveSubtitle,
    validatePdf,
    serveVideoThumbnail,
    serveDirectoryLibrary,
    serveDocxPreview
};