// Keyboard help for whatever is on screen: '?' or the corner button lists only the keys that
// work on the current page, each with a short description.
(function () {
    const MARKS = [
        ['1–5', 'Rate with 1 to 5 stars'],
        ['r g b y', 'Label red, green, blue or yellow'],
        ['c', 'Add or edit a comment']
    ];
    const PAGES = [
        ['← / a', 'Previous page'],
        ['→ / d', 'Next page'],
        ['Home / End', 'First / last page']
    ];
    const PANELS = [
        ['. / ,', 'Next / previous comic panel'],
        ['0', 'First panel']
    ];

    const HELP = {
        library: ['Folder', [
            ['Arrow keys', 'Move through the file list'],
            ['Enter', 'Open the selected file'],
            ['/', 'Search'],
            ...MARKS,
            ['w l o p', 'Label white, black, orange or purple'],
            ['s', 'Remove the colour label']
        ]],
        comic: ['Comic', [
            ...PAGES, ...PANELS,
            ['1', 'Single or double page'],
            ['n / p', 'Next / previous comic in the folder'],
            ['t', 'Table of contents'],
            ['b', 'Black background (full screen)'],
            ...MARKS
        ]],
        pdf: ['PDF', [
            ...PAGES, ...PANELS,
            ['n / p', 'Next / previous PDF (folder or ZIP)'],
            ['t', 'Table of contents'],
            ['b', 'Black background (full screen)'],
            ...MARKS
        ]],
        epub: ['E-book', [
            ['← / a, →', 'Previous / next chapter or screen'],
            ['. / ,', 'Forward / back one screen'],
            ['Home / End', 'First / last chapter'],
            ['+ / −', 'Larger / smaller text'],
            ['d', 'One or two chapters side by side'],
            ['v', 'Treat the first chapter as a cover'],
            ['t', 'Table of contents'],
            ['z', 'Focus view'],
            ['n / p', 'Next / previous e-book in the folder']
        ]],
        archive: ['Archive (ZIP / RAR)', [
            ['↑ / ↓', 'Move through the entries'],
            ['Enter', 'Open the entry'],
            ['Backspace', 'Go up one folder'],
            ['← / a, → / d', 'Previous / next page or file'],
            ['n / p', 'Next / previous file in the archive'],
            ...PANELS
        ]],
        video: ['Video', [
            ['Space', 'Play / pause'],
            ['n / p, PgDn / PgUp', 'Next / previous video'],
            ['↓ / ↑', 'Next / previous video'],
            ['z', 'Fill the screen, cropping black bars'],
            ['t', 'Chapters'],
            ['s', 'Search for subtitles'],
            ['m', 'Add a bookmark here'],
            ['b', 'List bookmarks'],
            ...MARKS
        ]],
        audio: ['Audio', [
            ['Space', 'Play / pause (player focused)'],
            ...MARKS
        ]],
        image: ['Image', [
            ['b', 'Black background (full screen)'],
            ...MARKS
        ]],
        text: ['Text', [
            ['t', 'Table of contents (headings)'],
            ['← / →', 'Previous / next page'],
            ['d', 'One or two pages'],
            ['c', 'Treat the first page as a cover']
        ]],
        model: ['3D model', [
            ['← / →', 'Previous / next model'],
            ['Drag / wheel', 'Rotate / zoom']
        ]],
        docx: ['Word document', [['← / →', 'Previous / next page']]],
        other: ['File', [...MARKS]]
    };

    const ALWAYS = [
        ['f / Ctrl+F', 'Full screen'],
        ['h', 'Hide / show the side columns'],
        ['Esc', 'Close this, or go back'],
        ['?', 'Show this help']
    ];

    const TYPES = {
        comic: /\.(cbz|cbr)$/i,
        pdf: /\.pdf$/i,
        epub: /\.epub$/i,
        archive: /\.(zip|rar|7z|tar|tgz|tar\.gz|oar)$/i,
        video: /\.(mp4|avi|mov|mkv|webm|mpe?g|wmv|m4v|flv|mts|m2ts|ogv|3gp)$/i,
        audio: /\.(mp3|wav|flac|ogg|aac|m4a|opus)$/i,
        image: /\.(jpe?g|jfif|png|gif|webp|bmp|ico|tiff?|svg)$/i,
        model: /\.(stl|obj|ply|glb|gltf|fbx|dae|3mf|blend)$/i,
        docx: /\.docx$/i,
        text: /\.(txt|md|markdown|log|json|js|ts|py|rs|c|h|cpp|java|go|css|xml|ya?ml|toml|ini|sh|ps1|sql|srt|vtt)$/i
    };

    let openName = null;

    function pageKind() {
        if (document.querySelector('.archive-container')) return 'archive';
        if (!openName) return 'library';
        return Object.keys(TYPES).find(kind => TYPES[kind].test(openName)) || 'other';
    }

    function close() {
        document.getElementById('shortcut-help-popup')?.remove();
        window.removeEventListener('keydown', onKey, true);
    }

    // Capture on window so Esc closes the help without also closing the viewer behind it
    function onKey(event) {
        if (event.key !== 'Escape') return;
        event.preventDefault();
        event.stopImmediatePropagation();
        close();
    }

    function section(title, rows) {
        const heading = document.createElement('h3');
        heading.textContent = title;
        heading.style.cssText = 'margin:14px 0 6px;color:#00aacc;font-size:1.05rem;';
        const table = document.createElement('table');
        table.style.cssText = 'width:100%;border-collapse:collapse;';
        for (const [key, text] of rows) {
            const tr = table.insertRow();
            const k = tr.insertCell();
            k.textContent = key;
            k.style.cssText = 'padding:3px 16px 3px 0;white-space:nowrap;font-weight:600;';
            tr.insertCell().textContent = text;
        }
        return [heading, table];
    }

    function showShortcutHelpPopup() {
        close();
        const [title, rows] = HELP[pageKind()];
        const backdrop = document.createElement('div');
        backdrop.id = 'shortcut-help-popup';
        backdrop.style.cssText = 'position:fixed;inset:0;background:rgba(0,0,0,0.5);z-index:2147483001;display:flex;align-items:center;justify-content:center;';
        const modal = document.createElement('div');
        modal.style.cssText = 'background:#23272e;color:#d4d4d4;border:1px solid #444;border-radius:10px;padding:18px 26px;min-width:340px;max-width:90vw;max-height:88vh;overflow:auto;';
        modal.append(...section(`Keys: ${title}`, rows), ...section('Everywhere', ALWAYS));
        backdrop.appendChild(modal);
        backdrop.addEventListener('click', e => { if (e.target === backdrop) close(); });
        // Only the full screen element's subtree is visible while in full screen
        (document.fullscreenElement || document.body).appendChild(backdrop);
        window.addEventListener('keydown', onKey, true);
    }

    function addButton() {
        const button = document.createElement('button');
        button.id = 'shortcut-help-button';
        button.textContent = '?';
        button.title = 'Keys for this page (?)';
        button.style.cssText = 'position:fixed;right:14px;bottom:14px;width:34px;height:34px;border-radius:50%;border:1px solid #555;background:rgba(35,39,46,0.85);color:#fff;font-size:1.1rem;cursor:pointer;z-index:2147483000;';
        button.addEventListener('click', showShortcutHelpPopup);
        document.body.appendChild(button);
        // Follow the full screen element, otherwise the button disappears there
        document.addEventListener('fullscreenchange', () => {
            const host = document.fullscreenElement;
            (host && !/^(VIDEO|IMG|IFRAME|CANVAS)$/.test(host.tagName) ? host : document.body).appendChild(button);
        });
    }

    window.showShortcutHelpPopup = showShortcutHelpPopup;
    window.setHelpContext = name => { openName = name; };
    addButton();
})();
