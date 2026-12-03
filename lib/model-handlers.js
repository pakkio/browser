/**
 * 3D models: the preview image Blender stores inside .blend files, and .blend → GLB conversion
 * through a local Blender install so the browser can show the model itself. Other formats
 * (glTF/GLB, FBX, Collada, OBJ, STL, PLY, 3MF) are read straight from /files by the viewer.
 */
const fs = require('fs');
const os = require('os');
const path = require('path');
const crypto = require('crypto');
const zlib = require('zlib');
const { execFile } = require('child_process');
const config = require('./config');
const logger = require('./logger');

const MODEL_EXTS = ['.glb', '.gltf', '.fbx', '.dae', '.obj', '.stl', '.ply', '.3mf'];
const BLEND_EXTS = ['.blend'];

/** Decompressed bytes read before giving up on finding the preview block. */
const BLEND_HEAD_LIMIT = 8 * 1024 * 1024;
const CONVERT_TIMEOUT_MS = 5 * 60 * 1000;

// ---------------------------------------------------------------------------------------------
// .blend preview

/**
 * The preview image in the decompressed start of a .blend file.
 * Header: "BLENDER" then either the legacy form ('_'|'-' pointer size, 'v'|'V' endianness,
 * 3-digit version: 12 bytes) or, since Blender 5.0, "17-01v0500" (header size, file format
 * version, endianness, version). Blocks start with a header: legacy {code, len, old pointer,
 * SDNA index, count}, format 1 {code, SDNA index, old (8), len (8), count (8)}. The "TEST" block
 * holds int width, int height and width*height RGBA pixels, bottom row first.
 * @param {Buffer} buf
 * @returns {{width:number,height:number,rgba:Buffer}|null|undefined} null when the file has no
 *   preview, undefined when buf ends before it is known (more data needed)
 */
function parseBlendThumbnail(buf) {
    if (buf.length < 12) return undefined;
    if (buf.toString('latin1', 0, 7) !== 'BLENDER') return null;
    let headerSize, ptrSize, little, large;
    const c7 = buf[7];
    if (c7 === 0x5f || c7 === 0x2d) { // '_' 4-byte pointers, '-' 8-byte
        headerSize = 12;
        ptrSize = c7 === 0x5f ? 4 : 8;
        little = buf[8] === 0x76; // 'v'
        large = false;
    } else if (c7 >= 0x30 && c7 <= 0x39) {
        headerSize = parseInt(buf.toString('latin1', 7, 9), 10);
        if (buf.length < headerSize) return undefined;
        const format = parseInt(buf.toString('latin1', 10, 12), 10);
        if (format !== 1) return null;
        ptrSize = 8;
        little = buf[12] === 0x76;
        large = true;
    } else {
        return null;
    }
    const i32 = (o) => (little ? buf.readInt32LE(o) : buf.readInt32BE(o));
    const i64 = (o) => Number(little ? buf.readBigInt64LE(o) : buf.readBigInt64BE(o));
    const bheadSize = large ? 32 : 16 + ptrSize;

    let off = headerSize;
    for (;;) {
        if (off + bheadSize > buf.length) return undefined;
        const code = buf.toString('latin1', off, off + 4);
        const len = large ? i64(off + 16) : i32(off + 4);
        const data = off + bheadSize;
        if (code === 'TEST') {
            if (data + 8 > buf.length) return undefined;
            const width = i32(data);
            const height = i32(data + 4);
            if (width <= 0 || height <= 0 || width > 2048 || height > 2048 || len < 8 + width * height * 4) return null;
            const end = data + 8 + width * height * 4;
            if (end > buf.length) return undefined;
            // Stored bottom row first: flip so the first row is the top
            const src = buf.subarray(data + 8, end);
            const rgba = Buffer.alloc(src.length);
            const row = width * 4;
            for (let y = 0; y < height; y++) src.copy(rgba, y * row, (height - 1 - y) * row, (height - y) * row);
            return { width, height, rgba };
        }
        // The preview comes before the scene data; past these it is not there
        if (code === 'ENDB' || code === 'DNA1' || code === 'GLOB' || len < 0) return null;
        off = data + len;
    }
}

/** Decompressor for a .blend file's first bytes, or null when it is stored plainly. */
function blendDecompressor(magic) {
    if (magic[0] === 0x1f && magic[1] === 0x8b) return zlib.createGunzip();
    if (magic.readUInt32LE(0) === 0xfd2fb528) {
        if (typeof zlib.createZstdDecompress !== 'function') throw new Error('zstd-compressed .blend needs Node.js 22.15 or newer');
        return zlib.createZstdDecompress();
    }
    return null;
}

/** Preview of a .blend file (see parseBlendThumbnail), reading only as much as it needs. */
async function readBlendThumbnail(filePath) {
    const fh = await fs.promises.open(filePath, 'r');
    let magic;
    try {
        magic = Buffer.alloc(4);
        await fh.read(magic, 0, 4, 0);
    } finally {
        await fh.close();
    }
    const decompressor = blendDecompressor(magic);
    const input = fs.createReadStream(filePath, { highWaterMark: 256 * 1024 });
    const stream = decompressor ? input.pipe(decompressor) : input;
    const chunks = [];
    let total = 0;
    try {
        for await (const chunk of stream) {
            chunks.push(chunk);
            total += chunk.length;
            const result = parseBlendThumbnail(chunks.length === 1 ? chunks[0] : Buffer.concat(chunks, total));
            if (result !== undefined) return result;
            if (total >= BLEND_HEAD_LIMIT) return null;
        }
    } finally {
        input.destroy();
        if (decompressor) decompressor.destroy();
    }
    return null;
}

const CRC_TABLE = (() => {
    const t = new Uint32Array(256);
    for (let n = 0; n < 256; n++) {
        let c = n;
        for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        t[n] = c >>> 0;
    }
    return t;
})();

function crc32(bufs) {
    let c = 0xffffffff;
    for (const buf of bufs) for (const b of buf) c = CRC_TABLE[(c ^ b) & 0xff] ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
}

function adler32(buf) {
    let a = 1, b = 0;
    for (let i = 0; i < buf.length; i++) {
        a = (a + buf[i]) % 65521;
        b = (b + a) % 65521;
    }
    return ((b << 16) | a) >>> 0;
}

/**
 * RGBA → PNG with stored (uncompressed) deflate blocks: the previews are small, and the bytes
 * are the same whichever server writes them.
 */
function encodePng(width, height, rgba) {
    const raw = Buffer.alloc(height * (width * 4 + 1));
    for (let y = 0; y < height; y++) {
        raw[y * (width * 4 + 1)] = 0; // filter: none
        rgba.copy(raw, y * (width * 4 + 1) + 1, y * width * 4, (y + 1) * width * 4);
    }
    const parts = [Buffer.from([0x78, 0x01])];
    for (let off = 0; off < raw.length; off += 65535) {
        const block = raw.subarray(off, Math.min(off + 65535, raw.length));
        const head = Buffer.alloc(5);
        head[0] = off + block.length >= raw.length ? 1 : 0; // last block
        head.writeUInt16LE(block.length, 1);
        head.writeUInt16LE(~block.length & 0xffff, 3);
        parts.push(head, block);
    }
    const tail = Buffer.alloc(4);
    tail.writeUInt32BE(adler32(raw), 0);
    parts.push(tail);
    const idat = Buffer.concat(parts);

    const chunk = (type, data) => {
        const len = Buffer.alloc(4);
        len.writeUInt32BE(data.length, 0);
        const t = Buffer.from(type, 'latin1');
        const crc = Buffer.alloc(4);
        crc.writeUInt32BE(crc32([t, data]), 0);
        return Buffer.concat([len, t, data, crc]);
    };
    const ihdr = Buffer.alloc(13);
    ihdr.writeUInt32BE(width, 0);
    ihdr.writeUInt32BE(height, 4);
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // RGBA
    return Buffer.concat([
        Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]),
        chunk('IHDR', ihdr),
        chunk('IDAT', idat),
        chunk('IEND', Buffer.alloc(0)),
    ]);
}

// ---------------------------------------------------------------------------------------------
// Request helpers

function realPath(p) {
    try {
        return fs.realpathSync.native(p);
    } catch {
        return fs.realpathSync(p);
    }
}

function baseReal() {
    try {
        return realPath(config.baseDir);
    } catch {
        return config.baseDir;
    }
}

/**
 * The file a request names, checked to stay inside the served root and to be a .blend file.
 * Sends the error response and returns null when it is not usable.
 */
function blendFileFor(req, res) {
    const requested = req.query.path;
    if (!requested) {
        res.status(400).json({ error: 'File path is required' });
        return null;
    }
    const joined = path.join(config.baseDir, requested);
    if (!joined.startsWith(config.baseDir)) {
        res.status(403).json({ error: 'Forbidden' });
        return null;
    }
    let full;
    try {
        full = realPath(joined);
    } catch {
        res.status(404).json({ error: 'File not found' });
        return null;
    }
    if (!full.startsWith(baseReal())) {
        res.status(403).json({ error: 'Forbidden' });
        return null;
    }
    if (!BLEND_EXTS.includes(path.extname(full).toLowerCase())) {
        res.status(400).json({ error: 'Not a Blender file' });
        return null;
    }
    return full;
}

// GET /blend-preview?path= : the preview image Blender saved in the file, as PNG
async function serveBlendPreview(req, res) {
    const full = blendFileFor(req, res);
    if (!full) return;
    let thumb;
    try {
        thumb = await readBlendThumbnail(full);
    } catch (e) {
        logger.info(` ⚠️ Blend preview failed: ${e.message}`);
        thumb = null;
    }
    if (!thumb) return res.status(404).json({ error: 'No preview stored in this file' });
    res.setHeader('Content-Type', 'image/png');
    res.setHeader('Cache-Control', 'public, max-age=86400');
    res.send(encodePng(thumb.width, thumb.height, thumb.rgba));
}

// ---------------------------------------------------------------------------------------------
// .blend → GLB through Blender

let blenderCache;

/** Blender's executable: BLENDER_PATH, then PATH, then the usual install folders. */
function findBlender() {
    if (blenderCache !== undefined) return blenderCache;
    const exe = process.platform === 'win32' ? 'blender.exe' : 'blender';
    const candidates = [];
    if (process.env.BLENDER_PATH) candidates.push(process.env.BLENDER_PATH);
    for (const dir of (process.env.PATH || '').split(path.delimiter)) if (dir) candidates.push(path.join(dir, exe));
    if (process.platform === 'win32') {
        for (const root of [process.env.ProgramFiles, process.env['ProgramFiles(x86)']].filter(Boolean)) {
            const foundation = path.join(root, 'Blender Foundation');
            let versions = [];
            try {
                versions = fs.readdirSync(foundation);
            } catch { /* not installed there */ }
            // Newest first: "Blender 5.2" before "Blender 4.5"
            versions.sort((a, b) => b.localeCompare(a, undefined, { numeric: true }));
            for (const v of versions) candidates.push(path.join(foundation, v, exe));
        }
    } else if (process.platform === 'darwin') {
        candidates.push('/Applications/Blender.app/Contents/MacOS/Blender');
    } else {
        candidates.push('/usr/bin/blender', '/snap/bin/blender', '/usr/local/bin/blender');
    }
    blenderCache = candidates.find(c => {
        try {
            return fs.statSync(c).isFile();
        } catch {
            return false;
        }
    }) || null;
    return blenderCache;
}

const EXPORT_SCRIPT = [
    'import bpy, sys',
    'out = sys.argv[sys.argv.index("--") + 1]',
    'bpy.ops.export_scene.gltf(filepath=out, export_format="GLB", export_apply=True, export_yup=True)',
].join('\n');

const conversions = new Map();

function convertBlend(blender, source, target) {
    const tmp = `${target}.${process.pid}.tmp.glb`;
    return new Promise((resolve, reject) => {
        execFile(blender, ['-b', source, '--factory-startup', '--python-expr', EXPORT_SCRIPT, '--', tmp],
            {
                timeout: CONVERT_TIMEOUT_MS, windowsHide: true, maxBuffer: 16 * 1024 * 1024,
                // A private settings folder: the user's own Blender preferences and add-ons stay untouched
                env: { ...process.env, BLENDER_USER_RESOURCES: path.join(os.homedir(), '.browser', 'blender-profile') },
            },
            (err, stdout, stderr) => {
                if (!err && fs.existsSync(tmp)) {
                    fs.renameSync(tmp, target);
                    return resolve();
                }
                fs.rmSync(tmp, { force: true });
                const tail = `${stderr || ''}${stdout || ''}`.trim().split('\n').slice(-3).join(' ');
                reject(new Error(err && err.killed ? 'Blender took too long to convert the file' : `Blender could not export the file${tail ? `: ${tail}` : ''}`));
            });
    });
}

// GET /model-convert?path=x.blend : the scene as GLB, converted by Blender and cached
async function serveModelConvert(req, res) {
    const full = blendFileFor(req, res);
    if (!full) return;
    const blender = findBlender();
    if (!blender) {
        return res.status(501).json({ error: 'Blender is not installed on the server (set BLENDER_PATH to its executable)' });
    }
    const stat = fs.statSync(full);
    const key = crypto.createHash('sha1').update(`${full}|${stat.size}|${stat.mtimeMs}`).digest('hex');
    const dir = path.join(os.homedir(), '.browser', 'cache', 'models');
    const target = path.join(dir, `${key}.glb`);
    if (!fs.existsSync(target)) {
        fs.mkdirSync(dir, { recursive: true });
        let job = conversions.get(key);
        if (!job) {
            logger.info(` 🧊 Converting ${path.basename(full)} to GLB with Blender`);
            job = convertBlend(blender, full, target).finally(() => conversions.delete(key));
            conversions.set(key, job);
        }
        try {
            await job;
        } catch (e) {
            logger.error(` ❌ ${e.message}`);
            return res.status(500).json({ error: e.message });
        }
    }
    res.setHeader('Content-Type', 'model/gltf-binary');
    res.setHeader('Cache-Control', 'private, max-age=3600');
    res.sendFile(target);
}

module.exports = {
    MODEL_EXTS,
    BLEND_EXTS,
    parseBlendThumbnail,
    readBlendThumbnail,
    encodePng,
    findBlender,
    serveBlendPreview,
    serveModelConvert,
};
