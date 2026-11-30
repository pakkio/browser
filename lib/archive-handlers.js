const fs = require('fs');
const path = require('path');
const { exec } = require('child_process');
const yauzl = require('yauzl');
const { createExtractorFromFile } = require('node-unrar-js');
const logger = require('./logger');
const tar = require('tar');
const { mimeTypes } = require('./config');
const config = require('./config');

async function serveArchiveContents(req, res, cache) {
    const requestedFile = req.query.path;
    const subPath = req.query.subPath || '';
    logger.info(` GET /archive-contents - file: "${requestedFile}", subPath: "${subPath}"`);
    
    if (!requestedFile) {
        logger.warn(` ❌ Archive contents: File path is required`);
        return res.status(400).send('File path is required');
    }
    
    const filePath = path.join(config.baseDir, requestedFile);
    
    if (!filePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Archive contents: Forbidden access to ${filePath}`);
        return res.status(403).send('Forbidden');
    }
    
    const ext = path.extname(filePath).toLowerCase();
    const isTar = ext === '.tar' || filePath.endsWith('.tar');
    const isTgz = ext === '.tgz' || filePath.endsWith('.tgz');
    const isTarGz = filePath.endsWith('.tar.gz');
    const isOar = ext === '.oar' || filePath.endsWith('.oar');
    // const isGzipped = isTarGz || isTgz; // No longer used
    
    if (!['zip', 'rar', 'tar', 'tgz', 'tar.gz', 'oar'].includes(ext.replace('.', '')) && !isTar && !isTgz && !isTarGz && !isOar) {
        logger.warn(` ❌ Archive contents: Not a supported archive: ${filePath}`);
        return res.status(400).send('Not a supported archive format');
    }
    
    try {
        let contents = [];
        
        if (ext === '.zip') {
            contents = await getZipContents(filePath, subPath, cache);
        } else if (ext === '.rar') {
            contents = await getRarContents(filePath, subPath, cache);
        } else if (isTar || isTgz || isTarGz || isOar) {
            contents = await getTarContents(filePath, subPath, cache);
        }
        
        logger.info(` ✅ Archive contents: Found ${contents.length} items`);
        res.json(contents);
    } catch (error) {
    logger.error(` ❌ Archive contents error:`, error);
    res.status(500).send(`Archive reading error: ${error.message}`);
    }
}

// Archives being listed right now, by full path: { entries, total, bytes, size }
const listing = new Map();

function startListing(filePath) {
    let p = listing.get(filePath);
    if (!p) {
        let size = null;
        try { size = fs.statSync(filePath).size; } catch { /* reported by the listing itself */ }
        p = { entries: 0, total: null, bytes: 0, size, users: 0 };
        listing.set(filePath, p);
    }
    p.users++;
    return p;
}

function endListing(filePath, p) {
    if (--p.users <= 0) listing.delete(filePath);
}

/** GET /api/archive-progress: how far a running /archive-contents listing has got */
function serveArchiveProgress(req, res) {
    const requestedFile = req.query.path;
    if (!requestedFile) return res.status(400).send('File path is required');
    const filePath = path.join(config.baseDir, requestedFile);
    if (!filePath.startsWith(config.baseDir)) return res.status(403).send('Forbidden');
    const p = listing.get(filePath);
    if (!p) return res.json({ active: false, entries: 0, total: null, bytes: 0, size: null });
    res.json({ active: true, entries: p.entries, total: p.total || null, bytes: p.bytes, size: p.size });
}

async function serveArchiveFile(req, res) {
    const archivePath = req.query.archive;
    const filePath = req.query.file;
    logger.info(` GET /archive-file - archive: "${archivePath}", file: "${filePath}"`);
    
    if (!archivePath || !filePath) {
        logger.warn(` ❌ Archive file: Archive and file path are required`);
        return res.status(400).send('Archive and file path are required');
    }
    
    const fullArchivePath = path.join(config.baseDir, archivePath);
    
    if (!fullArchivePath.startsWith(config.baseDir)) {
        logger.warn(` ❌ Archive file: Forbidden access to ${fullArchivePath}`);
        return res.status(403).send('Forbidden');
    }
    
    const ext = path.extname(fullArchivePath).toLowerCase();
    const isTar = ext === '.tar' || fullArchivePath.endsWith('.tar');
    const isTgz = ext === '.tgz' || fullArchivePath.endsWith('.tgz');
    const isTarGz = fullArchivePath.endsWith('.tar.gz');
    const isOar = ext === '.oar' || fullArchivePath.endsWith('.oar');
    // const isGzipped = isTarGz || isTgz; // No longer used
    
    try {
        if (ext === '.zip') {
            await extractFileFromZip(fullArchivePath, filePath, res);
        } else if (ext === '.rar') {
            await extractFileFromRar(fullArchivePath, filePath, res);
        } else if (isTar || isTgz || isTarGz || isOar) {
            await extractFileFromTar(fullArchivePath, filePath, res);
        } else {
            throw new Error('Unsupported archive format');
        }
        
        logger.info(` ✅ Archive file extraction completed`);
    } catch (error) {
        logger.error(` ❌ Archive file extraction error: ${error.message}`);
        res.status(500).send(`File extraction error: ${error.message}`);
    }
}

function buildSubPathItems(allEntries, subPath) {
    const cleanSub = (subPath || '').replace(/\\/g, '/').replace(/^\/+|\/+$/g, '');
    const entries = new Map();

    for (const item of allEntries) {
        const fullPath = String(item.path || '').replace(/\\/g, '/').replace(/^\/+/, '');
        if (!fullPath) continue;

        if (cleanSub) {
            if (!fullPath.startsWith(cleanSub + '/') && fullPath !== cleanSub) continue;
        }

        let relativePath = cleanSub ? fullPath.slice(cleanSub.length + 1) : fullPath;
        if (relativePath.startsWith('/')) relativePath = relativePath.slice(1);
        if (!relativePath) continue;

        // Directory entry or nested path
        if (relativePath.includes('/')) {
            const dirName = relativePath.split('/')[0];
            if (dirName && !entries.has(dirName)) {
                entries.set(dirName, {
                    name: dirName,
                    isDirectory: true,
                    size: null,
                    modified: null
                });
            }
            continue;
        }

        entries.set(relativePath, {
            name: relativePath,
            isDirectory: Boolean(item.isDirectory),
            size: item.isDirectory ? null : item.size,
            modified: item.modified || null
        });
    }

    return Array.from(entries.values()).sort((a, b) => {
        if (a.isDirectory && !b.isDirectory) return -1;
        if (!a.isDirectory && b.isDirectory) return 1;
        return a.name.localeCompare(b.name);
    });
}

const pendingZipIndex = new Map();

async function getZipAllEntries(filePath, cache) {
    const indexKey = cache.generateKey(filePath, 'zip-all-entries-v1', '');
    const cachedIndex = await cache.get('archive-contents', indexKey, filePath);
    if (Array.isArray(cachedIndex)) {
        return cachedIndex;
    }

    if (pendingZipIndex.has(indexKey)) {
        return pendingZipIndex.get(indexKey);
    }

    const progress = startListing(filePath);
    const promise = new Promise((resolve, reject) => {
        yauzl.open(filePath, { lazyEntries: true }, (err, zipfile) => {
            if (err) return reject(err);

            const allEntries = [];
            progress.total = zipfile.entryCount;
            zipfile.readEntry();
            zipfile.on('entry', (entry) => {
                progress.entries++;
                const rawName = entry.fileName.replace(/\\/g, '/');
                const isDir = rawName.endsWith('/');
                allEntries.push({
                    path: isDir ? rawName.slice(0, -1) : rawName,
                    isDirectory: isDir,
                    size: isDir ? null : entry.uncompressedSize,
                    modified: entry.getLastModDate ? entry.getLastModDate().toISOString() : null
                });
                zipfile.readEntry();
            });

            zipfile.on('end', async () => {
                await cache.set('archive-contents', indexKey, allEntries, filePath);
                resolve(allEntries);
            });

            zipfile.on('error', reject);
        });
    }).finally(() => {
        pendingZipIndex.delete(indexKey);
        endListing(filePath, progress);
    });

    pendingZipIndex.set(indexKey, promise);
    return promise;
}

async function getZipContents(filePath, subPath, cache) {
    // Check per-subPath cache first if already present and non-empty
    const subCacheKey = cache.generateKey(filePath, 'zip-contents', subPath);
    const cachedSub = await cache.get('archive-contents', subCacheKey, filePath);
    if (Array.isArray(cachedSub) && cachedSub.length > 0) {
        return cachedSub;
    }

    // Load or build the full ZIP central directory index once (instant for all subfolder navigation)
    const allEntries = await getZipAllEntries(filePath, cache);
    let result = buildSubPathItems(allEntries, subPath);

    // If subPath has an extra leading prefix or omitted a root wrapper folder at any depth
    // (1, 2, or more subfolders deep), progressively try suffix/prefix matches:
    if (result.length === 0 && subPath) {
        const cleanSub = subPath.replace(/\\/g, '/').replace(/^\/+|\/+$/g, '');
        const parts = cleanSub.split('/').filter(Boolean);

        // 1) Try stripping 1, 2, ... leading folder segments (e.g. "RatMan/Tutto RatMan/Sub" -> "Tutto RatMan/Sub")
        for (let i = 1; i < parts.length && result.length === 0; i++) {
            const stripped = parts.slice(i).join('/');
            result = buildSubPathItems(allEntries, stripped);
        }

        // 2) Try matching any entry inside the ZIP where "/<cleanSub>/" or "/<stripped>/" appears
        if (result.length === 0) {
            for (let i = 0; i < parts.length && result.length === 0; i++) {
                const needle = '/' + parts.slice(i).join('/') + '/';
                const hit = allEntries.find(e => ('/' + e.path.replace(/\\/g, '/') + '/').includes(needle));
                if (hit) {
                    const norm = hit.path.replace(/\\/g, '/');
                    const idx = ('/' + norm + '/').indexOf(needle);
                    const actualPrefix = norm.slice(0, idx + needle.length - 2);
                    result = buildSubPathItems(allEntries, actualPrefix);
                }
            }
        }
    }

    if (result.length > 0) {
        await cache.set('archive-contents', subCacheKey, result, filePath);
    }
    return result;
}

async function getRarContents(filePath, subPath, cache) {
    // Generate cache key including subPath
    const cacheKey = cache.generateKey(filePath, 'rar-contents', subPath);
    
    // Check disk cache first
    const cachedContents = await cache.get('archive-contents', cacheKey, filePath);
    if (cachedContents) {
        return cachedContents;
    }
    
    try {
        logger.info(`[archive-handlers] Entering serveArchiveContents for ${requestedFile}, subPath=${subPath}`);
        contents = await getTarContents(filePath, subPath, cache);
    } catch (error) {
        throw error;
    }
}

async function getTarContents(filePath, subPath, cache) {
    const cacheKey = cache.generateKey(filePath, 'tar-contents', `${subPath}`);
    const cachedContents = await cache.get('archive-contents', cacheKey, filePath);
    if (cachedContents) return cachedContents;

    const contents = [];
    const directories = new Set();
    let tarError = null;
    const progress = startListing(filePath);
    try {
        await tar.t({
            file: filePath,
            onentry: entry => {
                progress.entries++;
                const fullPath = entry.path;
                if (subPath && !fullPath.startsWith(subPath + '/') && fullPath !== subPath) return;
                let relativePath = subPath ? fullPath.slice(subPath.length + 1) : fullPath;
                if (relativePath.startsWith('/')) relativePath = relativePath.slice(1);
                if (!relativePath) return;
                if (relativePath.includes('/')) {
                    const dirName = relativePath.split('/')[0];
                    directories.add(dirName);
                } else {
                    contents.push({
                        name: relativePath,
                        isDirectory: entry.type === 'Directory',
                        size: entry.size || null,
                        modified: entry.mtime ? entry.mtime.toISOString() : null
                    });
                }
            }
        });
    } catch (err) {
        tarError = err;
    } finally {
        endListing(filePath, progress);
    }

    // If tar.t failed, try CLI fallback for .oar/.tar/.tgz/.tar.gz
    if (tarError) {
        const ext = path.extname(filePath).toLowerCase();
        const isOar = ext === '.oar' || filePath.endsWith('.oar');
        const isTgz = ext === '.tgz' || filePath.endsWith('.tgz');
        const isTarGz = filePath.endsWith('.tar.gz');
        const isTar = ext === '.tar' || filePath.endsWith('.tar');
        if (isOar || isTar || isTgz || isTarGz) {
            // Try system tar CLI
            const { exec } = require('child_process');
            const tarArgs = [];
            if (isTgz || isTarGz || isOar) {
                tarArgs.push('-tzf', filePath);
            } else {
                tarArgs.push('-tf', filePath);
            }
            try {
                const output = await new Promise((resolve, reject) => {
                    exec(`tar ${tarArgs.join(' ')}`, { maxBuffer: 10 * 1024 * 1024 }, (error, stdout, stderr) => {
                        if (error) return reject(error);
                        resolve(stdout);
                    });
                });
                // Parse output
                const seen = new Set();
                output.split('\n').forEach(line => {
                    if (!line) return;
                    let fullPath = line.trim();
                    if (subPath && !fullPath.startsWith(subPath + '/') && fullPath !== subPath) return;
                    let relativePath = subPath ? fullPath.slice(subPath.length + 1) : fullPath;
                    if (relativePath.startsWith('/')) relativePath = relativePath.slice(1);
                    if (!relativePath) return;
                    if (relativePath.includes('/')) {
                        const dirName = relativePath.split('/')[0];
                        if (!seen.has(dirName)) {
                            directories.add(dirName);
                            seen.add(dirName);
                        }
                    } else {
                        contents.push({
                            name: relativePath,
                            isDirectory: false, // Can't detect dir from tar CLI output
                            size: null,
                            modified: null
                        });
                    }
                });
            } catch (cliErr) {
                logger.error(`[archive-handlers] Both node-tar and CLI tar failed for ${filePath}:`, { tarError, cliErr });
                throw tarError;
            }
        } else {
            throw tarError;
        }
    }

    for (const dirName of directories) {
        contents.push({
            name: dirName,
            isDirectory: true,
            size: null,
            modified: null
        });
    }

    const result = contents.sort((a, b) => {
        if (a.isDirectory && !b.isDirectory) return -1;
        if (!a.isDirectory && b.isDirectory) return 1;
        return a.name.localeCompare(b.name);
    });

    await cache.set('archive-contents', cacheKey, result, filePath);
    return result;
}


const TEXT_EXTENSIONS = [
    '.txt', '.md', '.js', '.css', '.json', '.py', '.java', '.c', '.cpp', '.h', '.hpp', '.go', '.rs', '.csv', '.srt', '.xml', '.yaml', '.yml', '.ini', '.conf', '.log', '.sh', '.bat', '.ps1', '.sql', '.php', '.rb', '.swift', '.kt', '.dart', '.r', '.scala', '.clj', '.elm', '.vue', '.jsx', '.tsx', '.ts', '.less', '.scss', '.sass', '.styl', '.svelte', '.astro', '.lsl', '.lua', '.pl', '.asm', '.s', '.vb', '.pas', '.f90', '.f95', '.f03', '.f08', '.for', '.cobol', '.cob', '.zig', '.m', '.mm', '.groovy', '.gradle', '.cmake', '.dockerfile'
];

function isTextExtension(ext) {
    return TEXT_EXTENSIONS.includes(ext);
}

async function extractFileFromZip(archivePath, filePath, res) {
    const cleanTarget = filePath.replace(/\\/g, '/').replace(/^\/+/, '');
    const lastSegment = cleanTarget.split('/').slice(-2).join('/');
    return new Promise((resolve, reject) => {
        yauzl.open(archivePath, { lazyEntries: true, autoClose: false }, (err, zipfile) => {
            if (err) return reject(err);

            let closed = false;
            const closeZip = () => {
                if (!closed) {
                    closed = true;
                    try { zipfile.close(); } catch (e) {}
                }
            };

            zipfile.readEntry();
            zipfile.on('entry', (entry) => {
                if (closed) return;
                const entryPath = entry.fileName.replace(/\\/g, '/').replace(/^\/+/, '');
                if (entryPath === cleanTarget || (lastSegment && entryPath.endsWith('/' + lastSegment)) || entryPath === cleanTarget.split('/').slice(1).join('/')) {
                    zipfile.openReadStream(entry, (err, readStream) => {
                        if (err) {
                            closeZip();
                            return reject(err);
                        }

                        res.on('close', () => {
                            try { readStream.destroy(); } catch (e) {}
                            closeZip();
                        });

                        const ext = path.extname(filePath).toLowerCase();
                        const { getArchiveMimeType } = require('./config');
                        const archiveMimeType = getArchiveMimeType(filePath);

                        if (isTextExtension(ext)) {
                            // Text files - serve as plain text
                            res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                            res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                            readStream.pipe(res);
                            readStream.on('end', () => { closeZip(); resolve(); });
                            readStream.on('error', (e) => { closeZip(); reject(e); });
                        } else if (archiveMimeType) {
                            // Images, video, PDF, audio... - serve as binary with the proper mime type
                            const mimeType = archiveMimeType;
                            res.setHeader('Content-Type', mimeType);
                            res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                            readStream.pipe(res);
                            readStream.on('end', () => { closeZip(); resolve(); });
                            readStream.on('error', (e) => { closeZip(); reject(e); });
                        } else {
                            // Other binary files - hex dump mode
                            const chunks = [];
                            let bytesRead = 0;
                            readStream.on('data', chunk => {
                                if (bytesRead < 512) {
                                    const needed = Math.min(512 - bytesRead, chunk.length);
                                    chunks.push(chunk.slice(0, needed));
                                    bytesRead += needed;
                                    if (bytesRead >= 512) readStream.destroy();
                                }
                            });
                            readStream.on('end', () => {
                                closeZip();
                                const buffer = Buffer.concat(chunks);
                                const hex = buffer.toString('hex').match(/.{1,2}/g).map((b, i) => (i % 16 === 0 ? (i ? '\n' : '') + ('0000' + (i).toString(16)).slice(-4) + ': ' : '') + b + (i % 2 === 1 ? ' ' : '')).join('').replace(/\n/g, '\n');
                                res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                                res.setHeader('X-Content-Mode', 'hex');
                                res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}.hex"`);
                                res.end(hex);
                                resolve();
                            });
                            readStream.on('error', (e) => { closeZip(); reject(e); });
                        }
                    });
                } else {
                    zipfile.readEntry();
                }
            });

            zipfile.on('end', () => {
                closeZip();
                reject(new Error('File not found in archive'));
            });
            zipfile.on('error', (e) => {
                closeZip();
                reject(e);
            });
        });
    });
}

async function extractFileFromRar(archivePath, filePath, res) {
    try {
        logger.info(`[archive-handlers] Entering extractFileFromRar for ${archivePath}, filePath=${filePath}`);
        const extractor = await createExtractorFromFile({ filepath: archivePath });
        const list = await extractor.getFileList();
        let fileHeaders = [];
        if (list && list.fileHeaders) {
            fileHeaders = Array.isArray(list.fileHeaders) ? list.fileHeaders : Array.from(list.fileHeaders);
        } else if (Array.isArray(list)) {
            fileHeaders = list;
        }
        let found = false;
        for (const header of fileHeaders) {
            if ((header.name || header.filename) === filePath) {
                found = true;
                const ext = path.extname(filePath).toLowerCase();
                const stream = await extractor.stream(header);
                const { getArchiveMimeType } = require('./config');
                const archiveMimeType = getArchiveMimeType(filePath);

                if (isTextExtension(ext)) {
                    // Text files - serve as plain text
                    res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                    res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                    stream.pipe(res);
                    stream.on('end', () => {});
                    stream.on('error', (err) => { throw err; });
                } else if (archiveMimeType) {
                    // Images, video, PDF, audio... - serve as binary with the proper mime type
                    const mimeType = archiveMimeType;
                    res.setHeader('Content-Type', mimeType);
                    res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                    stream.pipe(res);
                    stream.on('end', () => {});
                    stream.on('error', (err) => { throw err; });
                } else {
                    // Other binary files - hex dump mode
                    const chunks = [];
                    let bytesRead = 0;
                    stream.on('data', chunk => {
                        if (bytesRead < 512) {
                            const needed = Math.min(512 - bytesRead, chunk.length);
                            chunks.push(chunk.slice(0, needed));
                            bytesRead += needed;
                            if (bytesRead >= 512) stream.destroy();
                        }
                    });
                    stream.on('end', () => {
                        const buffer = Buffer.concat(chunks);
                        const hex = buffer.toString('hex').match(/.{1,2}/g).map((b, i) => (i % 16 === 0 ? (i ? '\n' : '') + ('0000' + (i).toString(16)).slice(-4) + ': ' : '') + b + (i % 2 === 1 ? ' ' : '')).join('').replace(/\n/g, '\n');
                        res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                        res.setHeader('X-Content-Mode', 'hex');
                        res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}.hex"`);
                        res.end(hex);
                    });
                    stream.on('error', (err) => { throw err; });
                }
                break;
            }
        }
        if (!found) throw new Error('File not found in archive');
    } catch (error) {
        throw error;
    }
}

async function extractFileFromTar(archivePath, filePath, res) {
    let found = false;
    await tar.t({
        file: archivePath,
        onentry: entry => {
            if (entry.path === filePath) {
                found = true;
                const ext = path.extname(filePath).toLowerCase();
                const { getArchiveMimeType } = require('./config');
                const archiveMimeType = getArchiveMimeType(filePath);

                if (isTextExtension(ext)) {
                    // Text files - serve as plain text
                    res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                    res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                    entry.pipe(res);
                } else if (archiveMimeType) {
                    // Images, video, PDF, audio... - serve as binary with the proper mime type
                    const mimeType = archiveMimeType;
                    res.setHeader('Content-Type', mimeType);
                    res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}"`);
                    entry.pipe(res);
                } else {
                    // Other binary files - hex dump mode
                    const chunks = [];
                    let bytesRead = 0;
                    entry.on('data', chunk => {
                        if (bytesRead < 512) {
                            const needed = Math.min(512 - bytesRead, chunk.length);
                            chunks.push(chunk.slice(0, needed));
                            bytesRead += needed;
                            if (bytesRead >= 512) entry.destroy();
                        }
                    });
                    entry.on('end', () => {
                        const buffer = Buffer.concat(chunks);
                        const hex = buffer.toString('hex').match(/.{1,2}/g).map((b, i) => (i % 16 === 0 ? (i ? '\n' : '') + ('0000' + (i).toString(16)).slice(-4) + ': ' : '') + b + (i % 2 === 1 ? ' ' : '')).join('').replace(/\n/g, '\n');
                        res.setHeader('Content-Type', 'text/plain; charset=utf-8');
                        res.setHeader('X-Content-Mode', 'hex');
                        res.setHeader('Content-Disposition', `inline; filename="${path.basename(filePath)}.hex"`);
                        res.end(hex);
                    });
                    entry.on('error', (err) => { throw err; });
                }
            }
        }
    });
    if (!found) throw new Error('File not found in archive');
}


module.exports = {
    serveArchiveContents,
    serveArchiveProgress,
    serveArchiveFile
};
