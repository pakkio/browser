/**
 * @jest-environment jsdom
 */

const { extractTextHeadings, comicTocEntries, formatTocTime, TocPanel } = require('../../public/renderers/toc-panel');

describe('extractTextHeadings', () => {
    test('reads Markdown ATX and setext headings, skipping fenced code', () => {
        const md = [
            '# Title',
            'intro',
            '## Install ##',
            '```',
            '# not a heading',
            '```',
            'Usage',
            '-----',
            '### Deep',
        ].join('\n');
        expect(extractTextHeadings(md, 'md')).toEqual([
            { title: 'Title', level: 1, line: 0 },
            { title: 'Install', level: 2, line: 2 },
            { title: 'Usage', level: 2, line: 6 },
            { title: 'Deep', level: 3, line: 8 },
        ]);
    });

    test('finds chapter lines, Roman numerals and ALL-CAPS titles standing alone in plain text', () => {
        const txt = [
            'PART ONE',
            '',
            'Capitolo 1',
            '',
            'It was a dark night. The wind was blowing.',
            '',
            'IV',
            '',
            'More text here.',
            '',
            'THE RETURN',
            '',
            'Chapter 2 inline with text',
            'that continues on the next line.',
        ].join('\n');
        expect(extractTextHeadings(txt, 'txt')).toEqual([
            { title: 'PART ONE', level: 1, line: 0 },
            { title: 'Capitolo 1', level: 2, line: 2 },
            { title: 'IV', level: 2, line: 6 },
            { title: 'THE RETURN', level: 1, line: 10 },
        ]);
    });

    test('shifts levels so the outermost used is level 1', () => {
        const md = '### A\n\n#### B\n';
        expect(extractTextHeadings(md, 'md').map(e => e.level)).toEqual([1, 2]);
    });

    test('handles CRLF line endings', () => {
        expect(extractTextHeadings('Intro\r\n=====\r\ntext\r\n', 'txt')).toEqual([
            { title: 'Intro', level: 1, line: 0 },
        ]);
    });

    test('returns nothing for code files and for prose without titles', () => {
        expect(extractTextHeadings('# comment\nCHAPTER 1\n', 'py')).toEqual([]);
        expect(extractTextHeadings('Just a sentence.\nAnother one.\n', 'txt')).toEqual([]);
    });
});

describe('comicTocEntries', () => {
    test('one entry per chapter folder, nested, skipping the shared top folder', () => {
        const names = ['Saga/Ch 1/001.jpg', 'Saga/Ch 1/002.jpg', 'Saga/Ch 2/001.jpg', 'Saga/Ch 2/Part B/001.jpg'];
        expect(comicTocEntries(names)).toEqual([
            { title: 'Ch 1', level: 1, page: 1 },
            { title: 'Ch 2', level: 1, page: 3 },
            { title: 'Part B', level: 2, page: 4 },
        ]);
    });

    test('a PDF inside the archive is a chapter of its pages', () => {
        expect(comicTocEntries(['a.jpg', 'story.pdf', 'story.pdf', 'z.jpg'])).toEqual([
            { title: 'story', level: 1, page: 2 },
        ]);
    });

    test('a flat archive lists its pages', () => {
        expect(comicTocEntries(['scans/p1.jpg', 'scans/p2.jpg'])).toEqual([
            { title: '1. p1.jpg', level: 1, page: 1 },
            { title: '2. p2.jpg', level: 1, page: 2 },
        ]);
        expect(comicTocEntries([])).toEqual([]);
        expect(comicTocEntries(undefined)).toEqual([]);
    });

    test('handles backslash separators', () => {
        expect(comicTocEntries(['A\\1.jpg', 'B\\1.jpg']).map(e => e.title)).toEqual(['A', 'B']);
    });
});

describe('formatTocTime', () => {
    test('formats minutes and hours', () => {
        expect(formatTocTime(0)).toBe('0:00');
        expect(formatTocTime(61.9)).toBe('1:01');
        expect(formatTocTime(3725)).toBe('1:02:05');
    });
});

describe('comicPageNames', () => {
    test('reads plain names and page objects', () => {
        const { comicPageNames } = require('../../lib/comic-handlers');
        expect(comicPageNames(['a.jpg', { file: 'b.png', type: 'image' }, { file: 'c.pdf', pdfPage: 2 }]))
            .toEqual(['a.jpg', 'b.png', 'c.pdf']);
    });
});

describe('TocPanel', () => {
    let host;
    let selected;
    let panel;

    beforeEach(() => {
        document.body.innerHTML = '<div id="host"></div>';
        host = document.getElementById('host');
        Element.prototype.scrollIntoView = jest.fn();
        selected = [];
        panel = new TocPanel(host, [
            { title: 'Prologue', level: 1 },
            { title: 'The Storm', level: 2 },
            { title: 'Epilogue', level: 1 },
        ], (i) => selected.push(i));
    });

    test('opens on the current entry and closes again with toggle', () => {
        panel.toggle(1);
        expect(panel.isOpen).toBe(true);
        expect(host.querySelector('.toc-panel-item.current').textContent).toBe('The Storm');
        panel.toggle();
        expect(panel.isOpen).toBe(false);
    });

    test('a click selects the entry and closes the panel', () => {
        panel.open();
        host.querySelectorAll('.toc-panel-item')[2].click();
        expect(selected).toEqual([2]);
        expect(panel.isOpen).toBe(false);
    });

    test('indents nested entries', () => {
        const items = host.querySelectorAll('.toc-panel-item');
        expect(items[0].style.paddingLeft).toBe('12px');
        expect(items[1].style.paddingLeft).toBe('28px');
    });

    test('the filter hides non-matching entries and Enter opens the first match', () => {
        panel.open();
        const filter = host.querySelector('.toc-panel-filter');
        filter.value = 'logue';
        filter.dispatchEvent(new Event('input'));
        const hidden = [...host.querySelectorAll('.toc-panel-item')].map(li => li.hidden);
        expect(hidden).toEqual([false, true, false]);
        filter.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }));
        expect(selected).toEqual([0]);
    });

    test('destroy removes the panel', () => {
        panel.destroy();
        expect(host.querySelector('.toc-panel')).toBeNull();
    });
});
