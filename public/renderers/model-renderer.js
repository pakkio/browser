// 3D models: an orbit viewer (glTF/GLB, FBX, Collada, OBJ, STL, PLY, 3MF and, through Blender
// on the server, .blend) and the library's thumbnails of them, both drawn with three.js.
// three.js is served from /vendor/three (see tools/vendor-three.js) and imported on first use.

const MODEL_EXTENSIONS = ['glb', 'gltf', 'fbx', 'dae', 'obj', 'stl', 'ply', '3mf', 'blend'];

const ModelKit = {
    _loading: null,

    /** three.js and its add-ons, imported once. */
    load() {
        if (!this._loading) {
            const base = '/vendor/three/';
            this._loading = Promise.all([
                import(`${base}build/three.module.js`),
                import(`${base}addons/controls/OrbitControls.js`),
                import(`${base}addons/environments/RoomEnvironment.js`),
            ]).then(([THREE, { OrbitControls }, { RoomEnvironment }]) => ({ THREE, OrbitControls, RoomEnvironment }));
            this._loading.catch(() => { this._loading = null; });
        }
        return this._loading;
    },

    extension(name) {
        const n = name.toLowerCase().replace(/\.btpart$/, '');
        return n.includes('.') ? n.split('.').pop() : '';
    },

    fileUrl(p) {
        return `/files?path=${encodeURIComponent(p)}`;
    },

    /**
     * Files a model's textures may be in, by lower-case file name: the model's folder, its
     * FBX texture folder (<name>.fbm) and the usual texture subfolders. Models often name
     * textures by a path from the author's machine, so they are looked up by name.
     */
    async textureIndex(filePath, fileName, signal) {
        const dir = filePath.includes('/') ? filePath.slice(0, filePath.lastIndexOf('/')) : '';
        const join = (a, b) => (a ? `${a}/${b}` : b);
        const stem = fileName.replace(/\.[^.]+$/, '');
        const list = async (d) => {
            try {
                const res = await fetch(`/files/list?path=${encodeURIComponent(d)}`, { signal, credentials: 'same-origin' });
                if (!res.ok) return [];
                const files = await res.json();
                return Array.isArray(files) ? files : [];
            } catch {
                return [];
            }
        };
        const index = new Map();
        const top = await list(dir);
        const wanted = new Set([`${stem}.fbm`, 'textures', 'texture', 'tex', 'maps', 'images', 'materials'].map(n => n.toLowerCase()));
        const subdirs = top.filter(f => f.isDirectory && wanted.has(f.name.toLowerCase())).map(f => join(dir, f.name));
        // The model's own .fbm first, so its textures win over same-named ones elsewhere
        subdirs.sort((a, b) => Number(b.toLowerCase().endsWith('.fbm')) - Number(a.toLowerCase().endsWith('.fbm')));
        const lists = await Promise.all(subdirs.map(list));
        subdirs.forEach((d, i) => {
            for (const f of lists[i]) if (!f.isDirectory && !index.has(f.name.toLowerCase())) index.set(f.name.toLowerCase(), join(d, f.name));
        });
        for (const f of top) if (!f.isDirectory && !index.has(f.name.toLowerCase())) index.set(f.name.toLowerCase(), join(dir, f.name));
        return index;
    },

    /**
     * A LoadingManager that finds a model's textures, .bin and .mtl files: the loaders ask for
     * them relative to the model (the URL modifier sees "/<relative path>").
     */
    manager(THREE, filePath, index) {
        const dir = filePath.includes('/') ? filePath.slice(0, filePath.lastIndexOf('/')) : '';
        const manager = new THREE.LoadingManager();
        manager.setURLModifier((url) => {
            if (/^(data:|blob:|\/files\?|\/model-convert\?|https?:)/i.test(url)) return url;
            let rel = url.replace(/^\/+/, '');
            try { rel = decodeURIComponent(rel); } catch { /* keep as is */ }
            const parts = [];
            for (const seg of `${dir}/${rel}`.split(/[\\/]/)) {
                if (!seg || seg === '.') continue;
                if (seg === '..') parts.pop(); else parts.push(seg);
            }
            const direct = parts.join('/');
            const name = rel.split(/[\\/]/).pop().toLowerCase();
            // Where the model says, when that file is known to exist; else the same name nearby
            const known = [...index.values()].includes(direct);
            const found = known ? direct : (index.get(name) || direct);
            return this.fileUrl(found);
        });
        return manager;
    },

    /**
     * FBX, OBJ and Collada give Phong / Lambert materials, which ignore the environment light
     * that glTF materials get: turn them into standard (PBR) materials with the same colours
     * and textures, so every format is lit the same way and shows its real colours.
     */
    upgradeMaterials(THREE, object) {
        const done = new Map();
        const convert = (m) => {
            if (!m || !(m.isMeshPhongMaterial || m.isMeshLambertMaterial || m.isMeshBasicMaterial)) return m;
            if (done.has(m)) return done.get(m);
            const shininess = m.shininess !== undefined ? m.shininess : 10;
            const std = new THREE.MeshStandardMaterial({
                name: m.name,
                color: m.color.clone(),
                map: m.map || null,
                normalMap: m.normalMap || null,
                normalScale: m.normalScale ? m.normalScale.clone() : undefined,
                bumpMap: m.bumpMap || null,
                bumpScale: m.bumpScale !== undefined ? m.bumpScale : 1,
                aoMap: m.aoMap || null,
                alphaMap: m.alphaMap || null,
                emissive: m.emissive ? m.emissive.clone() : new THREE.Color(0),
                emissiveMap: m.emissiveMap || null,
                emissiveIntensity: m.emissiveIntensity !== undefined ? m.emissiveIntensity : 1,
                // Phong shininess 0..100+ → roughness 1..0.3; plain Lambert is matte
                roughness: m.isMeshPhongMaterial ? Math.max(0.3, 1 - Math.sqrt(Math.min(shininess, 100) / 100) * 0.7) : 0.9,
                metalness: 0,
                transparent: m.transparent,
                opacity: m.opacity,
                alphaTest: m.alphaTest,
                side: m.side,
                vertexColors: m.vertexColors,
                flatShading: m.flatShading,
                wireframe: m.wireframe,
            });
            // FBX sets white emissive with intensity 0; keep it black so nothing glows
            if (!m.emissiveMap && std.emissiveIntensity === 0) std.emissive.setRGB(0, 0, 0);
            done.set(m, std);
            m.dispose();
            return std;
        };
        object.traverse((o) => {
            if (!o.material) return;
            o.material = Array.isArray(o.material) ? o.material.map(convert) : convert(o.material);
        });
    },

    /** The same studio lighting for the viewer and the thumbnails. Returns the environment map. */
    setupLighting(THREE, RoomEnvironment, renderer, scene) {
        renderer.toneMapping = THREE.NeutralToneMapping;
        renderer.toneMappingExposure = 1;
        const pmrem = new THREE.PMREMGenerator(renderer);
        const env = pmrem.fromScene(new RoomEnvironment(), 0.04).texture;
        pmrem.dispose();
        scene.environment = env;
        scene.environmentIntensity = 0.8;
        const sun = new THREE.DirectionalLight(0xffffff, 1.0);
        sun.position.set(3, 5, 4);
        scene.add(sun);
        return env;
    },

    /** Textures that failed to load would draw black: take them off their materials. */
    dropMissingTextures(object) {
        object.traverse((o) => {
            const mats = Array.isArray(o.material) ? o.material : (o.material ? [o.material] : []);
            for (const m of mats) {
                let changed = false;
                for (const [k, v] of Object.entries(m)) {
                    if (v && v.isTexture && !v.isCompressedTexture && !v.isDataTexture && !v.image) {
                        m[k] = null;
                        changed = true;
                    }
                }
                if (changed) m.needsUpdate = true;
            }
        });
    },

    /**
     * Load a model file into a three.js Object3D.
     * @returns {Promise<{object: THREE.Object3D, animations: THREE.AnimationClip[]}>}
     */
    async loadModel(filePath, fileName, { signal } = {}) {
        const { THREE } = await this.load();
        const ext = this.extension(fileName);
        const index = ext === 'blend' ? new Map() : await this.textureIndex(filePath, fileName, signal);
        const manager = this.manager(THREE, filePath, index);
        // Resolves once the textures the model asked for have loaded or failed
        let pending = false;
        const settled = new Promise((resolve) => {
            manager.onStart = () => { pending = true; };
            manager.onLoad = resolve;
        });
        const url = ext === 'blend' ? `/model-convert?path=${encodeURIComponent(filePath)}` : this.fileUrl(filePath);
        const result = await this.parseModel(THREE, ext, url, manager, signal);
        this.upgradeMaterials(THREE, result.object);
        result.colours = ModelColours.create(THREE, result.object);
        result.colours.scan(false);
        result.ready = (pending ? Promise.race([settled, new Promise(r => setTimeout(r, 15000))]) : Promise.resolve())
            .then(() => {
                this.dropMissingTextures(result.object);
                // Surfaces whose textures never came are now plain: give them colours too
                result.colours.scan(true);
            });
        return result;
    },

    async parseModel(THREE, ext, url, manager, signal) {
        const addons = '/vendor/three/addons/';

        const fetchBuffer = async (u) => {
            const res = await fetch(u, { signal, credentials: 'same-origin' });
            if (!res.ok) {
                let msg = `HTTP ${res.status}`;
                try { msg = (await res.json()).error || msg; } catch { /* not JSON */ }
                const err = new Error(msg);
                err.status = res.status;
                throw err;
            }
            return res.arrayBuffer();
        };
        const meshFromGeometry = (geometry, vertexColors) => {
            if (!geometry.attributes.normal) geometry.computeVertexNormals();
            const material = new THREE.MeshStandardMaterial({
                color: vertexColors ? 0xffffff : 0xb8bcc6, roughness: 0.6, metalness: 0.05, vertexColors,
            });
            return new THREE.Mesh(geometry, material);
        };

        switch (ext) {
            case 'glb': case 'gltf': case 'blend': {
                const [{ GLTFLoader }, { DRACOLoader }, { MeshoptDecoder }] = await Promise.all([
                    import(`${addons}loaders/GLTFLoader.js`),
                    import(`${addons}loaders/DRACOLoader.js`),
                    import(`${addons}libs/meshopt_decoder.module.js`),
                ]);
                const loader = new GLTFLoader(manager);
                const draco = new DRACOLoader();
                draco.setDecoderPath(`${addons}libs/draco/gltf/`);
                loader.setDRACOLoader(draco);
                loader.setMeshoptDecoder(MeshoptDecoder);
                const buffer = await fetchBuffer(url);
                const gltf = await loader.parseAsync(buffer, '/');
                draco.dispose();
                return { object: gltf.scene, animations: gltf.animations || [] };
            }
            case 'fbx': {
                const { FBXLoader } = await import(`${addons}loaders/FBXLoader.js`);
                const object = new FBXLoader(manager).parse(await fetchBuffer(url), '/');
                return { object, animations: object.animations || [] };
            }
            case 'dae': {
                const { ColladaLoader } = await import(`${addons}loaders/ColladaLoader.js`);
                const text = new TextDecoder().decode(await fetchBuffer(url));
                const collada = new ColladaLoader(manager).parse(text, '/');
                if (!collada || !collada.scene) throw new Error('Unreadable Collada file');
                return { object: collada.scene, animations: collada.scene.animations || collada.animations || [] };
            }
            case 'obj': {
                const { OBJLoader } = await import(`${addons}loaders/OBJLoader.js`);
                const text = new TextDecoder().decode(await fetchBuffer(url));
                const loader = new OBJLoader(manager);
                const mtl = /^\s*mtllib\s+(.+?)\s*$/m.exec(text);
                if (mtl) {
                    try {
                        const { MTLLoader } = await import(`${addons}loaders/MTLLoader.js`);
                        const mtlLoader = new MTLLoader(manager);
                        const mtlText = new TextDecoder().decode(await fetchBuffer(manager.resolveURL(mtl[1])));
                        const materials = mtlLoader.parse(mtlText, '/');
                        materials.preload();
                        loader.setMaterials(materials);
                    } catch { /* no materials: plain grey */ }
                }
                return { object: loader.parse(text), animations: [] };
            }
            case 'stl': {
                const { STLLoader } = await import(`${addons}loaders/STLLoader.js`);
                const geometry = new STLLoader(manager).parse(await fetchBuffer(url));
                return { object: meshFromGeometry(geometry, !!geometry.hasColors), animations: [] };
            }
            case 'ply': {
                const { PLYLoader } = await import(`${addons}loaders/PLYLoader.js`);
                const geometry = new PLYLoader(manager).parse(await fetchBuffer(url));
                if (!geometry.index) {
                    // No faces: a point cloud
                    geometry.computeBoundingSphere();
                    const size = (geometry.boundingSphere ? geometry.boundingSphere.radius : 1) / 300;
                    const material = new THREE.PointsMaterial({ size, vertexColors: !!geometry.attributes.color });
                    return { object: new THREE.Points(geometry, material), animations: [] };
                }
                return { object: meshFromGeometry(geometry, !!geometry.attributes.color), animations: [] };
            }
            case '3mf': {
                const { ThreeMFLoader } = await import(`${addons}loaders/3MFLoader.js`);
                const object = new ThreeMFLoader(manager).parse(await fetchBuffer(url));
                object.rotation.x = -Math.PI / 2; // 3MF is Z-up
                return { object, animations: [] };
            }
            default:
                throw new Error(`Unsupported 3D format: .${ext}`);
        }
    },

    /** Centre the object and return its bounding sphere radius (1 when empty). */
    frame(THREE, object) {
        object.updateMatrixWorld(true);
        const box = new THREE.Box3().setFromObject(object);
        if (box.isEmpty()) return { radius: 1, center: new THREE.Vector3() };
        const sphere = box.getBoundingSphere(new THREE.Sphere());
        return { radius: sphere.radius || 1, center: sphere.center, box };
    },

    placeCamera(THREE, camera, center, radius) {
        const dist = radius / Math.sin((camera.fov * Math.PI) / 360) * 1.05;
        const dir = new THREE.Vector3(1, 0.7, 1.2).normalize();
        camera.position.copy(center).addScaledVector(dir, dist);
        camera.near = Math.max(dist / 1000, radius / 1000);
        camera.far = dist + radius * 20;
        camera.updateProjectionMatrix();
        camera.lookAt(center);
    },

    stats(object) {
        let meshes = 0, triangles = 0, vertices = 0;
        object.traverse((o) => {
            if (!o.isMesh || !o.geometry) return;
            meshes++;
            const g = o.geometry;
            const pos = g.attributes.position;
            if (!pos) return;
            vertices += pos.count;
            triangles += g.index ? g.index.count / 3 : pos.count / 3;
        });
        return { meshes, triangles: Math.round(triangles), vertices };
    },

    dispose(object) {
        object.traverse((o) => {
            if (o.geometry) o.geometry.dispose();
            const mats = Array.isArray(o.material) ? o.material : (o.material ? [o.material] : []);
            for (const m of mats) {
                for (const v of Object.values(m)) if (v && v.isTexture) v.dispose();
                m.dispose();
            }
        });
    },
};

/**
 * Colours for models that carry none: many files (kits, CAD exports, scans, conversions) come
 * with every surface plain white or grey. The colours are chosen, in order, from:
 *   1. the material's name ("Limestone", "Glass", "Gold", "Oak"...),
 *   2. the object's name when the material's is generic ("Pyramid", "Window", "Palm"...),
 *   3. a palette of muted, distinct tones, one per family of parts ("Column_01" and
 *      "Column_02" match), so a model's parts can still be told apart.
 * Real colour is never replaced: textures, vertex colours and any non-grey colour stay. A fully
 * metallic but rough material with no metal texture (a common conversion leftover, which draws
 * as white chrome) is made matte unless its name says metal. Switchable back to the file's own.
 */
const ModelColours = {
    // [name fragment, sRGB colour, roughness, metalness, extra] — first match wins, so
    // compound names come before their parts ("limestonebrick" before "limestone")
    MATERIALS: [
        ['limestonebrick', 0xc9b38f, 0.85, 0], ['sandstonebrick', 0xc29a66, 0.85, 0],
        ['limestone', 0xd9ccae, 0.85, 0], ['sandstone', 0xd1b07c, 0.85, 0],
        ['marble', 0xe9e5dc, 0.3, 0], ['granite', 0x8e5f55, 0.6, 0], ['basalt', 0x3f3d3b, 0.8, 0],
        ['obsidian', 0x1e1b22, 0.15, 0], ['slate', 0x5a6068, 0.75, 0], ['cobble', 0x87807a, 0.9, 0],
        ['gravel', 0x948b80, 0.95, 0], ['concrete', 0xa3a19c, 0.9, 0], ['cement', 0xa8a6a0, 0.9, 0],
        ['asphalt', 0x3b3c3e, 0.95, 0], ['plaster', 0xe8dfcf, 0.9, 0], ['stucco', 0xe2d6bf, 0.9, 0],
        ['adobe', 0xb98a5e, 0.95, 0], ['mud', 0x7d6044, 0.95, 0], ['clay', 0xb4703f, 0.9, 0],
        ['terracotta', 0xc0643c, 0.85, 0], ['brick', 0xa2523a, 0.85, 0], ['tile', 0xb35a37, 0.6, 0],
        ['roof', 0x9c4a30, 0.8, 0], ['shingle', 0x5c4a3d, 0.85, 0],
        ['stone', 0x9d9488, 0.85, 0], ['rock', 0x857c71, 0.9, 0], ['sand', 0xdcc394, 0.95, 0],
        ['dirt', 0x6f5239, 0.95, 0], ['soil', 0x5e4430, 0.95, 0], ['ground', 0x7c6a52, 0.95, 0],
        ['terrain', 0x7a7050, 0.95, 0],
        ['grass', 0x5f8a3a, 0.9, 0], ['moss', 0x55702f, 0.95, 0], ['leaf', 0x4e7a32, 0.7, 0],
        ['leaves', 0x4e7a32, 0.7, 0], ['foliage', 0x4c7531, 0.7, 0], ['palm', 0x5b8a3c, 0.7, 0],
        ['bush', 0x47702e, 0.8, 0], ['hedge', 0x3f6a2a, 0.85, 0], ['plant', 0x568a3a, 0.7, 0],
        ['bark', 0x5a4130, 0.95, 0], ['trunk', 0x604532, 0.95, 0],
        ['oak', 0x9a6b3f, 0.6, 0], ['pine', 0xc49a63, 0.6, 0], ['walnut', 0x5d3c25, 0.55, 0],
        ['mahogany', 0x6e2f1f, 0.5, 0], ['plank', 0x8f643d, 0.7, 0], ['timber', 0x8a5f3a, 0.75, 0],
        ['wood', 0x8b5e3c, 0.65, 0], ['door', 0x7a5232, 0.6, 0],
        ['gold', 0xd4af37, 0.3, 1], ['brass', 0xc9a55a, 0.35, 1], ['bronze', 0xa97142, 0.4, 1],
        ['copper', 0xb87333, 0.35, 1], ['silver', 0xc8ccd0, 0.25, 1], ['chrome', 0xdfe3e8, 0.08, 1],
        ['aluminium', 0xbfc4ca, 0.35, 1], ['aluminum', 0xbfc4ca, 0.35, 1], ['steel', 0x9ea4ab, 0.4, 1],
        ['iron', 0x6e6f72, 0.55, 1], ['rust', 0x8b4a2b, 0.9, 0], ['metal', 0xa7abb0, 0.4, 1],
        ['glass', 0xa9cbd8, 0.05, 0, { opacity: 0.35 }], ['window', 0x9fc1d0, 0.05, 0, { opacity: 0.4 }],
        ['water', 0x3d7ea6, 0.1, 0, { opacity: 0.75 }], ['ice', 0xcfe6f2, 0.15, 0, { opacity: 0.8 }],
        ['snow', 0xf3f5f8, 0.9, 0],
        ['leather', 0x6b4426, 0.6, 0], ['fabric', 0xb9ae9c, 0.95, 0], ['cloth', 0xb2a690, 0.95, 0],
        ['cotton', 0xe9e4da, 0.95, 0], ['wool', 0xcfc3ad, 1, 0], ['carpet', 0x8c3b3b, 1, 0],
        ['rubber', 0x2b2b2b, 0.9, 0], ['tire', 0x252525, 0.9, 0], ['tyre', 0x252525, 0.9, 0],
        ['plastic', 0xd5d5d2, 0.45, 0], ['paper', 0xf1ede2, 0.95, 0], ['skin', 0xe0b494, 0.6, 0],
        ['hair', 0x3b2a1e, 0.6, 0], ['eye', 0x3a5a7a, 0.2, 0], ['teeth', 0xf0ead8, 0.4, 0],
        ['light', 0xfff3d6, 0.5, 0, { emissive: 0.6 }], ['lamp', 0xfff1cf, 0.5, 0, { emissive: 0.6 }],
        ['candle', 0xf3e7c9, 0.6, 0],
    ],
    // Object names, used when the material's name says nothing
    OBJECTS: [
        ['pyramid', 'limestone'], ['sphinx', 'limestone'], ['obelisk', 'granite'], ['column', 'sandstone'],
        ['pillar', 'sandstone'], ['statue', 'granite'], ['temple', 'sandstone'], ['wall', 'plaster'],
        ['floor', 'stone'], ['stair', 'stone'], ['step', 'stone'], ['road', 'asphalt'], ['street', 'asphalt'],
        ['path', 'gravel'], ['tree', 'leaf'], ['fence', 'wood'], ['table', 'wood'], ['chair', 'wood'],
        ['shelf', 'wood'], ['beam', 'timber'], ['frame', 'wood'], ['pipe', 'steel'], ['rail', 'steel'],
        ['bolt', 'steel'], ['screw', 'steel'], ['wheel', 'tire'], ['bulb', 'light'], ['pool', 'water'],
        ['river', 'water'], ['sea', 'water'], ['ocean', 'water'], ['lake', 'water'], ['mountain', 'rock'],
        ['boulder', 'rock'], ['cliff', 'rock'], ['curtain', 'fabric'], ['pillow', 'cotton'],
        ['sofa', 'fabric'], ['rug', 'carpet'], ['book', 'paper'], ['roof', 'roof'], ['glass', 'glass'],
        ['window', 'window'], ['door', 'door'], ['grass', 'grass'], ['leaf', 'leaf'], ['palm', 'palm'],
    ],
    // 32 muted, clearly different tones for parts nothing else names
    PALETTE: [
        0xc9a77c, 0x9fb0c7, 0xb5c49a, 0xd4a59a, 0xa99bc4, 0x8fbfb3, 0xd8c58e, 0xb7928a,
        0x93a8a0, 0xc7b3d1, 0xa6b878, 0xd0b39b, 0x8ea3b8, 0xc2a3a3, 0x9fc0cf, 0xbfae7a,
        0xa38f7a, 0x7fa38f, 0xb9a0b8, 0xcfc0a5, 0x8f9fb0, 0xc49a6c, 0x9fb59a, 0xb8a9c8,
        0xd2b8a0, 0x88a9a6, 0xc5b07e, 0xa7949f, 0x9eb3c2, 0xbcb59a, 0xab8f86, 0x97b38c,
    ],
    GENERIC: /^(material|mat|default|defaultmaterial|lambert|phong|blinn|standardsurface|initialshadinggroup|none|nomaterial|unnamed|surface|shader|wire|color|colour|mtl|obj|object|mesh|untitled|scene|root)?(\d+)?$/,

    /** Lower-case letters only, so "Limestone_Bricks.001" reads "limestonebricks". */
    simplify(name) {
        return String(name || '').toLowerCase().replace(/[^a-z]/g, '');
    },

    find(name) {
        const n = this.simplify(name);
        if (!n) return null;
        return this.MATERIALS.find(([k]) => n.includes(k)) || null;
    },

    findByObject(mesh) {
        for (let o = mesh; o; o = o.parent) {
            const n = this.simplify(o.name);
            if (!n) continue;
            const hit = this.OBJECTS.find(([k]) => n.includes(k));
            if (hit) return this.MATERIALS.find(([k]) => k === hit[1]) || null;
            const direct = this.find(o.name);
            if (direct) return direct;
        }
        return null;
    },

    /** "Column_01", "Column.002" and "column3" are one family. */
    family(mesh) {
        for (let o = mesh; o; o = o.parent) {
            const n = String(o.name || '').toLowerCase().replace(/[\s._-]*\d+$/g, '').replace(/[\s._-]+$/, '');
            if (n && !this.GENERIC.test(this.simplify(n))) return n;
        }
        return '';
    },

    hash(s) {
        let h = 2166136261;
        for (let i = 0; i < s.length; i++) h = Math.imul(h ^ s.charCodeAt(i), 16777619) >>> 0;
        return h;
    },

    /** True when the material carries its own colour, which must stay. */
    hasRealColour(THREE, mesh, m) {
        if (m.map) return true;
        if (m.vertexColors && mesh.geometry && mesh.geometry.attributes.color) return true;
        const hsl = m.color.getHSL({ h: 0, s: 0, l: 0 }, THREE.SRGBColorSpace);
        return hsl.s > 0.08;
    },

    create(THREE, object) {
        const changes = [];
        const decided = new Set();
        const familyColours = new Map();
        let enabled = true;
        let paletteNext = 0;

        const look = (entry) => ({
            color: new THREE.Color(entry[1]),
            roughness: entry[2],
            metalness: entry[3],
            extra: entry[4] || {},
        });
        const paletteLook = (key) => {
            if (!familyColours.has(key)) {
                // Spread neighbouring families over the palette; same name, same colour
                const i = key ? this.hash(key) % this.PALETTE.length : paletteNext++ % this.PALETTE.length;
                let idx = i;
                const used = new Set(familyColours.values());
                for (let k = 0; k < this.PALETTE.length && used.has(idx); k++) idx = (idx + 7) % this.PALETTE.length;
                familyColours.set(key, idx);
            }
            return { color: new THREE.Color(this.PALETTE[familyColours.get(key)]), roughness: 0.8, metalness: 0, extra: {} };
        };
        const setLook = (m, l) => {
            m.color.copy(l.color);
            m.roughness = l.roughness;
            m.metalness = l.metalness;
            if (l.extra.opacity !== undefined) {
                m.transparent = true;
                m.opacity = l.extra.opacity;
                m.depthWrite = false;
            }
            if (l.extra.emissive && m.emissive) {
                m.emissive.copy(l.color);
                m.emissiveIntensity = l.extra.emissive;
            }
            m.needsUpdate = true;
        };
        const snapshot = (m) => ({
            color: m.color.clone(), roughness: m.roughness, metalness: m.metalness, transparent: m.transparent,
            opacity: m.opacity, depthWrite: m.depthWrite,
            emissive: m.emissive ? m.emissive.clone() : null, emissiveIntensity: m.emissiveIntensity,
        });
        const restore = (m, s) => {
            m.color.copy(s.color);
            Object.assign(m, { roughness: s.roughness, metalness: s.metalness, transparent: s.transparent, opacity: s.opacity, depthWrite: s.depthWrite, emissiveIntensity: s.emissiveIntensity });
            if (s.emissive && m.emissive) m.emissive.copy(s.emissive);
            m.needsUpdate = true;
        };
        // Rough, fully metallic, no metal texture: drawn as white chrome, almost never meant
        const fakeMetal = (m, entry) => m.metalness >= 0.99 && !m.metalnessMap && m.roughness > 0.5 && !(entry && entry[3] === 1);

        return {
            /** How many surfaces got colours that are not in the file. */
            get count() { return changes.length; },
            get enabled() { return enabled; },

            /**
             * Decide colours for surfaces not seen yet. Before textures finish (final false) a
             * surface with a texture is left for later; after, a texture that is still there is
             * the surface's real colour.
             */
            scan: (final) => {
                const sharedDone = new Map();
                object.traverse((mesh) => {
                    if (!mesh.isMesh && !mesh.isPoints) return;
                    const list = Array.isArray(mesh.material) ? mesh.material : [mesh.material];
                    list.forEach((m) => {
                        if (!m || !m.color || !('roughness' in m) || decided.has(m)) return;
                        if (m.map && !final) return;
                        if (sharedDone.has(m)) return;
                        decided.add(m);
                        const byName = this.find(m.name);
                        if (this.hasRealColour(THREE, mesh, m)) {
                            // Keep its colour, but not a fake chrome finish
                            if (fakeMetal(m, byName)) {
                                const before = snapshot(m);
                                const after = { ...before, color: before.color.clone(), metalness: 0 };
                                changes.push({ apply: () => restore(m, after), revert: () => restore(m, before) });
                                if (enabled) restore(m, after);
                            }
                            return;
                        }
                        if (byName || !this.GENERIC.test(this.simplify(m.name))) {
                            // A named material: one colour for every object that uses it
                            const l = byName ? look(byName) : paletteLook(`material:${this.simplify(m.name)}`);
                            const before = snapshot(m);
                            changes.push({ apply: () => setLook(m, l), revert: () => restore(m, before) });
                            if (enabled) setLook(m, l);
                            sharedDone.set(m, true);
                            return;
                        }
                        // A generic material: colour each object by what it is, or by its family
                        const users = [];
                        object.traverse((o) => {
                            const ms = Array.isArray(o.material) ? o.material : [o.material];
                            ms.forEach((mm, i) => { if (mm === m) users.push([o, i]); });
                        });
                        const byLook = new Map();
                        for (const [o, i] of users) {
                            const entry = this.findByObject(o);
                            const key = entry ? `material:${entry[0]}` : `family:${this.family(o)}`;
                            if (!byLook.has(key)) {
                                const clone = m.clone();
                                setLook(clone, entry ? look(entry) : paletteLook(this.family(o)));
                                byLook.set(key, clone);
                            }
                            const clone = byLook.get(key);
                            const swap = (to) => {
                                const current = Array.isArray(o.material) ? o.material[i] : o.material;
                                to.wireframe = current.wireframe;
                                if (Array.isArray(o.material)) o.material[i] = to; else o.material = to;
                            };
                            changes.push({ apply: () => swap(clone), revert: () => swap(m), material: clone });
                            if (enabled) swap(clone);
                        }
                        sharedDone.set(m, true);
                    });
                });
            },

            set: (on) => {
                if (on === enabled) return;
                enabled = on;
                for (const c of changes) (on ? c.apply : c.revert)();
            },

            /** Materials made here and not in the scene right now, for disposal. */
            extraMaterials: () => changes.filter(c => c.material).map(c => c.material),
        };
    },
};

class ModelRenderer {
    constructor() {
        this.state = null;
    }

    cleanup() {
        const s = this.state;
        if (!s) return;
        this.state = null;
        s.abort.abort();
        cancelAnimationFrame(s.raf);
        if (s.resizeObserver) s.resizeObserver.disconnect();
        if (s.onKey) document.removeEventListener('keydown', s.onKey);
        if (s.onNavKey) document.removeEventListener('keydown', s.onNavKey);
        if (s.controls) s.controls.dispose();
        if (s.object) ModelKit.dispose(s.object);
        if (s.colours) for (const m of s.colours.extraMaterials()) m.dispose();
        if (s.envTexture) s.envTexture.dispose();
        if (s.renderer) {
            s.renderer.dispose();
            s.renderer.forceContextLoss();
        }
    }

    /** Open the next (dir 1) or previous (dir -1) 3D model of the folder, wrapping around. */
    openAdjacent(fileName, dir) {
        const fx = window.fileExplorer;
        if (fx && fx.openAdjacentFile) fx.openAdjacentFile(fileName, dir, MODEL_EXTENSIONS);
    }

    async render(filePath, fileName, contentCode, contentOther) {
        this.cleanup();
        const abort = new AbortController();
        const state = { abort, raf: 0 };
        this.state = state;
        const ext = ModelKit.extension(fileName);

        // ← / → open the previous / next 3D model of the folder, also while this one loads
        state.onNavKey = (e) => {
            if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
            if (e.ctrlKey || e.altKey || e.metaKey) return;
            if (e.target.closest && e.target.closest('input, textarea, select, [contenteditable="true"]')) return;
            e.preventDefault();
            this.openAdjacent(fileName, e.key === 'ArrowRight' ? 1 : -1);
        };
        document.addEventListener('keydown', state.onNavKey);

        contentOther.innerHTML = '';
        contentOther.style.display = 'block';
        const wrap = document.createElement('div');
        wrap.className = 'model-viewer';
        wrap.innerHTML = `
            <div class="model-toolbar">
                <span class="model-title"></span>
                <span class="model-stats"></span>
                <span class="model-spacer"></span>
                <button data-act="rotate" title="Auto-rotate (R)">⟳</button>
                <button data-act="wire" title="Wireframe (W)">◇</button>
                <button data-act="grid" title="Grid (G)">#</button>
                <button data-act="colours" title="Invented colours for surfaces the file leaves plain (C)" hidden>🎨</button>
                <button data-act="anim" title="Play / pause animation (Space)" hidden>▶</button>
                <button data-act="reset" title="Reset view (F)">⌖</button>
                <a class="model-download" title="Download" download>⬇</a>
            </div>
            <div class="model-stage">
                <div class="model-status"><div class="model-spinner"></div><span>Loading model…</span></div>
            </div>`;
        wrap.querySelector('.model-title').textContent = fileName;
        const dl = wrap.querySelector('.model-download');
        dl.href = ModelKit.fileUrl(filePath);
        dl.setAttribute('download', fileName);
        contentOther.appendChild(wrap);
        const stage = wrap.querySelector('.model-stage');
        const status = wrap.querySelector('.model-status');
        const setStatus = (text, isError) => {
            status.innerHTML = '';
            if (!isError) status.insertAdjacentHTML('beforeend', '<div class="model-spinner"></div>');
            const span = document.createElement('span');
            span.textContent = text;
            status.appendChild(span);
            status.classList.toggle('error', !!isError);
            status.hidden = false;
        };

        if (ext === 'blend') {
            // Blender's own preview while the server converts the scene
            const img = document.createElement('img');
            img.className = 'model-blend-preview';
            img.alt = '';
            img.onerror = () => img.remove();
            img.src = `/blend-preview?path=${encodeURIComponent(filePath)}`;
            stage.appendChild(img);
            setStatus('Converting with Blender… (the first time can take a while)');
        }

        let kit, loaded;
        try {
            kit = await ModelKit.load();
            loaded = await ModelKit.loadModel(filePath, fileName, { signal: abort.signal });
        } catch (e) {
            if (abort.signal.aborted || this.state !== state) return;
            if (ext === 'blend' && e.status === 501) {
                setStatus('Showing the preview stored in the file. Install Blender on the server (or set BLENDER_PATH) to view the 3D scene.', true);
            } else {
                setStatus(`Could not load the model: ${e.message || e}`, true);
            }
            window.logger.warn('ModelRenderer:', e);
            return;
        }
        if (this.state !== state) {
            ModelKit.dispose(loaded.object);
            return;
        }
        status.hidden = true;
        loaded.ready.catch(() => {});
        const blendImg = stage.querySelector('.model-blend-preview');
        if (blendImg) blendImg.remove();

        const { THREE, OrbitControls, RoomEnvironment } = kit;
        const renderer = new THREE.WebGLRenderer({ antialias: true });
        renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
        state.renderer = renderer;
        stage.appendChild(renderer.domElement);

        const scene = new THREE.Scene();
        scene.background = new THREE.Color(0x1e1f24);
        state.envTexture = ModelKit.setupLighting(THREE, RoomEnvironment, renderer, scene);

        const object = loaded.object;
        state.object = object;
        scene.add(object);
        const { radius, center, box } = ModelKit.frame(THREE, object);

        const grid = new THREE.GridHelper(radius * 4, 20, 0x555a66, 0x33363e);
        grid.position.set(center.x, box ? box.min.y : 0, center.z);
        scene.add(grid);

        const camera = new THREE.PerspectiveCamera(45, 1, 0.01, 1000);
        const controls = new OrbitControls(camera, renderer.domElement);
        controls.enableDamping = true;
        controls.autoRotateSpeed = 1.5;
        state.controls = controls;
        const resetView = () => {
            ModelKit.placeCamera(THREE, camera, center, radius);
            controls.target.copy(center);
            controls.update();
        };
        resetView();

        let mixer = null, playing = false;
        const animBtn = wrap.querySelector('[data-act="anim"]');
        if (loaded.animations.length) {
            mixer = new THREE.AnimationMixer(object);
            for (const clip of loaded.animations) mixer.clipAction(clip).play();
            playing = true;
            animBtn.hidden = false;
            animBtn.textContent = '⏸';
        }

        const s = ModelKit.stats(object);
        const colours = loaded.colours;
        state.colours = colours;
        const coloursBtn = wrap.querySelector('[data-act="colours"]');
        const showStats = () => {
            const n = colours.count;
            wrap.querySelector('.model-stats').textContent =
                `${s.meshes} mesh${s.meshes === 1 ? '' : 'es'} · ${s.triangles.toLocaleString()} triangles` +
                (loaded.animations.length ? ` · ${loaded.animations.length} animation${loaded.animations.length === 1 ? '' : 's'}` : '') +
                (n ? ` · ${colours.enabled ? 'colours invented' : 'file colours'} (${n})` : '');
            coloursBtn.hidden = !n;
            coloursBtn.classList.toggle('active', colours.enabled);
        };
        showStats();
        loaded.ready.then(() => { if (this.state === state) showStats(); });

        const resize = () => {
            const w = stage.clientWidth || 1, h = stage.clientHeight || 1;
            renderer.setSize(w, h, false);
            camera.aspect = w / h;
            camera.updateProjectionMatrix();
        };
        state.resizeObserver = new ResizeObserver(resize);
        state.resizeObserver.observe(stage);
        resize();

        let wire = false;
        const actions = {
            rotate: () => { controls.autoRotate = !controls.autoRotate; return controls.autoRotate; },
            wire: () => {
                wire = !wire;
                object.traverse((o) => {
                    const mats = Array.isArray(o.material) ? o.material : (o.material ? [o.material] : []);
                    for (const m of mats) if ('wireframe' in m) m.wireframe = wire;
                });
                return wire;
            },
            grid: () => { grid.visible = !grid.visible; return grid.visible; },
            anim: () => {
                if (!mixer) return false;
                playing = !playing;
                animBtn.textContent = playing ? '⏸' : '▶';
                return playing;
            },
            reset: () => { resetView(); return null; },
            colours: () => { colours.set(!colours.enabled); showStats(); return colours.enabled; },
        };
        wrap.querySelector('[data-act="grid"]').classList.add('active');
        wrap.querySelector('.model-toolbar').addEventListener('click', (e) => {
            const btn = e.target.closest('button[data-act]');
            if (!btn) return;
            const on = actions[btn.dataset.act]();
            if (on !== null) btn.classList.toggle('active', !!on);
        });
        const keys = { r: 'rotate', w: 'wire', g: 'grid', f: 'reset', ' ': 'anim', c: 'colours' };
        state.onKey = (e) => {
            if (e.target.closest && e.target.closest('input, textarea, [contenteditable="true"]')) return;
            const act = keys[e.key.toLowerCase()];
            if (!act || (act === 'anim' && !mixer) || (act === 'colours' && !colours.count)) return;
            e.preventDefault();
            wrap.querySelector(`[data-act="${act}"]`).click();
        };
        document.addEventListener('keydown', state.onKey);

        const clock = new THREE.Clock();
        const tick = () => {
            if (this.state !== state) return;
            state.raf = requestAnimationFrame(tick);
            const dt = clock.getDelta();
            if (mixer && playing) mixer.update(dt);
            controls.update();
            renderer.render(scene, camera);
        };
        tick();
    }
}

/**
 * Library thumbnails of 3D models, drawn in the page with one shared WebGL context, one model
 * at a time, and kept in IndexedDB by path, size and date so a folder seen before shows at once.
 * .blend files use the preview stored in the file instead (server side).
 */
const ModelThumbnailer = {
    SIZE: 320,
    MAX_BYTES: 80 * 1024 * 1024,
    _db: null,
    _queue: Promise.resolve(),
    _ctx: null,
    _failed: new Set(),

    supports(name) {
        const ext = ModelKit.extension(name);
        return ext !== 'blend' && MODEL_EXTENSIONS.includes(ext);
    },

    db() {
        if (!this._db) {
            this._db = new Promise((resolve) => {
                try {
                    const req = indexedDB.open('fb-model-thumbs-v4', 1);
                    req.onupgradeneeded = () => req.result.createObjectStore('thumbs');
                    req.onsuccess = () => resolve(req.result);
                    req.onerror = () => resolve(null);
                } catch {
                    resolve(null);
                }
            });
        }
        return this._db;
    },

    async cached(key) {
        const db = await this.db();
        if (!db) return undefined;
        return new Promise((resolve) => {
            const req = db.transaction('thumbs').objectStore('thumbs').get(key);
            req.onsuccess = () => resolve(req.result);
            req.onerror = () => resolve(undefined);
        });
    },

    async store(key, value) {
        const db = await this.db();
        if (!db) return;
        try { db.transaction('thumbs', 'readwrite').objectStore('thumbs').put(value, key); } catch { /* quota */ }
    },

    context(THREE, RoomEnvironment) {
        if (this._ctx) return this._ctx;
        const renderer = new THREE.WebGLRenderer({ antialias: true, preserveDrawingBuffer: true });
        renderer.setPixelRatio(1);
        renderer.setSize(this.SIZE, this.SIZE, false);
        const scene = new THREE.Scene();
        scene.background = new THREE.Color(0x2a2a30);
        ModelKit.setupLighting(THREE, RoomEnvironment, renderer, scene);
        const camera = new THREE.PerspectiveCamera(40, 1, 0.01, 1000);
        this._ctx = { renderer, scene, camera };
        return this._ctx;
    },

    /**
     * A data URL thumbnail of the model, or null when it cannot be drawn.
     * @param {{path:string,name:string,size?:number,modified?:string,signal?:AbortSignal}} file
     */
    thumbnail(file) {
        const key = `${file.path}|${file.size || 0}|${file.modified || ''}`;
        const job = this._queue.then(async () => {
            if (file.signal && file.signal.aborted) return null;
            if (this._failed.has(key)) return null;
            const hit = await this.cached(key);
            if (hit) return hit;
            if (file.size && file.size > this.MAX_BYTES) return null;
            try {
                const url = await this.draw(file);
                await this.store(key, url);
                return url;
            } catch (e) {
                if (file.signal && file.signal.aborted) return null;
                // Remembered for this page only: a failure may be passing (server, network)
                this._failed.add(key);
                window.logger.warn('Model thumbnail failed for', file.name, e);
                return null;
            }
        });
        this._queue = job.catch(() => null);
        return job;
    },

    async draw(file) {
        const { THREE, RoomEnvironment } = await ModelKit.load();
        const { object, ready } = await ModelKit.loadModel(file.path, file.name, { signal: file.signal });
        const { renderer, scene, camera } = this.context(THREE, RoomEnvironment);
        await ready;
        scene.add(object);
        try {
            const { radius, center } = ModelKit.frame(THREE, object);
            ModelKit.placeCamera(THREE, camera, center, radius);
            renderer.render(scene, camera);
            return renderer.domElement.toDataURL('image/jpeg', 0.85);
        } finally {
            scene.remove(object);
            ModelKit.dispose(object);
        }
    },
};

window.ModelKit = ModelKit;
window.ModelRenderer = ModelRenderer;
window.ModelThumbnailer = ModelThumbnailer;
window.MODEL_EXTENSIONS = MODEL_EXTENSIONS;
