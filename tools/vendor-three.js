#!/usr/bin/env node
/**
 * Copies the parts of three.js the 3D model viewer uses from node_modules/three into
 * public/vendor/three, following each module's relative imports so nothing is missing.
 * The app serves them itself (no CDN), so the viewer also works offline and from the MSI.
 *
 *   npm install && node tools/vendor-three.js
 */
const fs = require('fs');
const path = require('path');

const root = path.join(__dirname, '..');
const src = path.join(root, 'node_modules', 'three');
const dest = path.join(root, 'public', 'vendor', 'three');

const ENTRIES = [
    'loaders/GLTFLoader.js', 'loaders/FBXLoader.js', 'loaders/ColladaLoader.js',
    'loaders/OBJLoader.js', 'loaders/MTLLoader.js', 'loaders/STLLoader.js',
    'loaders/PLYLoader.js', 'loaders/3MFLoader.js', 'loaders/DRACOLoader.js',
    'controls/OrbitControls.js', 'environments/RoomEnvironment.js',
    'libs/meshopt_decoder.module.js',
];
// Loaded at run time by DRACOLoader, not imported
const ASSETS = ['libs/draco/gltf/draco_decoder.wasm', 'libs/draco/gltf/draco_wasm_wrapper.js'];

function copy(from, to) {
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(from, to);
}

fs.rmSync(dest, { recursive: true, force: true });
for (const f of ['three.module.js', 'three.core.js']) {
    copy(path.join(src, 'build', f), path.join(dest, 'build', f));
}
copy(path.join(src, 'LICENSE'), path.join(dest, 'LICENSE'));

const addons = path.join(src, 'examples', 'jsm');
const seen = new Set();
const queue = [...ENTRIES];
while (queue.length) {
    const rel = queue.shift();
    if (seen.has(rel)) continue;
    seen.add(rel);
    const file = path.join(addons, rel);
    copy(file, path.join(dest, 'addons', rel));
    // Static imports only; comments name example URLs and 'three/addons/...' paths
    const code = fs.readFileSync(file, 'utf8').replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
    for (const m of code.matchAll(/^\s*(?:import|export)\b[^;]*?from\s*['"](\.{1,2}\/[^'"]+)['"]/gm)) {
        queue.push(path.posix.join(path.posix.dirname(rel), m[1]));
    }
}
for (const rel of ASSETS) copy(path.join(addons, rel), path.join(dest, 'addons', rel));

const version = require(path.join(src, 'package.json')).version;
fs.writeFileSync(path.join(dest, 'VERSION'), `${version}\n`);
console.log(`three ${version}: ${seen.size} addon modules copied to ${path.relative(root, dest)}`);
