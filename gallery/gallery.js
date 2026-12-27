"use strict";
const $ = id => document.getElementById(id);
const el = (tag, props = {}, ...kids) => {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...kids);
  return e;
};
const D = window.BAT2;

// ---- 3D stage
const renderer = new THREE.WebGLRenderer({ canvas: $("view"), antialias: true });
renderer.setPixelRatio(Math.min(devicePixelRatio, 2));
const scene = new THREE.Scene();
scene.background = new THREE.Color(0x3a3a48);
const camera = new THREE.PerspectiveCamera(40, 1, 0.05, 400);
const orbit = new THREE.OrbitControls(camera, renderer.domElement);
const sun = new THREE.DirectionalLight(0xffffff, 2.2);
scene.add(new THREE.AmbientLight(0xffffff, 1.6), sun);
const grid = new THREE.GridHelper(12, 24, 0x8886a0, 0x55536a);
scene.add(grid);

let model = null, wanted = 0;
const arrivals = {};
window.BAT2_GLB = (file, data) => arrivals[file]?.(data);

function loadScript(file) {
  return new Promise((ok, fail) => {
    const s = el("script", { src: `${file}.js` });
    arrivals[file] = data => { delete arrivals[file]; s.remove(); ok(Uint8Array.from(atob(data), c => c.charCodeAt(0)).buffer); };
    s.onerror = () => { s.remove(); fail(new Error(`${file}.js is missing. Run the gallery command again.`)); };
    document.head.append(s);
  });
}

function materials(root) {
  const set = new Set();
  root.traverse(o => o.isMesh && set.add(o.material));
  return set;
}

function dress(root) {
  const filter = $("smooth").checked ? THREE.LinearFilter : THREE.NearestFilter;
  for (const m of materials(root)) {
    // the console adds or subtracts these colours; glTF can only say "blend"
    const blend = m.userData.psxBlend;
    if (blend && blend !== "opaque" && blend !== "half") {
      m.blending = THREE.CustomBlending;
      m.blendEquation = blend === "subtract" ? THREE.ReverseSubtractEquation : THREE.AddEquation;
      m.blendSrc = THREE.SrcAlphaFactor;
      m.blendDst = THREE.OneFactor;
      m.depthWrite = false;
    }
    if (m.map && m.map.magFilter !== filter) {
      m.map.magFilter = m.map.minFilter = filter;
      m.map.generateMipmaps = false;
      m.map.needsUpdate = true;
    }
  }
}

async function wear(costume) {
  const { gltf } = model, { parser } = gltf, jobs = [];
  gltf.scene.traverse(o => {
    const at = o.isMesh && parser.associations.get(o);
    const maps = at && parser.json.meshes[at.meshes].primitives[at.primitives || 0].extensions?.KHR_materials_variants?.mappings;
    const map = maps?.find(m => m.variants.includes(costume));
    if (map) jobs.push(parser.getDependency("material", map.material).then(m => { o.material = m; parser.assignFinalMaterial(o); }));
  });
  await Promise.all(jobs);
  dress(gltf.scene);
  [...$("costumes").children].forEach((b, i) => b.setAttribute("aria-pressed", i === costume));
}

function drop() {
  if (!model) return;
  scene.remove(model.gltf.scene);
  model.gltf.scene.traverse(o => o.isMesh && o.geometry.dispose());
  for (const m of materials(model.gltf.scene)) { m.map?.dispose(); m.dispose(); }
  model = null;
}

function frameView() {
  const box = new THREE.Box3();
  model.gltf.scene.traverse(o => o.isMesh && o.name !== "backdrop" && box.expandByObject(o));
  const c = box.getCenter(new THREE.Vector3()), size = box.getSize(new THREE.Vector3());
  if (model.kind === "arenas") {
    orbit.target.set(0, 1, 0);
    camera.position.set(0, 2.6, Math.min(14, size.length() / 2));
  } else {
    orbit.target.copy(c);
    const d = Math.max(size.y, size.x / Math.max(camera.aspect, .5)) * 1.9;
    camera.position.set(c.x + d * .45, c.y + d * .15, c.z + d * .9);
  }
  orbit.update();
}

async function showModel(kind, item, note) {
  const ticket = ++wanted;
  $("status").textContent = `Loading ${item.name}`;
  try {
    const data = await loadScript(item.file);
    const gltf = await new Promise((ok, fail) => new THREE.GLTFLoader().parse(data, "", ok, fail));
    if (ticket !== wanted) return;
    drop();
    model = { kind, item, gltf, mixer: new THREE.AnimationMixer(gltf.scene), root: gltf.scene.getObjectByName("bone_00") };
    model.rest = model.root?.position.clone();
    scene.add(gltf.scene);
    grid.visible = kind === "fighters";
    dress(gltf.scene);
    $("name").textContent = item.name;
    $("info").textContent = note;
    $("file").href = item.file;
    $("costumes").replaceChildren(...(item.costumes > 1 ? [...Array(item.costumes).keys()].map(i =>
      el("button", { textContent: `Costume ${i + 1}`, onclick: () => wear(i) })) : []));
    if (item.costumes > 1) await wear(0);
    $("player").hidden = !item.clips?.length;
    if (item.clips?.length) { $("find").value = ""; listMoves(); startMove(0); pose(); }
    gltf.scene.updateMatrixWorld(true);
    frameView();
    $("status").textContent = "";
  } catch (e) {
    if (ticket === wanted) $("status").textContent = `Could not show ${item.name}: ${e.message}`;
  }
}

// ---- moves
let move = null, playing = true, dragging = false;

function listMoves() {
  const q = $("find").value.trim().toLowerCase();
  const groups = Map.groupBy(model.item.clips.map((c, i) => ({ ...c, i })).filter(c => c.name.toLowerCase().includes(q)), c => c.group);
  $("moves").replaceChildren(...[...groups].flatMap(([g, l]) => l.map((c, n) => {
    const b = el("button", { textContent: l.length > 1 ? `${g} ${n + 1}` : g, title: `Clip ${c.name}, ${c.frames} frames`, onclick: () => startMove(c.i) });
    b.dataset.i = c.i;
    b.setAttribute("aria-current", c.i === move?.i);
    return b;
  })));
  if (!groups.size) $("moves").append(el("p", { textContent: "No move matches. Try “attack” or a clip number." }));
}

function startMove(i) {
  model.mixer.stopAllAction();
  const clip = model.gltf.animations[i], extra = model.gltf.parser.json.animations[i].extras;
  move = { i, t: 0, wait: 0, clip, extra, action: model.mixer.clipAction(clip), frames: model.item.clips[i].frames };
  move.action.play();
  $("time").max = move.frames - 1;
  setPlaying(true);
  for (const b of $("moves").children) b.setAttribute("aria-current", +b.dataset?.i === i);
  hear(-1, 0);
}

function setPlaying(on) {
  playing = on;
  $("play").textContent = on ? "Pause" : "Play";
}

function hear(from, to) {
  if (!$("voice").checked) return;
  const dir = model.item.id.toLowerCase(), bank = D.sounds.find(b => b.bank === `${dir}_f`);
  for (const [tick, id] of move.extra.sounds) {
    const file = bank?.ids[id];
    if (tick > from && tick <= to && file !== undefined) play(`sounds/${dir}_f/${String(file).padStart(3, "0")}.wav`);
  }
}

function play(src) {
  const a = new Audio(src);
  a.play().catch(e => e.name === "NotAllowedError" || ($("status").textContent = `Could not play ${src}`));
  return a;
}

function pose() {
  // a hair before the end, or the mixer wraps to the first frame
  move.action.time = Math.min(move.t, Math.max(0, move.clip.duration - 1e-4));
  model.mixer.update(0);
  if (!$("travel").checked) { model.root.position.x = model.rest.x; model.root.position.z = model.rest.z; }
  const f = Math.min(move.frames - 1, Math.floor(move.t * 30 + 1e-3));
  $("time").value = f;
  $("frame").textContent = `${f + 1} / ${move.frames}`;
}

function advance(dt) {
  const end = (move.frames - 1) / 30, before = move.t * 30;
  move.t += dt * $("speed").value;
  hear(before, Math.min(move.t, end) * 30);
  if (move.t < end) return;
  const back = move.extra.loopStart;
  if (!$("repeat").checked) { move.t = end; setPlaying(false); }
  else if (back != null && back < end) move.t = back + (move.t - end) % (end - back);
  else if ((move.wait += dt) > .4) { move.t = move.wait = 0; hear(-1, 0); }
  else move.t = end;
}

$("play").onclick = () => {
  if (!playing && move.t >= (move.frames - 1) / 30) { move.t = 0; hear(-1, 0); }
  setPlaying(!playing);
};
$("time").oninput = () => { setPlaying(false); move.t = $("time").value / 30; };
$("find").oninput = listMoves;
$("reset").onclick = () => model && frameView();
$("smooth").onchange = () => { if (model) dress(model.gltf.scene); $("page").classList.toggle("sharp", !$("smooth").checked); };

let last = 0;
renderer.setAnimationLoop(now => {
  const dt = Math.min(.1, (now - last) / 1000);
  last = now;
  if ($("model").hidden) return;
  const { clientWidth: w, clientHeight: h } = $("tv"), size = renderer.getSize(new THREE.Vector2());
  if (w && h && (size.x !== w || size.y !== h)) {
    renderer.setSize(w, h, false);
    camera.aspect = w / h;
    camera.updateProjectionMatrix();
  }
  if (model && move && model.item.clips?.length) {
    if (playing) advance(dt);
    pose();
  }
  orbit.update();
  sun.position.copy(camera.position).sub(orbit.target).add(new THREE.Vector3(0, 2, 0));
  renderer.render(scene, camera);
});

// ---- pages
let sounding = null;
const bankName = b => {
  const [stem, kind] = b.split("_"), f = D.fighters.find(f => f.id.toLowerCase() === stem);
  if (f) return `${f.name}, ${kind === "v" ? "victory" : "fight"}`;
  return { comse: "Menu effects", continue: "Continue screen", music: "Music bank", name: "Name entry", referee: "Referee" }[b] || b;
};

function imagesPage(group) {
  const l = group === "Fighter textures"
    ? D.fighters.flatMap(f => f.textures.map((file, i) => ({ file, name: f.name, note: `Costume ${i + 1}` })))
    : group === "Backdrops" ? D.arenas.map(a => ({ file: a.backdrop, name: a.name, note: "512 × 128, repeats around the arena" }))
    : D.images.filter(i => i.group === group).map(i => ({ ...i, note: `${i.size.join(" × ")}${i.palettes > 1 ? `, shown in ${i.palettes} palettes` : ""}` }));
  $("page").replaceChildren(el("h2", { textContent: group }), el("div", { id: "images" }, ...l.map(i =>
    el("figure", {}, el("a", { href: i.file, target: "_blank" }, el("img", { src: i.file, alt: i.name, loading: "lazy" })),
      el("figcaption", { textContent: i.name }, el("small", { textContent: i.note }))))));
}

function soundsPage(bank) {
  $("page").replaceChildren(el("h2", { textContent: bankName(bank.bank) }), el("p", { textContent: "Press a sound to play it. Press it again to stop." }),
    el("div", { id: "pads" }, ...bank.items.map(s => {
      const b = el("button", {}, `Sound ${s.id}`, el("small", { textContent: `${s.seconds.toFixed(1)} s` }));
      b.onclick = () => {
        const same = sounding?.b === b;
        hush();
        if (same) return;
        sounding = { b, a: play(s.file) };
        b.setAttribute("aria-pressed", true);
        sounding.a.onended = hush;
      };
      return b;
    })));
}

function hush() {
  sounding?.a.pause();
  sounding?.b.setAttribute("aria-pressed", false);
  sounding = null;
}

function mediaPage(kind) {
  $("page").replaceChildren(el("h2", { textContent: kind.name }), ...D[kind.key].map(m => kind.key === "movies"
    ? el("video", { src: m.file.replace(".avi", ".mp4"), controls: true, preload: "metadata" })
    : el("div", { className: "track" }, m.name, el("audio", { src: m.file, controls: true, preload: "none", ariaLabel: m.name }))));
}
// one track at a time
document.addEventListener("play", e => document.querySelectorAll("audio, video").forEach(m => m !== e.target && m.pause()), true);

const count = (n, w) => `${n.toLocaleString("en")} ${w}${n === 1 ? "" : "s"}`;
const shape = m => `${count(m.triangles, "triangle")}, ${count(m.parts, "part")}`;
const named = l => l.map(name => ({ name }));
const sections = [
  { name: "Fighters", model: true, items: D.fighters, show: f => showModel("fighters", f, `${shape(f)}, ${count(f.clips.length, "move")}`) },
  { name: "Arenas", model: true, items: D.arenas, show: a => showModel("arenas", a, shape(a)) },
  { name: "Other models", model: true, items: [
    ...D.select.map(s => ({ ...s, name: `${s.name}, select screen` })), ...D.shadows.map(s => ({ ...s, name: `${s.name}, shadow shape` })),
  ], show: m => showModel(m.clips ? "fighters" : "select", m, shape(m)) },
  { name: "Images", items: named(["Fighter textures", "Backdrops", "Arena textures", "Effects", "Interface"]), show: g => imagesPage(g.name) },
  { name: "Sounds", items: D.sounds.map(b => ({ ...b, name: bankName(b.bank) })), show: soundsPage },
  { name: "Music and movies", items: [{ name: "CD music", key: "music" }, { name: "Ending audio", key: "endings" }, { name: "Opening movie", key: "movies" }], show: mediaPage },
];

function mark(box, i) { [...box.children].forEach((b, n) => b.setAttribute("aria-current", n === i)); }

function open(s, i = 0) {
  const sec = sections[s];
  hush();
  mark($("nav"), s);
  $("model").hidden = !sec.model;
  $("page").hidden = !!sec.model;
  if (!sec.model) { wanted++; $("page").replaceChildren(); }
  $("list").replaceChildren(...sec.items.map((it, n) => el("button", { textContent: it.name, onclick: () => pick(n) })));
  const pick = n => { hush(); mark($("list"), n); sec.show(sec.items[n]); };
  pick(i);
}
$("nav").append(...sections.map((s, i) => el("button", { textContent: s.name, onclick: () => open(i) })));
open(0);
