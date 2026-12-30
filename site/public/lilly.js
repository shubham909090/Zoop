// Lilly, on top of the page. Her shape and her poses come from lilly.wasm, written in Blood (see
// ../lilly). This file decides when she does what, and draws her fur. The page works without her.
// Scrolling never moves her and never cuts her short: she leaves by herself or with the thing she is on.

const clamp = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x))
const soft = (a, b, x) => { const t = clamp((x - a) / (b - a)); return t * t * (3 - 2 * t) }
const small = Math.min(screen.width, screen.height) < 700

// ---- shaders ----
const GLSL = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform mat4 uView; uniform vec3 uEye, uSun, uSunCol, uSky, uEarth; uniform highp sampler2D uBones;
`
// Fur: the same skin again and again, each time a little further out; every hair is there until it ends.
// `vR` is the place on her before she moved, so her colours are painted there and stay sharp.
const FUR = GLSL + `
layout(location=0) in vec4 aAt; layout(location=1) in vec4 aN; layout(location=2) in vec4 aBone; layout(location=3) in vec4 aPart;
out vec3 vP; out vec3 vN; out vec3 vR;
vec3 spin(vec4 q, vec3 v) { return v + 2. * cross(q.xyz, cross(q.xyz, v) + q.w * v); }
vec3 bend(vec3 r, vec3 n, vec3 d, out vec3 m, out vec3 e, out float size) {
  vec3 p = vec3(0.); m = p; e = p; size = 0.; vec4 part = aPart / dot(aPart, vec4(1.));
  for (int i = 0; i < 4; i++) {
    if (part[i] <= 0.) continue;
    int b = int(aBone[i]) * 2; vec4 q = texelFetch(uBones, ivec2(b, 0), 0), t = texelFetch(uBones, ivec2(b + 1, 0), 0);
    p += part[i] * (spin(q, r * t.w) + t.xyz); m += part[i] * spin(q, n); e += part[i] * spin(q, d); size += part[i] * t.w;
  }
  return p;
}

uniform vec4 uFur; // how many skins, the first one of this call, hairs in a metre
out float vH; out float vLong; flat out float vHair;
float furry(vec3 p) {
  float x = abs(p.x);
  if (p.z > .2 && p.y < .165) return 0.;
  float l = mix(.008, .031, smoothstep(.055, .15, p.y)) + .014 * smoothstep(-.08, -.15, p.z) * smoothstep(.03, .1, p.y);
  vec3 d = p - vec3(0., .236, .155); l += .03 * exp(-dot(d, d) / .0085);
  l = mix(l, .054, smoothstep(-.225, -.3, p.z)); l *= 1. - .35 * smoothstep(-.47, -.54, p.z);
  float head = mix(.02, .0034, smoothstep(.236, .264, p.z)) + .034 * smoothstep(.042, .075, x) * smoothstep(.352, .3, p.y);
  head = mix(head, .006, smoothstep(.058, .066, x) * smoothstep(.37, .38, p.y));
  l = mix(l, head, smoothstep(.17, .205, p.z) * smoothstep(.272, .3, p.y));
  if (p.z > .25 && p.y > .28) { l *= smoothstep(.0135, .021, length((vec2(x, p.y) - vec2(.0325, .336)) * vec2(1., 1.5))); if (p.z > .272) l *= smoothstep(.007, .013, length(vec2(x, p.y - .3262))); }
  return l * smoothstep(.003, .009, p.y);
}
void main() {
  vH = (uFur.y + float(gl_InstanceID)) / uFur.x; vR = aAt.xyz * 2.; vHair = aAt.w;
  vec3 n = normalize(aN.xyz), m, comb; float size, l = aAt.w > .5 ? 0. : furry(vR);
  vec3 p = bend(vR, n, vR.z > .17 && vR.y > .27 ? vec3(sign(vR.x) * .5, -.1, -.75) : vec3(0., -.1, -.8), m, comb, size);
  m = normalize(m); vLong = l;
  // Long hair bends the way it is combed and hangs down.
  p += size * l * (m * vH * mix(1., .8, vH) + (comb * .42 + vec3(0., -.62 * smoothstep(.006, .03, l), 0.)) * vH * vH);
  vP = p; vN = normalize(m + vec3(0., .12, 0.) * vH); gl_Position = uView * vec4(p, 1.);
}`
const FUR_F = GLSL + `
in vec3 vP; in vec3 vN; in vec3 vR; in float vH; in float vLong; flat in float vHair; out vec4 o;
uniform highp sampler3D uCloud; uniform vec4 uFur; uniform vec2 uGaze;
float cloud(vec3 p) { vec3 i = floor(p), f = p - i; return texture(uCloud, (i + f * f * (3. - 2. * f) + .5) / 32.).r; }
float h3(vec3 p) { p = fract(p * vec3(.1031, .103, .0973)); p += dot(p, p.yxz + 33.33); return fract((p.x + p.y) * p.z); }
float in_(float a, float w) { return smoothstep(w, -w, a); }
vec4 look(int i) { return texelFetch(uBones, ivec2(48 + i, 0), 0); }
vec3 film(vec3 c) {
  c = max(c, 0.); float m = max(c.r, max(c.g, c.b));
  float k = m > .7 ? (.7 + .3 * (1. - exp((.7 - m) / .3))) / m : 1.;
  return pow(mix(c * k, vec3(1.), clamp((m - 1.2) * .22, 0., .55)), vec3(1. / 2.2));
}
vec3 lin(vec3 c) { return pow(c, vec3(2.2)); }
// Wet things: her eyes.
vec3 light(vec3 base, vec3 n) {
  vec3 v = normalize(uEye - vP), h = normalize(v + uSun), r = reflect(-v, n);
  vec3 c = base * (mix(uEarth, uSky, n.y * .5 + .5) + uSunCol * max(dot(n, uSun), 0.)) + uSunCol * pow(max(dot(n, h), 0.), 240.) * 1.1;
  vec3 seen = mix(uEarth, uSky * 1.25, smoothstep(-.3, .6, r.y)) + (uSunCol * .5 + .12) * smoothstep(.1, -.1, abs(r.x + .35) - .28) * smoothstep(.1, -.1, abs(r.y - .55) - .22);
  return c + seen * (.041 + .46 * pow(1. - max(dot(n, v), 0.), 5.));
}
// Painted from a photo of her: a blue-grey Persian with cream in her coat, a cream patch between
// the eyes, a cream chin and cream toes, amber eyes that are never impressed, a silver heart.
const vec3 SLATE = vec3(.42, .42, .445), SILVER = vec3(.69, .675, .67), CREAM = vec3(.80, .685, .565), AMBER = vec3(.63, .40, .13), NOSE = vec3(.53, .36, .37);
vec3 lilly(vec3 r, inout float rough, inout float glow) {
  float x = abs(r.x), w = fwidth(r.x) + fwidth(r.y) + .0003, lock = cloud(r * vec3(60., 26., 34.));
  bool head = r.y > .27 && r.z > .17;
  // Grey, lighter on the chest and the flanks, with cream shining through in places.
  float pale = .25 + .45 * lock + .3 * smoothstep(.02, .2, r.z) * smoothstep(.31, .2, r.y) + .2 * smoothstep(-.02, -.16, r.z);
  float warm = smoothstep(.58, .88, cloud(r * vec3(15., 12., 11.) + 7.3)) * .24 + .16 * smoothstep(.16, .05, r.y);
  vec3 c = mix(mix(SLATE, SILVER, pale), CREAM * .93, warm);
  rough = .92;
  if (head) {
    float fuzz = cloud(r * 95.) - .5;
    c = mix(SLATE, SILVER, .1 + .35 * lock + .35 * smoothstep(.05, .085, x));
    // The mask is darker; then the patch on her forehead, brushed through with grey, her lip, her chin.
    c *= 1. - .26 * exp(-1500. * dot(vec2(x - .036, r.y - .338), vec2(x - .036, r.y - .338)));
    float brush = .6 * cloud(vec3(r.x * 330., r.y * 130., 3.)) + .4 * cloud(vec3(r.x * 120., r.y * 90., 9.)) - .5, spot = length(vec2((r.x + .001 + .15 * (r.y - .36)) / .0165, (r.y - .3605) / .0215));
    c = mix(c, CREAM, clamp((1.1 - spot) * 1.2 + brush * 1.7, 0., 1.) * smoothstep(1.5, .6, spot) * .62 * step(.2, r.z));
    c = mix(c, CREAM * 1.1, .62 * in_(length(vec2((r.x - .013) / .013, (r.y - .311) / .0095)) - 1. + fuzz * .7, .6) * step(.25, r.z));
    c = mix(c, CREAM, .62 * smoothstep(.3, .29, r.y + fuzz * .008) * smoothstep(.024, .01, x) * step(.24, r.z));
  }
  if (r.y < .05 && r.z < .2) c = mix(c, CREAM * .9, .85 * smoothstep(.046, .026, r.y + .012 * (lock - .5)));
  if (r.y < .0045 && r.z < .2) c = NOSE * 1.25;
  if (r.y < .165 && r.z > .2) { rough = .12; return r.y > .139 ? vec3(.78, .74, .12) : vec3(.86, .87, .9); }
  if (head && r.z > .2) {
    // Inside her ears.
    vec2 ear = vec2(x - .0655, r.y - .3795), up = vec2(.678, .735); float along = dot(ear, up);
    c = mix(c, vec3(.56, .46, .455), .85 * in_(length(ear - up * clamp(along, 0., .034)) - mix(.0135, .003, clamp(along / .034, 0., 1.)), .003) * smoothstep(-.012, -.002, along) * step(.224, r.z));
    float nose = max(length(vec2(r.x / (.0052 + .28 * max(0., r.y - .3235)), (r.y - .3265) / .0052)) - 1., -(r.z - .274) * 100.);
    c = mix(c, vec3(.2, .16, .17), in_(nose - .28, .12) * .7); c = mix(c, NOSE, in_(nose, .12)); if (nose < 0.) rough = .38;
    // The mouth goes down at the ends.
    if (r.z > .262) c *= 1. - .62 * in_(min(x + step(.3225, r.y) + step(r.y, .3125), abs(r.y - .3125 + .5 * x - 6. * x * x) + step(.0165, x)) - .0008, w * .6);
    vec2 e = vec2(x - .0325, r.y - .336); float open = look(2).a, R = .0152;
    float round_ = R * sqrt(max(0., 1. - e.x * e.x / (R * R))), top = min(round_ * .8, -.0095 + open * (.0142 + .16 * e.x)), low = round_ * .55;
    float front = step(.244, r.z) * step(abs(e.x), R), edge = max(e.y - top, -e.y - low);
    c = mix(c, SLATE * mix(1.02, .62, smoothstep(.1, .6, open)), in_(length(e * vec2(1., 1.35)) - R * 1.03, .002) * step(.244, r.z));
    c = mix(c, vec3(.018, .014, .014), in_(edge - .0016, w * .5) * front);
    vec2 g = e - vec2(uGaze.x * sign(r.x), uGaze.y * .6 - .1) * .005; float d = length(g);
    vec3 i = mix(AMBER * 1.15, AMBER * vec3(.4, .33, .3), smoothstep(.005, .014, d)) * (.72 + .55 * cloud(vec3(atan(g.y, g.x) * 7., d * 240., 1.)));
    i = mix(i, vec3(.004), in_(length(g / vec2(.0052, .0072)) - 1., .1));
    i *= mix(1., .45, smoothstep(.005, 0., top - e.y));
    i += 1.6 * in_(length(g * vec2(sign(r.x), 1.) - vec2(-.0038, .0012)) - .0015, w * .6);
    float eye = in_(edge, w * .5) * front;
    c = mix(c, i, eye); if (eye > .5) { rough = .06; glow = 1.; }
  }
  return c;
}
void main() {
  vec3 n = normalize(vN), v = normalize(uEye - vP); float rough = .9, glow = 0., a = 1.;
  // Hairs stand in locks; a lock ends together, each hair a little earlier or later.
  vec3 q = vR * uFur.z; float s = h3(floor(q)), root = length(fract(q) - .5), lock = cloud(vR * vec3(125., 95., 125.));
  if (vH > 0.) {
    if (vLong < .0006) discard;
    a = clamp(((.4 + .6 * s) * (.52 + .72 * lock) - vH) * 7., 0., 1.) * smoothstep(1., .4, root + vH * .4);
    if (a < .28) discard;
  }
  vec3 c = lin(vHair > .5 ? vec3(.95) : lilly(vR, rough, glow));
  if (rough < .2 && glow < .5) {
    // Silver shows the room: bright above, dark where the room ends, warm wood below.
    vec3 m = reflect(-v, n); float up = m.y + .25 * m.x;
    c *= mix(vec3(.30, .26, .23), vec3(1.5), smoothstep(-.05, .55, up)) * (1. - .7 * exp(-18. * (up - .02) * (up - .02))) + .25 * smoothstep(-.4, -.9, up);
    vec3 all = uSky + uSunCol * .35; all = mix(all, vec3(dot(all, vec3(.3, .6, .1))), .75);
    o = vec4(film(c * all + uSunCol * pow(max(dot(m, uSun), 0.), 40.) * 1.5), 1.); return;
  }
  if (glow > .5) { o = vec4(film(mix(light(c, n), c, .5)), 1.); return; }
  // Deep between the hairs it is dark. Long fur is darker at the root than short fur.
  if (vHair < .5) c *= mix(mix(1., .34, smoothstep(.003, .02, vLong)), 1.12, smoothstep(0., .75, vH)) * (.86 + .28 * s) * mix(.82 + .3 * lock, .5 + .95 * cloud(vR * vec3(105., 30., 80.)), smoothstep(.012, .03, vLong));
  float nl = dot(n, uSun), wrap = max(0., nl * .72 + .28);
  vec3 l = c * (mix(uEarth, uSky, n.y * .5 + .5) * 1.05 + uSunCol * wrap);
  // The light gets caught in the edge of the fur.
  l += c * (uSunCol * .55 + uSky * .4) * pow(1. - max(dot(n, v), 0.), 2.2) * vH;
  // She stays grey in the reddest evening.
  vec3 plain = c * dot(l, vec3(.3, .6, .1)) / max(dot(c, vec3(.3, .6, .1)), .001);
  o = vec4(film(mix(l, plain, .5)), a);
  o.rgb *= a;
}`

const WALKS = .62, STRIDE = .34, FALLS = 9.8, SETTLE = .42 // as in ../lilly/pose.blood
const HOLE = 1, ROW = 2, SWITCH = 3, RUN = 4, NAP = 5, HUNT = 6
// Cat metres of her canvas: left, bottom, width, height, seen from where she stands.
const ROOM = { [HOLE]: [-.166, -.158, .332, .332], [ROW]: [-.42, -.3, .84, .8], [SWITCH]: [-.45, -.12, .95, .72], [RUN]: [-.6, -.1, 1.2, .85], [NAP]: [-.45, -.45, .95, .85], [HUNT]: [-.62, -.12, 1.24, .92] }

/** `stage`: what the marble run lets her use: `at(x, y, z)`, `poke(link, mark)`, `lit()`, `calm`. */
export async function lilly(stage) {
  const { instance: { exports: run } } = await WebAssembly.instantiateStreaming(fetch('lilly.wasm'), {})
  run.__wasm_call_ctors?.()
  const room = (n) => { const at = run.blood_alloc(n * 4, 16) >>> 0; let v; return { n, at, get all() { return v?.buffer === run.memory.buffer ? v : (v = new Float32Array(run.memory.buffer, at, n)) } } }
  const inp = room(20), figs = room(256), ends = room(12), bell = room(8)
  for (const r of [inp, figs, ends, bell]) r.all.fill(0)

  const canvas = document.createElement('canvas')
  const gl = canvas.getContext('webgl2', { alpha: true, antialias: true, premultipliedAlpha: true, failIfMajorPerformanceCaveat: !stage.anyway })
  if (!gl) return
  const el = (tag, name) => { const e = document.createElement(tag); e.className = name; e.setAttribute('aria-hidden', 'true'); document.body.append(e); return e }
  const hole = el('i', 'burrow'), shade = el('i', 'lilly-shade'), says = el('p', 'lilly-says'), marble = el('i', 'marble')
  canvas.className = 'lilly'; canvas.setAttribute('aria-hidden', 'true'); document.body.append(canvas)

  // ---- drawing ----
  const p = gl.createProgram()
  for (const [kind, source] of [[gl.VERTEX_SHADER, FUR], [gl.FRAGMENT_SHADER, FUR_F]]) {
    const s = gl.createShader(kind); gl.shaderSource(s, source); gl.compileShader(s); gl.attachShader(p, s)
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS)) throw Error(gl.getShaderInfoLog(s))
  }
  gl.linkProgram(p); gl.useProgram(p)
  const at = {}, u = (name) => at[name] ??= gl.getUniformLocation(p, name)
  gl.activeTexture(gl.TEXTURE0); gl.bindTexture(gl.TEXTURE_2D, gl.createTexture()); gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA32F, 64, 1)
  for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_2D, k, gl.NEAREST)
  {
    // A cube of 32 x 32 x 32 random numbers that repeats.
    const dice = new Uint8Array(32 ** 3); let seed = 7
    for (let n = 0; n < dice.length; n++) { seed = Math.imul(seed ^ seed >>> 15, 0x2c1b3c6d) + 0x6d2b79f5 | 0; dice[n] = (seed ^ seed >>> 13) >>> 8 }
    gl.activeTexture(gl.TEXTURE1); gl.bindTexture(gl.TEXTURE_3D, gl.createTexture())
    gl.texStorage3D(gl.TEXTURE_3D, 1, gl.R8, 32, 32, 32); gl.texSubImage3D(gl.TEXTURE_3D, 0, 0, 0, 0, 32, 32, 32, gl.RED, gl.UNSIGNED_BYTE, dice)
    for (const k of [gl.TEXTURE_MIN_FILTER, gl.TEXTURE_MAG_FILTER]) gl.texParameteri(gl.TEXTURE_3D, k, gl.LINEAR)
  }
  gl.uniform1i(u('uBones'), 0); gl.uniform1i(u('uCloud'), 1)
  gl.uniform3f(u('uSun'), -.46, .63, .62); gl.uniform3f(u('uSunCol'), 1.25, 1.1, .92)
  gl.enable(gl.DEPTH_TEST); gl.enable(gl.BLEND); gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA); gl.clearColor(0, 0, 0, 0)

  const meshes = []
  const carver = new Worker('carve.js')
  carver.onmessage = ({ data: { level, corners, order, error } }) => {
    if (error) return
    const vao = gl.createVertexArray(); gl.bindVertexArray(vao)
    const put = (kind, data) => { gl.bindBuffer(kind, gl.createBuffer()); gl.bufferData(kind, data, gl.STATIC_DRAW) }
    put(gl.ARRAY_BUFFER, corners); put(gl.ELEMENT_ARRAY_BUFFER, order)
    for (const [k, kind, even, from] of [[0, gl.SHORT, true, 0], [1, gl.BYTE, true, 8], [2, gl.UNSIGNED_BYTE, false, 12], [3, gl.UNSIGNED_BYTE, true, 16]]) { gl.enableVertexAttribArray(k); gl.vertexAttribPointer(k, 4, kind, even, 20, from) }
    meshes[level] = { vao, count: order.byteLength / 2 }
    if (!level) carver.terminate()
    still = false; wake()
  }

  // ---- the visitor's hand ----
  const hand = { x: innerWidth / 2, y: innerHeight / 2, moved: -1e9, mouse: false }
  addEventListener('pointermove', (e) => { hand.x = e.clientX; hand.y = e.clientY; hand.moved = performance.now(); hand.mouse = e.pointerType === 'mouse'; wake() }, { passive: true })
  addEventListener('pointerdown', (e) => {
    hand.x = e.clientX; hand.y = e.clientY; hand.moved = performance.now()
    // Stroke her and she closes her eyes.
    if (act && !e.target.closest?.('a, button') && Math.hypot(hand.x - head[0], hand.y - head[1]) < size * .13) pet = 2.6
    wake()
  }, { passive: true })

  // ---- where she can be ----
  const q = (s) => document.querySelector(s)
  const word = q('.word'), rows = q('.box.rows'), board = q('.box.switches'), coil = q('.box.coil'), pcs = q('.box.pcs'), title = q('.close h2')
  const places = [[HOLE, word], [ROW, rows], [SWITCH, board], [RUN, coil], [NAP, pcs], [HUNT, title]]
  let act = 0, k = 0, size = 300, pet = 0, soothed = [0, 0], time = 3, anchor = [0, 0], head = [0, 0], look = null, here = 0, since = 0, still = false, away = false, m = {}
  const page = (r) => ({ x: r.left, y: r.top + scrollY, w: r.width, h: r.height })

  /** The place in the middle of the window, if there is one. */
  function now() {
    let best = 0, near = innerHeight * .46
    for (const [what, e] of places) {
      const r = e.getBoundingClientRect(), far = Math.abs((r.top + r.bottom) / 2 - innerHeight * .5)
      if (r.height && far < near && r.top < innerHeight * .92 && r.bottom > innerHeight * .1) { best = what; near = far }
    }
    return best
  }
  const WIDTH = () => document.documentElement.clientWidth
  /** The last of the three computers, as machine.blood puts it: Dad's. */
  const last = (r) => { const thin = matchMedia('(max-width: 860px)').matches, w = r.w * (thin ? .57 : .29); return { x: thin ? r.x : r.x + r.w - w, y: r.y + r.h - w * .98, w } }
  function begin(what) {
    act = what; k = 0; look = null; pet = 0; soothed = [0, 0]; still = false; m = { a: 0, v: 0, bye: 0 }; bell.all.fill(0)
    const r = page(places.find((x) => x[0] === what)[1].getBoundingClientRect())
    if (act === HOLE) { m.x = r.w / 5.08; size = m.x * .4 * 2 / ROOM[HOLE][2]; m.one = 0; m.up = 1 }
    if (act === ROW) { size = clamp(r.h / 3 * .76 / .22, 190, 430); m.hits = 0 }
    if (act === SWITCH) { size = clamp(r.h * .42 / .43, 170, 330); m.taps = 0; m.far = null }
    if (act === RUN) { size = small ? 210 : 330; m.x = -.7; m.jump = 0 }
    if (act === NAP) size = clamp(last(r).w * .8, 110, 330)
    if (act === HUNT) { size = small ? 230 : 320; m.x = null; m.b = -1; m.dir = -1; m.turn = 1; m.by = 0; m.from = -1; m.low = 0; m.walk = 0; m.sat = 0; m.step = 0; m.hit = -1; m.rest = 0; m.idle = 0; m.sleep = 0 }
    const [, , w, h] = ROOM[act], dpr = Math.min(devicePixelRatio, 3)
    canvas.width = Math.round(w * size * dpr); canvas.height = Math.round(h * size * dpr)
    canvas.style.width = canvas.width / dpr + 'px'; canvas.style.height = canvas.height / dpr + 'px'
    canvas.style.zIndex = act === HOLE || act === ROW || act === NAP ? 4 : 6
    canvas.style.position = act === RUN ? 'fixed' : '' // she runs along the edge of the window
    canvas.style.clipPath = act === HOLE ? 'circle(50%)' : ''
  }
  function end() {
    act = 0; canvas.style.display = 'none'; shade.style.opacity = 0; marble.style.display = 'none'; says.classList.remove('on')
    hole.classList.remove('open'); stage.poke(0, 0)
  }
  const spring = (to, dt, hard = 190, damp = 19) => { for (let n = 0; n < 3; n++) { m.v += ((to - m.a) * hard - m.v * damp) * dt / 3; m.a += m.v * dt / 3 } }
  const say = (text, x, y) => { if (says.textContent !== text) says.textContent = text; says.style.transform = `translate(${Math.round(x)}px, ${Math.round(y)}px)`; says.classList.add('on') }

  /** From `x` towards `to`, in `secs` seconds for the whole way. */
  const slide = (x, to, dt, secs) => x < to ? Math.min(to, x + dt / secs) : Math.max(to, x - dt / secs)
  /** Is she, or the place she comes to, in the window? */
  const seen = () => { const r = canvas.getBoundingClientRect(); return !r.height || r.bottom > 0 && r.top < innerHeight }

  /** Moves her on by `dt` and says what the engine needs. Gives back false when she is done. */
  function play(dt) {
    const s = inp.all, W = WIDTH(), r = page(places.find((x) => x[0] === act)[1].getBoundingClientRect())
    const idle = performance.now() - hand.moved
    if (act === HOLE) {
      // The middles of the two "o", as the track is drawn.
      const x = m.x, wide = x * .32, cx = r.x + wide / 2 + x * (m.one ? 2.93 : 1.6), cy = r.y + wide / 2 + x * .5
      const over = stage.at(cx, cy, wide * 1.2), mid = [(cx + over[0]) / 2, (cy + over[1]) / 2]
      anchor = mid
      const d = Math.hypot(hand.x - mid[0], hand.y + scrollY - mid[1])
      // Too near: down she goes, and comes up in the other one.
      if (m.bye) { if (m.up) { m.up = 0; m.down = k } if (m.a < .02) return false }
      else if (!stage.calm && m.up && k > .9 && d < x * .36 && idle < 900 && !pet) { m.up = 0; m.down = k }
      if (!m.bye && !m.up && m.a < .02 && k - m.down > .55) { m.one = 1 - m.one; m.up = 1; m.v = 0; hole.classList.remove('open'); return play(0) }
      if (stage.calm) m.a = 1; else if (k > .3) spring(m.up, dt, m.up ? 120 : 420, m.up ? 15 : 41)
      const wideHole = x * .8
      hole.style.width = hole.style.height = wideHole + 'px'; hole.style.translate = `${mid[0] - wideHole / 2}px ${mid[1] - wideHole / 2}px`
      hole.classList.toggle('open', m.up === 1 || m.a > .04)
      s[6] = Math.max(0, m.a)
    }
    if (act === ROW) {
      const pitch = r.h / 3, half = pitch * .38
      anchor = stage.at(r.x + r.w * .74, r.y + pitch * .5 - half, half * .5)
      if (m.bye >= 1) return false
      canvas.style.zIndex = k > 1.4 && m.bye < .38 ? 6 : 4
      // Three strokes, then a rest.
      const t = (k - 2) % 6.5, n = Math.floor(t / .85), one = k > 2 && n < 3 && (!m.bye || m.mid) ? (t % .85) / .85 : 0
      const hit = soft(0, .2, one) * (1 - soft(.34, .8, one))
      stage.poke(hit > .55 ? 50 : 0, 0)
      if (hit > .9) m.told = k
      const tell = m.told && k - m.told < 2.6 && m.told > 3.4
      if (tell) { const to = stage.at(r.x + r.w * .5, r.y + pitch * .5 - half, half); say('Which Delete? I clicked nothing.', to[0] - says.offsetWidth * .5, to[1] - says.offsetHeight - size * .52) } else says.classList.remove('on')
      m.mid = one > 0
      s[7] = hit; s[8] = m.bye
    }
    if (act === SWITCH) {
      const pitch = r.h / 3, turn = pitch * .5, w = r.w - turn * 2, wide = word.getBoundingClientRect().width / 5.08 * .32, col = w / 6
      const sh = Math.min(col * .23, (pitch - wide) * .33), y = r.y + pitch * 2.86 - wide * .5
      anchor = stage.at(r.x + turn + col * 4.5 + sh * .85 + size * .235, y + 1, wide * .9)
      m.far ??= (W - anchor[0]) / size + .5
      m.sat = k - m.far / WALKS - .2 // seconds since she has arrived
      const t = m.sat - 1.1, turnOf = t > 0 ? t % 7 : -1, one = turnOf >= 0 && turnOf < 3.6 && stage.lit() ? (turnOf % 1.8) / 1.8 : -1
      const ready = one >= 0 ? soft(0, .18, one) * (1 - soft(.5, .75, one)) : 0, hit = one >= 0 ? soft(.2, .3, one) * (1 - soft(.36, .5, one)) : 0
      if (hit > .6) m.off = k
      stage.poke(0, m.off && k - m.off < .75 ? 26 : 0)
      s[6] = m.far; s[7] = m.sat; s[8] = hit; s[9] = ready
    }
    if (act === RUN) {
      // The marble stays just out of reach. She leaps where her back legs have just pushed.
      const far = W / size, speed = 2.5, leap = Math.ceil(far * .5 + .7 - .36) + .36 - .7
      m.x += speed * dt
      const air = 2 * Math.sqrt(2 * .24 / FALLS), long = air * speed, up = clamp((m.x - leap) / long)
      m.step = m.x < leap ? m.x + .7 : m.x < leap + long ? leap + .7 + .1 * up : m.x + .8 - long
      const lead = .62 - .22 * soft(leap - 1.3, leap, m.x) + 1.1 * soft(leap + .3, leap + long + .8, m.x)
      const hop = Math.abs(Math.sin(soft(.3, 1, up) * Math.PI)) * .16
      anchor = [m.x * size, innerHeight - 3]
      const bx = (m.x + lead) * size, by = innerHeight - 3 - .075 * size - hop * size
      marble.style.display = 'block'; marble.style.width = marble.style.height = .075 * size + 'px'
      marble.style.transform = `translate(${bx}px, ${by}px) rotate(${(m.x + lead) / .0375}rad)`
      s[6] = m.step; s[8] = up
      if (m.x > far + .7) return false
    }
    if (act === NAP) {
      const pc = last(r)
      anchor = stage.at(pc.x + pc.w * .43, pc.y + 2, pc.w * .072)
      const d = Math.hypot(hand.x - head[0], hand.y - head[1])
      m.a += ((d < size * .9 && idle < 4000 ? 1 : 0) - m.a) * (1 - Math.exp(-dt * 5))
      if (m.bye >= 1) return false
      canvas.style.zIndex = k > .75 && m.bye < .28 ? 6 : 4
      s[6] = m.a; s[7] = m.bye
    }
    if (act === HUNT) {
      const range = document.createRange(); range.selectNodeContents(title)
      const line = range.getClientRects()[0], font = parseFloat(getComputedStyle(title).fontSize)
      const from = line.left + .3 * size, to = Math.max(from + 1, line.right - .22 * size)
      const top = line.top + (line.height - font * .98) / 2 + font * .155
      if (m.x === null) {
        // She jumps up from below the window.
        m.x = to; m.deep = Math.max(.5, (innerHeight - top) / size + .45); m.over = .16
        m.air = Math.sqrt(2 * (m.deep + m.over) / FALLS) + Math.sqrt(2 * m.over / FALLS)
      }
      m.x = clamp(m.x, from, to)
      const px = (hand.x - m.x) / size, py = (top - hand.y) / size, here_ = k > m.air + SETTLE + .1
      const there = here_ && idle < 6000 && py > -.6 && py < 1.5 && Math.abs(px) < 3.5
      m.rest += dt; m.px = px; m.py = py
      let walk = 0, low = 0, sit = 1
      if (m.hit >= 0) {
        m.hit += dt / .5
        if (m.hit > .28 && !m.done) {
          m.done = true
          const e = ends.all, x = m.x + e[3] * size, y = top - e[4] * size
          if (hand.mouse && Math.hypot(x - hand.x, y - hand.y) < size * .16) knock()
        }
        if (m.hit >= 1) { m.hit = -1; m.rest = 0 }
      } else if (here_ && m.turn >= 1) {
        const reach = px * m.dir, near = reach < .4 && reach > -.12 && py > .02 && py < .62
        if (there && reach < -.12 && m.walk < .05) { m.dir = -m.dir; m.from = m.b; m.turn = 0; m.by = 1.12 * (m.dir - m.b) }
        else if (there && near && m.rest > .3) { if (m.low < .03 && m.sat > .97 && m.sleep < .03) { m.hit = 0; m.done = false } }
        else if (there && reach > .36 && (m.dir > 0 ? m.x < to - 1 : m.x > from + 1)) { sit = 0; if (m.sat < .03 && m.low < .03 && m.sleep < .03) walk = 1 }
        // She cannot get there, so she gets ready to jump.
        else if (there && m.rest > .5 && Math.abs(px) < 2) low = 1
      }
      if (m.turn < 1) { m.turn = Math.min(1, m.turn + dt / .75); m.b = m.from + (m.dir - m.from) * soft(0, 1, m.turn) }
      const tired = idle > 8000 && k > 5 ? 1 : 0
      m.sat = here_ ? slide(m.sat, sit, dt, .7) : 0
      m.low = slide(m.low, tired ? 0 : low, dt, low ? .7 : .4)
      m.sleep = slide(m.sleep, tired, dt, tired ? 1.6 : .6)
      m.walk = slide(m.walk, walk, dt, .3)
      const go = clamp(m.walk * .75 / .42)
      m.x = clamp(m.x + m.dir * m.walk * dt * size * .75, from, to); m.step += dt * .75 * m.walk / STRIDE / Math.max(.3, go)
      // Up she comes, as anything would that is thrown like that.
      const t = Math.min(k, m.air), v = Math.sqrt(2 * FALLS * (m.deep + m.over)), high = k < m.air ? v * t - FALLS * t * t / 2 - m.deep : 0
      anchor = [m.x + (1 - t / m.air) * .8 * size, top + scrollY - high * size]
      const d = m.hit < 0 ? 0 : soft(0, .28, m.hit) * (1 - soft(.42, 1, m.hit))
      s.set([m.step, m.b, m.low, d, m.sleep, px, py, go, k, m.air, m.by, soft(0, 1, m.turn), m.sat], 6)
    }
    return true
  }
  /** She hit the pointer: a copy of it flies off, the real one stays where it is. */
  function knock() {
    const c = el('i', 'mouse'); c.style.left = hand.x + 'px'; c.style.top = hand.y + scrollY + 'px'
    const far = (90 + Math.random() * 120) * m.dir, down = innerHeight - hand.y + 60
    c.animate(Array.from({ length: 12 }, (_, n) => { const t = n / 11; return { transform: `translate(${far * t}px, ${-190 * t + (down + 190) * t * t}px) rotate(${m.dir * 620 * t}deg)` } }), { duration: 950, easing: 'linear' }).onfinish = () => c.remove()
  }

  /** Where she looks. Her head follows the hand, it does not snap to it: a tap can be anywhere at once. */
  function sees(part) {
    const x = hand.x - head[0], y = hand.y - head[1]
    const to = [x / (innerWidth * .4), y / (innerHeight * .5), x / 300, -y / 300, m.px || 0, m.py || 0].map((v) => clamp(v, -1, 1))
    look = look ? look.map((v, n) => v + (to[n] - v) * part) : to
  }
  function draw() {
    const s = inp.all, e = ends.all, [x0, y0, w, h] = ROOM[act]
    s[0] = act; s[1] = k; s[4] = soothed[0]; s[5] = time
    if (look) { sees(1 - Math.exp(-9 * bell.all[7])); s[2] = look[0]; s[3] = look[1] } else s[2] = s[3] = 0
    if (look && act === HUNT) { s[11] = look[4]; s[12] = look[5] }
    run.z_lilly(inp.at, inp.n, figs.at, figs.n, ends.at, ends.n, bell.at, bell.n)
    const sy = act === RUN ? anchor[1] : anchor[1] - scrollY
    head = [anchor[0] + e[6] * size, sy - e[7] * size]
    if (!look) { sees(1); return draw() }
    // On whole pixels of the screen: between them she would be blurred.
    const dpr = devicePixelRatio, snap = (x) => Math.round(x * dpr) / dpr
    canvas.style.transform = `translate(${snap(anchor[0] + x0 * size)}px, ${snap(anchor[1] - (y0 + h) * size)}px)`
    canvas.style.display = 'block'
    const on = { [SWITCH]: 1, [HUNT]: clamp((k - m.air) * 6), [NAP]: .8 * soft(.4, .8, k) * (1 - soft(0, .5, m.bye)) }[act] || 0
    shade.style.opacity = on
    if (on) shade.style.transform = `translate(${anchor[0] + (e[9] - .24) * size}px, ${anchor[1] - .03 * size}px) scale(${size * .48 / 200}, ${size * .055 / 40})`

    gl.viewport(0, 0, canvas.width, canvas.height); gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
    // Flat, like the page: x and y are the screen.
    gl.uniformMatrix4fv(u('uView'), false, [2 / w, 0, 0, 0, 0, 2 / h, 0, 0, 0, 0, -.5, 0, -2 * x0 / w - 1, -2 * y0 / h - 1, 0, 1])
    gl.uniform3f(u('uEye'), 0, .3, 30)
    const dark = act === HOLE ? .9 : 1
    gl.uniform3f(u('uSky'), .66 * dark, .66 * dark, .7 * dark); gl.uniform3f(u('uEarth'), .36, .3, .27)
    gl.uniform2f(u('uGaze'), look[2], look[3])
    gl.activeTexture(gl.TEXTURE0); gl.texSubImage2D(gl.TEXTURE_2D, 0, 0, 0, 64, 1, gl.RGBA, gl.FLOAT, figs.all)
    const dots = canvas.height / h, skins = Math.round(clamp(dots * .022, 9, small ? 16 : 26)), hairs = dots > 900 ? 820 : dots > 420 ? 480 : 240, fine = dots > 420 ? 0 : 1
    for (const [level, first, n] of [[fine, 0, 1], [fine + 1, 1, skins - 1]]) {
      const mesh = meshes.slice(level).find(Boolean); if (!mesh) continue
      gl.uniform4f(u('uFur'), skins, first, hairs, 0)
      gl.bindVertexArray(mesh.vao); gl.drawElementsInstanced(gl.TRIANGLES, mesh.count, gl.UNSIGNED_SHORT, 0, n)
    }
  }

  // ---- only while she is there ----
  let asked = 0, was = 0, odd = false
  function wake() { if (!asked && !document.hidden) asked = requestAnimationFrame(tick) }
  function tick(t) {
    asked = 0
    const dt = Math.min(.05, (t - was) / 1000); was = t
    if (!meshes.length || away) return
    const place = now()
    if (place !== here) { here = place; since = t }
    // Out of the window: she is gone. Still in it, she goes by herself.
    if (act && act !== RUN && !(act === HUNT && k < 1.5) && !seen()) end()
    if (stage.calm) {
      // No tricks: she looks out of the hole, or sleeps.
      if (act && !still) end()
      if (act) return
      if (here === HOLE || here === NAP) { begin(here); k = 9; time = 3; hand.x = innerWidth / 2; hand.y = innerHeight / 2; play(0); draw(); play(0); draw(); still = true }
      return
    }
    const wait = { [HOLE]: 3400, [ROW]: 500, [SWITCH]: 700, [RUN]: 900, [NAP]: 0, [HUNT]: 500 }[here]
    if (!act && here && t - since > wait && !(here === RUN && done)) { if (here === RUN) done = true; begin(here) }
    if (here !== RUN && here) done = false
    if (act) {
      // At rest half of the pictures are enough.
      const rests = act === NAP && !pet && m.a < .05
      odd = !odd
      if (!(rests && odd)) { const d = rests ? dt * 2 : dt; k += d; time += d; pet = Math.max(0, pet - d); bell.all[7] = d
        if (m.bye || here !== act && t - since > 350 && (act === HOLE || act === ROW || act === NAP)) m.bye = Math.min(1, m.bye + d / .9)
        // Softly there and softly gone, however often somebody taps.
        const want = pet > 0 ? 1 : 0, quick = want ? 9 : 5, off = soothed[0] - want, e = Math.exp(-quick * d), n = (soothed[1] + quick * off) * d
        soothed = [want + (off + n) * e, (soothed[1] - quick * n) * e]
        if (play(d)) draw(); else end() }
    }
    if (act || (here && !(here === RUN && done))) wake()
  }
  let done = false
  addEventListener('scroll', wake, { passive: true }); let wide = WIDTH(); addEventListener('resize', () => { if (act && WIDTH() !== wide) end(); wide = WIDTH(); wake() }); document.addEventListener('visibilitychange', wake)
  const shoo = q('[data-shoo]')
  if (shoo) { shoo.hidden = false; shoo.onclick = () => { away = !away; if (away && act) end(); shoo.textContent = away ? 'Call Lilly back' : 'Shoo Lilly'; wake() } }
  wake()
}
