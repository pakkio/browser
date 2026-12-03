// Library View Renderer - displays directory contents as a visual book shelf
class LibraryRenderer {
    sortFiles(sortField, sortAscending) {
        const compareFn = (a, b) => {
            // Directories first
            if (a.isDirectory !== b.isDirectory) {
                return a.isDirectory ? -1 : 1;
            }

            let comparison = 0;
            switch (sortField) {
                case 'name': {
                    comparison = a.name.toLowerCase().localeCompare(b.name.toLowerCase());
                    break;
                }
                case 'date': {
                    const dateA = a.modified ? new Date(a.modified).getTime() : 0;
                    const dateB = b.modified ? new Date(b.modified).getTime() : 0;
                    comparison = dateA - dateB;
                    break;
                }
                case 'size': {
                    const sizeA = a.size || 0;
                    const sizeB = b.size || 0;
                    comparison = sizeA - sizeB;
                    break;
                }
                case 'type': {
                    const extA = (a.extension || '').toLowerCase();
                    const extB = (b.extension || '').toLowerCase();
                    comparison = extA.localeCompare(extB);
                    if (comparison === 0) {
                        comparison = a.name.toLowerCase().localeCompare(b.name.toLowerCase());
                    }
                    break;
                }
            }

            return sortAscending ? comparison : -comparison;
        };

        this.files.sort(compareFn);
    }

    /**
     * Filter files by a free-text query. Whitespace-separated tokens are ANDed;
     * a token matches a file when it is part of the name, matches the type or
     * extension, or matches the modified date (year "2024", month "mar"/"march",
     * "2024-03", "03/2024").
     */
    filterFiles(files, query) {
        const tokens = (query || '').toLowerCase().split(/\s+/).filter(Boolean);
        if (tokens.length === 0) return files;

        const months = ['january', 'february', 'march', 'april', 'may', 'june',
            'july', 'august', 'september', 'october', 'november', 'december'];

        const matchesToken = (file, token) => {
            const name = file.name.toLowerCase();
            const ext = (file.extension || '').toLowerCase().replace(/^\./, '');
            const type = (file.isDirectory ? 'directory folder' : (file.thumbnailType || '')).toLowerCase();
            if (name.includes(token)) return true;
            if (ext && ext === token.replace(/^\./, '')) return true;
            if (type.split(' ').includes(token)) return true;

            if (!file.modified) return false;
            const d = new Date(file.modified);
            if (isNaN(d.getTime())) return false;
            const year = String(d.getFullYear());
            const month = d.getMonth();
            const mm = String(month + 1).padStart(2, '0');

            if (/^\d{4}$/.test(token)) return token === year;
            if (token === `${year}-${mm}` || token === `${mm}/${year}`) return true;
            if (token.length >= 3 && months[month].startsWith(token)) return true;
            return false;
        };

        return files.filter(file => tokens.every(token => matchesToken(file, token)));
    }

    constructor() {
        this.currentPath = '';
        this.files = [];
        this.annotations = {};
        this.colors = [
            { name: 'blue', hex: '#2196f3', label: 'Blue' },
            { name: 'red', hex: '#f44336', label: 'Red' },
            { name: 'green', hex: '#4caf50', label: 'Green' },
            { name: 'white', hex: '#ffffff', label: 'White' },
            { name: 'black', hex: '#333333', label: 'Black' },
            { name: 'orange', hex: '#ff9800', label: 'Orange' },
            { name: 'purple', hex: '#9c27b0', label: 'Purple' },
            { name: 'yellow', hex: '#ffeb3b', label: 'Yellow' }
        ];
    }

    async render(dirPath, contentOther, options = {}) {
        // Filter is per folder: reset when navigating elsewhere
        if (this.currentPath !== dirPath) this.filterQuery = '';
        this.currentPath = dirPath;

        // Fetch library data and annotations in parallel
        const [libraryResponse, annotationsResponse] = await Promise.all([
            window.authManager.authenticatedFetch(`/api/library?path=${encodeURIComponent(dirPath)}`),
            window.authManager.authenticatedFetch(`/api/annotations?path=${encodeURIComponent(dirPath)}&directory=true`)
        ]);

        if (!libraryResponse || !libraryResponse.ok) {
            contentOther.innerHTML = '<div class="library-error">Failed to load library</div>';
            contentOther.style.display = 'block';
            return;
        }

        const data = await libraryResponse.json();
        this.files = data.files;

        // Parse annotations
        this.annotations = {};
        if (annotationsResponse && annotationsResponse.ok) {
            try {
                const annotData = await annotationsResponse.json();
                if (annotData.annotations) {
                    // Index annotations by filename
                    for (const [path, annot] of Object.entries(annotData.annotations)) {
                        const fileName = path.split('/').pop();
                        this.annotations[fileName] = annot;
                    }
                }
            } catch (e) {
                window.logger.info('Could not load annotations:', e);
            }
        }

        // Sort using saved preferences (same semantics as main file list)
        const sortField = localStorage.getItem('librarySortField') || 'name';
        const sortAscending = (localStorage.getItem('librarySortAsc') || 'true') === 'true';
        this.sortFiles(sortField, sortAscending);

        // Create library container
        const container = document.createElement('div');
        container.className = 'library-container';

         // Header
         const header = document.createElement('div');
         header.className = 'library-header';

         const sortControls = document.createElement('div');
         sortControls.className = 'library-sort-controls';

         const sortFieldSelect = document.createElement('select');
         sortFieldSelect.className = 'library-sort-field';
         sortFieldSelect.innerHTML = `
             <option value="name">Name</option>
             <option value="date">Date</option>
             <option value="size">Size</option>
             <option value="type">Type</option>
         `;

         const sortDirectionBtn = document.createElement('button');
         sortDirectionBtn.className = 'library-sort-direction';
         sortDirectionBtn.type = 'button';

         header.innerHTML = `
             <div class="library-header-main">
                 <h2 class="library-title">${this.getDirectoryName(dirPath)}</h2>
                 <span class="library-count">${this.files.length} items</span>
             </div>
         `;

         // Restore saved sort preferences
         const savedField = localStorage.getItem('librarySortField') || 'name';
         let savedAsc = (localStorage.getItem('librarySortAsc') || 'true') === 'true';
         sortFieldSelect.value = savedField;
         sortDirectionBtn.textContent = savedAsc ? '↑' : '↓';
         sortDirectionBtn.title = savedAsc ? 'Sorted ascending (click for descending)' : 'Sorted descending (click for ascending)';

         const renderShelf = () => {
             // Rebuild shelf to reflect new ordering
             shelf.innerHTML = '';
             const visible = this.filterFiles(this.files, this.filterQuery);
             const countEl = header.querySelector('.library-count');
             if (countEl) {
                 countEl.textContent = visible.length === this.files.length
                     ? `${this.files.length} items`
                     : `${visible.length} of ${this.files.length} items`;
             }
             const maxSize = Math.max(...this.files.map(f => f.size || 0), 1);
             for (const file of visible) {
                 shelf.appendChild(this.createBookItem(file, dirPath, maxSize));
             }

             // Thumbnails need reloading after rebuilding
             const loadingEl = document.getElementById('library-loading');
             if (loadingEl) {
                 loadingEl.style.display = 'block';
                 loadingEl.classList.remove('complete');
             }
             this.loadThumbnails(shelf, dirPath);
         };

         const applySort = () => {
             this.sortFiles(sortFieldSelect.value, savedAsc);
             localStorage.setItem('librarySortField', sortFieldSelect.value);
             localStorage.setItem('librarySortAsc', String(savedAsc));
             renderShelf();
         };

         sortFieldSelect.addEventListener('change', () => {
             applySort();
         });

         sortDirectionBtn.addEventListener('click', () => {
             savedAsc = !savedAsc;
             sortDirectionBtn.textContent = savedAsc ? '↑' : '↓';
             sortDirectionBtn.title = savedAsc ? 'Sorted ascending (click for descending)' : 'Sorted descending (click for ascending)';
             applySort();
         });

         const filterInput = document.createElement('input');
         filterInput.type = 'search';
         filterInput.className = 'library-filter';
         filterInput.placeholder = 'Filter: name, type, 2024, mar…';
         filterInput.title = 'Filter by name, type/extension (pdf, epub…), year (2024), month (mar) or 2024-03. Multiple words must all match.';
         filterInput.value = this.filterQuery || '';

         filterInput.addEventListener('input', () => {
             this.filterQuery = filterInput.value;
             renderShelf();
         });

         sortControls.appendChild(filterInput);
         sortControls.appendChild(sortFieldSelect);
         sortControls.appendChild(sortDirectionBtn);
         header.appendChild(sortControls);

         container.appendChild(header);

        // Bookshelf
        const shelf = document.createElement('div');
        shelf.className = 'library-shelf';

        // Find max file size for shadow scaling
        const maxSize = Math.max(...this.files.map(f => f.size), 1);

        for (const file of this.filterFiles(this.files, this.filterQuery)) {
            const bookItem = this.createBookItem(file, dirPath, maxSize);
            shelf.appendChild(bookItem);
        }

        container.appendChild(shelf);

        // Add tooltip container
        const tooltip = document.createElement('div');
        tooltip.className = 'library-tooltip';
        tooltip.id = 'library-tooltip';
        container.appendChild(tooltip);

        // Add loading indicator
        const loadingBar = document.createElement('div');
        loadingBar.className = 'library-loading';
        loadingBar.id = 'library-loading';
        loadingBar.innerHTML = `
            <div class="library-loading-text">Loading thumbnails... <span id="library-loading-percent">0%</span></div>
            <div class="library-loading-bar">
                <div class="library-loading-fill" id="library-loading-fill"></div>
            </div>
        `;
        container.insertBefore(loadingBar, shelf);

        contentOther.innerHTML = '';
        contentOther.appendChild(container);
        contentOther.style.display = 'block';

        // Load thumbnails with progress tracking
        this.loadThumbnails(shelf, dirPath);
    }

    getDirectoryName(path) {
        if (!path) return 'Root';
        const parts = path.split('/');
        return parts[parts.length - 1] || 'Root';
    }

    createBookItem(file, dirPath, maxSize) {
        const item = document.createElement('div');
        item.className = 'library-book';
        item.dataset.name = file.name;
        item.dataset.path = dirPath ? `${dirPath}/${file.name}` : file.name;

        // Calculate shadow depth based on file size (1-20px)
        const sizeRatio = file.size / maxSize;
        const shadowDepth = Math.max(3, Math.min(20, Math.floor(sizeRatio * 20)));
        const shadowBlur = shadowDepth * 1.5;

        item.style.setProperty('--book-shadow-depth', `${shadowDepth}px`);
        item.style.setProperty('--book-shadow-blur', `${shadowBlur}px`);

        // Collage look: a stable per-file tilt and placeholder height (same file, same look)
        let hash = 0;
        for (let i = 0; i < file.name.length; i++) {
            hash = (hash * 31 + file.name.charCodeAt(i)) >>> 0;
        }
        const tilt = ((hash % 7) - 3) * 0.6; // -1.8deg .. +1.8deg
        const placeholderRatio = 0.6 + ((hash >>> 3) % 8) * 0.12; // width / height
        item.style.setProperty('--tilt', `${tilt}deg`);
        item.style.setProperty('--thumb-ratio', placeholderRatio.toFixed(2));

        // Create thumbnail container
        const thumbContainer = document.createElement('div');
        thumbContainer.className = 'library-thumb-container';

        const thumbnail = document.createElement('div');
        thumbnail.className = `library-thumbnail library-thumb-${file.thumbnailType}`;
        thumbnail.dataset.type = file.thumbnailType;
        thumbnail.dataset.file = file.name;

        // Placeholder icon based on type
        const icon = this.getTypeIcon(file.thumbnailType, file.extension);
        thumbnail.innerHTML = `<span class="library-placeholder-icon">${icon}</span>`;

        thumbContainer.appendChild(thumbnail);

        // Add annotation badges overlay
        const annotation = this.annotations[file.name];
        if (annotation) {
            const badges = this.createAnnotationBadges(annotation);
            thumbContainer.appendChild(badges);
        }

        item.appendChild(thumbContainer);

        // File info
        const info = document.createElement('div');
        info.className = 'library-info';
        info.innerHTML = `
            <span class="library-name">${this.truncateName(file.name)}</span>
            <span class="library-size">${this.formatSize(file.size)}</span>
        `;
        item.appendChild(info);

        // Hover handlers for tooltip
        item.addEventListener('mouseenter', (e) => this.showTooltip(e, file, annotation));
        item.addEventListener('mousemove', (e) => this.moveTooltip(e));
        item.addEventListener('mouseleave', () => this.hideTooltip());

        // Click handler - directories navigate, files open
        item.addEventListener('click', (e) => {
            e.preventDefault();
            const filePath = dirPath ? `${dirPath}/${file.name}` : file.name;

            // Remove selection from other items
            const container = item.closest('.library-shelf');
            if (container) {
                container.querySelectorAll('.library-book.selected').forEach(el => {
                    el.classList.remove('selected');
                });
            }

            // Select this item
            item.classList.add('selected');

            if (file.isDirectory) {
                // Navigate into directory within library view
                this.render(filePath, document.getElementById('content-other'));
                return;
            }

            // Open file in new tab
            this.openInNewTab(filePath, file.name);
        });

        // Right-click: select the tile and offer rename / move / delete (same menu as the list)
        item.addEventListener('contextmenu', (e) => {
            e.preventDefault();
            e.stopPropagation();
            this.hideTooltip();
            const container = item.closest('.library-shelf');
            if (container) {
                container.querySelectorAll('.library-book.selected').forEach(el => el.classList.remove('selected'));
            }
            item.classList.add('selected');
            const filePath = dirPath ? `${dirPath}/${file.name}` : file.name;
            // The list view refreshes after the operation; this view has to redraw itself
            this.refreshAfterChange = true;
            if (typeof showContextMenu === 'function') {
                showContextMenu(e.clientX, e.clientY, filePath, file.name, file.isDirectory);
            }
        });

        return item;
    }

    createAnnotationBadges(annotation) {
        const badges = document.createElement('div');
        badges.className = 'library-badges';

        // Color indicator
        if (annotation.color) {
            const colorInfo = this.colors.find(c => c.name === annotation.color);
            if (colorInfo) {
                const colorBadge = document.createElement('span');
                colorBadge.className = 'library-badge library-badge-color';
                colorBadge.style.backgroundColor = colorInfo.hex;
                badges.appendChild(colorBadge);
            }
        }

        // Stars indicator
        if (annotation.stars) {
            const starsBadge = document.createElement('span');
            starsBadge.className = 'library-badge library-badge-stars';
            starsBadge.textContent = '★'.repeat(annotation.stars);
            badges.appendChild(starsBadge);
        }

        // Comment indicator
        if (annotation.comment) {
            const commentBadge = document.createElement('span');
            commentBadge.className = 'library-badge library-badge-comment';
            commentBadge.textContent = '💬';
            badges.appendChild(commentBadge);
        }

        // Bookmark indicator
        if (annotation.bookmark || annotation.bookmarks) {
            const bookmarkBadge = document.createElement('span');
            bookmarkBadge.className = 'library-badge library-badge-bookmark';
            bookmarkBadge.textContent = '🔖';
            badges.appendChild(bookmarkBadge);
        }

        return badges;
    }

    showTooltip(e, file, annotation) {
        const tooltip = document.getElementById('library-tooltip');
        if (!tooltip) return;

        let html = `<div class="tooltip-filename">${file.name}</div>`;
        html += `<div class="tooltip-size">${this.formatSize(file.size)}</div>`;
        if (file.corruptedReason) {
            const safeReason = String(file.corruptedReason)
                .replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
            html += `<div class="tooltip-corrupted">⚠️ ${safeReason}</div>`;
        }

        if (annotation) {
            html += '<div class="tooltip-annotations">';

            if (annotation.stars) {
                html += `<div class="tooltip-stars">${'⭐'.repeat(annotation.stars)} (${annotation.stars}/5)</div>`;
            }

            if (annotation.color) {
                const colorInfo = this.colors.find(c => c.name === annotation.color);
                if (colorInfo) {
                    html += `<div class="tooltip-color">
                        <span class="tooltip-color-dot" style="background:${colorInfo.hex}"></span>
                        ${colorInfo.label}
                    </div>`;
                }
            }

            if (annotation.comment) {
                html += `<div class="tooltip-comment">💬 ${annotation.comment}</div>`;
            }

            if (annotation.bookmark || annotation.bookmarks) {
                const bookmarkList = [];
                
                if (annotation.bookmark) {
                    bookmarkList.push(annotation.bookmark);
                }
                if (Array.isArray(annotation.bookmarks)) {
                    bookmarkList.push(...annotation.bookmarks);
                }

                const uniqueNames = [...new Set(bookmarkList
                    .map(b => b && typeof b === 'object' ? b.name : null)
                    .filter(Boolean)
                )];

                if (uniqueNames.length > 0) {
                    html += `<div class="tooltip-bookmark">🔖 Bookmarks:<br>${uniqueNames.join('<br>')}</div>`;
                } else if (bookmarkList.length > 0) {
                    html += `<div class="tooltip-bookmark">🔖 Bookmarked (${bookmarkList.length})</div>`;
                }
            }

            html += '</div>';
        }

        tooltip.innerHTML = html;
        tooltip.style.display = 'block';
        this.moveTooltip(e);
    }

    moveTooltip(e) {
        const tooltip = document.getElementById('library-tooltip');
        if (!tooltip) return;

        const rect = tooltip.getBoundingClientRect();
        let x = e.clientX + 15;
        let y = e.clientY + 15;

        // Keep tooltip on screen
        if (x + rect.width > window.innerWidth) {
            x = e.clientX - rect.width - 15;
        }
        if (y + rect.height > window.innerHeight) {
            y = e.clientY - rect.height - 15;
        }

        tooltip.style.left = x + 'px';
        tooltip.style.top = y + 'px';
    }

    hideTooltip() {
        const tooltip = document.getElementById('library-tooltip');
        if (tooltip) {
            tooltip.style.display = 'none';
        }
    }

     getTypeIcon(type, extension) {
         const icons = {
             'directory': '📁',
             'video': '🎬',
             'image': '🖼️',
             'pdf': '📄',
             'comic': '📚',
             'epub': '📖',
             'docx': '📝',
             'model': '🧊',
             'blend': '🧊',
             'generic': '📄'
         };
         return icons[type] || icons.generic;
     }

    truncateName(name) {
        if (name.length > 25) {
            const ext = name.includes('.') ? name.split('.').pop() : '';
            const baseName = name.substring(0, name.length - ext.length - 1);
            return baseName.substring(0, 20) + '...' + (ext ? '.' + ext : '');
        }
        return name;
    }

    formatSize(bytes) {
        if (bytes === 0) return '0 B';
        const k = 1024;
        const sizes = ['B', 'KB', 'MB', 'GB'];
        const i = Math.floor(Math.log(bytes) / Math.log(k));
        return parseFloat((bytes / Math.pow(k, i)).toFixed(1)) + ' ' + sizes[i];
    }

    /**
     * Thumbnails in two levels of detail, for the whole folder in one streamed request each:
     * a tiny pass fills every tile quickly (it drives the progress bar), then a sharp pass
     * replaces them. The server renders them in parallel and caches both levels, so a folder
     * seen before shows at once. Servers without /api/thumbnails get one request per tile.
     */
    async loadThumbnails(shelf, dirPath) {
        if (this.thumbAbort) this.thumbAbort.abort();
        const abort = new AbortController();
        this.thumbAbort = abort;

        const items = [...shelf.querySelectorAll('.library-thumbnail')];
        this.loadModelThumbnails(items, dirPath, abort.signal);
        const total = items.length;
        let loaded = 0;
        const updateProgress = () => this.updateThumbProgress(total, loaded);
        updateProgress();

        const THUMB_TYPES = new Set(['video', 'image', 'pdf', 'comic', 'epub', 'docx', 'blend']);
        const jobs = [];
        for (const item of items) {
            if (THUMB_TYPES.has(item.dataset.type)) jobs.push({ item, name: item.dataset.file, ok: false });
            else loaded++;
        }
        updateProgress();
        if (jobs.length === 0) return;

        const byName = new Map(jobs.map(j => [j.name, j]));
        const tiny = await this.streamThumbnails(dirPath, jobs, 96, abort.signal, (job, url, msg) => {
            if (url) {
                job.ok = true;
                this.showThumbnail(job.item, url);
            } else if (msg && msg.corrupted) {
                this.showCorrupted(job.item, job.name, msg.error);
            } else {
                this.showPlaceholder(job.item);
            }
            loaded++;
            updateProgress();
        }, byName);
        if (tiny === 'unsupported') {
            if (!abort.signal.aborted) this.loadThumbnailsOneByOne(shelf, dirPath);
            return;
        }
        if (abort.signal.aborted) return;
        // Whatever never arrived (stream cut) must not leave the bar stuck
        for (const job of jobs) if (!job.done) { job.done = true; loaded++; }
        updateProgress();

        const sharp = jobs.filter(j => j.ok);
        if (sharp.length) {
            await this.streamThumbnails(dirPath, sharp, 400, abort.signal, (job, url) => {
                if (url) this.showThumbnail(job.item, url);
            }, byName);
        }
    }

    /**
     * POST the folder's file names and handle each thumbnail as the server streams it back.
     * Returns 'unsupported' when the server has no batch endpoint.
     */
    async streamThumbnails(dirPath, jobs, size, signal, onThumb, byName) {
        for (const job of jobs) job.done = false;
        let response;
        try {
            response = await fetch('/api/thumbnails', {
                method: 'POST',
                headers: { 'Content-Type': 'application/json' },
                body: JSON.stringify({ dir: dirPath || '', files: jobs.map(j => j.name), size }),
                signal,
            });
        } catch (e) {
            return signal.aborted ? 'aborted' : 'unsupported';
        }
        if (response.status === 404 || response.status === 405) return 'unsupported';
        if (!response.ok || !response.body) return 'failed';

        const reader = response.body.getReader();
        const decoder = new TextDecoder();
        let buffer = '';
        const handle = (line) => {
            if (!line.trim()) return;
            let msg;
            try { msg = JSON.parse(line); } catch { return; }
            const job = byName.get(msg.name);
            if (!job || job.done) return;
            job.done = true;
            onThumb(job, msg.data ? `data:${msg.type};base64,${msg.data}` : null, msg);
        };
        try {
            for (;;) {
                const { value, done } = await reader.read();
                if (done) break;
                buffer += decoder.decode(value, { stream: true });
                let nl;
                while ((nl = buffer.indexOf('\n')) >= 0) {
                    handle(buffer.slice(0, nl));
                    buffer = buffer.slice(nl + 1);
                }
            }
            handle(buffer);
        } catch (e) {
            if (!signal.aborted) window.logger.info('Thumbnail stream interrupted', e);
        }
        return 'ok';
    }

    showThumbnail(item, url) {
        let img = item.querySelector('img.library-thumb-img');
        if (!img) {
            img = document.createElement('img');
            img.className = 'library-thumb-img';
            img.onload = () => {
                // Tile takes the image's own shape so the shelf packs like a collage
                if (img.naturalWidth && img.naturalHeight) {
                    const ratio = Math.min(1.8, Math.max(0.5, img.naturalWidth / img.naturalHeight));
                    item.closest('.library-book').style.setProperty('--thumb-ratio', ratio.toFixed(3));
                }
                item.querySelector('.library-placeholder-icon').style.display = 'none';
            };
            img.onerror = () => this.showPlaceholder(item);
            item.insertBefore(img, item.firstChild);
        }
        img.src = url;
    }

    /** 3D model tiles are drawn in the page (see ModelThumbnailer), one after another. */
    async loadModelThumbnails(items, dirPath, signal) {
        if (!window.ModelThumbnailer) return;
        for (const item of items) {
            if (signal.aborted) return;
            if (item.dataset.type !== 'model' || !window.ModelThumbnailer.supports(item.dataset.file)) continue;
            const name = item.dataset.file;
            const info = (this.files || []).find(f => f.name === name) || {};
            const url = await window.ModelThumbnailer.thumbnail({
                path: dirPath ? `${dirPath}/${name}` : name,
                name,
                size: info.size,
                modified: info.modified,
                signal,
            });
            if (url && !signal.aborted && item.isConnected) this.showThumbnail(item, url);
        }
    }

    showPlaceholder(item) {
        const img = item.querySelector('img.library-thumb-img');
        if (img) img.style.display = 'none';
        item.querySelector('.library-placeholder-icon').style.display = 'flex';
    }

    showCorrupted(item, fileName, reason) {
        this.showPlaceholder(item);
        const text = reason || 'Corrupted or unreadable file';
        const shortText = text.replace(/^Corrupted:\s*/i, '');
        const book = item.closest('.library-book');
        if (book) {
            book.classList.add('library-book-corrupted');
            book.title = `⚠️ ${text}`;
        }
        const f = this.files && this.files.find(entry => entry.name === fileName);
        if (f) f.corruptedReason = text;

        if (!item.querySelector('.library-corrupted-badge')) {
            const badge = document.createElement('div');
            badge.className = 'library-corrupted-badge';
            badge.textContent = '⚠️ CORRUPTED';
            item.appendChild(badge);
        }
        let reasonEl = item.querySelector('.library-corrupted-reason');
        if (!reasonEl) {
            reasonEl = document.createElement('div');
            reasonEl.className = 'library-corrupted-reason';
            item.appendChild(reasonEl);
        }
        reasonEl.textContent = shortText;
    }

    updateThumbProgress(total, loaded) {
        const percent = total > 0 ? Math.round((loaded / total) * 100) : 100;
        const percentEl = document.getElementById('library-loading-percent');
        const fillEl = document.getElementById('library-loading-fill');
        const loadingEl = document.getElementById('library-loading');
        if (percentEl) percentEl.textContent = `${percent}%`;
        if (fillEl) fillEl.style.width = `${percent}%`;
        if (percent >= 100 && loadingEl) {
            setTimeout(() => {
                loadingEl.classList.add('complete');
                setTimeout(() => { loadingEl.style.display = 'none'; }, 300);
            }, 200);
        }
    }

    /** One request per tile (servers without /api/thumbnails). */
    async loadThumbnailsOneByOne(shelf, dirPath) {
        const items = shelf.querySelectorAll('.library-thumbnail');
        const total = items.length;
        let loaded = 0;

        const updateProgress = () => {
            const percent = total > 0 ? Math.round((loaded / total) * 100) : 100;
            const percentEl = document.getElementById('library-loading-percent');
            const fillEl = document.getElementById('library-loading-fill');
            const loadingEl = document.getElementById('library-loading');

            if (percentEl) percentEl.textContent = `${percent}%`;
            if (fillEl) fillEl.style.width = `${percent}%`;

            // Hide loading bar when complete
            if (percent >= 100 && loadingEl) {
                setTimeout(() => {
                    loadingEl.classList.add('complete');
                    setTimeout(() => {
                        loadingEl.style.display = 'none';
                    }, 300);
                }, 200);
            }
        };

        // Show initial state
        updateProgress();

        for (const item of items) {
            const type = item.dataset.type;
            const fileName = item.dataset.file;
            const filePath = dirPath ? `${dirPath}/${fileName}` : fileName;

            try {
                let thumbnailUrl = null;

                if (type === 'video') {
                    thumbnailUrl = `/video-thumbnail?path=${encodeURIComponent(filePath)}&position=0.5`;
                } else if (type === 'image') {
                    thumbnailUrl = `/files?path=${encodeURIComponent(filePath)}`;
                } else if (type === 'pdf') {
                    thumbnailUrl = `/pdf-preview?path=${encodeURIComponent(filePath)}&page=1`;
                } else if (type === 'comic') {
                    thumbnailUrl = `/comic-preview?path=${encodeURIComponent(filePath)}&index=0`;
                } else if (type === 'epub') {
                    thumbnailUrl = `/epub-cover?path=${encodeURIComponent(filePath)}`;
                } else if (type === 'docx') {
                    thumbnailUrl = `/docx-preview?path=${encodeURIComponent(filePath)}`;
                } else if (type === 'blend') {
                    thumbnailUrl = `/blend-preview?path=${encodeURIComponent(filePath)}`;
                }

                if (thumbnailUrl) {
                    const img = document.createElement('img');
                    img.className = 'library-thumb-img';
                    img.loading = 'lazy';
                    img.onerror = () => {
                        img.style.display = 'none';
                        item.querySelector('.library-placeholder-icon').style.display = 'flex';
                        loaded++;
                        updateProgress();
                    };
                    img.onload = () => {
                        // Tile takes the image's own shape so the shelf packs like a collage
                        if (img.naturalWidth && img.naturalHeight) {
                            const ratio = Math.min(1.8, Math.max(0.5, img.naturalWidth / img.naturalHeight));
                            item.closest('.library-book').style.setProperty('--thumb-ratio', ratio.toFixed(3));
                        }
                        item.querySelector('.library-placeholder-icon').style.display = 'none';
                        loaded++;
                        updateProgress();
                    };
                    img.src = thumbnailUrl;
                    item.insertBefore(img, item.firstChild);
                } else {
                    // No thumbnail URL, count as loaded
                    loaded++;
                    updateProgress();
                }
            } catch (e) {
                window.logger.info('Thumbnail load error for', fileName, e);
                loaded++;
                updateProgress();
            }
        }
    }

    openInNewTab(filePath, fileName) {
        // Open file in a new browser tab with the app
        // Note: URLSearchParams.get('file') returns a decoded value, so we must
        // encode each segment to preserve slashes and special characters.
        const encodedFilePath = filePath
            .split('/')
            .map(segment => encodeURIComponent(segment))
            .join('/');
        const url = `/?file=${encodedFilePath}`;
        window.open(url, '_blank');
    }
}

// Create global instance
window.libraryRenderer = new LibraryRenderer();

// A file renamed, moved or deleted from this view's right-click menu: show the folder again
document.addEventListener('files-changed', () => {
    const lib = window.libraryRenderer;
    if (!lib.refreshAfterChange) return;
    lib.refreshAfterChange = false;
    const contentOther = document.getElementById('content-other');
    if (contentOther) lib.render(lib.currentPath, contentOther);
});
