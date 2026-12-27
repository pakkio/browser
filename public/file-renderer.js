// Enhanced file renderer with modular architecture
// Renderer classes are loaded from separate modules in /renderers/ folder

class FileRenderer {
    constructor() {
        this.handlers = new Map();
        this.currentHandler = null; // To keep track of the active renderer
        this.setupHandlers();
    }

    setupHandlers() {
        this.handlers.set('text', new TextRenderer());
        this.handlers.set('image', new ImageRenderer());
        this.handlers.set('image-pair', new ImagePairRenderer());
        this.handlers.set('pdf', new PDFRenderer());
        this.handlers.set('comic', new ComicRenderer());
        this.handlers.set('notebook', new NotebookRenderer());
        this.handlers.set('audio', new AudioRenderer());
        this.handlers.set('video', new VideoRenderer());
        this.handlers.set('docx', new DocxRenderer());
        this.handlers.set('xlsx', new XlsxRenderer());
        this.handlers.set('pptx', new PptxRenderer());
        // Native EPUB reader
        this.handlers.set('epub', new EpubRenderer());
        this.handlers.set('archive', new ArchiveRenderer());
        this.handlers.set('html', new HtmlRenderer());
        this.handlers.set('model', new ModelRenderer());
        // Treat .doc as .docx for rendering
        this.handlers.set('doc', this.handlers.get('docx'));
        // Add a CSS class to the <pre> element for better text contrast and fix font rendering
        const style = document.createElement('style');
        style.innerHTML = `
            pre#content-code, pre code#content-code {
                background: #222 !important;
                color: #f8f8f2 !important;
                border-radius: 8px;
                padding: 16px;
                font-size: 1em;
                font-family: 'Fira Mono', 'Consolas', 'Menlo', 'Monaco', 'Liberation Mono', monospace !important;
                line-height: 1.8 !important;
                letter-spacing: 0.02em !important;
                overflow-x: auto;
                white-space: pre-wrap !important;
                word-break: break-word !important;
                box-sizing: border-box;
            }
            pre#content-code code, pre code#content-code {
                display: block;
                line-height: inherit !important;
                font-family: inherit !important;
                font-size: inherit !important;
                background: none !important;
                color: inherit !important;
                padding: 0;
                margin: 0;
            }
            pre#content-code::-webkit-scrollbar, pre code#content-code::-webkit-scrollbar {
                height: 8px;
                background: #222;
            }
            pre#content-code::-webkit-scrollbar-thumb, pre code#content-code::-webkit-scrollbar-thumb {
                background: #444;
                border-radius: 4px;
            }
        `;
        document.head.appendChild(style);
    }

    async getFileType(fileName, filePath) {
        // Handle .btpart files (BitTorrent partial downloads)
        // Try to detect the actual file type from the name before .btpart
        let actualFileName = fileName;
        if (fileName.toLowerCase().endsWith('.btpart')) {
            actualFileName = fileName.substring(0, fileName.length - 7); // Remove '.btpart'
        }

        const extension = actualFileName.split('.').pop().toLowerCase();
        // Treat .doc as .docx
        if (extension === 'doc') return 'docx';

        if (extension === 'html') {
            return 'html';
        } else if (['txt', 'md', 'js', 'css', 'json', 'py', 'java', 'c', 'cpp', 'h', 'hpp', 'go', 'rs', 'csv', 'srt', 'xml', 'yaml', 'yml', 'ini', 'conf', 'log', 'sh', 'bat', 'ps1', 'sql', 'php', 'rb', 'swift', 'kt', 'dart', 'r', 'scala', 'clj', 'elm', 'vue', 'jsx', 'tsx', 'ts', 'less', 'scss', 'sass', 'styl', 'svelte', 'astro', 'lsl', 'lua', 'pl', 'asm', 's', 'vb', 'pas', 'f90', 'f95', 'f03', 'f08', 'for', 'cobol', 'cob', 'zig', 'm', 'mm', 'groovy', 'gradle', 'cmake', 'dockerfile'].includes(extension)) {
            return 'text';
        } else if (['jpg', 'jpeg', 'jfif', 'pjpeg', 'pjp', 'png', 'gif', 'webp', 'bmp', 'tiff', 'tif'].includes(extension)) {
            const response = await window.authManager.authenticatedFetch(`/files/list?path=${encodeURIComponent(filePath.substring(0, filePath.lastIndexOf('/')))}`);
            if (!response) return extension;
            const files = await response.json();
            const imageFiles = files.filter(file => {
                // Strip .btpart from filename if present
                const name = file.name.toLowerCase().endsWith('.btpart')
                    ? file.name.substring(0, file.name.length - 7)
                    : file.name;
                return ['jpg', 'jpeg', 'jfif', 'pjpeg', 'pjp', 'png', 'gif', 'webp', 'bmp', 'tiff', 'tif'].includes(name.split('.').pop().toLowerCase());
            });
            return imageFiles.length > 1 ? 'image-pair' : 'image';
        } else if (extension === 'pdf') {
            return 'pdf';
        } else if (['cbz', 'cbr'].includes(extension)) {
            return 'comic';
        } else if (['mp4', 'avi', 'mov', 'mkv', 'webm', 'mpg', 'mpeg', 'wmv', 'm4v', 'flv', '3gp', 'ts', 'mts', 'm2ts'].includes(extension)) {
            return 'video';
        } else if (['mp3', 'wav', 'flac', 'ogg', 'm4a', 'aac', 'wma', 'opus'].includes(extension)) {
            return 'audio';
        } else if (extension === 'docx') {
            return 'docx';
        } else if (extension === 'xlsx') {
            return 'xlsx';
        } else if (extension === 'pptx') {
            return 'pptx';
        } else if (extension === 'ipynb') {
            return 'notebook';
        } else if (extension === 'epub') {
            return 'epub';
        } else if (window.MODEL_EXTENSIONS && window.MODEL_EXTENSIONS.includes(extension)) {
            return 'model';
        } else if (["zip", "rar", "tar", "tgz", "tar.gz", "oar"].includes(extension) || fileName.endsWith('.tar.gz') || fileName.endsWith('.tgz') || fileName.endsWith('.tar') || fileName.endsWith('.oar')) {
            return 'archive';
        }
        return 'unsupported';
    }

    async stopAllMedia(options = {}) {
        // Track if we were in fullscreen (to restore it later if needed)
        const wasFullscreen = !!document.fullscreenElement;
        
        // Exit fullscreen FIRST - this must happen before we remove the video element
        // otherwise the browser may not properly clean up the fullscreen state
        if (document.fullscreenElement) {
            try {
                await document.exitFullscreen();
            } catch (err) {
                window.logger.info('Error exiting fullscreen:', err);
            }
        }
        
        // Stop all video elements
        const videos = document.querySelectorAll('video');
        const stopVideoPromises = [];

        videos.forEach(video => {
            // Create a promise that resolves when the video is fully stopped
            const stopPromise = new Promise(resolve => {
                // Mute immediately to stop audio
                video.muted = true;
                video.volume = 0;
                video.pause();
                // Remove all event listeners
                video.onloadstart = null;
                video.oncanplay = null;
                video.onerror = null;
                video.onplay = null;
                video.onplaying = null;
                video.onended = null;
                video.ontimeupdate = null;
                // Clear the src to stop any loading/playback completely
                video.removeAttribute('src');
                // Remove all source children too
                while (video.firstChild) {
                    video.removeChild(video.firstChild);
                }
                video.load();
                // Wait a bit for the video to process the stop
                setTimeout(resolve, 50);
            });
            stopVideoPromises.push(stopPromise);
        });

        // Stop all audio elements
        const audios = document.querySelectorAll('audio');
        audios.forEach(audio => {
            audio.muted = true;
            audio.pause();
            audio.currentTime = 0;
            audio.removeAttribute('src');
            audio.load();
        });

        // Wait for all videos to stop
        await Promise.all(stopVideoPromises);
        
        // Return whether we were in fullscreen (useful for restoring state)
        return { wasFullscreen };
    }

    async render(filePath, fileName, contentCode, contentOther, options = {}) {
        if (window.setHelpContext) window.setHelpContext(fileName);
        try {
            // Stop all media playback before switching files (await to ensure cleanup completes)
            const { wasFullscreen } = await this.stopAllMedia();
            
            // Pass fullscreen state to the new renderer so it can restore it
            if (wasFullscreen && options.keyboardNavigation) {
                options.restoreFullscreen = true;
                window.logger.info('FileRenderer: Will restore fullscreen for', fileName);
            }

            // Cleanup previous renderer's specific event listeners or states
            if (this.currentHandler && typeof this.currentHandler.cleanup === 'function') {
                try {
                    this.currentHandler.cleanup();
                } catch (cleanupError) {
                    window.logger.warn('Error during renderer cleanup:', cleanupError);
                }
            }

            const fileType = await this.getFileType(fileName, filePath);
            const handler = this.handlers.get(fileType);
            this.currentHandler = handler; // Set the new handler

            if (fileType === 'image-pair') {
                const response = await window.authManager.authenticatedFetch(`/files/list?path=${encodeURIComponent(filePath.substring(0, filePath.lastIndexOf('/')))}`);
                if (!response) return;
                const files = await response.json();
                options.images = files.filter(file => {
                    // Strip .btpart from filename if present
                    const name = file.name.toLowerCase().endsWith('.btpart')
                        ? file.name.substring(0, file.name.length - 7)
                        : file.name;
                    return ['jpg', 'jpeg', 'jfif', 'pjpeg', 'pjp', 'png', 'gif', 'webp', 'bmp', 'tiff', 'tif'].includes(name.split('.').pop().toLowerCase());
                });
            }

            window.logger.info(`FileRenderer: ${fileName} -> ${fileType} -> ${handler?.constructor?.name || 'no handler'}`);

            // Show progress for file rendering
            if (window.debugConsole) {
                window.debugConsole.showProgress(`Rendering ${fileType}: ${fileName}`, 20);
            }

            // Now safe to clear the DOM after media is stopped
            contentCode.innerHTML = '';
            contentOther.innerHTML = '';
            contentCode.parentElement.style.display = 'none';
            contentOther.style.display = 'none';
            
            if (handler) {
                try {
                    if (window.debugConsole) {
                        window.debugConsole.updateProgress(`Processing ${fileType}...`, 60);
                    }
                    await handler.render(filePath, fileName, contentCode, contentOther, options);
                    if (window.debugConsole) {
                        window.debugConsole.showProgress('Rendering complete', 100);
                        setTimeout(() => {
                            window.debugConsole.hideProgress();
                        }, 300);
                    }
                } catch (renderError) {
                    window.logger.error(`Error rendering ${fileType} file "${fileName}":`, renderError);
                    this.showErrorMessage(contentOther, fileName, renderError, filePath);
                    if (window.debugConsole) {
                        window.debugConsole.hideProgress();
                    }
                }
            } else {
                contentOther.textContent = 'File type not supported for preview.';
                contentOther.style.display = 'block';
                if (window.debugConsole) {
                    window.debugConsole.hideProgress();
                }
            }
        } catch (fatalError) {
            window.logger.error(`Fatal error in FileRenderer for "${fileName}":`, fatalError);
            this.showErrorMessage(contentOther, fileName, fatalError, filePath);
            if (window.debugConsole) {
                window.debugConsole.hideProgress();
            }
        }
    }

    showErrorMessage(contentContainer, fileName, error, filePath) {
        // Check if this is a "file not found" error - trigger auto-refresh
        if (this.isFileNotFoundError(error)) {
            this.handleFileNotFound(fileName);
            // Still show a minimal message while refreshing
            const refreshDiv = document.createElement('div');
            refreshDiv.style.cssText = `
                padding: 20px;
                margin: 20px;
                background: rgba(33, 150, 243, 0.1);
                border: 1px solid rgba(33, 150, 243, 0.3);
                border-radius: 8px;
                color: #64b5f6;
                font-family: monospace;
                text-align: center;
            `;
            refreshDiv.innerHTML = `
                <h3 style="color: #64b5f6; margin: 0 0 15px 0;">🔄 File Changed</h3>
                <p style="margin: 10px 0; font-size: 14px;">
                    <strong>${fileName}</strong> was not found.
                </p>
                <p style="margin: 10px 0; font-size: 12px; opacity: 0.8;">
                    The file may have been renamed, moved, or deleted. Refreshing directory...
                </p>
            `;
            contentContainer.innerHTML = '';
            contentContainer.appendChild(refreshDiv);
            contentContainer.style.display = 'block';
            return;
        }

        const errorDiv = document.createElement('div');
        errorDiv.style.cssText = `
            padding: 20px;
            margin: 20px;
            background: rgba(255, 0, 0, 0.1);
            border: 1px solid rgba(255, 0, 0, 0.3);
            border-radius: 8px;
            color: #ff6b6b;
            font-family: monospace;
            text-align: center;
        `;
        
        const isCorruptedFile = this.isCorruptionError(error);
        const errorType = isCorruptedFile ? 'File appears to be corrupted' : 'File rendering error';
        
        errorDiv.innerHTML = `
            <h3 style="color: #ff6b6b; margin: 0 0 15px 0;">⚠️ ${errorType}</h3>
            <p style="margin: 10px 0; font-size: 14px;">
                <strong>File:</strong> ${fileName}
            </p>
            <p style="margin: 10px 0; font-size: 12px; opacity: 0.8;">
                ${isCorruptedFile 
                    ? 'The file may be damaged, incomplete, or in an unsupported format variant.' 
                    : 'An unexpected error occurred while trying to render this file.'}
            </p>
            <details style="margin: 15px 0; text-align: left;">
                <summary style="cursor: pointer; color: #ff9999;">Show error details</summary>
                <pre style="margin: 10px 0; padding: 10px; background: rgba(0,0,0,0.2); border-radius: 4px; font-size: 11px; overflow-x: auto;">${error.message || error.toString()}</pre>
            </details>
            <div style="margin-top: 15px;">
                <a href="/files?path=${encodeURIComponent(filePath)}" 
                   download="${fileName}" 
                   style="display: inline-block; padding: 8px 16px; background: #4ecdc4; color: white; text-decoration: none; border-radius: 4px; font-size: 14px;">
                    📥 Download File
                </a>
                <button onclick="location.reload()" 
                        style="margin-left: 10px; padding: 8px 16px; background: #666; color: white; border: none; border-radius: 4px; cursor: pointer; font-size: 14px;">
                    🔄 Retry
                </button>
            </div>
        `;
        
        contentContainer.innerHTML = '';
        contentContainer.appendChild(errorDiv);
        contentContainer.style.display = 'block';
    }

    isCorruptionError(error) {
        const errorMessage = (error.message || error.toString()).toLowerCase();
        const corruptionIndicators = [
            'corrupt', 'corrupted', 'damaged', 'invalid', 'malformed', 
            'unexpected end', 'truncated', 'bad format', 'parse error',
            'failed to load', 'network error', 'decode error', 'format error',
            'unsupported', 'cannot read', 'invalid signature', 'header error'
        ];
        return corruptionIndicators.some(indicator => errorMessage.includes(indicator));
    }

    isFileNotFoundError(error) {
        const errorMessage = (error.message || error.toString()).toLowerCase();
        const notFoundIndicators = [
            'not found', '404', 'enoent', 'no such file', 'does not exist',
            'file not found', 'inaccessible'
        ];
        return notFoundIndicators.some(indicator => errorMessage.includes(indicator));
    }

    async handleFileNotFound(fileName) {
        window.logger.info(`[FileRenderer] File not found: ${fileName}, triggering directory refresh`);
        
        // Show toast notification
        if (typeof showToast === 'function') {
            showToast(`File "${fileName}" not found. The file may have been renamed, moved, or deleted. Refreshing...`, 'info');
        }
        
        // Trigger directory refresh after a brief delay
        setTimeout(() => {
            if (window.fileExplorer && window.fileExplorer.loadFiles) {
                const currentPath = window.fileExplorer.currentPath();
                window.logger.info(`[FileRenderer] Refreshing directory: ${currentPath}`);
                window.fileExplorer.loadFiles(currentPath);
            }
        }, 500);
    }

    async testRender(fileType, testFilePath, testFileName) {
        const handler = this.handlers.get(fileType);
        if (!handler) {
            window.logger.error(`No handler for file type: ${fileType}`);
            return false;
        }

        try {
            const testContainer = document.createElement('div');
            testContainer.id = 'test-container';
            document.body.appendChild(testContainer);

            const mockContentCode = document.createElement('pre');
            const mockContentOther = document.createElement('div');
            testContainer.appendChild(mockContentCode);
            testContainer.appendChild(mockContentOther);

            window.logger.info(`Testing ${fileType} with file: ${testFileName}`);
            await handler.render(testFilePath, testFileName, mockContentCode, mockContentOther);
            
            window.logger.info(`✓ ${fileType} render completed successfully`);
            return true;
        } catch (error) {
            window.logger.error(`✗ ${fileType} render failed:`, error);
            return false;
        }
    }
}