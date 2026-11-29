const jpeg = require('jpeg-js');

const GRID_SIDE = 500;       // the page is sampled on a grid of about this many cells along its long side
const BACKGROUND_TOLERANCE = 28;  // gray levels from the page background that still count as background
const GUTTER_INK = 0.012;    // a row or column with less ink than this is part of a gutter
const GUTTER_SIZE = 0.012;   // narrowest gutter, as a fraction of the page side
// Second pass, for scanned albums: thin gutters, a tilted scan and shadowed page edges
const FINE_GUTTER_SIZE = 0.003;
const FINE_GUTTER_INK = 0.05;  // balloon tails and stray strokes may cross a gutter
const FINE_MAX_PANEL_AREA = 0.5;  // one box this big means the layout was missed
const EDGE_BAND = 0.04;      // outer band of the page left out, where scans darken
const SKEW_STEP = 0.0025;    // tilt tried, as the slope of a gutter (about 0.14 degrees a step)
const SKEW_STEPS = 12;       // up to about 1.7 degrees either way
const MIN_SIDE = 0.03;
const MIN_AREA = 0.015;
const MAX_PANELS = 12;
const MIN_COVERAGE = 0.35;
const FULL_PAGE_AREA = 0.7;

const FIRST_PASS = { gutterSize: GUTTER_SIZE, gutterInk: GUTTER_INK };
const SCANNED_PASS = { gutterSize: FINE_GUTTER_SIZE, gutterInk: FINE_GUTTER_INK };

/** Sample the decoded image on a coarse grid of gray levels. */
function toGrid({ width, height, data }) {
    const step = Math.max(1, Math.floor(Math.max(width, height) / GRID_SIDE));
    const w = Math.floor(width / step);
    const h = Math.floor(height / step);
    const gray = new Uint8Array(w * h);
    for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
            const i = ((y * step) * width + x * step) * 4;
            gray[y * w + x] = (data[i] * 299 + data[i + 1] * 587 + data[i + 2] * 114) / 1000;
        }
    }
    return { gray, w, h };
}

/** The page background is the median gray of the outer ring of the page. */
function backgroundLevel({ gray, w, h }) {
    const ring = Math.max(1, Math.round(Math.min(w, h) * 0.02));
    const levels = [];
    for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
            if (x < ring || y < ring || x >= w - ring || y >= h - ring) levels.push(gray[y * w + x]);
        }
    }
    levels.sort((a, b) => a - b);
    return levels[levels.length >> 1];
}

/** Ink fraction of every row (axis 'y') or column (axis 'x') of a box. */
function profile(ink, w, box, axis) {
    const rows = axis === 'y';
    const out = new Array(rows ? box.y1 - box.y0 : box.x1 - box.x0).fill(0);
    for (let y = box.y0; y < box.y1; y++) {
        for (let x = box.x0; x < box.x1; x++) {
            if (ink[y * w + x]) out[rows ? y - box.y0 : x - box.x0]++;
        }
    }
    const length = rows ? box.x1 - box.x0 : box.y1 - box.y0;
    return out.map((count) => count / length);
}

/** Runs of content in a profile, split wherever a gap of at least minGap cells separates them. */
function spans(values, minGap, gutterInk) {
    const out = [];
    let start = -1;
    let last = -1;
    values.forEach((value, i) => {
        if (value <= gutterInk) return;
        if (start >= 0 && i - last - 1 >= minGap) {
            out.push([start, last + 1]);
            start = -1;
        }
        if (start < 0) start = i;
        last = i;
    });
    if (start >= 0) out.push([start, last + 1]);
    return out;
}

/** Shrink a box to the rows and columns that hold content; null when it holds none. */
function trim(ink, w, box, pass) {
    const rows = spans(profile(ink, w, box, 'y'), Infinity, pass.gutterInk);
    if (rows.length === 0) return null;
    const rowTrimmed = { ...box, y0: box.y0 + rows[0][0], y1: box.y0 + rows[0][1] };
    const cols = spans(profile(ink, w, rowTrimmed, 'x'), Infinity, pass.gutterInk);
    if (cols.length === 0) return null;
    return { ...rowTrimmed, x0: box.x0 + cols[0][0], x1: box.x0 + cols[0][1] };
}

/** Cut a box along the gutters that run across it on the given axis. */
function cut(ink, w, box, axis, pass) {
    const rows = axis === 'y';
    const minGap = Math.max(2, Math.floor((rows ? box.gh : box.gw) * pass.gutterSize + 0.5));
    return spans(profile(ink, w, box, axis), minGap, pass.gutterInk).map(([a, b]) => (rows
        ? { ...box, y0: box.y0 + a, y1: box.y0 + b }
        : { ...box, x0: box.x0 + a, x1: box.x0 + b }));
}

/** X-Y cut: split along row gutters, then column gutters, and so on until no gutter is left. */
function split(ink, w, box, axis, leaves, pass, otherTried = false) {
    const inner = trim(ink, w, box, pass);
    if (!inner) return;
    const parts = cut(ink, w, inner, axis, pass);
    const next = axis === 'y' ? 'x' : 'y';
    if (parts.length > 1) {
        parts.forEach((part) => split(ink, w, part, next, leaves, pass));
    } else if (!otherTried) {
        split(ink, w, inner, next, leaves, pass, true);
    } else {
        leaves.push(inner);
    }
}

/**
 * Where cell (u, v) of the page turned by the slope t comes from in the page as scanned
 * (a small-angle turn about the centre).
 */
function source(u, v, t, w, h) {
    const cx = w / 2, cy = h / 2;
    return [cx + (u - cx) - (v - cy) * t, cy + (v - cy) + (u - cx) * t];
}

/** Ink grid of the page turned by the slope t; cells from outside the page are background. */
function turn(ink, w, h, t) {
    const out = new Uint8Array(w * h);
    for (let v = 0; v < h; v++) {
        for (let u = 0; u < w; u++) {
            const [xs, ys] = source(u, v, t, w, h);
            const x = Math.floor(xs + 0.5), y = Math.floor(ys + 0.5);
            if (x >= 0 && x < w && y >= 0 && y < h) out[v * w + u] = ink[y * w + x];
        }
    }
    return out;
}

/**
 * Rows that would be gutters between content if the page were turned by the slope t. Empty
 * rows above the first and below the last content row are not counted: turning the page
 * slants its top and bottom edges, which would always make the untilted page look best.
 */
function gutterRows(ink, w, h, t) {
    const cx = w / 2, cy = h / 2;
    let count = 0;
    let inside = 0;  // gutter rows since the last content row
    let seenContent = false;
    for (let v = 0; v < h; v++) {
        let n = 0;
        let gutter = true;
        for (let u = 0; u < w; u++) {
            // Same arithmetic as source(), inlined: this loop runs for every tilt tried
            const x = Math.floor(cx + (u - cx) - (v - cy) * t + 0.5);
            const y = Math.floor(cy + (v - cy) + (u - cx) * t + 0.5);
            if (x >= 0 && x < w && y >= 0 && y < h && ink[y * w + x]) {
                n++;
                if (n / w > FINE_GUTTER_INK) {
                    gutter = false;
                    break;
                }
            }
        }
        if (!gutter) {
            if (seenContent) count += inside;
            seenContent = true;
            inside = 0;
        } else {
            inside++;
        }
    }
    return count;
}

/** The tilt that straightens the most gutters; 0 unless another one does strictly better. */
function findSkew(ink, w, h) {
    let best = 0;
    let bestRows = gutterRows(ink, w, h, 0);
    for (let i = 1; i <= SKEW_STEPS; i++) {
        for (const t of [i * SKEW_STEP, -i * SKEW_STEP]) {
            const rows = gutterRows(ink, w, h, t);
            if (rows > bestRows) {
                best = t;
                bestRows = rows;
            }
        }
    }
    return best;
}

/** Panel boxes in grid cells (x0, y0, x1, y1) found by the X-Y cut. */
function leafBoxes(ink, w, h, pass) {
    const leaves = [];
    split(ink, w, { x0: 0, y0: 0, x1: w, y1: h, gw: w, gh: h }, 'y', leaves, pass);
    return leaves.map((b) => [b.x0, b.y0, b.x1, b.y1]);
}

/**
 * Second pass for scanned pages: leave out the edge band (shadows, binding), straighten the
 * tilt and accept thinner gutters. Boxes are mapped back onto the page as scanned, and a box
 * that reaches the edge band is stretched to the page edge.
 */
function scannedPageBoxes(ink, w, h) {
    const bx = Math.floor(w * EDGE_BAND + 0.5), by = Math.floor(h * EDGE_BAND + 0.5);
    const inner = new Uint8Array(w * h);
    for (let y = by; y < h - by; y++) {
        for (let x = bx; x < w - bx; x++) inner[y * w + x] = ink[y * w + x];
    }
    const t = findSkew(inner, w, h);
    const grid = t === 0 ? inner : turn(inner, w, h, t);
    return leafBoxes(grid, w, h, SCANNED_PASS).map(([u0, v0, u1, v1]) => {
        const corners = [[u0, v0], [u1, v0], [u0, v1], [u1, v1]].map(([u, v]) => source(u, v, t, w, h));
        let x0 = Math.max(0, Math.min(...corners.map((c) => c[0])));
        let y0 = Math.max(0, Math.min(...corners.map((c) => c[1])));
        let x1 = Math.min(w, Math.max(...corners.map((c) => c[0])));
        let y1 = Math.min(h, Math.max(...corners.map((c) => c[1])));
        if (x0 <= bx + 1) x0 = 0;
        if (y0 <= by + 1) y0 = 0;
        if (x1 >= w - bx - 1) x1 = w;
        if (y1 >= h - by - 1) y1 = h;
        return [x0, y0, x1, y1];
    });
}

/** Turn grid boxes into page fractions, or null when they do not look like a panel layout. */
function toPanels(boxes, w, h, maxPanelArea = 1) {
    const panels = boxes
        .map(([x0, y0, x1, y1]) => ({ x: x0 / w, y: y0 / h, w: (x1 - x0) / w, h: (y1 - y0) / h }))
        .filter((p) => p.w >= MIN_SIDE && p.h >= MIN_SIDE && p.w * p.h >= MIN_AREA)
        .map((p) => ({ x: round(p.x), y: round(p.y), w: round(p.w), h: round(p.h) }));

    if (panels.length === 0 || panels.length > MAX_PANELS) return null;
    // A single page-sized panel is as likely a missed layout as a splash page
    if (panels.length === 1 && panels[0].w * panels[0].h >= FULL_PAGE_AREA) return null;
    if (panels.reduce((sum, p) => sum + p.w * p.h, 0) < MIN_COVERAGE) return null;
    if (panels.some((p) => p.w * p.h > maxPanelArea)) return null;
    return panels;
}

/**
 * Find comic panels by their gutters: the bands of page background between them.
 * Returns panels as fractions of the image in reading order, or null when the layout is not
 * clear enough to trust (not a JPEG, no gutters, borderless art), so the caller can ask an AI.
 */
function detectPanelsByGutters(jpegBuffer) {
    let image;
    try {
        image = jpeg.decode(jpegBuffer, { useTArray: true, maxMemoryUsageInMB: 512 });
    } catch (e) {
        return null;
    }

    const { gray, w, h } = toGrid(image);
    if (w < 20 || h < 20) return null;

    const background = backgroundLevel({ gray, w, h });
    const ink = new Uint8Array(w * h);
    let inkCount = 0;
    for (let i = 0; i < ink.length; i++) {
        if (Math.abs(gray[i] - background) > BACKGROUND_TOLERANCE) {
            ink[i] = 1;
            inkCount++;
        }
    }
    const inkRatio = inkCount / ink.length;
    if (inkRatio < 0.02 || inkRatio > 0.97) return null;

    return toPanels(leafBoxes(ink, w, h, FIRST_PASS), w, h)
        || toPanels(scannedPageBoxes(ink, w, h), w, h, FINE_MAX_PANEL_AREA);
}

function round(value) {
    return Math.floor(value * 10000 + 0.5) / 10000;
}

module.exports = { detectPanelsByGutters };
