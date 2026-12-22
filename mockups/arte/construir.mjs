// Genera los temas de Monix: lo fijo va a un fondo (fondo.svg), los datos a theme.json.
// Uso: node construir.mjs <carpeta de trabajo>   (después, montar_temas.py)
import fs from "node:fs";
import path from "node:path";

const OUT = process.argv[2];
/* plantillas de texto y sensores */
const V = {
  cl: "{cpu.load:0,nounit}", ct: "{cpu.temp:0,nounit}", cc: "{cpu.clock:0,nounit}", cp: "{cpu.power:0,nounit}",
  gl: "{gpu0.load:0,nounit}", gt: "{gpu0.temp:0,nounit}", gp: "{gpu0.power:0,nounit}", ml: "{mem.load:0,nounit}", dt: "{disk0.temp:0,nounit}",
  ram: "{mem.used:G,.1}", vram: "{gpu0.vram.used:G,.1}", dn: "{net.main.down}", up: "{net.main.up}",
  hm: "{time:HH:mm}", hms: "{time:HH:mm:ss}", day: "{date:dddd}", date: "{date:d 'de' MMMM}", year: "{date:yyyy}",
};
const DF = "{vol.c.free}";
const D = { cl: "cpu.load", ct: "cpu.temp", gl: "gpu0.load", gt: "gpu0.temp", gv: "gpu0.vram.load", ml: "mem.load", dn: "net.main.down", up: "net.main.up" };
const cores = Array.from({ length: 32 }, (_, i) => `cpu.load.${i}`);
const N = 90;

/* ---------- elementos vivos ---------- */
let els = [], group = "", vw = 0;
const grp = n => { group = n; }, view = n => { vw = n; };
const num = v => typeof v === "number" ? Math.round(v * 100) / 100 : v;
const col = c => { if (!c || c === "none") return undefined; const h = c.slice(1).toUpperCase(); return "#" + (h.length < 6 ? [...h].map(x => x + x).join("") : h); };
const push = e => { const o = {}; for (const [k, v] of Object.entries({ ...e, group, view: vw || undefined, locked: group ? true : undefined })) if (v !== undefined && v !== "") o[k] = num(v); els.push(o); return ""; };
const th = t => t && t.map(([value, color]) => ({ value, color: col(color) }));
/* colores por tramos: [[hasta, color], ...] */
const zones = z => Array.from({ length: 20 }, (_, i) => col(z.find(([u]) => (i + .5) / 20 <= u)[1]));
/* distancia del borde superior a la línea base, por fuente */
const ASC = { Bahnschrift: 0.994, "Cascadia Mono": 0.928, Arial: 0.938, "Franklin Gothic Medium": 0.917, "Palatino Linotype": 1.065, Consolas: 0.914, "Segoe UI Variable Display": 1.079, "Segoe UI": 1.079, "Sitka Banner": 1.007, "Sitka Text": 1.007, Orbitron: 1.011, flecha: 1.079 };
const FONT = { "'Segoe UI Variable Display','Segoe UI'": "Segoe UI Variable Display", "'Cascadia Mono',Consolas,monospace": "Cascadia Mono", "Bahnschrift,'Segoe UI'": "Bahnschrift", "Orbitron,Bahnschrift": "Orbitron", "Arial,Helvetica": "Arial", "'Franklin Gothic Medium','Segoe UI'": "Franklin Gothic Medium", "Consolas,monospace": "Consolas", "'Sitka Banner',Georgia,serif": "Sitka Banner", "'Sitka Text',Georgia,serif": "Sitka Text", "'Palatino Linotype',Georgia,serif": "Palatino Linotype" };
const T = (x, y, s, z, o = {}) => {
  if (s === "") return "";
  const base = FONT[o.f || "'Segoe UI Variable Display','Segoe UI'"] || o.f;
  const asc = /[↓↑]/.test(s) && ["Bahnschrift", "Orbitron", "Palatino Linotype", "Sitka Text", "Sitka Banner"].includes(base) ? Math.max(ASC[base], ASC.flecha) : ASC[base];
  return push({ type: "text", x, y: y - asc * z, text: String(s), size: z, font: base + (o.st ? " Condensed" : ""), weight: o.w && o.w !== 400 ? o.w : undefined, italic: o.i ? true : undefined, color: col(o.c || "#ffffff"), align: o.a === "r" ? "right" : o.a === "c" ? "center" : undefined, shadow: o.sh ? col(o.sh) + "C0" : undefined, ...(o.move ? { sensor: o.move[0], move_y: o.move[1], min: 0, max: 100 } : {}) });
};
const B = (x, y, w, h, sensor, on, off, { dir, t, ...o } = {}) => push({ type: "bar", x, y, w, h, sensor, color: col(on), background: col(off), direction: dir, thresholds: th(t), ...o });
const S = (x, y, w, h, n, gap, sensor, on, off, o = {}) => Array.isArray(on) ? B(x, y, w, h, sensor, on[0][1], off, { segments: n, gap, gradient: zones(on), ...o }) : B(x, y, w, h, sensor, on, off, { segments: n, gap, ...o });
const G = (k, x, y, w, h, o) => push({ type: "graph", x, y, w, h, sensor: D[k], samples: N, color: o.c ? col(o.c) : "#00000000", thickness: o.w || 2, fill: col(o.fill), min: 0, max: o.hi });
const AV = (cx, cy, r, start_angle, sweep, sensor, c, w, { t, ...o } = {}) => push({ type: "gauge", x: cx - r - w / 2, y: cy - r - w / 2, w: 2 * r + w, h: 2 * r + w, sensor, start_angle, sweep, thickness: w, color: col(c), background: "#00000000", thresholds: th(t), ...o, flat: o.flat ? true : undefined });
/* aguja de color / imagen que gira */
const NE = (cx, cy, r, a, sweep, sensor, c, w) => AV(cx, cy, r, a, sweep, sensor, "#0000", w, { needle: col(c) });
const NI = (cx, cy, r, a, sweep, sensor, image) => push({ type: "gauge", x: cx - r, y: cy - r, w: 2 * r, h: 2 * r, sensor, start_angle: a, sweep, thickness: 1, color: "#00000000", background: "#00000000", image });
const EL = (type, x, y, w, h, c, o = {}) => push({ type, x, y, w, h, color: col(c), ...o });
const IMG = (x, y, w, h, image, o) => push({ type: "image", x, y, w, h, image, ...o });
/* cifra enorme: con tres cifras (100 °C) deja paso a otra más pequeña que sí cabe */
const HOT = (x, y, s, big, small, sensor, o) => {
  T(x, y, s, big, o); Object.assign(els.at(-1), { sensor, thresholds: th([[99.5, "#0000"]]) });
  T(x, y, s, small, { ...o, c: "#0000" }); Object.assign(els.at(-1), { sensor, thresholds: th([[99.5, o.c || "#ffffff"]]) });
  return "";
};
/* tarjeta que pasa de un disco a otro al tocarla */
const disks = (box, fn, dots) => {
  grp("Discos"); EL("rect", ...box, "#0000"); let o = "";
  ["C", "D", "E", "F", "G", "H"].forEach((k, i) => { const v = `vol.${k.toLowerCase()}`; view(i + 1); o += fn(k, `{${v}.free}`, v + ".usage"); });
  view(0); if (dots) EL("pages", box[0], box[1] + box[3] + 6, box[2], 6, dots, { background: dots + "50" });
  return o;
};

/* ---------- parte fija ---------- */
const R = (x, y, w, h, c, o = {}) => `<rect x="${x}" y="${y}" width="${Math.max(0, w)}" height="${Math.max(0, h)}" fill="${c}" rx="${o.r || 0}"${o.s ? ` stroke="${o.s}" stroke-width="${o.sw || 1}"` : ""}${o.o ? ` opacity="${o.o}"` : ""}/>`;
const L = (x, y, x2, y2, c, w = 1) => `<line x1="${x}" y1="${y}" x2="${x2}" y2="${y2}" stroke="${c}" stroke-width="${w}" stroke-linecap="round"/>`;
const C = (x, y, r, c, o = {}) => `<circle cx="${x}" cy="${y}" r="${r}" fill="${c}"${o.s ? ` stroke="${o.s}" stroke-width="${o.sw || 1}"` : ""}/>`;
const pol = (cx, cy, r, d) => [cx + r * Math.sin(d * Math.PI / 180), cy - r * Math.cos(d * Math.PI / 180)];
const A = (cx, cy, r, a, b, c, w, cap = "round") => { b = Math.min(b, a + 359.9); const [x, y] = pol(cx, cy, r, a), [u, v] = pol(cx, cy, r, b); return `<path d="M${x} ${y}A${r} ${r} 0 ${b - a > 180 ? 1 : 0} 1 ${u} ${v}" fill="none" stroke="${c}" stroke-width="${w}" stroke-linecap="${cap}"/>`; };
const P = (d, c, w, fill = "none") => `<path d="${d}" fill="${fill}" stroke="${c}" stroke-width="${w}" stroke-linejoin="round" stroke-linecap="round"/>`;
const BAHN = "Bahnschrift,'Segoe UI'", COND = "75%";

function terminal() {
  const f = "'Cascadia Mono',Consolas,monospace", g = "#86f5a0", m = "#3f9a5a", d = "#17402a", y = "#f5d76a", bg = "#06100a";
  const box = (x, y0, w, h, t) => R(x, y0, w, h, "none", { s: m, sw: 1.5 }) + R(x + 14, y0 - 10, t.length * 9.8 + 14, 20, bg) + T(x + 21, y0 + 5, t, 16, { f, c: g, w: 600 });
  let o = R(0, 0, 1024, 600, bg);
  grp("Cabecera"); o += T(24, 34, "monix@pc:~$ sensores --vivo", 17, { f, c: m }) + T(1000, 34, V.hms, 17, { f, c: g, a: "r", w: 600 }) + (grp("CPU"), "");
  o += box(24, 64, 640, 286, "cpu");
  grp("Hilos"); cores.forEach((v, i) => {
    const x = 42 + Math.floor(i / 8) * 154, yy = 88 + (i % 8) * 23;
    o += T(x, yy + 13, String(i).padStart(2, "0"), 15, { f, c: m }) + S(x + 26, yy + 2, 114, 13, 14, 2, v, g, d, { t: [[75, y]] });
  }); grp("CPU");
  o += T(42, 306, `carga ${V.cl} %`, 19, { f, c: g, w: 600 }) + T(204, 306, `${V.ct} °C`, 19, { f, c: y, w: 600 }) + T(306, 306, `${V.cc} MHz`, 19, { f, c: g }) + T(448, 306, `${V.cp} W`, 19, { f, c: g });
  o += S(42, 322, 604, 12, 60, 3, D.cl, g, d);
  grp("GPU"); o += box(688, 64, 312, 286, "gpu");
  o += T(708, 140, V.gl + "%", 60, { f, c: g, w: 600 }) + T(982, 118, V.gt + " °C", 20, { f, c: y, a: "r", w: 600 }) + T(982, 144, V.gp + " W", 20, { f, c: g, a: "r" });
  o += G("gl", 706, 168, 276, 96, { c: g, w: 2, fill: "#86f5a022" }) + L(706, 264, 982, 264, m);
  o += T(706, 306, "vram {gpu0.vram.used:G,.1}/{gpu0.vram.total:G,0}", 19, { f, c: g }) + S(706, 322, 276, 12, 27, 3, D.gv, g, d);
  grp("Memoria"); o += box(24, 382, 312, 194, "memoria");
  o += T(42, 432, V.ram, 32, { f, c: g, w: 600 }) + T(318, 432, "de {mem.total:G,0}", 17, { f, c: m, a: "r" }) + S(42, 450, 276, 24, 23, 4, D.ml, [[.8, g], [1, y]], d);
  o += T(42, 516, "usada", 17, { f, c: m }) + T(318, 516, V.ml + " %", 17, { f, c: g, a: "r" }) + T(42, 548, "libre", 17, { f, c: m }) + T(318, 548, "{mem.free:G,.1}", 17, { f, c: g, a: "r" });
  grp("Red"); o += box(356, 382, 308, 194, "red");
  o += T(374, 426, "↓ " + V.dn, 19, { f, c: g, w: 600 }) + T(374, 454, "↑ " + V.up, 19, { f, c: y, w: 600 }) + G("dn", 374, 472, 272, 86, { c: g, fill: "#86f5a022" }) + G("up", 374, 472, 272, 86, { c: y });
  grp("Discos"); o += box(688, 382, 312, 194, "discos");
  ["c", "d", "e", "f"].forEach((k, i) => { const yy = 410 + i * 40; o += T(706, yy + 14, k.toUpperCase() + ":", 17, { f, c: g }) + S(738, yy, 142, 17, 14, 3, `vol.${k}.usage`, g, d, { t: [[90, y]] }) + T(982, yy + 14, `{vol.${k}.free}`, 17, { f, c: g, a: "r" }); });
  return o;
}

function plano() {
  const f = BAHN, w = "#eaf2ff", s = "#8fb4ee", bg = "#1c4a96", v2 = "#2b5cab";
  let o = R(0, 0, 1024, 600, bg);
  for (let x = 24; x <= 1000; x += 24.4) o += L(x, 24, x, 576, "#255399", 1);
  for (let y = 24; y <= 576; y += 24) o += L(24, y, 1000, y, "#255399", 1);
  o += R(24, 24, 976, 552, "none", { s: w, sw: 2 });
  /* placa */
  o += R(300, 64, 400, 440, bg, { s: w, sw: 2 });
  o += R(380, 120, 130, 130, v2, { s: w, sw: 2 }) + R(400, 140, 90, 90, bg, { s, sw: 1 }) + T(445, 199, V.cl + "%", 34, { f, a: "c", c: w, w: 600 });
  for (let i = 0; i < 9; i++) { const k = 390 + i * 13.75; o += L(k, 112, k, 120, s) + L(k, 250, k, 258, s) + L(372, k - 260, 380, k - 260, s) + L(510, k - 260, 518, k - 260, s); }
  for (let i = 0; i < 4; i++) { const x = 560 + i * 28; o += R(x, 104, 16, 160, bg, { s: w, sw: 1.5 }) + B(x + 3, 107, 10, 154, D.ml, w, "#0000", { dir: "up" }); }
  o += R(330, 310, 340, 74, v2, { s: w, sw: 2 });
  [390, 500, 610].forEach(x => { o += C(x, 347, 28, bg, { s: w, sw: 1.5 }) + C(x, 347, 7, w); for (let a = 0; a < 360; a += 45) { const [p, q] = pol(x, 347, 9, a), [u, z] = pol(x, 347, 25, a + 30); o += L(p, q, u, z, s, 1.5); } });
  o += R(360, 420, 200, 34, bg, { s: w, sw: 1.5 }) + B(364, 424, 192, 26, "vol.c.usage", w, "#0000") + C(576, 437, 5, "none", { s: w, sw: 1.5 });
  o += R(610, 416, 44, 44, bg, { s: w, sw: 1.5 }) + L(618, 438, 646, 438, s) + L(632, 424, 632, 452, s);
  /* cotas */
  const lead = (pts, c = w) => P("M" + pts.map(p => p.join(" ")).join("L"), c, 1.5) + C(pts[0][0], pts[0][1], 4, c);
  const note = (x, y, t, v, sub, a) => T(x, y, t, 17, { f, c: s, a }) + T(x, y + 38, v, 36, { f, c: w, a, w: 600 }) + T(x, y + 64, sub, 17, { f, c: w, a });
  grp("CPU"); o += lead([[380, 160], [330, 130], [48, 130]]) + T(48, 72, "Procesador {cpu.name:short}", 17, { f, c: s }) + T(48, 118, V.ct + " °C", 38, { f, c: w, w: 600 }) + T(48, 158, V.cc + " MHz", 19, { f, c: w }) + T(48, 184, V.cp + " W", 19, { f, c: w });
  grp("GPU"); o += lead([[330, 347], [290, 330], [48, 330]]) + T(48, 272, "Gráfica {gpu0.name:short}", 17, { f, c: s }) + T(48, 318, V.gl + " %", 38, { f, c: w, w: 600 }) + T(48, 358, V.gt + " °C", 19, { f, c: w }) + T(48, 384, V.gp + " W", 19, { f, c: w }) + T(48, 410, V.vram + " de {gpu0.vram.total:G,0}", 19, { f, c: w });
  grp("Memoria"); o += lead([[660, 184], [716, 130], [976, 130]]) + T(976, 72, "Memoria", 17, { f, c: s, a: "r" }) + T(976, 118, V.ram, 38, { f, c: w, a: "r", w: 600 }) + T(976, 158, `${V.ml} % de {mem.total:G,0}`, 19, { f, c: w, a: "r" });
  grp("Red"); o += lead([[654, 430], [708, 376], [708, 312], [720, 300], [976, 300]]) + T(976, 242, "Red", 17, { f, c: s, a: "r" }) + T(976, 288, "↓ " + V.dn, 34, { f, c: w, a: "r", w: 600 }) + T(976, 328, "↑ " + V.up, 19, { f, c: w, a: "r" }) + G("dn", 800, 344, 176, 56, { c: w, w: 1.5 }) + L(800, 402, 976, 402, s);
  grp("Disco C"); o += lead([[400, 454], [360, 530], [48, 530]]) + T(48, 472, "Unidad del sistema", 17, { f, c: s }) + T(48, 518, DF+" libres", 32, { f, c: w, w: 600 }) + T(48, 558, `${V.dt} °C, salud {disk0.health:0,nounit} %`, 19, { f, c: w });
  /* cajetín */
  grp("Reloj"); o += R(720, 456, 280, 120, bg, { s: w, sw: 2 }) + L(720, 520, 1000, 520, w, 1.5) + L(880, 520, 880, 576, w, 1.5) + T(736, 505, V.hm, 44, { f, c: w, w: 600 }) + T(984, 500, "Hoja 1", 17, { f, c: s, a: "r" }) + T(736, 554, V.date, 17, { f, c: w }) + T(896, 554, "Esc. 1:1", 17, { f, c: w });
  return o;
}

function agujero() {
  const f = BAHN, w = "#fff7ea", s = "#d9b48c", o1 = { f, w: 300, st: COND, c: w }, o2 = { f, c: s };
  let o = "";
  const cx = 512, cy = 282, r = 290;
  o += A(cx, cy, r, 226, 314, "#ffffff24", 4) + AV(cx, cy, r, 226, 88, D.cl, "#ffb765", 6);
  grp("GPU"); o += A(cx, cy, r, 46, 134, "#ffffff24", 4) + AV(cx, cy, r, 134, -88, D.gl, "#8fb8ff", 6);
  grp("CPU"); o += T(cx + 8, cy + 8, V.ct + "°", 104, { ...o1, a: "c" });
  const col = (x, a, n, v, l, k) => (grp(n), "") + T(x, 50, n, 22, { ...o2, a, c: k }) + T(x, 128, v + "%", 86, { ...o1, a }) + T(x, 162, l, 21, { ...o2, a, c: w });
  o += col(32, "l", "CPU", V.cl, `${V.cp} W  ·  ${V.cc} MHz`, "#ffb765") + col(992, "r", "GPU", V.gl, `${V.gt} °C  ·  ${V.gp} W`, "#8fb8ff");
  const low = (x, a, n, v) => (grp(n), "") + T(x, 524, n, 20, { ...o2, a }) + T(x, 568, v, 43, { ...o1, a });
  o += low(32, "l", "Memoria", V.ram) + low(236, "l", "VRAM", V.vram) + low(788, "r", "Bajada", V.dn) + disks([850, 505, 150, 75], (k, v) => T(992, 524, "Disco " + k, 20, { ...o2, a: "r" }) + T(992, 568, v, 43, { ...o1, a: "r" }), "#d9b48c");
  grp("Reloj"); o += T(502, 524, V.date, 20, { ...o2, a: "c" }) + T(502, 568, V.hm, 43, { ...o1, a: "c" });
  return o;
}

function neon() {
  const f = "Orbitron,Bahnschrift", c = "#3df2ff", p = "#ff4fc3", y = "#ffd75e";
  let o = `<defs><linearGradient id="n1" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#12052e"/><stop offset=".62" stop-color="#4a0f63"/><stop offset="1" stop-color="#a81d74"/></linearGradient><linearGradient id="n2" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#ffe066"/><stop offset=".55" stop-color="#ff7a59"/><stop offset="1" stop-color="#ff2f92"/></linearGradient><linearGradient id="n3" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#3b0a55"/><stop offset="1" stop-color="#0c0322"/></linearGradient><mask id="nc"><rect width="1024" height="392" fill="#fff"/>${[[250, 5], [280, 8], [312, 11], [346, 14], [380, 14]].map(([y, h]) => R(320, y, 384, h, "#000")).join("")}</mask></defs>`;
  o += R(0, 0, 1024, 392, "url(#n1)") + `<g mask="url(#nc)">` + C(512, 270, 176, "url(#n2)") + "</g>";
  o += R(0, 392, 1024, 208, "url(#n3)");
  for (let i = -14; i <= 14; i++) o += `<line x1="${512 + i * 30}" y1="392" x2="${512 + i * 150}" y2="600" stroke="#ff4fc3" stroke-width="1.5" opacity=".6"/>`;
  [392, 402, 416, 436, 464, 504, 560].forEach((yy, i) => o += R(0, yy, 1024, 1 + i * .3, p, { o: .7 }));
  grp("Reloj"); o += T(512, 214, V.hm, 82, { f, w: 900, a: "c", c: "#2a0838" });
  const side = (x, a, col, n, l, t, w, ex) => { grp(n); const e = a === "r"; return T(x, 62, n, 22, { f, w: 700, c: col, a }) + T(x, 148, l + "%", 76, { f, w: 900, a }) + S(e ? x - 270 : x, 172, 270, 20, 18, 4, n === "CPU" ? D.cl : D.gl, col, "#ffffff1f", { dir: e ? "left" : "right" }) + T(x, 236, `${t} °C`, 28, { f, w: 700, a }) + T(x, 272, `${w} W`, 20, { f, a, c: "#e8d6ff" }) + T(x, 302, ex, 20, { f, a, c: "#e8d6ff" }); };
  o += side(36, "l", c, "CPU", V.cl, V.ct, V.cp, V.cc + " MHz") + side(988, "r", p, "GPU", V.gl, V.gt, V.gp, V.vram + " VRAM");
  [["RAM", V.ram, D.ml, y], ["Bajada", V.dn, D.dn, c], ["Subida", V.up, D.up, p], ["Disco C", DF, "vol.c.usage", y]].forEach(([n, v, q, k], i) => { const x = 36 + i * 244; grp(n); o += R(x, 446, 220, 122, "#0c0322", { s: k, sw: 2, r: 6 }) + T(x + 16, 476, n, 17, { f, c: k, w: 700 }) + T(x + 16, 520, v, 27, { f, w: 700 }) + B(x + 16, 540, 188, 10, q, k, "#ffffff22"); });
  return o;
}

function puente() {
  const f = BAHN, c = "#7fe9ff", w = "#eafcff", am = "#ffc35a", d = "#7fe9ff40", s = "#8fc3d4";
  const cx = 512, cy = 206; let o = "";
  /* mira central */
  o += A(cx, cy, 128, -140, 140, d, 10, "butt") + AV(cx, cy, 128, -140, 280, D.cl, c, 10, { flat: 1, t: [[80, am]] });
  for (let i = 0; i <= 28; i++) { const a = -140 + i * 10, [x, y] = pol(cx, cy, 140, a), [u, v] = pol(cx, cy, i % 7 ? 146 : 154, a); o += L(x, y, u, v, c, i % 7 ? 1.2 : 2.5); }
  grp("CPU"); o += T(cx, cy - 46, "CPU", 22, { f, c, a: "c" }) + T(cx, cy + 34, V.cl + "%", 88, { f, c: w, a: "c", w: 600, sh: "#04121c" }) + T(cx, cy + 72, `${V.ct} °C  ·  ${V.cp} W`, 24, { f, c: w, a: "c", sh: "#04121c" });
  /* escalas laterales */
  const tape = (x, v, n, t, dir) => { let q = L(x, 96, x, 316, c, 2); for (let i = 0; i <= 10; i++) q += L(x, 316 - i * 22, x + dir * (i % 5 ? 8 : 16), 316 - i * 22, c, i % 5 ? 1.2 : 2.5); grp(n + " escala"); return q + IMG(dir > 0 ? x - 15 : x + 1, 306, 14, 20, dir > 0 ? "der.png" : "izq.png", { sensor: v, move_y: -220, min: 0, max: 100 }) + T(x - dir * 20, 324, t, 24, { move: [v, -220], f, c: w, a: dir > 0 ? "r" : "l", w: 600, sh: "#04121c" }) + T(x, 72, n, 18, { f, c, a: "c" }); };
  o += tape(330, D.ml, "RAM", V.ml + "%", 1) + tape(694, D.gl, "GPU", V.gl + "%", -1);
  /* blanco fijado en la luna */
  const [mx, my, q] = [842, 118, 60]; [[-1, -1], [1, -1], [1, 1], [-1, 1]].forEach(([a, b]) => o += P(`M${mx + a * q} ${my + b * (q - 20)}V${my + b * q}H${mx + a * (q - 20)}`, am, 2.5));
  grp("GPU"); o += T(916, 96, "GPU", 20, { f, c: am }) + T(916, 132, V.gt + " °C", 34, { f, c: w, w: 600 }) + T(916, 160, V.gp + " W", 22, { f, c: w });
  grp("Reloj"); o += T(28, 56, V.hm, 40, { f, c: w, w: 600 }) + T(28, 84, V.date, 18, { f, c });
  /* consola */
  const row = (y, n, v, p) => T(46, y, n, 19, { f, c: s }) + T(298, y, v, 20, { f, c: w, a: "r", w: 600 }) + S(46, y + 8, 252, 7, 42, 2, p, c, d, { t: [[85, am]] });
  grp("Memoria"); o += row(480, "RAM", V.ram, D.ml) + row(518, "VRAM", V.vram, D.gv);
  o += disks([40, 538, 264, 42], (k, v, p) => row(556, "Disco " + k, v, p));
  grp("Historial"); o += T(356, 474, "CPU", 18, { f, c }) + T(398, 474, "GPU", 18, { f, c: am }) + T(668, 474, V.cc + " MHz", 18, { f, c: w, a: "r" });
  for (let i = 0; i < 4; i++) o += L(354, 488 + i * 28, 670, 488 + i * 28, "#7fe9ff22");
  o += G("gl", 354, 488, 316, 84, { c: am, w: 2 }) + G("cl", 354, 488, 316, 84, { c, w: 2, fill: "#7fe9ff20" });
  grp("Red"); o += T(726, 482, "Bajada", 18, { f, c: s }) + T(726, 514, V.dn, 27, { f, c: w, w: 600 }) + T(978, 482, "Subida", 18, { f, c: s, a: "r" }) + T(978, 514, V.up, 27, { f, c: w, w: 600, a: "r" }) + G("dn", 726, 526, 252, 46, { c, w: 2, fill: "#7fe9ff20" });
  return o;
}

function ciudad() {
  const f = "'Segoe UI Variable Display','Segoe UI'", w = "#fff", pk = "#ff8ad0", cy = "#74e6ff", ink = "#33103f", s = "#e3c9f2";
  let o = "";
  grp("Hilos");
  cores.forEach((v, i) => {
    const x = 22 + i * 30.8, c = i < 16 ? pk : cy, k = "#0b0618", t = [[85, "#ffd166"]], b = { dir: "up", segments: 28, gap: 0, min: -8, max: 100 };
    o += R(x, 440, 25, 6, k);
    const p = 6, H = 28 * p, g = 2.6; /* 28 plantas de 6 px */
    B(x, 440 - H, 25, H, v, k, "#0000", b); B(x + 11.5, 431 - H, 2, H, v, k, "#0000", b);
    const lo = -8 + 1.3 * 108 / H;
    for (const dx of [3, 13.2]) B(x + dx, 446 - 1.3 - (H - g), 8.8, H - g, v, c, "#0000", { ...b, gap: g, min: lo, max: lo + 108 * (H - g) / H, t });
    B(x + 3, 450, 19, 48, v, c + "55", "#0000", { dir: "down", segments: 8, gap: 3, min: -8, max: 20, t: [[85, "#ffd16655"]] });
  });
  grp("Reloj");
  o += T(512, 226, V.hm, 96, { f, w: 600, a: "c", c: ink }) + T(512, 262, `${V.day}, ${V.date}`, 21, { f, a: "c", c: ink, w: 600 });
  const side = (x, a, n, l, t, e, k) => (grp(n), "") + T(x, 52, n, 24, { f, a, c: k, w: 600 }) + T(x, 124, l + "%", 78, { f, a, w: 600 }) + T(x, 158, `${t} °C  ·  ${e} W`, 22, { f, a, c: s });
  o += side(30, "l", "CPU", V.cl, V.ct, V.cp, pk) + side(994, "r", "GPU", V.gl, V.gt, V.gp, cy);
  [["Memoria", V.ram], ["VRAM", V.vram], ["Bajada", V.dn], ["Subida", V.up]].forEach(([n, v], i) => { const x = 110 + i * 201; grp(n); o += T(x, 540, n, 18, { f, a: "c", c: s, sh: "#0b0618" }) + T(x, 576, v, 32, { f, a: "c", w: 600, sh: "#0b0618" }); });
  o += disks([850, 518, 128, 64], (k, v) => T(914, 540, "Disco " + k, 18, { f, a: "c", c: s, sh: "#0b0618" }) + T(914, 576, v, 32, { f, a: "c", w: 600, sh: "#0b0618" }), "#e3c9f2");
  return o;
}

function carreras() {
  const f = BAHN, y = "#ffe500", gr = "#19e36b", re = "#ff2a2a", bl = "#3d7bff", ma = "#d04bff";
  const o1 = { f, w: 600, st: COND };
  let o = R(0, 0, 1024, 600, "#08090b");
  grp("Luces"); for (let i = 0; i < 15; i++) { const c = i < 5 ? gr : i < 10 ? re : bl; o += EL("ellipse", 72 + i * 60, 24, 40, 40, "#1c1f25", { sensor: D.cl, thresholds: [{ value: Math.max(1, i / 15 * 80), color: c }] }); }
  const tile = (x, yy, w, h, n, v, c, ink = "#000", z = 62) => R(x, yy, w, h, "#14171c", { r: 6 }) + (Array.isArray(c) ? EL("rect", x, yy, w, 32, gr, { radius: 6, sensor: c[0], thresholds: [{ value: 70, color: re }] }) + EL("rect", x, yy + 16, w, 16, gr, { sensor: c[0], thresholds: [{ value: 70, color: re }] }) : R(x, yy, w, 32, c, { r: 6 }) + R(x, yy + 16, w, 16, c)) + T(x + 14, yy + 24, n, 21, { ...o1, c: ink }) + T(x + w - 14, yy + h - 18, v, z, { ...o1, a: "r" });
  grp("CPU"); o += tile(24, 84, 300, 122, "Temp. CPU", V.ct + "°", [D.ct]) + tile(24, 218, 300, 122, "Frecuencia MHz", V.cc, "#c9ced6") + tile(24, 352, 300, 122, "Consumo CPU", V.cp + " W", "#c9ced6");
  grp("GPU"); o += tile(700, 84, 300, 122, "Temp. GPU", V.gt + "°", [D.gt]) + tile(700, 218, 300, 122, "VRAM GB", "{gpu0.vram.used:G,.1,nounit}", ma) + tile(700, 352, 300, 122, "Consumo GPU", V.gp + " W", "#c9ced6");
  grp("Centro"); o += R(340, 84, 344, 390, "#000", { s: y, sw: 4, r: 10 }) + T(512, 128, "CPU %", 27, { ...o1, c: y, a: "c" }) + T(512, 372, V.cl, 300, { f, w: 700, st: COND, a: "c", c: y }) + T(366, 448, "GPU", 27, { ...o1, c: "#c9ced6" }) + T(658, 452, V.gl + " %", 54, { ...o1, a: "r" });
  grp("Pie"); o += R(24, 490, 976, 86, "#14171c", { r: 6 });
  o += T(40, 520, "RAM", 21, { ...o1, c: y }) + T(324, 520, V.ram, 21, { ...o1, a: "r" }) + S(40, 534, 284, 26, 20, 3, D.ml, [[.6, gr], [.8, y], [1, re]], "#2a2f37");
  o += T(364, 520, "Bajada", 21, { ...o1, c: y }) + T(364, 562, V.dn, 38, o1) + T(546, 520, "Subida", 21, { ...o1, c: y }) + T(546, 562, V.up, 38, o1) + disks([716, 498, 140, 72], (k, v) => T(726, 520, "Libre " + k, 21, { ...o1, c: y }) + T(726, 562, v, 38, o1)) + (grp("Pie"), "") + T(984, 520, "Hora", 21, { ...o1, c: y, a: "r" }) + T(984, 562, V.hm, 38, { ...o1, a: "r" });
  return o;
}

function magma() {
  const f = BAHN, w = "#fff1dc", e = "#ff9a4a", o1 = { f, w: 600, st: COND, c: w }, o2 = { f, c: e };
  let o = "";
  grp("CPU"); o += T(36, 62, "CPU", 28, o2) + T(30, 252, V.ct + "°", 232, { ...o1, w: 700 }) + T(38, 300, `${V.cc} MHz`, 25, { f, c: w });
  grp("GPU"); o += T(478, 48, "GPU", 24, o2) + T(474, 142, V.gt + "°", 112, { ...o1, w: 700 }) + T(728, 108, V.gl + " %", 40, { ...o1, a: "r" }) + T(728, 142, V.gp + " W", 27, { f, c: w, a: "r" });
  grp("Reloj"); o += T(996, 104, V.hm, 84, { ...o1, a: "r" }) + T(996, 142, V.date, 21, { ...o2, a: "r" });
  grp("Memoria"); o += T(722, 290, "Memoria", 21, { ...o2, a: "r" }) + T(722, 346, V.ram, 56, { ...o1, a: "r" });
  grp("Red"); o += T(996, 290, "Red", 21, { ...o2, a: "r" }) + T(996, 338, "↓ " + V.dn, 42, { ...o1, a: "r" }) + T(996, 376, "↑ " + V.up, 26, { f, c: w, a: "r" });
  grp("Carga"); o += T(36, 432, "Carga CPU", 21, o2) + T(34, 510, V.cl + " %", 80, o1) + T(326, 510, V.cp + " W", 32, { ...o1, a: "r" }) + S(36, 536, 290, 24, 24, 3, D.cl, [[.4, "#ff5a1a"], [.75, "#ffa02e"], [1, "#fff0b0"]], "#ffffff14");
  grp("VRAM"); o += T(410, 500, "VRAM", 21, o2) + T(410, 562, V.vram, 58, o1);
  o += disks([780, 478, 226, 100], (k, v) => T(996, 500, "Disco " + k, 21, { ...o2, a: "r" }) + T(996, 562, v, 58, { ...o1, a: "r" }), e);
  return o;
}

function reactor() {
  const f = BAHN, c = "#5fe6ff", w = "#f2fdff", s = "#8fb0bd", am = "#ffb84d", cx = 300, cy = 300;
  let o = "";
  grp("CPU"); o += AV(cx, cy, 253, 0, 360, D.cl, c, 18, { segments: 60, gap: 7.9, background: "#FFFFFF12", gradient: zones([[.8, c], [1, am]]) });
  o += T(cx, 246, "CPU", 25, { f, a: "c", c }) + T(cx, 334, V.cl, 118, { f, a: "c", w: 700, c: w }) + T(cx, 376, `${V.ct} °C`, 32, { f, a: "c", w: 600, c: w }) + T(cx, 404, `${V.cp} W`, 22, { f, a: "c", c: w });
  const line = (y, n, v, p, t) => S(630, y - 7, 356, 14, 60, 1.5, p, [[.8, c], [1, am]], "#ffffff0a") + T(630, y - 22, n, 23, { f, c: w, w: 600 }) + T(988, y - 22, v, 31, { f, c: w, a: "r", w: 600 }) + T(988, y + 38, t, 18, { f, c: s, a: "r" });
  [["GPU", V.gl + " %", D.gl, `${V.gt} °C  ·  ${V.gp} W`], ["VRAM", V.vram, D.gv, "de {gpu0.vram.total:G,0}"], ["Memoria", V.ram, D.ml, "de {mem.total:G,0}"], ["Bajada", V.dn, D.dn, `subida ${V.up}`]].forEach(([n, v, p, t], i) => { grp(n); o += line(92 + i * 104, n, v, p, t); });
  o += disks([620, 460, 376, 92], (k, v, p) => line(508, "Disco " + k, v, p, `libres de {vol.${k.toLowerCase()}.total}`));
  grp("Reloj"); o += T(630, 582, `${V.hm}  ·  ${V.day}, ${V.date}`, 20, { f, c });
  return o;
}

function solar() {
  const f = "'Segoe UI Variable Display','Segoe UI'", w = "#fff", s = "#c9d6f5", ink = "#2c0800", sh = "#050818";
  let o = "";
  /* la carga de la CPU recorre el borde del Sol */
  grp("Sol · CPU"); o += A(-70, 300, 322, 42, 138, "#ffffff30", 5) + AV(-70, 300, 322, 138, -96, D.cl, "#fff3c0", 8);
  o += T(26, 214, "CPU", 28, { f, w: 700, c: ink }) + HOT(20, 322, V.ct + "°", 122, 92, D.ct, { f, w: 700, c: ink }) + T(26, 366, V.cl + " %", 38, { f, w: 700, c: ink }) + T(26, 400, V.cp + " W", 27, { f, w: 700, c: ink });
  const orb = (x, y, r, p, c) => C(x, y, r, "none", { s: "#ffffff30", sw: 2 }) + AV(x, y, r, 0, 360, p, c, 5);
  const lab = (x, y, a, n, v, t, c) => T(x, y, n, 20, { f, a, c, w: 600, sh }) + T(x, y + 40, v, 40, { f, a, w: 600, c: w, sh }) + T(x, y + 66, t, 19, { f, a, c: s, sh });
  const card = (name, box, views) => { grp(name); EL("rect", ...box, "#0000"); views.forEach((v, i) => { view(i + 1); o += v(); }); view(0); EL("pages", box[0], box[1] + box[3] - 7, box[2], 7, "#ffffff", { background: "#FFFFFF40" }); };
  const near = "#7cc4ff", pl = (y, n, v, t) => lab(430, y, "c", n, v, t, near);
  o += C(430, 168, 64, "none", { s: "#ffffff30", sw: 2 });
  card("Tierra · GPU", [340, 100, 180, 252], [
    () => AV(430, 168, 64, 0, 360, D.gl, near, 5) + pl(264, "GPU", V.gl + " %", `${V.gt} °C  ·  ${V.gp} W`),
    () => AV(430, 168, 64, 0, 360, D.gv, near, 5) + pl(264, "VRAM", V.vram, "de {gpu0.vram.total:G,0}"),
    () => AV(430, 168, 64, 0, 360, "gpu0.fan", near, 5) + pl(264, "Frecuencia", "{gpu0.clock.core:0}", "ventilador {gpu0.fan:0,nounit} %")]);
  grp("Júpiter · Memoria"); o += orb(712, 196, 104, D.ml, "#ffd2a0") + lab(834, 172, "l", "Memoria", V.ram, `${V.ml} % de {mem.total:G,0}`, "#ffd2a0");
  o += C(548, 452, 44, "none", { s: "#ffffff30", sw: 2 });
  card("Marte · Red", [440, 400, 216, 186], [
    () => AV(548, 452, 44, 0, 360, D.dn, "#ff9a78", 5) + lab(548, 522, "c", "Bajada", V.dn, "", "#ff9a78"),
    () => AV(548, 452, 44, 0, 360, D.up, "#ff9a78", 5) + lab(548, 522, "c", "Subida", V.up, "", "#ff9a78")]);
  card("Saturno · Discos", [724, 396, 244, 190], ["c", "d", "e", "f", "g", "h"].map(k => () => lab(846, 526, "c", "Disco " + k.toUpperCase(), `{vol.${k}.free} libres`, "", "#f5dfae")));
  grp("Reloj"); o += T(996, 62, V.hm, 54, { f, w: 300, a: "r" }) + T(996, 92, V.date, 20, { f, a: "r", c: s });
  return o;
}

function suizo() {
  const f = "Arial,Helvetica", k = "#111", r = "#e3000f";
  let o = R(0, 0, 1024, 600, "#fff") + R(0, 0, 616, 600, r);
  grp("CPU"); o += HOT(20, 470, V.ct, 492, 344, D.ct, { f, w: 700 }) + T(40, 66, "Procesador", 34, { f, w: 700 }) + T(576, 66, "°C", 34, { f, w: 700, a: "r" });
  o += R(40, 520, 536, 8, "#ffffff55") + B(40, 520, 536, 8, D.cl, "#fff", "#0000") + T(40, 566, `${V.cl} % de carga`, 26, { f, w: 700 }) + T(576, 566, `${V.cp} W`, 26, { f, w: 700, a: "r" });
  grp("Reloj"); o += T(652, 66, V.hm, 34, { f, w: 700, c: k }) + T(988, 66, V.day, 34, { f, w: 700, c: k, a: "r" });
  [["Gráfica", V.gt, "°C", D.gl], ["Memoria", V.ml, "%", D.ml], ["Bajada", "{net.main.down:0,nounit}", "{net.main.down:unit}", D.dn], ["Disco C", "{vol.c.free:0,nounit}", "{vol.c.free:unit}", "vol.c.usage"]].forEach(([n, v, u, p], i) => {
    const y = 104 + i * 124; grp(n); o += R(652, y, 336, 4, "#ddd") + B(652, y, 336, 4, p, k, "#0000") + T(652, y + 38, n, 24, { f, c: k, w: 700 }) + T(988, y + 38, u, 24, { f, c: k, a: "r" }) + T(988, y + 108, v, 84, { f, c: k, w: 700, a: "r" });
  });
  return o;
}

function metro() {
  const f = "'Franklin Gothic Medium','Segoe UI'", k = "#1a1d24", s = "#5b6270", bg = "#f3f5f7";
  const red = "#d8232a", bl = "#0067b1", gr = "#00963f", ye = "#f2a900";
  const ln = (d, c) => P(d, c, 15);
  const st = (x, y, big) => C(x, y, big ? 17 : 11, "#fff", { s: k, sw: big ? 5 : 4 });
  const end = (x, y, t, c) => R(x - 26, y - 22, 52, 44, c, { r: 6 }) + T(x, y + 9, t, 26, { f, a: "c" });
  const lb = (x, y, n, v, a) => T(x, y, v, 30, { f, c: k, a }) + T(x, y + 22, n, 17, { f, c: s, a });
  let o = R(0, 0, 1024, 600, bg);
  o += T(28, 50, "Red de sensores", 32, { f, c: k }) + T(996, 50, V.hm, 32, { f, c: k, a: "r" }) + T(880, 50, `${V.day}, ${V.date}`, 18, { f, c: s, a: "r" });
  o += ln("M60 160H420L560 300H960", red) + ln("M60 440H300L440 300", bl) + ln("M440 300H560L700 440H960", bl) + ln("M500 110V500L540 540H960", gr) + ln("M60 540H300L460 380V300", ye);
  o += ln("M440 300H470", bl);
  o += end(60, 160, "C", red) + end(60, 440, "G", bl) + end(500, 110, "M", gr) + end(60, 540, "R", ye);
  grp("CPU"); o += st(170, 160) + lb(170, 118, "Carga CPU", V.cl + " %", "c") + st(330, 160) + lb(330, 118, "Temperatura", V.ct + " °C", "c");
  o += st(690, 300) + lb(690, 258, "Frecuencia", V.cc + " MHz", "c") + st(880, 300) + lb(880, 258, "Consumo CPU", V.cp + " W", "c");
  grp("GPU"); o += st(180, 440) + lb(180, 398, "Carga GPU", V.gl + " %", "c") + st(396, 344) + lb(376, 304, "Temperatura", V.gt + " °C", "r");
  o += st(780, 440) + lb(780, 398, "VRAM", V.vram, "c") + st(920, 440) + lb(920, 398, "Consumo GPU", V.gp + " W", "c");
  grp("Memoria"); o += st(500, 190) + lb(524, 190, "RAM en uso", V.ram, "l");
  grp("Disco"); o += st(700, 540) + lb(700, 498, "Disco C libre", DF, "c") + st(880, 540) + lb(880, 498, "Temp. disco", V.dt + " °C", "c");
  grp("Red"); o += st(126, 540) + lb(126, 498, "Bajada", V.dn, "c") + st(346, 494) + T(345, 476, V.up, 30, { f, c: k, a: "r" }) + T(326, 498, "Subida", 17, { f, c: s, a: "r" });
  grp("Fijo"); o += R(430, 278, 156, 44, "#fff", { s: k, sw: 5, r: 22 }) + T(508, 309, "PC Central", 24, { f, c: k, a: "c" });
  return o;
}

function periodico() {
  const s = "'Sitka Banner',Georgia,serif", t = "'Sitka Text',Georgia,serif", k = "#1b1a18", g = "#5c5a55", bg = "#e7e6e1";
  const para = (x, y, lines, z = 17, lh = 24) => lines.map((l, i) => T(x, y + i * lh, l, z, { f: t, c: k })).join("");
  let o = R(0, 0, 1024, 600, bg);
  grp("Cabecera"); o += T(512, 78, "El Monitor", 78, { f: s, w: 700, c: k, a: "c" }) + T(28, 48, `${V.day},`, 17, { f: t, c: k }) + T(28, 70, `${V.date} de ${V.year}`, 17, { f: t, c: k }) + T(996, 48, "Edición de las", 17, { f: t, c: k, a: "r" }) + T(996, 72, V.hms, 20, { f: t, c: k, a: "r", w: 700 });
  o += L(28, 98, 996, 98, k, 3) + L(28, 104, 996, 104, k, 1);
  grp("CPU"); o += T(28, 166, `La CPU trabaja al ${V.cl} %`, 58, { f: s, w: 700, c: k }) + T(28, 202, `El {cpu.name:short} se mantiene en ${V.ct} grados con un gasto de ${V.cp} vatios`, 23, { f: s, i: 1, c: k });
  o += G("cl", 28, 224, 620, 146, { c: k, w: 2.5, fill: "#1b1a1822" }) + L(28, 370, 648, 370, k, 1.5) + T(28, 394, `Carga del procesador en el último minuto. Frecuencia: ${V.cc} MHz.`, 16, { f: t, c: g });
  grp("GPU"); o += L(668, 122, 668, 576, g) + T(688, 154, "La gráfica,", 34, { f: s, w: 700, c: k }) + T(688, 190, `a ${V.gt} °C`, 34, { f: s, w: 700, c: k });
  o += para(688, 224, [`La {gpu0.name:short} rinde al ${V.gl} %,`, `consume ${V.gp} W y ocupa`, `${V.vram} de memoria.`]) + G("gl", 688, 296, 308, 74, { fill: k }) + L(688, 370, 996, 370, k, 1.5);
  o += L(28, 412, 648, 412, k, 1.5);
  grp("Memoria"); o += T(28, 448, "Memoria", 27, { f: s, w: 700, c: k }) + T(28, 508, V.ram, 50, { f: s, w: 700, c: k }) + para(28, 540, [`en uso de los {mem.total:G,0}`, `instalados (${V.ml} %)`]);
  grp("Red"); o += L(236, 430, 236, 576, g) + T(254, 448, "Tráfico", 27, { f: s, w: 700, c: k }) + T(254, 508, "{net.main.down:nounit}", 50, { f: s, w: 700, c: k }) + para(254, 540, ["{net.main.down:unit} de bajada,", `${V.up} de subida`]);
  grp("Disco"); o += L(442, 430, 442, 576, g) + T(460, 448, "El disco", 27, { f: s, w: 700, c: k }) + T(460, 508, DF, 50, { f: s, w: 700, c: k }) + para(460, 540, ["libres en C. Salud del", "disco: {disk0.health:0,nounit} %"]);
  grp("Tiempo"); o += R(688, 392, 308, 184, "none", { s: k, sw: 2 }) + T(842, 424, "El tiempo dentro de la caja", 21, { f: s, w: 700, c: k, a: "c" }) + L(704, 438, 980, 438, k);
  [["CPU", V.ct], ["GPU", V.gt], ["Disco", V.dt]].forEach(([n, v], i) => { const x = 742 + i * 100; o += T(x, 506, v + "°", 48, { f: s, w: 700, c: k, a: "c" }) + T(x, 540, n, 18, { f: t, c: k, a: "c" }); });
  return o;
}

function montana() {
  const f = "'Segoe UI Variable Display','Segoe UI'";
  let o = `<defs><linearGradient id="m1" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#23577a"/><stop offset=".26" stop-color="#6f9fab"/><stop offset=".42" stop-color="#e9c3a0"/><stop offset=".55" stop-color="#ffd9ae"/></linearGradient></defs>`;
  o += R(0, 0, 1024, 600, "url(#m1)") + C(742, 262, 54, "#fff1d6");
  o += P("M0 330L90 268L150 300L262 196L340 262L420 224L520 312L640 244L742 306L850 216L930 280L1024 240V600H0Z", "none", 0, "#5e8b9b");
  /* la GPU dibuja la sierra del medio y la CPU la de delante */
  grp("Montañas"); o += R(0, 420, 1024, 180, "#2f6076") + G("gl", 0, 270, 1024, 152, { fill: "#2f6076", hi: 110 }) + R(0, 480, 1024, 120, "#12303f") + G("cl", 0, 350, 1024, 132, { fill: "#12303f", hi: 90 });
  grp("Reloj"); o += T(44, 142, V.hm, 124, { f, w: 300 }) + T(50, 184, `${V.day}, ${V.date}`, 25, { f });
  grp("CPU y GPU"); o += T(980, 74, `CPU  ${V.ct}°`, 34, { f, w: 600, a: "r" }) + T(980, 104, `${V.cl} % · ${V.cp} W`, 19, { f, a: "r" }) + T(980, 156, `GPU  ${V.gt}°`, 34, { f, w: 600, a: "r" }) + T(980, 186, `${V.gl} % · ${V.gp} W`, 19, { f, a: "r" });
  [["Memoria", V.ram, D.ml], ["VRAM", V.vram, D.gv], ["Bajada", V.dn, D.dn], ["Disco C", DF, "vol.c.usage"]].forEach(([n, v, p], i) => { const x = 44 + i * 242; grp(n); o += T(x, 518, n, 18, { f, c: "#b9d3da" }) + T(x, 550, v, 29, { f, w: 600 }) + B(x, 564, 206, 5, p, "#f6c9a0", "#FFFFFF2E", { radius: 2.5 }); });
  return o;
}

function hifi() {
  const f = "'Franklin Gothic Medium','Segoe UI'", k = "#2a1c0c", am = "#ffb43a", vf = "Consolas,monospace";
  let o = `<defs><linearGradient id="h1" x1="0" y1="0" x2="1" y2="0"><stop offset="0" stop-color="#4a2814"/><stop offset=".5" stop-color="#7a4522"/><stop offset="1" stop-color="#4a2814"/></linearGradient><linearGradient id="h2" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#d2d3d2"/><stop offset=".5" stop-color="#b3b5b5"/><stop offset="1" stop-color="#989b9c"/></linearGradient><radialGradient id="h3" cx=".5" cy="1" r="1"><stop offset="0" stop-color="#fff0be"/><stop offset="1" stop-color="#f0c878"/></radialGradient></defs>`;
  o += R(0, 0, 1024, 600, "url(#h2)") + R(0, 0, 36, 600, "url(#h1)") + R(988, 0, 36, 600, "url(#h1)");
  const vu = (x, n, v, a, b, c) => {
    const cx = x + 220, cy = 346, r = 204; let q = R(x, 32, 440, 330, "#17150f", { r: 10 }) + R(x + 12, 44, 416, 306, "url(#h3)", { r: 5 });
    q += A(cx, cy, r, -48, 29, k, 4, "butt") + A(cx, cy, r, 29, 48, "#c21f16", 10, "butt");
    for (let i = 0; i <= 10; i++) { const d = -48 + i * 9.6, [p, t] = pol(cx, cy, r, d), [u, w] = pol(cx, cy, r + (i % 2 ? 9 : 17), d); q += L(p, t, u, w, i >= 8 ? "#c21f16" : k, i % 2 ? 2 : 3); if (i % 2 === 0) { const [m, z] = pol(cx, cy, r + 36, d); q += T(m, z + 6, i * 10, 20, { f, a: "c", c: i >= 8 ? "#c21f16" : k }); } }
    grp(n);
    q += T(cx, 226, n, 30, { f, a: "c", c: k }) + T(cx, 250, "% de carga", 17, { f, a: "c", c: k });
    q += NE(cx, cy, r + 4, -48, 96, v, "#1a120a", 10) + EL("rect", x + 12, 298, 416, 52, "#17150f") + EL("ellipse", cx - 26, 290, 52, 52, "#2b2721");
    q += T(x + 34, 334, a, 25, { f, c: "#ffe2a4" }) + T(x + 406, 334, b, 25, { f, a: "r", c: "#ffe2a4" }); return q;
  };
  o += vu(56, "CPU", D.cl, V.ct + " °C", V.cp + " W") + vu(528, "GPU", D.gl, V.gt + " °C", V.gp + " W");
  o += R(56, 384, 912, 184, "#0f0b06", { r: 10, s: "#6d6f70", sw: 2 });
  grp("Reloj"); o += T(84, 474, V.hm, 84, { f: vf, c: am, w: 700 }) + T(86, 516, V.day, 24, { f: vf, c: "#c98a26" }) + T(86, 544, V.date, 24, { f: vf, c: "#c98a26" });
  [["RAM", D.ml, V.ram], ["VRAM", D.gv, V.vram], ["RED ↓", D.dn, V.dn], ["RED ↑", D.up, V.up], ["C:", "vol.c.usage", DF]].forEach(([n, p, v], i) => { const y = 402 + i * 32; grp(n); o += T(384, y + 17, n, 21, { f: vf, c: am }) + S(470, y, 330, 20, 30, 3, p, [[.8, am], [1, "#ff5a36"]], "#33230c") + T(944, y + 17, v, 21, { f: vf, c: am, a: "r" }); });
  return o;
}

function celeste() {
  const f = "'Palatino Linotype',Georgia,serif", go = "#e6c079", w = "#f4eede", bg = "#0a1330", d = "#33406a";
  let o = "";
  const cx = 512, cy = 300;
  o += C(cx, cy, 284, "#060c2499", { s: go, sw: 1.5 }) + C(cx, cy, 276, "none", { s: go, sw: 1 });
  for (let a = 0; a < 360; a += 5) { const [x, y] = pol(cx, cy, 276, a), [u, v] = pol(cx, cy, a % 30 ? 270 : 260, a); o += L(x, y, u, v, go, a % 30 ? 1 : 2); }
  grp("Órbitas"); [[236, D.cl, "#ffb26b", "marte"], [200, D.gl, "#8fd3ff", "tierra"], [164, D.ml, "#c9a8ff", "neptuno"], [128, "vol.c.usage", "#9fe0b0", "saturno"]].forEach(([r, v, c, p]) => { o += C(cx, cy, r, "none", { s: d, sw: 1.5 }) + AV(cx, cy, r, 0, 360, v, c, 3) + NI(cx, cy, r + 20, 0, 360, v, p + ".png"); });
  grp("Reloj"); o += T(cx, 314, V.hm, 66, { f, a: "c", c: w }) + T(cx, 346, V.date, 20, { f, a: "c", c: go });
  const cons = (x, y, a, n, c, v, sub) => { const e = a === "r"; grp(n); return C(x + (e ? -8 : 8), y - 8, 8, c) + T(e ? x - 26 : x + 26, y, n, 23, { f, c, a }) + T(x, y + 54, v, 54, { f, c: w, a }) + sub.map((s, i) => T(x, y + 84 + i * 25, s, 19, { f, c: "#c4cbe2", a })).join(""); };
  o += cons(28, 54, "l", "Procesador", "#ffb26b", V.cl + " %", [`${V.ct} °C`, `${V.cp} W`, `${V.cc} MHz`]);
  o += cons(996, 54, "r", "Gráfica", "#8fd3ff", V.gl + " %", [`${V.gt} °C`, `${V.gp} W`, `${V.vram} VRAM`]);
  o += cons(28, 446, "l", "Memoria", "#c9a8ff", V.ram, [`de {mem.total:G,0}`, `↓ ${V.dn}`]);
  o += cons(996, 446, "r", "Disco C", "#9fe0b0", DF, ["libres", `↑ ${V.up}`]);
  return o;
}

const LIST = [
  ["terminal", "Terminal", terminal], ["plano-tecnico", "Plano técnico", plano], ["agujero-negro", "Agujero negro", agujero, "agujero"], ["neon-84", "Neón 84", neon],
  ["puente-de-mando", "Puente de mando", puente, "puente"], ["ciudad-de-hilos", "Ciudad de hilos", ciudad, "ciudad"], ["carreras", "Carreras", carreras], ["magma", "Magma", magma, "magma"],
  ["reactor", "Reactor", reactor, "reactor"], ["sistema-solar", "Sistema solar", solar, "solar"], ["suizo", "Suizo", suizo], ["metro", "Metro", metro],
  ["periodico", "Periódico", periodico], ["montana", "Montaña", montana], ["alta-fidelidad", "Alta fidelidad", hifi], ["carta-celeste", "Carta celeste", celeste, "carta"],
];
for (const [slug, name, fn, photo] of LIST) {
  els = []; group = ""; vw = 0;
  const svg = fn(), dir = path.join(OUT, slug);
  if (/undefined|NaN|\{cpu/.test(svg) || /undefined|NaN/.test(JSON.stringify(els))) throw new Error(slug + ": valor sin resolver");
  fs.mkdirSync(dir, { recursive: true });
  const bg = photo ? `<image href="../${photo}.jpg" width="1024" height="600"/>` : "";
  fs.writeFileSync(path.join(dir, "fondo.html"), `<!DOCTYPE html><meta charset="utf-8"><style>body{margin:0;background:#000}svg{display:block}</style><svg width="1024" height="600" viewBox="0 0 1024 600">${bg}${svg}</svg>`);
  const theme = { name, author: "Monix", width: 1024, height: 600, background: "#000000", background_image: photo ? "fondo.jpg" : "fondo.png", elements: els };
  fs.writeFileSync(path.join(dir, "theme.json"), JSON.stringify(theme, null, 1).replace(/\n {4}(?=")/g, " ").replace(/\n {3}\}/g, " }"));
  console.log(slug, els.length);
}
