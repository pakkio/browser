// Table of contents side panel shared by the EPUB and text readers (T opens and closes it).

/** Extensions whose headings are read as Markdown */
const TOC_MARKDOWN_EXTS = ['md', 'markdown'];
/** Plain-text extensions where chapter-like lines are looked for */
const TOC_PLAIN_EXTS = ['txt', 'text', 'log', 'nfo'];
/** A heading line longer than this is prose, not a title */
const TOC_MAX_TITLE = 90;
/** Stop collecting past this many entries (a list this long is noise, not a contents page) */
const TOC_MAX_ENTRIES = 2000;

const TOC_CHAPTER_WORDS = /^(chapter|capitolo|cap\.|part|parte|book|libro|section|sezione|act|atto|scene|scena|prologue|prologo|epilogue|epilogo|introduction|introduzione|preface|prefazione|foreword|premessa|appendix|appendice|conclusion|conclusione|afterword|postfazione|interlude|interludio)\b/i;
const TOC_TOP_WORDS = /^(part|parte|book|libro|act|atto)\b/i;
const TOC_ROMAN = /^(?=[MDCLXVI])M{0,4}(CM|CD|D?C{0,3})(XC|XL|L?X{0,3})(IX|IV|V?I{0,3})\.?$/;

function tocIsBlank(line) {
    return line === undefined || line.trim() === '';
}

/**
 * Headings of a text file, for the contents panel.
 * Markdown: ATX (#) and setext (=== / ---) headings, outside fenced code.
 * Plain text: chapter words (Chapter, Capitolo, Part…), lone Roman numerals, short ALL-CAPS lines
 * and underlined lines, each standing alone between blank lines.
 * @param {string} text file contents
 * @param {string} extension lower-case extension without the dot
 * @returns {{title: string, level: number, line: number}[]} line is 0-based
 */
function extractTextHeadings(text, extension) {
    const isMarkdown = TOC_MARKDOWN_EXTS.includes(extension);
    if (!isMarkdown && !TOC_PLAIN_EXTS.includes(extension)) return [];

    const lines = text.replace(/\r/g, '').split('\n');
    const entries = [];
    let inFence = false;

    for (let i = 0; i < lines.length && entries.length < TOC_MAX_ENTRIES; i++) {
        const raw = lines[i];
        const line = raw.trim();
        if (!line) continue;
        const next = lines[i + 1] !== undefined ? lines[i + 1].trim() : '';

        if (isMarkdown) {
            if (/^(```|~~~)/.test(line)) { inFence = !inFence; continue; }
            if (inFence) continue;
            const atx = /^(#{1,6})\s+(.+?)\s*#*\s*$/.exec(line);
            if (atx) {
                entries.push({ title: atx[2], level: atx[1].length, line: i });
                continue;
            }
        }

        // Underlined: Title / ===== (level 1) or Title / ----- (level 2)
        if (line.length <= TOC_MAX_TITLE && /^(={3,}|-{3,})$/.test(next) && !/^[-*+>|]/.test(line)) {
            entries.push({ title: line, level: next[0] === '=' ? 1 : 2, line: i });
            i++;
            continue;
        }
        if (isMarkdown) continue;

        // Plain text: a title stands alone, with a blank line (or the file edge) on both sides
        if (line.length > TOC_MAX_TITLE || !tocIsBlank(lines[i - 1]) || !tocIsBlank(lines[i + 1])) continue;
        if (TOC_CHAPTER_WORDS.test(line)) {
            entries.push({ title: line, level: TOC_TOP_WORDS.test(line) ? 1 : 2, line: i });
        } else if (TOC_ROMAN.test(line)) {
            entries.push({ title: line, level: 2, line: i });
        } else if (line.length >= 3 && line.length <= 60 && /[A-Z].*[A-Z]/.test(line)
            && line === line.toUpperCase() && !/[.,;:]$/.test(line) && /^[^a-z]*$/.test(line)
            && !/^[\d\W_]+$/.test(line)) {
            entries.push({ title: line, level: 1, line: i });
        }
    }

    // Shift levels so the outermost one used starts at the left edge
    const top = entries.reduce((min, e) => Math.min(min, e.level), Infinity);
    entries.forEach(e => { e.level -= top - 1; });
    return entries;
}

/**
 * Contents of a comic archive from the entry name of each page (in page order).
 * Pages in subfolders (chapters, issues) give one entry per folder, nested like the folders and
 * pointing at the folder's first page; a PDF stored in the archive counts as a folder of its
 * pages. An archive with every page in one folder lists the pages themselves.
 * @param {string[]} names
 * @returns {{title: string, level: number, page: number}[]} page is 1-based
 */
function comicTocEntries(names) {
    if (!Array.isArray(names) || names.length === 0) return [];
    const counts = new Map();
    names.forEach(n => counts.set(n, (counts.get(n) || 0) + 1));

    // Grouping path of each page: its folders, plus the file itself when it holds several pages (a PDF)
    const paths = names.map(n => {
        const parts = String(n).replace(/\\/g, '/').split('/').filter(Boolean);
        const file = parts.pop() || String(n);
        return counts.get(n) > 1 ? [...parts, file] : parts;
    });

    // Leave out the folders every page shares (an archive often wraps everything in one folder)
    let common = 0;
    while (paths.every(p => p.length > common && p[common] === paths[0][common])) common++;
    const grouped = paths.map(p => p.slice(common));

    if (grouped.every(p => p.length === 0)) {
        return names.map((n, i) => ({
            title: `${i + 1}. ${String(n).replace(/\\/g, '/').split('/').pop()}`,
            level: 1,
            page: i + 1,
        }));
    }

    const entries = [];
    let previous = [];
    grouped.forEach((p, i) => {
        let same = 0;
        while (same < p.length && same < previous.length && p[same] === previous[same]) same++;
        for (let depth = same; depth < p.length; depth++) {
            entries.push({ title: p[depth].replace(/\.[^.]+$/, ''), level: depth + 1, page: i + 1 });
        }
        previous = p;
    });
    return entries;
}

/**
 * Seconds as h:mm:ss or m:ss, for chapter start times.
 * @param {number} seconds
 */
function formatTocTime(seconds) {
    const s = Math.max(0, Math.floor(seconds || 0));
    const h = Math.floor(s / 3600);
    const m = Math.floor((s % 3600) / 60);
    const sec = String(s % 60).padStart(2, '0');
    return h > 0 ? `${h}:${String(m).padStart(2, '0')}:${sec}` : `${m}:${sec}`;
}

class TocPanel {
    /**
     * @param {HTMLElement} host positioned element the panel overlays (left side)
     * @param {{title: string, level?: number}[]} entries
     * @param {(index: number) => void} onSelect called with the clicked entry's index
     */
    constructor(host, entries, onSelect) {
        this.entries = entries;
        this.onSelect = onSelect;
        this.current = -1;

        this.el = document.createElement('div');
        this.el.className = 'toc-panel';
        this.el.innerHTML = `
            <div class="toc-panel-header">
                <span>Contents</span>
                <button class="toc-panel-close" title="Close (T or Esc)">✕</button>
            </div>
            <input class="toc-panel-filter" type="search" placeholder="Filter…">
            <ul class="toc-panel-list"></ul>
        `;
        this.list = this.el.querySelector('.toc-panel-list');
        this.filter = this.el.querySelector('.toc-panel-filter');

        entries.forEach((entry, index) => {
            const li = document.createElement('li');
            li.className = 'toc-panel-item';
            const label = document.createElement('span');
            label.className = 'toc-panel-label';
            label.textContent = entry.title;
            li.appendChild(label);
            if (entry.hint) {
                const hint = document.createElement('span');
                hint.className = 'toc-panel-hint';
                hint.textContent = entry.hint;
                li.appendChild(hint);
            }
            li.title = entry.title;
            li.style.paddingLeft = `${12 + ((entry.level || 1) - 1) * 16}px`;
            li.addEventListener('click', () => this.select(index));
            this.list.appendChild(li);
        });

        this.el.querySelector('.toc-panel-close').addEventListener('click', () => this.close());
        this.filter.addEventListener('input', () => this.applyFilter());
        this.filter.addEventListener('keydown', (e) => {
            e.stopPropagation();
            if (e.key === 'Escape') {
                e.preventDefault();
                this.close();
            } else if (e.key === 'Enter') {
                const first = [...this.list.children].findIndex(li => !li.hidden);
                if (first >= 0) this.select(first);
            }
        });

        host.appendChild(this.el);
    }

    get isOpen() {
        return this.el.classList.contains('open');
    }

    /** @param {number} current index of the entry the reader is in (highlighted and scrolled to) */
    open(current = -1) {
        this.setCurrent(current);
        this.el.classList.add('open');
        const item = this.list.children[this.current];
        if (item) item.scrollIntoView({ block: 'center' });
    }

    close() {
        this.el.classList.remove('open');
        this.filter.value = '';
        this.applyFilter();
        if (document.activeElement === this.filter) this.filter.blur();
    }

    toggle(current = -1) {
        if (this.isOpen) this.close(); else this.open(current);
    }

    setCurrent(index) {
        const old = this.list.children[this.current];
        if (old) old.classList.remove('current');
        this.current = index;
        const item = this.list.children[index];
        if (item) item.classList.add('current');
    }

    select(index) {
        this.setCurrent(index);
        this.close();
        this.onSelect(index);
    }

    applyFilter() {
        const q = this.filter.value.trim().toLowerCase();
        [...this.list.children].forEach((li, i) => {
            li.hidden = q !== '' && !this.entries[i].title.toLowerCase().includes(q);
        });
    }

    destroy() {
        this.el.remove();
    }
}

if (typeof module !== 'undefined' && module.exports) {
    module.exports = { extractTextHeadings, comicTocEntries, formatTocTime, TocPanel };
}
