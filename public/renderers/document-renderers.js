// EpubRenderer for EPUB books
const EPUB_ZOOM_MIN = 0.7;
const EPUB_ZOOM_MAX = 2.0;
const EPUB_ZOOM_STEP = 0.1;
const EPUB_ZOOM_KEY = 'epub-zoom';
const EPUB_POSITION_KEY = 'epub-pos:';
const EPUB_SWIPE_MIN_PX = 50;

function epubEscape(text) {
    return String(text ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

function epubStorageGet(key) {
    try { return localStorage.getItem(key); } catch (e) { return null; }
}

function epubStorageSet(key, value) {
    try { localStorage.setItem(key, value); } catch (e) { /* storage unavailable */ }
}

class EpubRenderer {
    constructor() {
        this.handleKeyDown = null;
        this.doublePageMode = false; // one continuous flow, like the other readers; d switches to two pages
        this.coverMode = true;
        this.currentChapter = 0;
        this.totalChapters = 0;
        this.instanceId = Math.random().toString(36).substr(2, 9);
        this.isFullscreen = false;
        this.originalParent = null;
        this.fullscreenContainer = null;
        this.container = null;
        this.zoom = 1;
        this.filePath = '';
        this.fileName = '';
        this.touchHandlers = null;
        this.touchTarget = null;
        this.scrollTarget = null;
        this.onScroll = null;
        this.saveTimer = null;
        this.pendingPosition = null;
        this.toc = null;
        window.logger.info(`[EPUB Debug] Creating EpubRenderer instance: ${this.instanceId}`);
    }

    cleanup() {
        if (this.handleKeyDown) {
            document.removeEventListener('keydown', this.handleKeyDown);
            this.handleKeyDown = null;
        }
        if (this.touchTarget && this.touchHandlers) {
            this.touchTarget.removeEventListener('touchstart', this.touchHandlers.start);
            this.touchTarget.removeEventListener('touchend', this.touchHandlers.end);
        }
        this.touchTarget = null;
        this.touchHandlers = null;
        if (this.scrollTarget && this.onScroll) {
            this.scrollTarget.removeEventListener('scroll', this.onScroll);
        }
        this.scrollTarget = null;
        this.onScroll = null;
        this.flushPosition();
        if (this.toc) {
            this.toc.destroy();
            this.toc = null;
        }
        if (this.onFullscreenChange) {
            document.removeEventListener('fullscreenchange', this.onFullscreenChange);
            this.onFullscreenChange = null;
        }
        if (this.isFullscreen) {
            this.exitFullscreen();
        }
        if (this.focusView) {
            this.toggleFocusView();
        }
        this.container = null;
    }

    loadZoom() {
        const stored = parseFloat(epubStorageGet(EPUB_ZOOM_KEY));
        return Number.isFinite(stored) ? Math.min(EPUB_ZOOM_MAX, Math.max(EPUB_ZOOM_MIN, stored)) : 1;
    }

    setZoom(zoom) {
        this.zoom = Math.min(EPUB_ZOOM_MAX, Math.max(EPUB_ZOOM_MIN, Math.round(zoom * 10) / 10));
        epubStorageSet(EPUB_ZOOM_KEY, String(this.zoom));
        if (this.container) {
            this.container.style.setProperty('--epub-zoom', this.zoom);
            const level = this.container.querySelector('#epub-zoom-level');
            if (level) level.textContent = `${Math.round(this.zoom * 100)}%`;
        }
    }

    loadPosition() {
        try {
            const saved = JSON.parse(epubStorageGet(EPUB_POSITION_KEY + this.filePath));
            if (saved && Number.isInteger(saved.chapter)) return saved;
        } catch (e) { /* no saved position */ }
        return null;
    }

    // Debounced: scrolling fires continuously, so only the last position within 300 ms is written.
    savePosition() {
        if (!this.filePath) return;
        const area = this.container && this.container.querySelector('#epub-content');
        this.pendingPosition = { chapter: this.currentChapter, scroll: area ? area.scrollTop : 0 };
        clearTimeout(this.saveTimer);
        this.saveTimer = setTimeout(() => this.flushPosition(), 300);
    }

    flushPosition() {
        clearTimeout(this.saveTimer);
        this.saveTimer = null;
        if (this.pendingPosition && this.filePath) {
            epubStorageSet(EPUB_POSITION_KEY + this.filePath, JSON.stringify(this.pendingPosition));
        }
        this.pendingPosition = null;
    }

    async render(filePath, fileName, contentCode, contentOther, options = {}) {
        window.logger.info(`[EPUB Debug] Render called on instance ${this.instanceId} for file: ${fileName}`);
        this.cleanup();
        this.filePath = filePath;
        this.fileName = fileName;
        this.zoom = this.loadZoom();

        // Show prominent loading popup
        if (window.debugConsole) {
            window.debugConsole.showProgress('Loading EPUB document...', 10);
        }

        // Clear the content area completely first
        contentOther.innerHTML = '';
        contentOther.style.display = 'none';

        try {
            window.logger.info(`[EPUB Debug] Fetching: /epub-preview?path=${encodeURIComponent(filePath)}`);
            const response = await window.authManager.authenticatedFetch(`/epub-preview?path=${encodeURIComponent(filePath)}`);
            window.logger.info(`[EPUB Debug] Response status: ${response.status}`);

            const responseText = await response.text();

            let epubData;
            try {
                epubData = JSON.parse(responseText);
            } catch (parseError) {
                window.logger.error(`[EPUB Debug] JSON parse error:`, parseError);
                window.logger.error(`[EPUB Debug] Response was not JSON:`, responseText);
                throw new Error(`Server returned non-JSON response: ${responseText.substring(0, 100)}`);
            }

            if (!response.ok) {
                throw new Error(epubData.error || 'Failed to load EPUB');
            }

            const epubContainer = document.createElement('div');
            epubContainer.className = 'epub-container';
            epubContainer.style.setProperty('--epub-zoom', this.zoom);
            this.container = epubContainer;

            const header = document.createElement('div');
            header.className = 'epub-header';
            header.style.cssText = `
                margin-bottom: 20px;
                padding: 15px;
                background: rgba(78, 205, 196, 0.1);
                border-radius: 10px;
                border-left: 3px solid #4ecdc4;
                display: flex;
                gap: 20px;
                align-items: flex-start;
            `;

            let headerContent = `
                <div style="flex: 1;">
                    <h3 style="color: #4ecdc4; margin: 0 0 10px 0; font-size: 1.4rem; font-weight: bold;">
                        ${epubEscape(epubData.metadata.title || fileName)}
                    </h3>
                    ${epubData.metadata.creator ? `<p style="color: #ffffff; margin: 8px 0; font-size: 1rem; font-weight: 500;">Author: ${epubEscape(epubData.metadata.creator)}</p>` : ''}
                    ${epubData.metadata.description ? `<p style="color: rgba(255,255,255,0.9); margin: 8px 0; font-size: 0.9rem; font-style: italic; line-height: 1.4;">${epubEscape(epubData.metadata.description)}</p>` : ''}
                </div>
            `;

            if (epubData.coverImage) {
                headerContent += `
                    <div style="flex-shrink: 0;">
                        <img src="/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(epubData.coverImage)}"
                             alt="Book cover"
                             style="max-width: 120px; max-height: 160px; border-radius: 8px; box-shadow: 0 4px 12px rgba(0,0,0,0.3);"
                             onerror="this.parentNode.innerHTML='<div style=&quot;width: 120px; height: 160px; background: rgba(78, 205, 196, 0.1); border: 2px dashed #4ecdc4; border-radius: 8px; display: flex; align-items: center; justify-content: center; color: #4ecdc4; font-size: 0.8rem; text-align: center; padding: 10px;&quot;>Cover image<br>not found</div>'">
                    </div>
                `;
            }

            header.innerHTML = headerContent;

            const controls = document.createElement('div');
            controls.className = 'epub-controls';
            controls.innerHTML = `
                <button id="epub-toc-toggle" title="Table of contents (T)">☰ Contents</button>
                <button id="epub-prev">‹ Previous</button>
                <select id="epub-chapter-select"></select>
                <button id="epub-next">Next ›</button>
                <button id="epub-zoom-out" title="Smaller text (-)">A-</button>
                <span id="epub-zoom-level"></span>
                <button id="epub-zoom-in" title="Larger text (+)">A+</button>
                <button id="epub-double-page-toggle" title="Toggle Double Chapter View (D)">📖</button>
                <button id="epub-cover-mode-toggle" title="Treat first chapter as cover for proper book layout (V)">📚</button>
                <button id="epub-fullscreen" title="Toggle Fullscreen (F key)">📺 Fullscreen</button>
                <span id="epub-page-info"></span>
                <input type="number" id="epub-page-jump" placeholder="Chapter">
                <button id="epub-jump-btn">Go</button>
            `;

            const chapterSelect = controls.querySelector('#epub-chapter-select');
            epubData.chapters.forEach((chapter, index) => {
                const option = document.createElement('option');
                option.value = index;
                option.textContent = chapter.title || `Chapter ${index + 1}`;
                chapterSelect.appendChild(option);
            });

            // Create content area
            const contentContainer = document.createElement('div');
            contentContainer.className = 'epub-content-container';

            const contentArea = document.createElement('div');
            contentArea.id = 'epub-content';
            contentArea.className = 'epub-page';

            const contentArea2 = document.createElement('div');
            contentArea2.id = 'epub-content-2';
            contentArea2.className = 'epub-page';

            contentArea2.style.display = this.doublePageMode ? 'block' : 'none';

            contentContainer.appendChild(contentArea);
            contentContainer.appendChild(contentArea2);

            // Assemble the container
            epubContainer.appendChild(header);
            epubContainer.appendChild(contentContainer);
            epubContainer.appendChild(controls);

            const prevBtn = controls.querySelector('#epub-prev');
            const nextBtn = controls.querySelector('#epub-next');
            const pageInfo = controls.querySelector('#epub-page-info');
            const jumpInput = controls.querySelector('#epub-page-jump');
            const jumpBtn = controls.querySelector('#epub-jump-btn');
            const doublePageToggle = controls.querySelector('#epub-double-page-toggle');
            const coverModeToggle = controls.querySelector('#epub-cover-mode-toggle');
            const fullscreenBtn = controls.querySelector('#epub-fullscreen');
            const zoomOutBtn = controls.querySelector('#epub-zoom-out');
            const zoomInBtn = controls.querySelector('#epub-zoom-in');

            // Set initial button states to reflect default enabled modes
            doublePageToggle.textContent = this.doublePageMode ? '📖 Double Page ON' : '📄 Single Page';
            doublePageToggle.style.background = this.doublePageMode ? '#4CAF50' : '#FF9800';
            coverModeToggle.innerHTML = '📚 Cover Mode ON';
            coverModeToggle.style.background = '#4CAF50';
            this.setZoom(this.zoom);

            this.currentChapter = 0;
            this.totalChapters = epubData.chapters.length;

            const toggleCoverMode = () => {
                this.coverMode = !this.coverMode;
                coverModeToggle.innerHTML = this.coverMode ? '📚 Cover Mode ON' : '📚 Cover Mode';
                coverModeToggle.style.background = this.coverMode ? '#4CAF50' : '#9C27B0';

                // Simply refresh the current view - no complex logic needed
                showChapter(this.currentChapter);
            };

            const toggleDoublePageMode = () => {
                this.doublePageMode = !this.doublePageMode;
                doublePageToggle.textContent = this.doublePageMode ? '📖 Double Page ON' : '📄 Single Page';
                doublePageToggle.style.background = this.doublePageMode ? '#4CAF50' : '#FF9800';
                contentArea2.style.display = this.doublePageMode ? 'block' : 'none';
                showChapter(this.currentChapter);
            };

            const styleContent = (container) => {
                const elements = container.querySelectorAll('*');
                elements.forEach(el => {
                    el.style.color = '#ffffff';
                    if (el.tagName === 'H1') {
                        el.style.color = '#4ecdc4';
                        el.style.fontSize = '1.8rem';
                        el.style.fontWeight = 'bold';
                        el.style.marginBottom = '20px';
                        el.style.marginTop = '25px';
                        el.style.borderBottom = '2px solid rgba(78, 205, 196, 0.3)';
                        el.style.paddingBottom = '10px';
                    }
                    if (el.tagName === 'H2') {
                        el.style.color = '#4ecdc4';
                        el.style.fontSize = '1.5rem';
                        el.style.fontWeight = '600';
                        el.style.marginBottom = '18px';
                        el.style.marginTop = '20px';
                    }
                    if (el.tagName === 'H3') {
                        el.style.color = '#4ecdc4';
                        el.style.fontSize = '1.3rem';
                        el.style.fontWeight = '600';
                        el.style.marginBottom = '15px';
                        el.style.marginTop = '18px';
                    }
                    if (el.tagName === 'P') {
                        el.style.marginBottom = '16px';
                        el.style.textAlign = 'justify';
                        // em, not px, so the zoom set on the page container scales the text
                        el.style.fontSize = '1em';
                        el.style.lineHeight = '1.8';
                        el.style.color = 'rgba(255,255,255,0.95)';
                    }
                    if (el.tagName === 'IMG') {
                        el.style.maxWidth = '100%';
                        el.style.height = 'auto';
                        el.style.display = 'block';
                        el.style.margin = '20px auto';
                        el.style.borderRadius = '8px';
                        el.style.boxShadow = '0 4px 12px rgba(0,0,0,0.3)';

                        const src = el.src || el.getAttribute('src');
                        if (src && !src.startsWith('http') && !src.startsWith('/epub-cover')) {
                            const cleanPath = src.replace(/^\.\.\//, '');
                            el.src = `/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(cleanPath)}`;
                            el.onerror = function() {
                                this.style.display = 'none';
                            };
                        }
                    }
                    if (el.tagName === 'BLOCKQUOTE') {
                        el.style.borderLeft = '4px solid #4ecdc4';
                        el.style.paddingLeft = '20px';
                        el.style.marginLeft = '0';
                        el.style.fontStyle = 'italic';
                        el.style.color = 'rgba(255,255,255,0.9)';
                        el.style.background = 'rgba(78, 205, 196, 0.05)';
                        el.style.padding = '15px 20px';
                        el.style.borderRadius = '0 8px 8px 0';
                    }
                });
            };

            const processContent = (content) => {
                // Fix HTML entities and escaped tags that might be causing display issues
                let processedContent = content
                    .replace(/&lt;/g, '<')
                    .replace(/&gt;/g, '>')
                    .replace(/&amp;/g, '&')
                    .replace(/&quot;/g, '"')
                    .replace(/&#39;/g, "'");

                // Rewrite src attributes
                processedContent = processedContent.replace(/src=["']([^"']*\.(jpg|jpeg|png|gif))["']/gi, (match, imagePath) => {
                    const cleanPath = imagePath.replace(/^\.\.\//, '');
                    return `src="/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(cleanPath)}"`;
                });

                // Rewrite CSS background-image in style attributes
                processedContent = processedContent.replace(/style=["']([^"']*background[^"']*url\(["']?([^"')]*\.(jpg|jpeg|png|gif))["']?\)[^"']*)["']/gi, (match, styleContent, imagePath) => {
                    const cleanPath = imagePath.replace(/^\.\.\//, '');
                    const newUrl = `/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(cleanPath)}`;
                    const newStyle = styleContent.replace(/url\(["']?[^"')]*\.(jpg|jpeg|png|gif)["']?\)/gi, `url("${newUrl}")`);
                    return `style="${newStyle}"`;
                });

                // Rewrite CSS background-image in style blocks
                processedContent = processedContent.replace(/background-image:\s*url\(["']?([^"')]*\.(jpg|jpeg|png|gif))["']?\)/gi, (match, imagePath) => {
                    const cleanPath = imagePath.replace(/^\.\.\//, '');
                    return `background-image: url("/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(cleanPath)}")`;
                });

                // Rewrite href attributes for image links
                processedContent = processedContent.replace(/href=["']([^"']*\.(jpg|jpeg|png|gif))["']/gi, (match, imagePath) => {
                    const cleanPath = imagePath.replace(/^\.\.\//, '');
                    return `href="/epub-cover?path=${encodeURIComponent(filePath)}&cover=${encodeURIComponent(cleanPath)}"`;
                });

                return processedContent;
            };

            const cleanContent = (container) => {
                // Remove duplicate navigation elements from EPUB content
                const navElements = container.querySelectorAll('button, input[type="button"], input[type="submit"], a[href*="next"], a[href*="prev"], form');
                navElements.forEach(el => {
                    const text = el.textContent?.toLowerCase() || '';
                    const href = el.getAttribute('href')?.toLowerCase() || '';
                    if (text.includes('next') || text.includes('prev') || text.includes('continue') ||
                        href.includes('next') || href.includes('prev') || el.tagName === 'FORM') {
                        el.remove();
                    }
                });
            };

            const fillPage = (area, index) => {
                const chapter = epubData.chapters[index];
                area.innerHTML = `
                    <div style="border-bottom: 2px solid #4ecdc4; margin-bottom: 20px; padding-bottom: 10px;">
                        <h3 style="color: #4ecdc4; margin: 0; font-size: 1.2rem;">
                            Chapter ${index + 1}: ${epubEscape(chapter.title || 'Untitled')}
                        </h3>
                    </div>
                    ${processContent(chapter.content)}
                `;
                cleanContent(area);
                styleContent(area);
            };

            const showChapter = (chapterIndex, scroll = 0) => {
                if (chapterIndex < 0 || chapterIndex >= this.totalChapters) return;
                this.currentChapter = chapterIndex;
                chapterSelect.value = chapterIndex;

                fillPage(contentArea, chapterIndex);
                contentArea.scrollTop = scroll;

                const nextChapterIndex = chapterIndex + 1;
                const hasNext = nextChapterIndex < this.totalChapters;

                // Double page: the right page shows the next chapter when there is one
                if (this.doublePageMode) {
                    if (hasNext) {
                        fillPage(contentArea2, nextChapterIndex);
                        contentArea2.scrollTop = 0;
                    } else {
                        contentArea2.innerHTML = '<div style="color: rgba(255,255,255,0.5); text-align: center; padding: 50px; font-style: italic;">End of book</div>';
                    }
                }

                // Update page info and navigation
                pageInfo.textContent = this.doublePageMode && hasNext
                    ? `Chapters ${chapterIndex + 1}-${nextChapterIndex + 1} of ${this.totalChapters}`
                    : `Chapter ${chapterIndex + 1} of ${this.totalChapters}`;

                prevBtn.disabled = chapterIndex === 0;
                nextBtn.disabled = chapterIndex >= this.totalChapters - 1;
                prevBtn.style.opacity = prevBtn.disabled ? '0.5' : '1';
                nextBtn.style.opacity = nextBtn.disabled ? '0.5' : '1';

                this.savePosition();
            };

            // Links inside the book (its own contents page, cross references) name a chapter file:
            // open that chapter instead of letting the browser load the file name as a page URL
            const onBookLink = (e) => {
                const a = e.target.closest && e.target.closest('a[href]');
                if (!a) return;
                const href = a.getAttribute('href');
                if (/^(?:[a-z][a-z0-9+.-]*:|\/|#)/i.test(href)) return;
                e.preventDefault();
                const [file, anchor] = decodeURIComponent(href).split('#');
                const base = f => f.split('/').pop();
                const target = epubData.chapters.findIndex(c => c.href && base(c.href) === base(file));
                if (target < 0) return;
                showChapter(target);
                const el = anchor && contentArea.querySelector(`[id="${CSS.escape(anchor)}"]`);
                if (el) contentArea.scrollTop += el.getBoundingClientRect().top - contentArea.getBoundingClientRect().top - 10;
            };
            contentArea.addEventListener('click', onBookLink);
            if (contentArea2) contentArea2.addEventListener('click', onBookLink);

            // T: chapter list in a side panel, with the headings inside each chapter (many books keep
            // several chapters in one file); a click opens the chapter and scrolls to the heading
            const tocEntries = [];
            const parser = new DOMParser();
            epubData.chapters.forEach((chapter, index) => {
                const chapterTitle = chapter.title || `Chapter ${index + 1}`;
                tocEntries.push({ title: chapterTitle, level: 1, chapter: index, heading: -1 });
                const doc = parser.parseFromString(processContent(chapter.content || ''), 'text/html');
                doc.querySelectorAll('h1, h2, h3').forEach((h, n) => {
                    const title = h.textContent.replace(/\s+/g, ' ').trim();
                    if (!title || title.length > 120) return;
                    // The first heading usually repeats the chapter's own title
                    if (n === 0 && title.toLowerCase() === chapterTitle.toLowerCase()) return;
                    tocEntries.push({ title, level: Number(h.tagName[1]) + 1, chapter: index, heading: n });
                });
            });
            // Shift heading levels so the shallowest one used sits right under its chapter
            const shallowest = tocEntries.reduce((min, e) => (e.heading >= 0 ? Math.min(min, e.level) : min), Infinity);
            tocEntries.forEach(e => { if (e.heading >= 0) e.level -= shallowest - 2; });

            this.toc = new TocPanel(epubContainer, tocEntries, (index) => {
                const entry = tocEntries[index];
                showChapter(entry.chapter);
                if (entry.heading < 0) return;
                // The page starts with its own chapter banner (an h3): headings of the text follow it
                const target = contentArea.querySelectorAll('h1, h2, h3')[entry.heading + 1];
                if (target) {
                    contentArea.scrollTop += target.getBoundingClientRect().top - contentArea.getBoundingClientRect().top - 10;
                }
            });
            const toggleToc = () => {
                // Highlight the last entry at or above the top of the page being read
                let current = -1;
                const top = contentArea.getBoundingClientRect().top + 20;
                const headings = contentArea.querySelectorAll('h1, h2, h3');
                tocEntries.forEach((e, i) => {
                    if (e.chapter !== this.currentChapter) return;
                    if (e.heading < 0) { current = i; return; }
                    const h = headings[e.heading + 1];
                    if (h && h.getBoundingClientRect().top <= top) current = i;
                });
                this.toc.toggle(current);
            };
            controls.querySelector('#epub-toc-toggle').addEventListener('click', toggleToc);

            const navigatePrev = () => showChapter(this.currentChapter - 1);
            const navigateNext = () => showChapter(this.currentChapter + 1);
            // . / , step through the text a screen at a time (the "panel" of a book), rolling over chapters
            const stepScreen = (dir) => {
                const area = this.scrollTarget;
                if (!area) return;
                const max = area.scrollHeight - area.clientHeight;
                if (dir > 0 && area.scrollTop >= max - 4) {
                    navigateNext();
                } else if (dir < 0 && area.scrollTop <= 4) {
                    if (this.currentChapter > 0) {
                        navigatePrev();
                        requestAnimationFrame(() => { area.scrollTop = area.scrollHeight; });
                    }
                } else {
                    area.scrollBy({ top: dir * area.clientHeight * 0.85, behavior: 'smooth' });
                }
            };

            prevBtn.addEventListener('click', navigatePrev);
            nextBtn.addEventListener('click', navigateNext);
            doublePageToggle.addEventListener('click', toggleDoublePageMode);
            coverModeToggle.addEventListener('click', toggleCoverMode);
            fullscreenBtn.addEventListener('click', () => this.toggleFullscreen());
            zoomOutBtn.addEventListener('click', () => this.setZoom(this.zoom - EPUB_ZOOM_STEP));
            zoomInBtn.addEventListener('click', () => this.setZoom(this.zoom + EPUB_ZOOM_STEP));
            chapterSelect.addEventListener('change', (e) => showChapter(parseInt(e.target.value)));
            jumpBtn.addEventListener('click', () => {
                const chapterNum = parseInt(jumpInput.value, 10);
                if (chapterNum >= 1 && chapterNum <= this.totalChapters) {
                    showChapter(chapterNum - 1);
                }
            });

            this.handleKeyDown = (e) => {
                const tag = e.target.tagName;
                if (tag === 'INPUT' || tag === 'SELECT' || tag === 'TEXTAREA') return;
                if (e.ctrlKey || e.altKey || e.metaKey) return;
                switch (e.key) {
                    case 'ArrowLeft':
                    case 'a':
                        e.preventDefault();
                        navigatePrev();
                        break;
                    case 'ArrowRight':
                        e.preventDefault();
                        navigateNext();
                        break;
                    case '.':
                        e.preventDefault();
                        stepScreen(1);
                        break;
                    case ',':
                        e.preventDefault();
                        stepScreen(-1);
                        break;
                    case 't':
                    case 'T':
                        e.preventDefault();
                        toggleToc();
                        break;
                    case 'z':
                    case 'Z':
                        // z: focus view (side panels hidden, browser full screen), like the video player
                        e.preventDefault();
                        this.toggleFocusView();
                        break;
                    case 'Home':
                        e.preventDefault();
                        showChapter(0);
                        break;
                    case 'End':
                        e.preventDefault();
                        showChapter(this.totalChapters - 1);
                        break;
                    case '+':
                    case '=':
                        e.preventDefault();
                        this.setZoom(this.zoom + EPUB_ZOOM_STEP);
                        break;
                    case '-':
                        e.preventDefault();
                        this.setZoom(this.zoom - EPUB_ZOOM_STEP);
                        break;
                    case 'd':
                    case 'D':
                        e.preventDefault();
                        toggleDoublePageMode();
                        break;
                    case 'v':
                    case 'V':
                        e.preventDefault();
                        toggleCoverMode();
                        break;
                    case 'f':
                    case 'F':
                        e.preventDefault();
                        this.toggleFullscreen();
                        break;
                    case 'n':
                    case 'N':
                    case 'p':
                    case 'P': {
                        // n / p: next / previous EPUB in the folder
                        e.preventDefault();
                        const step = e.key.toLowerCase() === 'n' ? 1 : -1;
                        if (options.onAdjacentFile) {
                            options.onAdjacentFile(step);
                        } else if (window.fileExplorer && window.fileExplorer.openAdjacentFile) {
                            window.fileExplorer.openAdjacentFile(fileName, step, ['epub']);
                        }
                        break;
                    }
                    case 'Escape':
                        if (this.toc && this.toc.isOpen) {
                            e.preventDefault();
                            this.toc.close();
                        } else if (this.isFullscreen) {
                            e.preventDefault();
                            this.exitFullscreen();
                        }
                        break;
                    case 'r': case 'g': case 'y': case 'b': case 'c':
                    case '1': case '2': case '3': case '4': case '5':
                        if (typeof handleAnnotationShortcut === 'function') {
                            handleAnnotationShortcut(e.key);
                        }
                        break;
                }
            };
            document.addEventListener('keydown', this.handleKeyDown);

            // Esc in browser full screen is eaten by the browser: close the overlay with it
            this.onFullscreenChange = () => {
                if (!document.fullscreenElement && this.isFullscreen) this.exitFullscreen();
            };
            document.addEventListener('fullscreenchange', this.onFullscreenChange);

            // Touch: a horizontal swipe turns the chapter, a tap shows/hides the toolbar
            let touchStartX = 0;
            let touchStartY = 0;
            this.touchHandlers = {
                start: (e) => {
                    touchStartX = e.changedTouches[0].clientX;
                    touchStartY = e.changedTouches[0].clientY;
                },
                end: (e) => {
                    const dx = e.changedTouches[0].clientX - touchStartX;
                    const dy = e.changedTouches[0].clientY - touchStartY;
                    if (Math.abs(dx) >= EPUB_SWIPE_MIN_PX && Math.abs(dx) > Math.abs(dy) * 1.5) {
                        if (dx < 0) navigateNext(); else navigatePrev();
                    } else if (Math.abs(dx) < 10 && Math.abs(dy) < 10) {
                        controls.classList.toggle('visible');
                    }
                }
            };
            this.touchTarget = contentContainer;
            contentContainer.addEventListener('touchstart', this.touchHandlers.start, { passive: true });
            contentContainer.addEventListener('touchend', this.touchHandlers.end, { passive: true });

            this.scrollTarget = contentArea;
            this.onScroll = () => this.savePosition();
            contentArea.addEventListener('scroll', this.onScroll, { passive: true });

            contentOther.appendChild(epubContainer);
            contentOther.style.display = 'block';

            // Reopen where the reader left off
            const saved = this.loadPosition();
            if (saved && saved.chapter >= 0 && saved.chapter < this.totalChapters) {
                showChapter(saved.chapter, Number(saved.scroll) || 0);
            } else {
                showChapter(0);
            }

            // Hide loading popup on success
            if (window.debugConsole) {
                window.debugConsole.updateProgress('EPUB loaded successfully', 100);
                setTimeout(() => {
                    window.debugConsole.hideProgress();
                }, 500);
            }

        } catch (error) {
            window.logger.error('EPUB render error:', error);

            // Hide loading popup on error
            if (window.debugConsole) {
                window.debugConsole.hideProgress();
            }

            // Check if this is a file-not-found error
            const errorMessage = (error.message || error.toString()).toLowerCase();
            const isFileNotFound = ['not found', '404', 'enoent', 'no such file', 'does not exist', 'file not found', 'inaccessible']
                .some(indicator => errorMessage.includes(indicator));

            if (isFileNotFound) {
                window.logger.info(`[EpubRenderer] File not found: ${fileName}, triggering directory refresh`);

                // Show toast notification
                if (typeof showToast === 'function') {
                    showToast(`File "${fileName}" not found. The file may have been renamed, moved, or deleted. Refreshing...`, 'info');
                }

                contentOther.innerHTML = `
                    <div style="padding: 20px; margin: 20px; background: rgba(33, 150, 243, 0.1); border: 1px solid rgba(33, 150, 243, 0.3); border-radius: 8px; color: #64b5f6; font-family: monospace; text-align: center;">
                        <h3 style="color: #64b5f6; margin: 0 0 15px 0;">🔄 File Changed</h3>
                        <p style="margin: 10px 0; font-size: 14px;">
                            <strong>${epubEscape(fileName)}</strong> was not found.
                        </p>
                        <p style="margin: 10px 0; font-size: 12px; opacity: 0.8;">
                            The file may have been renamed, moved, or deleted. Refreshing directory...
                        </p>
                    </div>
                `;
                contentOther.style.display = 'block';

                // Trigger directory refresh after a brief delay
                setTimeout(() => {
                    if (window.fileExplorer && window.fileExplorer.loadFiles) {
                        const currentPath = window.fileExplorer.currentPath();
                        window.logger.info(`[EpubRenderer] Refreshing directory: ${currentPath}`);
                        window.fileExplorer.loadFiles(currentPath);
                    }
                }, 500);
                return;
            }

            contentOther.innerHTML = `
                <div style="color: red; padding: 20px; background: rgba(255,255,255,0.1); border-radius: 10px;">
                    <h3>Error loading EPUB file</h3>
                    <p>${epubEscape(error.message)}</p>
                    <p style="margin-top: 15px; font-size: 0.9rem; opacity: 0.8;">
                        <a href="/files?path=${encodeURIComponent(filePath)}"
                           download="${epubEscape(fileName)}"
                           style="color: #4ecdc4; text-decoration: none;">
                            Download file instead
                        </a>
                    </p>
                </div>
            `;
            contentOther.style.display = 'block';
        }
    }

    toggleFocusView() {
        this.focusView = !this.focusView;
        if (window.fileExplorer && window.fileExplorer.setFocusView) {
            window.fileExplorer.setFocusView(this.focusView);
        }
    }

    toggleFullscreen() {
        if (this.isFullscreen) {
            this.exitFullscreen();
        } else {
            this.enterFullscreen();
        }
    }

    // Fullscreen is a CSS overlay (.epub-fullscreen-overlay in style.css): the container moves into it
    // and keeps its own markup, so entering and leaving only reparent the node.
    enterFullscreen() {
        if (this.isFullscreen || !this.container) return;

        this.originalParent = this.container.parentNode;
        this.fullscreenContainer = document.createElement('div');
        this.fullscreenContainer.className = 'epub-fullscreen-overlay';
        this.fullscreenContainer.appendChild(this.container);
        document.body.appendChild(this.fullscreenContainer);

        const fullscreenBtn = this.container.querySelector('#epub-fullscreen');
        if (fullscreenBtn) {
            fullscreenBtn.textContent = '🪟 Exit Fullscreen';
            fullscreenBtn.title = 'Exit Fullscreen (ESC key)';
        }

        this.isFullscreen = true;
        if (!document.fullscreenElement && document.documentElement.requestFullscreen) {
            document.documentElement.requestFullscreen().catch(() => { /* needs a user gesture */ });
        }
        window.logger.info('EPUB entered fullscreen mode');
    }

    exitFullscreen() {
        if (!this.isFullscreen || !this.fullscreenContainer) return;

        if (this.container && this.originalParent) {
            const fullscreenBtn = this.container.querySelector('#epub-fullscreen');
            if (fullscreenBtn) {
                fullscreenBtn.textContent = '📺 Fullscreen';
                fullscreenBtn.title = 'Toggle Fullscreen (F key)';
            }
            this.originalParent.appendChild(this.container);
        }

        this.fullscreenContainer.remove();
        this.fullscreenContainer = null;
        this.originalParent = null;
        this.isFullscreen = false;
        if (document.fullscreenElement && document.exitFullscreen) {
            document.exitFullscreen().catch(() => { /* already leaving full screen */ });
        }
        window.logger.info('EPUB exited fullscreen mode');
    }
}
