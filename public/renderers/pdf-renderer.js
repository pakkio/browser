class PDFRenderer {
    constructor() {
        this.handleKeyDown = null;
        this.handleWheel = null;
        this.pdfDoc = null;
        this.renderTask1 = null;
        this.renderTask2 = null;
        this.renderTimeout = null;
        this.uiManager = new PDFUIManager();
        this.filePath = null;
        this.zoomLevel = 1.7; // Default zoom level (170%)
        this.fitToWidth = false; // Open at the default zoom; the Fit button switches to fit-to-width
        this.isFullscreen = false;
        this.originalParent = null;
        this.fullscreenContainer = null;
        this.isTruncatedView = false;
        this.outline = null; // PDF outline/TOC
        this.outlineVisible = false;
        this.onAdjacentFile = null;
        this.panelMode = false;
        this.panels = null;
        this.panelIndex = -1;
        this.panelsFromAI = false;
        this.panelNavBusy = false;
        this.aiPanelAbort = null;
        this.panView = null;
        this.drag = null;
        this.prevDoublePageMode = null;
        this.handleMouseDown = null;
        this.handleMouseMove = null;
        this.handleMouseUp = null;
        this.handleWingsChanged = null;
    }

    cleanup() {
        this.exitPanelMode({ reload: false });
        if (this.handleKeyDown) {
            document.removeEventListener('keydown', this.handleKeyDown);
            this.handleKeyDown = null;
        }
        if (this.handleMouseDown) {
            document.removeEventListener('mousedown', this.handleMouseDown);
            document.removeEventListener('mousemove', this.handleMouseMove);
            document.removeEventListener('mouseup', this.handleMouseUp);
            this.handleMouseDown = this.handleMouseMove = this.handleMouseUp = null;
        }
        if (this.handleWingsChanged) {
            window.removeEventListener('wings-changed', this.handleWingsChanged);
            this.handleWingsChanged = null;
        }
        if (this.handleWheel) {
            document.removeEventListener('wheel', this.handleWheel);
            
            // Remove from specific PDF containers
            if (this.wheelListenerElements) {
                this.wheelListenerElements.forEach(element => {
                    if (element) {
                        element.removeEventListener('wheel', this.handleWheel);
                    }
                });
                this.wheelListenerElements = null;
            }
            
            this.handleWheel = null;
        }
        
        // Exit fullscreen if active
        if (this.isFullscreen) {
            this.exitFullscreen();
        }
        
        if (this.renderTask1) {
            this.renderTask1.cancel();
            this.renderTask1 = null;
        }
        if (this.renderTask2) {
            this.renderTask2.cancel();
            this.renderTask2 = null;
        }
        if (this.renderTimeout) {
            clearTimeout(this.renderTimeout);
            this.renderTimeout = null;
        }
        
        // Cancel and clean up any active render tasks
        if (this.activeRenderTasks) {
            this.activeRenderTasks.forEach((task, canvasId) => {
                try {
                    task.cancel();
                } catch (e) {
                    window.logger.warn(`Failed to cancel render task for ${canvasId}:`, e);
                }
            });
            this.activeRenderTasks.clear();
            this.activeRenderTasks = null;
        }
        
        this.pdfDoc = null;
    }

    async render(filePath, fileName, contentCode, contentOther, options = {}) {
        try {
            this.cleanup();
            this.filePath = filePath;
            this.fileName = fileName; // Store for error messages
            this.onAdjacentFile = options.onAdjacentFile || null;

            const pdfContainer = this.uiManager.createPDFContainer();
            const controls = this.uiManager.createControls(pdfContainer);
            const pagesContainer = this.uiManager.createPagesContainer();
            
            pdfContainer.appendChild(pagesContainer);
            pdfContainer.appendChild(controls);
            contentOther.appendChild(pdfContainer);
            contentOther.style.display = 'block';
            
            this.uiManager.addTextLayerStyles();
            
            this.setupEventHandlers(controls);
            this.setupKeyboardNavigation();
            
            try {
                await this.loadPDF(filePath);
            } catch (error) {
                window.logger.error('PDF loading error:', error);
                this.showPDFError(pagesContainer, error, fileName, filePath);
                this.uiManager.setStatus(`Error: ${error.message}`);
            }
        } catch (error) {
            window.logger.error(`Fatal error in PDFRenderer for ${fileName}:`, error);
            throw new Error(`PDF rendering failed: ${error.message}`);
        }
    }

    setupEventHandlers(controls) {
        this.uiManager.setupEventHandlers(
            controls,
            (page) => this.loadPage(page),
            (mode) => this.handleModeChange(mode),
            () => this.toggleFullscreen(),
            () => this.toggleOutline()
        );
        
        // Add wheel listeners to PDF containers after they're created
        setTimeout(() => {
            const pdfContainer = document.querySelector('.pdf-container');
            const pagesContainer = document.querySelector('.pdf-pages-container');
            const leftContainer = document.getElementById('pdf-container-left');
            const rightContainer = document.getElementById('pdf-container-right');
            
            [pdfContainer, pagesContainer, leftContainer, rightContainer].forEach(container => {
                if (container) {
                    window.logger.info('PDF: Adding wheel listener to', container.className || container.id);
                    container.addEventListener('wheel', this.handleWheel, { passive: false });
                    // Store reference for cleanup
                    if (!this.wheelListenerElements) this.wheelListenerElements = [];
                    this.wheelListenerElements.push(container);
                }
            });
        }, 50);
    }

    setupKeyboardNavigation() {
        this.handleKeyDown = (e) => {
            if (e.target.tagName === 'INPUT') return;
            
            switch (e.key) {
                case 'ArrowLeft':
                case 'a':
                    e.preventDefault();
                    this.previousPage();
                    break;
                case 'ArrowRight':
                case 'd':
                    e.preventDefault();
                    this.nextPage();
                    break;
                case 'n':
                case 'N':
                case 'p':
                case 'P':
                    // n / p: next / previous PDF in the folder (or inside the open ZIP archive)
                    if (e.ctrlKey || e.altKey || e.metaKey) break;
                    e.preventDefault();
                    const step = e.key.toLowerCase() === 'n' ? 1 : -1;
                    if (this.onAdjacentFile) {
                        this.onAdjacentFile(step);
                    } else if (window.fileExplorer && window.fileExplorer.openAdjacentFile) {
                        window.fileExplorer.openAdjacentFile(this.fileName, step, ['pdf']);
                    }
                    break;
                case '.':
                    e.preventDefault();
                    this.nextPanel();
                    break;
                case ',':
                    e.preventDefault();
                    this.previousPanel();
                    break;
                case '0':
                    e.preventDefault();
                    this.firstPanel();
                    break;
                case 'Home':
                    e.preventDefault();
                    if (this.panelMode) this.exitPanelMode({ reload: false });
                    this.loadPage(1);
                    break;
                case 'End':
                    e.preventDefault();
                    if (this.panelMode) this.exitPanelMode({ reload: false });
                    if (this.uiManager.totalPages) this.loadPage(this.uiManager.totalPages);
                    break;
                case 'f':
                case 'F':
                    e.preventDefault();
                    this.toggleFullscreen();
                    break;
                case 'Escape':
                    if (this.panelMode) {
                        e.preventDefault();
                        this.exitPanelMode({ reload: true });
                    } else if (this.isFullscreen) {
                        e.preventDefault();
                        this.exitFullscreen();
                    }
                    break;
                case 'b':
                case 'B':
                    e.preventDefault();
                    if (this.isFullscreen) {
                        this.toggleTruncatedView();
                    }
                    break;
                case 't':
                case 'T':
                    e.preventDefault();
                    if (this.outline && this.outline.length > 0) {
                        this.toggleOutline();
                    }
                    break;
                case 'r': case 'g': case 'y': case 'c':
                case '1': case '2': case '3': case '4': case '5':
                    if (typeof handleAnnotationShortcut === 'function') {
                        handleAnnotationShortcut(e.key);
                    }
                    break;
            }
        };

        this.handleWheel = (e) => {
            window.logger.info('PDF Wheel event fired:', {
                target: e.target.tagName,
                targetId: e.target.id,
                targetClass: e.target.className,
                deltaY: e.deltaY
            });
            
            // Skip if target is an input
            if (e.target.tagName === 'INPUT') {
                window.logger.info('PDF Wheel: Skipping - target is INPUT');
                return;
            }
            
            window.logger.info('PDF Wheel: Processing scroll', e.deltaY > 0 ? 'DOWN (next page)' : 'UP (previous page)');
            
            e.preventDefault();
            e.stopPropagation();
            
            if (e.deltaY > 0) {
                this.nextPage();
            } else if (e.deltaY < 0) {
                this.previousPage();
            }
        };

        this.handleMouseDown = (e) => {
            if (e.button !== 0 || !this.panelMode || !this.panView) return;
            const canvas = document.getElementById('pdf-page-left');
            if (!canvas || !canvas.parentElement || !canvas.parentElement.contains(e.target)) return;
            e.preventDefault();
            this.drag = { x: e.clientX, y: e.clientY, tx: this.panView.tx, ty: this.panView.ty };
            canvas.style.transition = 'none';
            canvas.style.cursor = 'grabbing';
        };
        this.handleMouseMove = (e) => {
            if (!this.drag) return;
            const canvas = document.getElementById('pdf-page-left');
            if (!canvas) return;
            this.panView.tx = this.drag.tx + e.clientX - this.drag.x;
            this.panView.ty = this.drag.ty + e.clientY - this.drag.y;
            canvas.style.transform = `translate(${this.panView.tx}px, ${this.panView.ty}px) scale(${this.panView.scale})`;
        };
        this.handleMouseUp = () => {
            if (!this.drag) return;
            this.drag = null;
            const canvas = document.getElementById('pdf-page-left');
            if (canvas) {
                canvas.style.transition = 'transform 0.25s ease';
                canvas.style.cursor = this.panelMode ? 'grab' : '';
            }
        };
        this.handleWingsChanged = () => {
            if (this.panelMode && this.panels) {
                setTimeout(() => this.showPanel(this.panelIndex), 0);
            }
        };

        document.addEventListener('keydown', this.handleKeyDown);
        document.addEventListener('wheel', this.handleWheel, { passive: false });
        document.addEventListener('mousedown', this.handleMouseDown);
        document.addEventListener('mousemove', this.handleMouseMove);
        document.addEventListener('mouseup', this.handleMouseUp);
        window.addEventListener('wings-changed', this.handleWingsChanged);
    }

    async enterPanelMode() {
        const helper = window.ComicPanelHelper;
        const canvas = document.getElementById('pdf-page-left');
        if (!helper || !canvas || !canvas.width) return;

        this.panelMode = true;
        if (this.prevDoublePageMode === null) {
            this.prevDoublePageMode = this.uiManager.doublePageMode;
        }
        if (this.uiManager.doublePageMode) {
            this.uiManager.doublePageMode = false;
            await this.loadPage(this.uiManager.currentPage);
        }
        const rightWrap = document.getElementById('pdf-container-right');
        if (rightWrap) rightWrap.style.display = 'none';
        const leftWrap = document.getElementById('pdf-container-left');
        if (leftWrap) {
            leftWrap.style.overflow = 'hidden';
            leftWrap.style.height = '100%';
            leftWrap.style.alignItems = 'center';
        }
        await this.preparePanels();
        this.showPanel(0);
    }

    exitPanelMode({ reload = false } = {}) {
        if (this.aiPanelAbort) {
            this.aiPanelAbort.abort('exit');
            this.aiPanelAbort = null;
        }
        const canvas = document.getElementById('pdf-page-left');
        if (canvas) {
            canvas.style.transform = '';
            canvas.style.transition = '';
            canvas.style.cursor = '';
        }
        const leftWrap = document.getElementById('pdf-container-left');
        if (leftWrap) {
            leftWrap.style.overflow = 'auto';
            leftWrap.style.height = '';
            leftWrap.style.alignItems = 'flex-start';
        }
        const rightWrap = document.getElementById('pdf-container-right');
        if (rightWrap) rightWrap.style.display = 'flex';
        this.drag = null;
        this.panView = null;
        this.panelMode = false;
        this.panels = null;
        this.panelIndex = -1;
        this.panelsFromAI = false;
        if (this.prevDoublePageMode !== null) {
            this.uiManager.doublePageMode = this.prevDoublePageMode;
            this.prevDoublePageMode = null;
            if (reload && this.pdfDoc) this.loadPage(this.uiManager.currentPage);
        }
        this.uiManager.setStatus('');
    }

    async preparePanels() {
        const helper = window.ComicPanelHelper;
        const canvas = document.getElementById('pdf-page-left');
        if (!helper || !canvas) return;
        canvas.style.transition = 'transform 0.25s ease';
        this.panels = helper.detectPanels(canvas);
        this.panelIndex = -1;
        this.panelsFromAI = false;
        this.requestAIPanels(canvas);
    }

    async requestAIPanels(canvas) {
        const helper = window.ComicPanelHelper;
        if (!helper) return;
        if (this.aiPanelAbort) this.aiPanelAbort.abort('superseded');
        const abort = new AbortController();
        this.aiPanelAbort = abort;
        const page = this.uiManager.currentPage;
        const filePath = this.filePath;
        const key = `pdf:${filePath}:${page}`;
        try {
            const res = await helper.fetchAIPanels(canvas, key, { signal: abort.signal });
            if (abort.signal.aborted || !this.panelMode || this.uiManager.currentPage !== page || this.filePath !== filePath) return;
            if (res && res.panels) {
                this.panels = res.panels;
                this.panelsFromAI = true;
                this.panelsCost = res.cost;
                this.showPanel(Math.min(Math.max(this.panelIndex, 0), res.panels.length - 1));
            }
        } catch (err) {
            if (err?.name !== 'AbortError') window.logger.warn('[PDFRenderer] AI panels failed:', err?.message || err);
        }
    }

    async nextPanel() {
        if (!this.panelMode) {
            await this.enterPanelMode();
            return;
        }
        if (this.panels && this.panelIndex + 1 < this.panels.length) {
            this.showPanel(this.panelIndex + 1);
            return;
        }
        if (this.uiManager.totalPages && this.uiManager.currentPage >= this.uiManager.totalPages) return;
        if (this.panelNavBusy) return;
        this.panelNavBusy = true;
        try {
            await this.loadPage(this.uiManager.currentPage + 1);
            await this.preparePanels();
            this.showPanel(0);
        } finally {
            this.panelNavBusy = false;
        }
    }

    async previousPanel() {
        if (!this.panelMode) {
            await this.enterPanelMode();
            return;
        }
        if (this.panelIndex > 0) {
            this.showPanel(this.panelIndex - 1);
            return;
        }
        if (this.uiManager.currentPage <= 1) return;
        if (this.panelNavBusy) return;
        this.panelNavBusy = true;
        try {
            await this.loadPage(this.uiManager.currentPage - 1);
            await this.preparePanels();
            this.showPanel(this.panels.length - 1);
        } finally {
            this.panelNavBusy = false;
        }
    }

    async firstPanel() {
        if (!this.panelMode) {
            await this.enterPanelMode();
            return;
        }
        this.showPanel(0);
    }

    showPanel(index) {
        const helper = window.ComicPanelHelper;
        const canvas = document.getElementById('pdf-page-left');
        const container = document.getElementById('pdf-container-left');
        if (!helper || !canvas || !container || !this.panels || !this.panels.length) return;
        this.panelIndex = Math.max(0, Math.min(index, this.panels.length - 1));
        this.panView = helper.applyPanelTransform(canvas, container, this.panels[this.panelIndex]);
        this.uiManager.setStatus(`Panel ${this.panelIndex + 1}/${this.panels.length}${window.ComicPanelHelper.aiLabel(this.panelsFromAI, this.panelsCost)}`);
    }

    showPDFError(pagesContainer, error, fileName, filePath) {
        // Check if this is a file-not-found error - trigger auto-refresh
        if (this.isFileNotFoundError(error)) {
            this.handleFileNotFound(fileName, pagesContainer);
            return;
        }

        // Clear pages container and show error
        pagesContainer.innerHTML = '';
        const errorDiv = document.createElement('div');
        errorDiv.style.cssText = `
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            min-height: 400px;
            padding: 30px;
            background: rgba(255, 0, 0, 0.1);
            border: 2px dashed rgba(255, 0, 0, 0.3);
            border-radius: 8px;
            color: #ff6b6b;
            text-align: center;
            margin: 20px;
        `;

        const isCorrupted = this.isPDFCorruptionError(error);
        
        // Show initial error while we fetch detailed diagnosis
        errorDiv.innerHTML = `
            <div style="font-size: 64px; margin-bottom: 20px;">📄</div>
            <h3 style="margin: 0 0 15px 0; color: #ff6b6b;">
                ${isCorrupted ? 'PDF File Corrupted' : 'PDF Load Failed'}
            </h3>
            <p style="margin: 10px 0; font-size: 14px;">
                <strong>File:</strong> ${fileName}
            </p>
            <div id="pdf-diagnosis-loading" style="margin: 15px 0;">
                <p style="font-size: 12px; opacity: 0.8;">🔍 Analyzing PDF file...</p>
            </div>
            <div id="pdf-diagnosis-result" style="display: none; margin: 15px 0; text-align: left; max-width: 500px;"></div>
            <details style="margin: 15px 0; text-align: left; max-width: 500px;">
                <summary style="cursor: pointer; color: #ff9999; text-align: center;">Show error details</summary>
                <pre style="margin: 10px 0; padding: 10px; background: rgba(0,0,0,0.2); border-radius: 4px; font-size: 11px; overflow-x: auto; text-align: left;">${error.message || error.toString()}</pre>
            </details>
            <div style="margin-top: 20px;">
                <a href="/files?path=${encodeURIComponent(filePath)}" 
                   download="${fileName}"
                   style="display: inline-block; padding: 10px 20px; background: #4ecdc4; color: white; text-decoration: none; border-radius: 4px; margin-right: 10px;">
                    📥 Download PDF
                </a>
                <button onclick="location.reload()" 
                        style="padding: 10px 20px; background: #666; color: white; border: none; border-radius: 4px; cursor: pointer;">
                    🔄 Retry
                </button>
            </div>
        `;
        
        pagesContainer.appendChild(errorDiv);
        
        // Fetch detailed PDF diagnosis from server
        this.fetchPDFDiagnosis(filePath);
    }

    async fetchPDFDiagnosis(filePath) {
        const loadingEl = document.getElementById('pdf-diagnosis-loading');
        const resultEl = document.getElementById('pdf-diagnosis-result');
        
        if (!loadingEl || !resultEl) return;
        
        try {
            const response = await window.authManager.authenticatedFetch(
                `/api/validate-pdf?path=${encodeURIComponent(filePath)}`,
                { timeout: 35000 }
            );
            
            if (!response.ok) {
                throw new Error('Validation request failed');
            }
            
            const diagnosis = await response.json();
            
            loadingEl.style.display = 'none';
            resultEl.style.display = 'block';
            
            // Build diagnosis display
            let severityIcon = '✅';
            let severityColor = '#4ecdc4';
            
            if (diagnosis.severity === 'critical') {
                severityIcon = '❌';
                severityColor = '#ff6b6b';
            } else if (diagnosis.severity === 'warning') {
                severityIcon = '⚠️';
                severityColor = '#ffd93d';
            } else if (diagnosis.severity === 'protected') {
                severityIcon = '🔒';
                severityColor = '#ff9f43';
            }
            
            let issuesHtml = '';
            if (diagnosis.issues && diagnosis.issues.length > 0) {
                issuesHtml = `
                    <div style="margin: 10px 0; padding: 10px; background: rgba(0,0,0,0.2); border-radius: 4px;">
                        <strong style="color: ${severityColor};">Issues Found:</strong>
                        <ul style="margin: 5px 0 0 0; padding-left: 20px; font-size: 12px;">
                            ${diagnosis.issues.map(issue => `<li>${issue}</li>`).join('')}
                        </ul>
                    </div>
                `;
            }
            
            resultEl.innerHTML = `
                <div style="padding: 15px; background: rgba(0,0,0,0.2); border-radius: 8px; border-left: 4px solid ${severityColor};">
                    <div style="font-size: 16px; margin-bottom: 10px;">
                        ${severityIcon} <strong style="color: ${severityColor};">Diagnosis</strong>
                    </div>
                    <p style="margin: 5px 0; font-size: 13px;">${diagnosis.diagnosis}</p>
                    ${diagnosis.recommendation ? `
                        <p style="margin: 10px 0 5px 0; font-size: 12px; color: #aaa;">
                            <strong>💡 Recommendation:</strong> ${diagnosis.recommendation}
                        </p>
                    ` : ''}
                    ${issuesHtml}
                    <p style="margin: 10px 0 0 0; font-size: 11px; opacity: 0.6;">
                        File size: ${diagnosis.fileSize || 'Unknown'}
                    </p>
                </div>
            `;
            
        } catch (error) {
            window.logger.warn('Failed to fetch PDF diagnosis:', error);
            loadingEl.innerHTML = `<p style="font-size: 11px; opacity: 0.6;">Could not analyze PDF (ghostscript may not be available)</p>`;
        }
    }

    isPDFCorruptionError(error) {
        const errorMessage = (error.message || error.toString()).toLowerCase();
        const corruptionIndicators = [
            'corrupt', 'corrupted', 'damaged', 'invalid', 'malformed',
            'unexpected end', 'truncated', 'bad format', 'parse error',
            'failed to load', 'network error', 'decode error', 'format error',
            'pdf', 'password', 'encrypted', 'access denied', 'permission denied',
            'invalid pdf', 'not a pdf', 'unsupported encryption'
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

    handleFileNotFound(fileName, pagesContainer) {
        window.logger.info(`[PDFRenderer] File not found: ${fileName}, triggering directory refresh`);
        
        // Show toast notification
        if (typeof showToast === 'function') {
            showToast(`File "${fileName}" not found. The file may have been renamed, moved, or deleted. Refreshing...`, 'info');
        }
        
        // Show a message in the container
        pagesContainer.innerHTML = '';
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
        pagesContainer.appendChild(refreshDiv);
        
        // Trigger directory refresh after a brief delay
        setTimeout(() => {
            if (window.fileExplorer && window.fileExplorer.loadFiles) {
                const currentPath = window.fileExplorer.currentPath();
                window.logger.info(`[PDFRenderer] Refreshing directory: ${currentPath}`);
                window.fileExplorer.loadFiles(currentPath);
            }
        }, 500);
    }

    async loadPDF(filePath) {
        this.uiManager.setStatus('Loading PDF...');
        
        // Wait for PDF.js to load
        if (window.pdfJsLoaded) {
            try {
                await window.pdfJsLoaded;
            } catch (error) {
                throw new Error('PDF.js library failed to load. Please refresh the page.');
            }
        }
        
        // Check if PDF.js is loaded
        if (typeof pdfjsLib === 'undefined') {
            throw new Error('PDF.js library not loaded. Please refresh the page.');
        }
        
        // Show prominent loading popup
        if (window.debugConsole) {
            window.debugConsole.showProgress('Loading PDF document...', 10);
        }
        
        try {
            // Determine the URL to fetch
            // If filePath starts with /, treat it as a full API path (e.g., /epub-pdf?path=...)
            // Otherwise, construct the standard /files?path=... URL
            const fetchUrl = filePath.startsWith('/epub-pdf') || filePath.startsWith('/files') || filePath.startsWith('/archive-file')
                ? filePath
                : `/files?path=${encodeURIComponent(filePath)}`;
            
            window.logger.info(`[PDF] Fetching from: ${fetchUrl}`);
            
            // Load the PDF document using authenticated fetch
            const response = await window.authManager.authenticatedFetch(
                fetchUrl,
                { timeout: 120000 } // 120 second timeout for EPUB conversion
            );
            
            if (!response.ok) {
                let errorMessage;
                
                // Try to parse JSON error response first (e.g., from /epub-pdf)
                try {
                    const contentType = response.headers.get('content-type');
                    if (contentType && contentType.includes('application/json')) {
                        const errorData = await response.json();
                        errorMessage = errorData.error || errorData.message || `HTTP ${response.status}`;
                    } else {
                        const errorText = await response.text();
                        errorMessage = errorText || `HTTP ${response.status}`;
                    }
                } catch (parseError) {
                    // If parsing fails, use generic message
                    if (response.status === 404) {
                        errorMessage = `PDF file not found`;
                    } else if (response.status === 500) {
                        errorMessage = `Server error loading PDF - file may be corrupted`;
                    } else if (response.status === 403) {
                        errorMessage = `Access denied - PDF may be password protected`;
                    } else {
                        errorMessage = `HTTP ${response.status}: Unknown error`;
                    }
                }
                
                throw new Error(errorMessage);
            }
            
            const arrayBuffer = await response.arrayBuffer();
            
            if (window.debugConsole) {
                window.debugConsole.updateProgress('Processing PDF document...', 50);
            }
            
            this.pdfDoc = await pdfjsLib.getDocument({ data: arrayBuffer }).promise;
            
            if (window.debugConsole) {
                window.debugConsole.updateProgress('PDF loaded successfully', 70);
            }
            
            this.uiManager.setTotalPages(this.pdfDoc.numPages);
            this.uiManager.setStatus('');
            
            // Load and display PDF outline/TOC if available
            await this.loadOutline();
            
            // Initialize zoom display
            this.uiManager.updateZoomDisplay(this.zoomLevel, this.fitToWidth);
            
            await this.loadPage(1);
            
            // Hide loading popup on success
            if (window.debugConsole) {
                window.debugConsole.updateProgress('PDF ready', 100);
                setTimeout(() => {
                    window.debugConsole.hideProgress();
                }, 500);
            }
        } catch (error) {
            window.logger.error('Failed to load PDF:', error);
            
            // Hide loading popup on error
            if (window.debugConsole) {
                window.debugConsole.hideProgress();
            }
            
            throw error;
        }
    }

    async loadPage(page) {
        if (page < 1) page = 1;
        if (this.uiManager.totalPages && page > this.uiManager.totalPages) {
            page = this.uiManager.totalPages;
        }

        this.uiManager.setCurrentPage(page);
        
        // Cancel any pending renders
        if (this.renderTask1) this.renderTask1.cancel();
        if (this.renderTask2) this.renderTask2.cancel();
        if (this.renderTimeout) clearTimeout(this.renderTimeout);

        const canvas1 = document.getElementById('pdf-page-left');
        const canvas2 = document.getElementById('pdf-page-right');
        
        if (!canvas1 || !canvas2) return;

        try {
            this.uiManager.setStatus(`Loading page ${page}...`);
            
            // Show brief loading popup for page changes (only if not initial load)
            if (window.debugConsole && page > 1) {
                window.debugConsole.showProgress(`Loading page ${page}...`, 50);
            }
            
            if (this.uiManager.doublePageMode) {
                await this.loadDoublePage(page, canvas1, canvas2);
            } else {
                await this.loadSinglePage(page, canvas1);
                this.hideCanvas(canvas2);
            }
            
            this.uiManager.setStatus('');
            
            // Hide loading popup for page changes
            if (window.debugConsole && page > 1) {
                setTimeout(() => {
                    window.debugConsole.hideProgress();
                }, 300);
            }
        } catch (error) {
            window.logger.error('Error loading page:', error);
            this.uiManager.setStatus(`Error loading page: ${error.message}`);
            
            // Hide loading popup on error
            if (window.debugConsole && page > 1) {
                window.debugConsole.hideProgress();
            }
        }
    }

    async loadDoublePage(page, canvas1, canvas2) {
        const leftPage = page;
        let rightPage = null;

        if (this.uiManager.coverMode) {
            if (page === 1 || page === this.uiManager.totalPages) {
                // Show cover alone
                await this.renderPage(leftPage, canvas1);
                this.hideCanvas(canvas2);
                return;
            } else {
                rightPage = Math.min(page + 1, this.uiManager.totalPages);
            }
        } else {
            rightPage = Math.min(page + 1, this.uiManager.totalPages);
        }

        // Load left page
        await this.renderPage(leftPage, canvas1);
        
        // Load right page if needed
        if (rightPage && rightPage <= this.uiManager.totalPages && rightPage !== leftPage) {
            await this.renderPage(rightPage, canvas2);
        } else {
            this.hideCanvas(canvas2);
        }
    }

    async loadSinglePage(page, canvas) {
        await this.renderPage(page, canvas);
    }

    async renderPage(pageNum, canvas) {
        try {
            // Check if PDF.js is loaded
            if (typeof pdfjsLib === 'undefined') {
                throw new Error('PDF.js library not loaded. Please refresh the page.');
            }
            
            // Cancel any existing render task for this canvas
            const canvasId = canvas.id;
            if (this.activeRenderTasks && this.activeRenderTasks.has(canvasId)) {
                const existingTask = this.activeRenderTasks.get(canvasId);
                existingTask.cancel();
                this.activeRenderTasks.delete(canvasId);
                // Small delay to ensure canvas is freed
                await new Promise(resolve => setTimeout(resolve, 10));
            }
            
            // Clear the canvas to ensure clean state
            const ctx = canvas.getContext('2d');
            ctx.clearRect(0, 0, canvas.width, canvas.height);
            
            if (!this.activeRenderTasks) {
                this.activeRenderTasks = new Map();
            }
            
            if (!this.pdfDoc) {
                const fetchUrl = this.filePath.startsWith('/epub-pdf') || this.filePath.startsWith('/files') || this.filePath.startsWith('/archive-file')
                    ? this.filePath
                    : `/files?path=${encodeURIComponent(this.filePath)}`;
                // Load the PDF document using authenticated fetch
                const response = await window.authManager.authenticatedFetch(
                    fetchUrl,
                    { timeout: 30000 } // 30 second timeout
                );
                
                if (!response.ok) {
                    const errorText = await response.text().catch(() => 'Unknown error');
                    let errorMessage;
                    if (response.status === 404) {
                        errorMessage = `PDF file not found`;
                    } else if (response.status === 500) {
                        errorMessage = `Server error loading PDF - file may be corrupted`;
                    } else if (response.status === 403) {
                        errorMessage = `Access denied - PDF may be password protected`;
                    } else {
                        errorMessage = `HTTP ${response.status}: ${errorText}`;
                    }
                    throw new Error(errorMessage);
                }
                
                const arrayBuffer = await response.arrayBuffer();
                this.pdfDoc = await pdfjsLib.getDocument({ data: arrayBuffer }).promise;
            }
            
            // Get the page
            const page = await this.pdfDoc.getPage(pageNum);
            
            // Get viewport and calculate scale for better readability
            const containerRect = canvas.parentElement.getBoundingClientRect();
            const maxWidth = containerRect.width - 40; // More padding
            const maxHeight = window.innerHeight - 200; // Use more of the viewport height
            
            const viewport = page.getViewport({ scale: 1.0 });
            
            // Calculate scale based on zoom mode
            let scale;
            
            if (this.fitToWidth) {
                // Fit to width mode
                scale = maxWidth / viewport.width;
                // Ensure minimum scale for readability (at least 1.0)
                scale = Math.max(scale, 1.0);
                // If the scaled height would be too tall, reduce scale but not below 0.8
                if (scale * viewport.height > maxHeight) {
                    scale = Math.max(maxHeight / viewport.height, 0.8);
                }
            } else {
                // Manual zoom mode
                scale = this.zoomLevel;
            }
            
            // Apply high-DPI rendering for crisp text on retina displays
            const pixelRatio = window.devicePixelRatio || 1;
            const outputScale = pixelRatio * scale;
            
            const scaledViewport = page.getViewport({ scale: outputScale });
            
            window.logger.info(`PDF page ${pageNum}: original size ${viewport.width}x${viewport.height}, scale: ${scale.toFixed(2)}, pixelRatio: ${pixelRatio}, final size: ${scaledViewport.width}x${scaledViewport.height}`);
            
            // Set canvas dimensions for high-DPI rendering
            canvas.width = scaledViewport.width;
            canvas.height = scaledViewport.height;
            // Scale down the CSS size to display at correct size
            canvas.style.width = Math.floor(scaledViewport.width / pixelRatio) + 'px';
            canvas.style.height = Math.floor(scaledViewport.height / pixelRatio) + 'px';
            canvas.style.display = 'block';
            
            // Render the page
            const renderContext = {
                canvasContext: canvas.getContext('2d'),
                viewport: scaledViewport
            };
            
            const renderTask = page.render(renderContext);
            
            // Store the render task for cancellation if needed
            this.activeRenderTasks.set(canvasId, renderTask);
            
            // Wait for the render to complete
            await renderTask.promise;
            
            // Remove the completed task from tracking
            this.activeRenderTasks.delete(canvasId);
            
            // Render the text layer
            await this.renderTextLayer(page, scaledViewport, pageNum);
            
            return renderTask.promise;
        } catch (error) {
            // Clean up the render task from tracking on error
            const canvasId = canvas.id;
            if (this.activeRenderTasks && this.activeRenderTasks.has(canvasId)) {
                this.activeRenderTasks.delete(canvasId);
            }
            
            // Check if this is a rendering cancellation (not an actual error)
            if (error.name === 'RenderingCancelledException') {
                console.debug(`PDF rendering cancelled for page ${pageNum} (this is normal when scrolling quickly)`);
                return; // Don't treat this as an error
            }
            
            window.logger.error(`Error rendering PDF page ${pageNum} from ${this.fileName || 'unknown file'}:`, {
                error: error.message,
                page: pageNum,
                filePath: this.filePath,
                timestamp: new Date().toISOString()
            });
            throw error;
        }
    }
    
    async renderTextLayer(page, viewport, pageNum) {
        try {
            // Check if PDF.js is loaded
            if (typeof pdfjsLib === 'undefined') {
                window.logger.warn('PDF.js library not loaded, skipping text layer');
                return;
            }
            
            // Get text content
            const textContent = await page.getTextContent();
            
            // Get the text layer div
            const textLayerId = pageNum === this.uiManager.currentPage ? 'pdf-text-layer-left' : 'pdf-text-layer-right';
            const textLayerDiv = document.getElementById(textLayerId);
            
            if (!textLayerDiv) return;
            
            // Clear previous content
            textLayerDiv.innerHTML = '';
            
            // Set text layer dimensions
            textLayerDiv.style.width = `${viewport.width}px`;
            textLayerDiv.style.height = `${viewport.height}px`;
            
            // Render text layer
            pdfjsLib.renderTextLayer({
                textContent: textContent,
                container: textLayerDiv,
                viewport: viewport,
                textDivs: []
            });
        } catch (error) {
            window.logger.warn(`Failed to render text layer for page ${pageNum}:`, error);
        }
    }

    hideCanvas(canvas) {
        canvas.style.display = 'none';
        const ctx = canvas.getContext('2d');
        ctx.clearRect(0, 0, canvas.width, canvas.height);
    }

    previousPage() {
        if (this.panelMode) this.exitPanelMode({ reload: false });
        const newPage = this.uiManager.calculatePreviousPage();
        if (newPage !== this.uiManager.currentPage) {
            this.loadPage(newPage);
        }
    }

    nextPage() {
        if (this.panelMode) this.exitPanelMode({ reload: false });
        const newPage = this.uiManager.calculateNextPage();
        if (newPage !== this.uiManager.currentPage) {
            this.loadPage(newPage);
        }
    }

    refreshCurrentPage() {
        this.loadPage(this.uiManager.currentPage);
    }

    handleModeChange(mode) {
        if (mode === 'zoom-out') {
            this.fitToWidth = false;
            this.zoomLevel = Math.max(0.5, this.zoomLevel - 0.20);
        } else if (mode === 'zoom-in') {
            this.fitToWidth = false;
            this.zoomLevel = Math.min(3.0, this.zoomLevel + 0.20);
        } else if (mode === 'fit-width') {
            this.fitToWidth = !this.fitToWidth;
            if (!this.fitToWidth && this.zoomLevel === 1.0) {
                this.zoomLevel = 1.10; // Default manual zoom
            }
        }
        
        // Update zoom display
        this.uiManager.updateZoomDisplay(this.zoomLevel, this.fitToWidth);
        
        // Refresh the current page with new zoom
        this.refreshCurrentPage();
    }

    toggleFullscreen() {
        if (this.isFullscreen) {
            this.exitFullscreen();
        } else {
            this.enterFullscreen();
        }
    }

    enterFullscreen() {
        if (this.isFullscreen) return;

        const pdfContainer = document.querySelector('.pdf-container');
        if (!pdfContainer) return;

        // Store original parent and position
        this.originalParent = pdfContainer.parentNode;

        // Create fullscreen container
        this.fullscreenContainer = document.createElement('div');
        this.fullscreenContainer.className = 'pdf-fullscreen-overlay';
        this.fullscreenContainer.style.cssText = `
            position: fixed;
            top: 0;
            left: 0;
            width: 100vw;
            height: 100vh;
            background: #222;
            z-index: 10000;
            display: flex;
            flex-direction: column;
        `;

        // Move PDF container to fullscreen
        this.fullscreenContainer.appendChild(pdfContainer);
        document.body.appendChild(this.fullscreenContainer);

        // Update styles for fullscreen
        pdfContainer.style.cssText = `
            width: 100%;
            height: 100%;
            display: flex;
            flex-direction: column;
            background: #222;
        `;

        // Set initial view mode to 100% (non-truncated)
        this.isTruncatedView = false;

        // Update controls for fullscreen - float them as overlay
        const controls = pdfContainer.querySelector('.pdf-controls');
        if (controls) {
            // Reset position or use saved position
            if (!this.controlsPosition) {
                this.controlsPosition = { bottom: 10, left: '50%', transform: 'translateX(-50%)', top: 'auto' };
            }

            const topPos = this.controlsPosition.top !== 'auto' && this.controlsPosition.top !== undefined
                ? `${this.controlsPosition.top}px` : 'auto';
            const bottomPos = this.controlsPosition.bottom !== 'auto' && this.controlsPosition.bottom !== undefined
                ? `${this.controlsPosition.bottom}px` : 'auto';

            controls.style.cssText = `
                position: fixed;
                top: ${topPos};
                bottom: ${bottomPos};
                left: ${this.controlsPosition.left};
                transform: ${this.controlsPosition.transform};
                display: flex;
                align-items: center;
                justify-content: center;
                padding: 15px 20px;
                background: rgba(0, 0, 0, 0.85);
                backdrop-filter: blur(10px);
                border: 1px solid rgba(255, 255, 255, 0.2);
                border-radius: 10px;
                opacity: 0.9;
                transition: opacity 0.3s ease-in-out;
                flex-wrap: wrap;
                gap: 10px;
                color: white;
                z-index: 10001;
                pointer-events: auto;
                max-width: 90vw;
                cursor: move;
                user-select: none;
            `;

            // Add hover effect to make controls more visible when needed
            controls.addEventListener('mouseenter', () => {
                controls.style.opacity = '1';
            });
            controls.addEventListener('mouseleave', () => {
                controls.style.opacity = '0.9';
            });

            // Make controls draggable
            this.makeDraggable(controls);
        }

        // Update fullscreen button
        const fullscreenBtn = controls?.querySelector('#pdf-fullscreen');
        if (fullscreenBtn) {
            fullscreenBtn.textContent = '🪟 Exit Fullscreen';
            fullscreenBtn.title = 'Exit Fullscreen (ESC key)';
        }

        this.isFullscreen = true;
        
        // Apply initial fullscreen page styles
        this.updateFullscreenPageStyles();
        
        window.logger.info('PDF entered fullscreen mode');
        
        // Refresh current page to fit new container
        this.refreshCurrentPage();
    }

    exitFullscreen() {
        if (!this.isFullscreen || !this.fullscreenContainer || !this.originalParent) return;

        const pdfContainer = this.fullscreenContainer.querySelector('.pdf-container');
        if (pdfContainer) {
            // Restore original styles
            pdfContainer.style.cssText = 'height: 100%; display: flex; flex-direction: column; position: relative;';

            // Restore pages container
            const pagesContainer = pdfContainer.querySelector('.pdf-pages-container');
            if (pagesContainer) {
                pagesContainer.style.cssText = `
                    display: flex;
                    gap: 20px;
                    flex: 1;
                    align-items: flex-start;
                    justify-content: center;
                    min-height: 0;
                    padding: 20px;
                    overflow: auto;
                    height: 100%;
                `;
            }

            // Restore controls
            const controls = pdfContainer.querySelector('.pdf-controls');
            if (controls) {
                controls.style.cssText = `
                    position: absolute;
                    bottom: 0;
                    left: 0;
                    right: 0;
                    display: flex;
                    align-items: center;
                    justify-content: center;
                    padding: 10px;
                    background: rgba(0, 0, 0, 0.6);
                    backdrop-filter: blur(10px);
                    border-top: 1px solid rgba(255, 255, 255, 0.2);
                    flex-wrap: wrap;
                    gap: 10px;
                    z-index: 10;
                    flex-shrink: 0;
                    opacity: 0;
                    transition: opacity 0.3s ease-in-out;
                `;
            }

            // Update fullscreen button
            const fullscreenBtn = controls?.querySelector('#pdf-fullscreen');
            if (fullscreenBtn) {
                fullscreenBtn.textContent = '📺 Fullscreen';
                fullscreenBtn.title = 'Toggle Fullscreen (F key)';
            }

            // Move back to original parent
            this.originalParent.appendChild(pdfContainer);
        }

        // Remove fullscreen container
        document.body.removeChild(this.fullscreenContainer);

        // Reset state
        this.fullscreenContainer = null;
        this.originalParent = null;
        this.isFullscreen = false;
        this.isTruncatedView = false;
        this.controlsPosition = null; // Reset controls position for next time
        window.logger.info('PDF exited fullscreen mode');
        
        // Refresh current page to fit new container
        this.refreshCurrentPage();
    }

    toggleTruncatedView() {
        if (!this.isFullscreen) return;

        this.isTruncatedView = !this.isTruncatedView;
        this.updateFullscreenPageStyles();
        window.logger.info(`PDF view mode: ${this.isTruncatedView ? 'truncated' : '100%'}`);
    }

    updateFullscreenPageStyles() {
        if (!this.isFullscreen || !this.fullscreenContainer) return;

        const pdfContainer = this.fullscreenContainer.querySelector('.pdf-container');
        if (!pdfContainer) return;

        // Update pages container based on view mode
        const pagesContainer = pdfContainer.querySelector('.pdf-pages-container');
        if (pagesContainer) {
            if (this.isTruncatedView) {
                // Truncated view - show page end clearly with more padding
                pagesContainer.style.cssText = `
                    display: flex;
                    gap: 20px;
                    flex: 1;
                    align-items: center;
                    justify-content: center;
                    min-height: 0;
                    padding: 40px;
                    overflow: auto;
                    height: 100%;
                    background: #222;
                `;
            } else {
                // 100% view - maximize space usage
                pagesContainer.style.cssText = `
                    display: flex;
                    gap: 20px;
                    flex: 1;
                    align-items: center;
                    justify-content: center;
                    min-height: 0;
                    padding: 20px;
                    overflow: auto;
                    height: 100%;
                    background: #222;
                `;
            }
        }
    }

    makeDraggable(element) {
        let isDragging = false;
        let currentX;
        let currentY;
        let initialX;
        let initialY;

        const dragStart = (e) => {
            // Don't drag if clicking on a button or input
            if (e.target.tagName === 'BUTTON' || e.target.tagName === 'INPUT' || e.target.tagName === 'SELECT') {
                return;
            }

            if (e.type === 'mousedown') {
                initialX = e.clientX;
                initialY = e.clientY;
            }

            // Get current position
            const rect = element.getBoundingClientRect();
            currentX = rect.left;
            currentY = rect.top;

            isDragging = true;
            element.style.cursor = 'grabbing';
        };

        const drag = (e) => {
            if (!isDragging) return;

            e.preventDefault();

            let clientX, clientY;
            if (e.type === 'mousemove') {
                clientX = e.clientX;
                clientY = e.clientY;
            }

            const deltaX = clientX - initialX;
            const deltaY = clientY - initialY;

            const newX = currentX + deltaX;
            const newY = currentY + deltaY;

            // Update element position
            element.style.left = `${newX}px`;
            element.style.top = `${newY}px`;
            element.style.bottom = 'auto';
            element.style.transform = 'none';

            // Save position
            this.controlsPosition = {
                left: `${newX}px`,
                top: newY,
                bottom: 'auto',
                transform: 'none'
            };
        };

        const dragEnd = () => {
            if (!isDragging) return;

            isDragging = false;
            element.style.cursor = 'move';
        };

        // Mouse events
        element.addEventListener('mousedown', dragStart);
        document.addEventListener('mousemove', drag);
        document.addEventListener('mouseup', dragEnd);

        // Clean up on exit fullscreen
        element.addEventListener('remove', () => {
            document.removeEventListener('mousemove', drag);
            document.removeEventListener('mouseup', dragEnd);
        });
    }

    async loadOutline() {
        try {
            if (!this.pdfDoc) return;
            
            this.outline = await this.pdfDoc.getOutline();
            
            if (this.outline && this.outline.length > 0) {
                window.logger.info(`PDF: Found ${this.outline.length} outline entries`);
                this.uiManager.enableOutlineButton();
                this.uiManager.createOutlineSidebar(this.outline, (dest) => this.navigateToDestination(dest));
            } else {
                window.logger.info('PDF: No outline/TOC available');
                this.uiManager.disableOutlineButton();
            }
        } catch (error) {
            window.logger.warn('Failed to load PDF outline:', error);
            this.uiManager.disableOutlineButton();
        }
    }

    async navigateToDestination(dest) {
        try {
            if (!this.pdfDoc || !dest) return;
            
            let pageNumber;
            
            // Handle different destination types
            if (typeof dest === 'string') {
                // Named destination - resolve it
                const resolvedDest = await this.pdfDoc.getDestination(dest);
                if (resolvedDest) {
                    const pageRef = resolvedDest[0];
                    pageNumber = await this.pdfDoc.getPageIndex(pageRef) + 1; // 0-indexed
                }
            } else if (Array.isArray(dest)) {
                // Explicit destination array
                const pageRef = dest[0];
                if (typeof pageRef === 'object' && pageRef !== null) {
                    pageNumber = await this.pdfDoc.getPageIndex(pageRef) + 1;
                } else if (typeof pageRef === 'number') {
                    pageNumber = pageRef + 1; // Already a page index
                }
            }
            
            if (pageNumber && pageNumber >= 1 && pageNumber <= this.uiManager.totalPages) {
                window.logger.info(`PDF: Navigating to page ${pageNumber} from outline`);
                this.loadPage(pageNumber);
            }
        } catch (error) {
            window.logger.warn('Failed to navigate to destination:', error);
        }
    }

    toggleOutline() {
        this.outlineVisible = !this.outlineVisible;
        this.uiManager.toggleOutlineSidebar(this.outlineVisible);
    }
}