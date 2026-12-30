// The marble run. The machine, its physics and its meshes come from run.wasm, written in Blood
// (see ../engine). This file measures the page, hands it over and draws what comes back.

const $ = (s, el = document) => [...el.querySelectorAll(s)]
const html = document.documentElement

// ---- the page itself, also without any 3D ---------------------------------
const system = (navigator.userAgentData?.platform || navigator.platform || '').toLowerCase()
if (system.includes('win')) for (const g of $('[data-downloads]')) g.prepend(g.querySelector('[data-os=win]'))
for (const cmd of $('.cmd')) {
  const button = cmd.querySelector('button')
  if (!navigator.clipboard) break
  button.hidden = false
  button.onclick = async () => {
    try {
      await navigator.clipboard.writeText(cmd.querySelector('code').textContent.trim())
      button.textContent = 'Copied'
      button.dataset.done = ''
    } catch { button.textContent = 'Select it' }
    setTimeout(() => { button.textContent = 'Copy'; delete button.dataset.done }, 1800)
  }
}

// A wheel moves the page in steps. Here it glides to where the wheel wants it.
// Fingers, keys, links and the scroll bar are left to the browser, and so is less motion.
{
  const still = matchMedia('(prefers-reduced-motion: reduce)')
  const QUICK = 15 // how soon it is there: about two thirds of the way in 2 / QUICK seconds
  let at = 0, to = 0, speed = 0, was = 0, asked = 0
  const stop = () => { cancelAnimationFrame(asked); asked = 0 }
  const glide = (now) => {
    asked = 0
    // Something else moved the page: that goes first.
    if (Math.abs(scrollY - at) > 2) return
    const dt = Math.min(.05, Math.max(0, now - was) / 1000), off = at - to, e = Math.exp(-QUICK * dt), n = (speed + QUICK * off) * dt
    was = now; at = to + (off + n) * e; speed = (speed - QUICK * n) * e
    if (Math.abs(to - at) < .3 && Math.abs(speed) < 12) at = to
    scrollTo({ top: at, behavior: 'instant' })
    if (at !== to) asked = requestAnimationFrame(glide)
  }
  addEventListener('wheel', (e) => {
    if (still.matches || e.defaultPrevented || !e.cancelable || e.ctrlKey || e.shiftKey || Math.abs(e.deltaX) > Math.abs(e.deltaY)) return
    if (!asked) { at = to = scrollY; speed = 0; was = performance.now() }
    const next = Math.min(html.scrollHeight - innerHeight, Math.max(0, to + e.deltaY * [1, 40, innerHeight][e.deltaMode]))
    if (next === to && !asked) return // at the end of the page
    e.preventDefault()
    to = next
    asked ||= requestAnimationFrame(glide)
  }, { passive: false })
  for (const e of ['pointerdown', 'keydown']) addEventListener(e, stop, { passive: true })
}

if (html.classList.contains('gl')) start().catch((e) => { console.warn('Zoop: no 3D here.', e); flat() })
function flat() {
  html.classList.remove('gl')
  $('.scene').forEach((el) => el.remove())
}

// ---- shaders ---------------------------------------------------------------
const HEAD = `#version 300 es
precision highp float; precision highp int; precision highp sampler2D;
uniform vec4 uEye; uniform vec4 uBox; uniform vec4 uSun; uniform vec4 uSunBox; uniform float uBall; uniform vec4 uBand[10];
vec3 wallAt(float y) {
  vec3 c = uBand[0].rgb;
  for (int i = 1; i < 10; i++) c = mix(c, uBand[i].rgb, smoothstep(uBand[i].a - 1., uBand[i].a + 1., y));
  return c;
}
`
const PLACE = `
uniform bool uShadowPass;
out vec3 vP; out vec3 vWall;
const float FAR = -40.;
// Page pixels, with a real depth: what lies on the wall stays exactly where the page has it.
vec4 place(vec3 p) {
  vP = p;
  vWall = wallAt(p.y);
  if (uShadowPass) {
    vec2 q = (p.xy + p.z * uSun.xy - uSunBox.xy) / uSunBox.zw * 2. - 1.;
    return vec4(q, 1. - 2. * (p.z - FAR) / (uSun.w - FAR), 1.);
  }
  float w = (uEye.z - p.z) / uEye.z, wf = (uEye.z - FAR) / uEye.z, wn = (uEye.z - uSun.w) / uEye.z;
  vec2 q = (p.xy - uEye.xy + (uEye.xy - uBox.xy) * w) / uBox.zw * 2. - w;
  float b = 2. / (1. / wf - 1. / wn);
  return vec4(q.x, -q.y, (1. - b / wf) * w + b, w);
}
vec3 spin(vec4 q, vec3 v) { return v + 2. * cross(q.xyz, cross(q.xyz, v) + q.w * v); }
`
const LIGHT = `
in vec3 vP; in vec3 vWall; out vec4 o;
uniform sampler2D uShadow; uniform float uWide;
const float FAR = -40.;
const vec2 TAP[16] = vec2[](vec2(-.326,-.406),vec2(-.840,-.074),vec2(-.696,.457),vec2(-.203,.621),vec2(.962,-.195),vec2(.473,-.480),vec2(.519,.767),vec2(.185,-.893),vec2(.507,.064),vec2(.896,.412),vec2(-.322,-.933),vec2(-.792,-.598),vec2(.05,.12),vec2(-.42,.05),vec2(.12,.42),vec2(.1,-.35));
float high(vec2 q) { return (1. - texture(uShadow, (q - uSunBox.xy) / uSunBox.zw).r) * (uSun.w - FAR) + FAR; }
// How much of the lamp is seen from here. Things high above throw softer shadows.
float lit(vec3 p, float bias) {
  vec2 q = p.xy + p.z * uSun.xy;
  float a = 6.2832 * fract(52.9829189 * fract(dot(gl_FragCoord.xy, vec2(.06711056, .00583715))));
  mat2 r = mat2(cos(a), sin(a), -sin(a), cos(a));
  float sum = 0., n = 0.;
  for (int i = 0; i < 8; i++) {
    float z = high(q + r * TAP[i * 2] * uWide);
    if (z > p.z + bias + 1.5) { sum += z; n += 1.; }
  }
  if (n < .5) return 1.;
  float soft = clamp((sum / n - p.z) * .2, 1.4, uWide * 1.25);
  float on = 0.;
  for (int i = 0; i < 16; i++) on += step(high(q + r * TAP[i] * soft), p.z + bias + soft * .12);
  // Where few things are in the way, the edge fades out instead of breaking up.
  return 1. - (1. - on / 16.) * min(1., n / 3.);
}
float soft(float a, float b, float x) { return smoothstep(a, b, x); }
vec3 paint(vec3 base, vec3 n, float rough, float glow) {
  n = normalize(n);
  vec3 v = normalize(uEye.xyz - vP), l = normalize(vec3(-uSun.xy, 1.));
  float nl = dot(n, l), nv = max(dot(n, v), 0.);
  float sh = nl > -.05 ? lit(vP + n * 1.6, 1.2) : 0.;
  float sun = clamp((nl + .08) / 1.08, 0., 1.) * sh;
  // Near the wall there is less light, and it has the colour of the wall.
  float open = mix(.62, 1., smoothstep(0., 60., vP.z)) * mix(.8, 1., sh);
  vec3 room = mix(vWall * .62, vec3(.60, .62, .66), n.z * .5 + .5) + vec3(.13) * max(-n.y, 0.);
  // A studio: one big soft window up left, a strip on the right, the wall behind.
  vec3 r = reflect(-v, n);
  float e = .03 + rough * .5;
  vec2 w = r.xy / (max(r.z, 0.) + .35);
  float box = soft(e, -e, abs(w.x + .62) - .42) * soft(e, -e, abs(w.y + .95) - .34);
  box += .55 * soft(e, -e, abs(w.x - 1.35) - .1) * soft(e, -e, abs(w.y - .1) - .9);
  float edge = pow(1. - nv, 4.);
  vec3 seen = mix(vWall * .7, vec3(.8, .84, .9), soft(-.5, .7, r.z - r.y * .4));
  vec3 c = base * (room * open + vec3(1.02, .98, .9) * sun * .82 + glow);
  c += seen * (.035 + .3 * edge) * (1. - rough * .7) * open;
  c += box * (1. - rough) * mix(.35, .85, sh) * (.5 + .5 * edge);
  return c;
}
// Bright parts roll off instead of clipping, so colours keep their colour.
vec3 film(vec3 c) {
  float m = max(c.r, max(c.g, c.b));
  float k = m > .72 ? (.72 + .28 * (1. - exp((.72 - m) / .28))) / m : 1.;
  return pow(mix(c * k, vec3(1.), clamp((m - 1.1) * .35, 0., .6)), vec3(1. / 2.2));
}
`
const PART = HEAD + PLACE + `
layout(location=0) in vec2 aCorner; layout(location=1) in vec4 aTurn;
layout(location=2) in vec4 iAt; layout(location=3) in vec4 iHalf; layout(location=4) in vec4 iSpin; layout(location=5) in vec4 iColor;
out vec3 vN; out vec3 vOwn; flat out vec4 vColor;
void main() {
  float e = iHalf.w;
  vec3 n = vec3(aTurn.xy * aTurn.z, aTurn.w);
  vec3 p = vec3(aCorner * max(iHalf.xy - iAt.w, 0.) + aTurn.xy * (iAt.w - e + e * aTurn.z), sign(aTurn.w) * max(iHalf.z - e, 0.) + e * aTurn.w);
  vOwn = n; vColor = iColor; vN = spin(iSpin, n);
  gl_Position = place(iAt.xyz + spin(iSpin, p));
}`
const PART_F = HEAD + LIGHT + `
in vec3 vN; in vec3 vOwn; flat in vec4 vColor;
void main() {
  vec3 base = pow(vColor.rgb, vec3(2.2));
  float rough = vColor.a;
  if (rough > 1.) {
    // The one that does the work wears a white belt and two caps, so one can see it roll.
    vec3 n = normalize(vOwn);
    float w = fwidth(n.y) + .002, belt = soft(.17 + w, .17 - w, abs(n.y)), cap = soft(.93 - w, .93 + w, abs(n.y));
    base = mix(base, vec3(.96, .93, .86), max(belt, cap));
    rough = .16;
  }
  o = vec4(film(paint(base, vN, rough, 0.)), 1.);
}`
const TRACK = HEAD + PLACE + `
layout(location=0) in vec3 aAt; layout(location=1) in vec3 aN; layout(location=2) in vec2 aWay;
out vec3 vN; out vec2 vWay;
void main() { vN = aN; vWay = aWay; gl_Position = place(aAt); }`
const TRACK_F = HEAD + LIGHT + `
in vec3 vN; in vec2 vWay;
void main() {
  float inside = soft(.55, .45, vWay.y), w = fwidth(vWay.x) + .4;
  float done = inside * soft(uBall + w, uBall - w, vWay.x);
  vec3 base = mix(vec3(.93, .89, .81), vec3(.70, .655, .58), inside);
  base = mix(base, vec3(.012, .76, .30), done);
  o = vec4(film(paint(base, vN, mix(.38, .2, done), done * .16)), 1.);
}`
const WALL = HEAD + PLACE + `
void main() { vec2 q = vec2(gl_VertexID & 1, gl_VertexID >> 1); gl_Position = place(vec3(uBox.xy + uBox.zw * (q * 1.2 - .1), 0.)); }`
const WALL_F = HEAD + LIGHT + `
void main() {
  float a = (1. - lit(vec3(vP.xy, 0.), 1.)) * .42;
  if (a < .004) discard;
  // The same colour, only deeper: a grey shadow would look like dirt.
  vec3 c = pow(wallAt(vP.y), vec3(1. / 2.2));
  o = vec4(c * c * .34 * a, a);
}`
const LABEL = HEAD + PLACE + `
layout(location=2) in vec4 iAt; layout(location=3) in vec4 iUv; layout(location=4) in vec4 iSpin; layout(location=5) in vec4 iInk;
out vec2 vUv; out vec3 vN; flat out vec3 vInk;
void main() {
  vec2 q = vec2(gl_VertexID & 1, gl_VertexID >> 1);
  vUv = mix(iUv.xy, iUv.zw, q); vInk = iInk.rgb; vN = spin(iSpin, vec3(0., 0., 1.));
  gl_Position = place(iAt.xyz + spin(iSpin, vec3((q * 2. - 1.) * vec2(iAt.w, iInk.w), 0.)));
}`
const LABEL_F = HEAD + LIGHT + `
in vec2 vUv; in vec3 vN; flat in vec3 vInk; uniform sampler2D uText;
void main() {
  float a = texture(uText, vUv).a;
  if (a < .01) discard;
  o = vec4(film(paint(pow(vInk, vec3(2.2)), vN, .9, 0.)), 1.) * a;
}`
const DARK_F = `#version 300 es
precision mediump float; void main() {}`

const WORDS = ['Download for Mac', 'Download for Windows', 'New customer', 'Full name', 'Ana Lopes', 'Email', 'ana@lopes.co', 'Cancel', 'Submit',
  'Buy stamps', 'Pay rent', 'Call mum', 'Delete', 'Your Mac', 'Shop PC', 'Get the sales', '1', '2', '3', 'Ask once',
  'Office PC', 'Send the report', 'Dad’s PC', 'Check the printer']

async function start() {
  const code = window.engine.then((r) => { if (!r.ok) throw Error('run.wasm ' + r.status); return r.arrayBuffer() })
  await Promise.race([document.fonts.load('700 96px Gabarito'), new Promise((r) => setTimeout(r, 2500))])
  const { instance: { exports: run } } = await WebAssembly.instantiate(await code, {})
  run.__wasm_call_ctors?.()

  // The engine keeps nothing: all its numbers live in these.
  const room = (n, Kind = Float32Array) => {
    const at = run.blood_alloc(n * 4, 16) >>> 0
    let view
    return { n, at, get all() { return view?.buffer === run.memory.buffer ? view : (view = new Kind(run.memory.buffer, at, n)) } }
  }
  const inp = room(400), fin = room(16), raw = room(8 * 26000), pts = room(13 * 5000), parts = room(32 * 160), st = room(256), balls = room(8 * 360)
  const inst = room(16 * 560), text = room(16 * 80), rings = room(8 * 25 * 5000), order = room(160 * 5000, Uint32Array)
  for (const b of [inp, fin, raw, pts, parts, st, balls, inst, text]) b.all.fill(0)
  const pass = (...rooms) => rooms.flatMap((r) => [r.at, r.n])

  const scene = document.createElement('div')
  scene.className = 'scene'
  scene.setAttribute('aria-hidden', 'true')
  const canvas = scene.appendChild(document.createElement('canvas'))
  document.body.append(scene)
  const gl = canvas.getContext('webgl2', { ...window.quick, alpha: true, antialias: true, powerPreference: 'high-performance' })
  if (!gl) return flat()
  canvas.addEventListener('webglcontextlost', flat)

  const program = (vert, frag) => {
    const p = gl.createProgram()
    const shaders = [[gl.VERTEX_SHADER, vert], [gl.FRAGMENT_SHADER, frag]].map(([kind, source]) => {
      const s = gl.createShader(kind)
      gl.shaderSource(s, source)
      gl.compileShader(s)
      gl.attachShader(p, s)
      return s
    })
    gl.linkProgram(p)
    const at = {}
    return { p, shaders, at, u: (name) => at[name] ??= gl.getUniformLocation(p, name) }
  }
  const all = { partDark: program(PART, DARK_F), trackDark: program(TRACK, DARK_F), part: program(PART, PART_F), track: program(TRACK, TRACK_F), wall: program(WALL, WALL_F), label: program(LABEL, LABEL_F) }
  // Let the driver compile them side by side, away from the page.
  const later = gl.getExtension('KHR_parallel_shader_compile')
  for (const q of Object.values(all)) {
    while (later && !gl.getProgramParameter(q.p, later.COMPLETION_STATUS_KHR)) await new Promise((r) => setTimeout(r, 8))
    if (!gl.getProgramParameter(q.p, gl.LINK_STATUS)) throw Error(gl.getProgramInfoLog(q.p) + q.shaders.map((s) => gl.getShaderInfoLog(s)).join('\n'))
  }

  // ---- meshes ----
  const buffer = (kind, data, use = gl.STATIC_DRAW) => { const b = gl.createBuffer(); gl.bindBuffer(kind, b); gl.bufferData(kind, data, use); return b }
  const attribute = (at, size, stride, from, each = 0) => { gl.enableVertexAttribArray(at); gl.vertexAttribPointer(at, size, gl.FLOAT, false, stride, from); gl.vertexAttribDivisor(at, each) }
  const shape = room(6 * 504), sides = room(3300, Uint32Array)
  const partCount = run.z_shape(shape.at, shape.n, sides.at, sides.n)
  const partMesh = gl.createVertexArray()
  gl.bindVertexArray(partMesh)
  buffer(gl.ARRAY_BUFFER, shape.all)
  attribute(0, 2, 24, 0); attribute(1, 4, 24, 8)
  buffer(gl.ELEMENT_ARRAY_BUFFER, sides.all.subarray(0, partCount))
  const instances = buffer(gl.ARRAY_BUFFER, inst.n * 4, gl.DYNAMIC_DRAW)
  for (let k = 0; k < 4; k++) attribute(2 + k, 4, 64, k * 16, 1)
  const labelMesh = gl.createVertexArray()
  gl.bindVertexArray(labelMesh)
  const labels = buffer(gl.ARRAY_BUFFER, text.n * 4, gl.DYNAMIC_DRAW)
  for (let k = 0; k < 4; k++) attribute(2 + k, 4, 64, k * 16, 1)
  const trackMesh = gl.createVertexArray()
  gl.bindVertexArray(trackMesh)
  const ringBuffer = buffer(gl.ARRAY_BUFFER, 4)
  attribute(0, 3, 32, 0); attribute(1, 3, 32, 12); attribute(2, 2, 32, 24)
  const orderBuffer = buffer(gl.ELEMENT_ARRAY_BUFFER, 4)
  const none = gl.createVertexArray()

  // ---- the words on the parts ----
  {
    const paper = document.createElement('canvas'), pen = paper.getContext('2d', { willReadFrequently: true })
    paper.width = 1536; paper.height = 1024
    pen.font = '700 88px Gabarito, ui-rounded, system-ui, sans-serif'
    pen.textBaseline = 'middle'
    let x = 8, y = 0
    const cell = 118
    WORDS.forEach((word, i) => {
      const w = Math.ceil(pen.measureText(word).width) + 8
      if (x + w > paper.width) { x = 8; y += cell }
      pen.fillText(word, x + 4, y + cell / 2 + 3)
      inp.all.set([x / paper.width, y / paper.height, (x + w) / paper.width, (y + cell) / paper.height, w / cell], 160 + i * 5)
      x += w + 12
    })
    gl.bindTexture(gl.TEXTURE_2D, gl.createTexture())
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, paper)
    gl.generateMipmap(gl.TEXTURE_2D)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE)
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE)
  }

  // ---- the shadow map ----
  const SHADE = Math.min(devicePixelRatio * innerWidth, 2048) > 1100 ? 2048 : 1024
  gl.activeTexture(gl.TEXTURE1)
  const shadow = gl.createTexture()
  gl.bindTexture(gl.TEXTURE_2D, shadow)
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.DEPTH_COMPONENT16, SHADE, SHADE)
  for (const [k, v] of [[gl.TEXTURE_MIN_FILTER, gl.NEAREST], [gl.TEXTURE_MAG_FILTER, gl.NEAREST], [gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE], [gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE]]) gl.texParameteri(gl.TEXTURE_2D, k, v)
  const dark = gl.createFramebuffer()
  gl.bindFramebuffer(gl.FRAMEBUFFER, dark)
  gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.DEPTH_ATTACHMENT, gl.TEXTURE_2D, shadow, 0)

  // ---- measuring the page ----
  const calm = matchMedia('(prefers-reduced-motion: reduce)')
  let W = 0, H = 0, tall = 0, pad = 0, page = 0, depth = 0, top = 1500, sharp = 1, points = 0, starts = new Uint32Array(1), bands = new Float32Array(40), built = 0
  const linear = (hex) => [1, 3, 5].map((k) => (parseInt(hex.slice(k, k + 2), 16) / 255) ** 2.2)
  function size() {
    // As sharp as the screen. Only `watch` makes it less, for as long as this computer needs it.
    const scale = Math.max(.7, Math.min(devicePixelRatio, 3, Math.max(1, Math.sqrt(16e6 / (W * tall)))) * sharp)
    const w = Math.round(W * scale), h = Math.round(tall * scale)
    if (canvas.width !== w || canvas.height !== h) { canvas.width = w; canvas.height = h }
    canvas.style.width = W + 'px'
    canvas.style.height = tall + 'px'
  }
  function measure() {
    const w = html.clientWidth, h = innerHeight, y = scrollY
    page = html.scrollHeight
    // A phone's address bar comes and goes: that is no new page.
    if (w !== W || Math.abs(h - H) > 130) { W = w; H = h; pad = Math.round(Math.min(170, H * .18)); tall = H + pad * 2 }
    const narrow = matchMedia('(max-width: 860px)').matches
    depth = Math.max(1500, Math.max(W, H) * 1.35)
    top = depth * .55
    size()
    const a = inp.all
    a.set([W, H, 0, page, page - H, +narrow, y], 0)
    a.fill(0, 16, 160)
    for (const el of $('[data-r]')) { const r = el.getBoundingClientRect(); a.set([r.left, r.top + y, r.width, r.height], 16 + el.dataset.r * 4) }
    for (const el of $('[data-lane]')) { const r = el.getBoundingClientRect(); if (r.height) a.set([r.left, r.top + y, r.bottom + y], 96 + el.dataset.lane * 3) }
    if (narrow) {
      // Down beside the text, where the padding leaves room for it.
      const x = W - Math.max(17, a[18] / 5.08 * .16 + 7)
      for (const el of $('[data-beside]')) { const r = el.getBoundingClientRect(); a.set([x, r.top + y + 10, r.bottom + y - 10], 96 + el.dataset.beside * 3) }
    }
    bands = new Float32Array(40).fill(1e9)
    $('.band').forEach((el, i) => bands.set([...linear(el.dataset.wall), i ? el.getBoundingClientRect().top + y : -1e9], i * 4))
    for (let i = $('.band').length; i < 10; i++) bands.set(bands.subarray(0, 3), i * 4)

    points = run.z_build(...pass(inp, raw, pts, parts, st, balls))
    const count = run.z_track(...pass(pts, st, rings, order))
    gl.bindVertexArray(null)
    gl.bindBuffer(gl.ARRAY_BUFFER, ringBuffer)
    gl.bufferData(gl.ARRAY_BUFFER, rings.all.subarray(0, points * 200), gl.STATIC_DRAW)
    gl.bindVertexArray(trackMesh)
    gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, order.all.subarray(0, count), gl.STATIC_DRAW)
    // Where the triangles of each ring start: only the part near the window is drawn.
    starts = new Uint32Array(points + 1).fill(count)
    for (let i = 0; i < points; i++) starts[i] = pts.all[i * 13 + 11]
    built = performance.now()
  }

  // ---- drawing ----
  const eye = { x: 0, y: 0, tx: 0, ty: 0 }
  const hand = { x: 0, y: 0, on: 0 }
  function draw() {
    const y = scrollY, a = st.all, p = pts.all
    const from = Math.min(y - pad, page - tall)
    canvas.style.transform = `translateY(${from}px)`
    const low = from - 700, high = from + tall + 200
    let first = points, last = 0
    for (let i = 0; i < points; i++) if (p[i * 13 + 1] > low && p[i * 13 + 1] < high) { if (i < first) first = i; last = i }
    const rings = first < last ? [starts[first], starts[last + 1] - starts[first]] : [0, 0]

    gl.bindBuffer(gl.ARRAY_BUFFER, instances)
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, inst.all.subarray(0, a[210] * 16))
    gl.bindBuffer(gl.ARRAY_BUFFER, labels)
    gl.bufferSubData(gl.ARRAY_BUFFER, 0, text.all.subarray(0, a[211] * 16))

    const sun = [.38, .64]
    const box = [-top * sun[0] * .5 - 40, from - 60, W + top * sun[0] * .5 + 120, tall + top * sun[1] * .6 + 120]
    const use = (q, dark) => {
      gl.useProgram(q.p)
      if (q.frame !== draws) {
        q.frame = draws
        gl.uniform4f(q.u('uEye'), W / 2 + eye.x, y + H / 2 + eye.y, depth, 0)
        gl.uniform4f(q.u('uBox'), 0, from, W, tall)
        gl.uniform4f(q.u('uSun'), sun[0], sun[1], 0, top)
        gl.uniform4f(q.u('uSunBox'), ...box)
        gl.uniform4fv(q.u('uBand'), bands)
        gl.uniform1f(q.u('uBall'), a[0])
        gl.uniform1f(q.u('uWide'), Math.min(38, W * .035))
        gl.uniform1i(q.u('uShadow'), 1)
        gl.uniform1i(q.u('uText'), 0)
      }
      gl.uniform1i(q.u('uShadowPass'), dark)
    }
    const solids = (part, track, dark) => {
      use(part, dark)
      gl.bindVertexArray(partMesh)
      gl.drawElementsInstanced(gl.TRIANGLES, partCount, gl.UNSIGNED_INT, 0, a[210])
      if (!rings[1]) return
      use(track, dark)
      gl.bindVertexArray(trackMesh)
      gl.drawElements(gl.TRIANGLES, rings[1], gl.UNSIGNED_INT, rings[0] * 4)
    }
    draws++
    gl.enable(gl.DEPTH_TEST)
    gl.disable(gl.BLEND)
    gl.depthMask(true)
    gl.activeTexture(gl.TEXTURE1)
    gl.bindTexture(gl.TEXTURE_2D, null)
    gl.bindFramebuffer(gl.FRAMEBUFFER, dark)
    gl.viewport(0, 0, SHADE, SHADE)
    gl.clear(gl.DEPTH_BUFFER_BIT)
    solids(all.partDark, all.trackDark, 1)

    gl.bindFramebuffer(gl.FRAMEBUFFER, null)
    gl.bindTexture(gl.TEXTURE_2D, shadow)
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.clearColor(0, 0, 0, 0)
    gl.clear(gl.COLOR_BUFFER_BIT | gl.DEPTH_BUFFER_BIT)
    solids(all.part, all.track, 0)
    gl.enable(gl.BLEND)
    gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
    gl.depthMask(false)
    use(all.wall, 0)
    gl.bindVertexArray(none)
    gl.drawArrays(gl.TRIANGLE_STRIP, 0, 4)
    if (a[211]) {
      use(all.label, 0)
      gl.bindVertexArray(labelMesh)
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, a[211])
    }
  }

  // Too slow here: draw fewer points rather than fewer pictures. If that does not help it was not
  // the points, and once there is time again the picture gets sharp again.
  const STEP = .8
  let gaps = [], tried = 0, waitUntil = 0, well = 0, raised = -1e9, patience = 5000
  function watch(gap, now) {
    waitUntil ||= now + 3000
    if (gap > 250 || now < waitUntil) { gaps = []; tried = 0; well = now; return }
    gaps.push(gap)
    if (gaps.length < 40) return
    const mid = gaps.sort((a, b) => a - b)[20]; gaps = []
    if (mid >= 18.5) well = now
    if (tried) {
      if (mid > tried * .88) { sharp = Math.min(1, sharp / STEP); waitUntil = now + 30000 }
      tried = 0
    } else if (mid > 23 && sharp > .5) {
      if (now - raised < 6000) patience = Math.min(60000, patience * 4)
      tried = mid; sharp *= STEP
    } else if (sharp < 1 && now - well > patience) { sharp = Math.min(1, sharp / STEP); raised = well = now } else return
    size()
  }

  // ---- only while something moves ----
  let draws = 0, asked = 0, was = 0, rolling = false
  const wake = () => { if (!asked) asked = requestAnimationFrame(tick) }
  function tick(now) {
    asked = 0
    const gap = now - was
    const dt = rolling ? gap / 1000 : 1 / 60
    was = now
    const still = calm.matches
    const k = still ? 1 : 1 - Math.exp(-dt * 7)
    eye.x += (eye.tx - eye.x) * k
    eye.y += (eye.ty - eye.y) * k
    const f = fin.all
    f[0] = scrollY; f[1] = dt; f[3] = hand.x; f[4] = hand.y + scrollY; f[9] = +still; f[10] = hand.on
    const moving = run.z_frame(...pass(inp, fin, pts, parts, balls, st, inst, text))
    draw()
    if (rolling && now - built > 600) watch(gap, now)
    rolling = !!moving || Math.abs(eye.tx - eye.x) + Math.abs(eye.ty - eye.y) > .4
    if (rolling) wake()
  }
  const link = (id) => (fin.all[7] = id, wake())
  for (const el of $('[data-key]')) {
    const id = +el.dataset.key
    el.addEventListener('pointerenter', () => link(id))
    el.addEventListener('focus', () => link(id))
    for (const e of ['pointerleave', 'blur']) el.addEventListener(e, () => { fin.all[8] = 0; link(0) })
    el.addEventListener('pointerdown', () => { fin.all[8] = 1; link(id) })
    addEventListener('pointerup', () => { fin.all[8] = 0; wake() })
  }
  addEventListener('scroll', wake, { passive: true })
  addEventListener('pointermove', (e) => {
    hand.x = e.clientX; hand.y = e.clientY; hand.on = 1
    if (!calm.matches && e.pointerType === 'mouse') { eye.tx = (e.clientX / W - .5) * W * .16; eye.ty = (e.clientY / H - .5) * H * .16 }
    wake()
  }, { passive: true })
  document.addEventListener('pointerleave', () => { hand.on = 0 })
  calm.addEventListener('change', wake)

  let waiting = 0
  new ResizeObserver(() => {
    clearTimeout(waiting)
    waiting = setTimeout(() => {
      if (html.clientWidth === W && html.scrollHeight === page) return
      measure()
      wake()
    }, 120)
  }).observe(document.body)
  measure()
  wake()
  html.dataset.ready = ''

  // Lilly comes when everything else is done. `at`: where a point of the machine is seen on the page.
  const stage = {
    anyway: location.search.includes('3d'),
    get calm() { return calm.matches },
    lit: () => st.all[213] === 18,
    at(x, y, z) {
      const w = (depth - z) / depth, ex = W / 2 + eye.x, ey = scrollY + H / 2 + eye.y
      return [(x - ex) / w + ex, (y - ey) / w + ey]
    },
    poke(link, mark) { const f = fin.all; if (f[11] !== link || f[12] !== mark) { f[11] = link; f[12] = mark; wake() } },
  }
  const idle = window.requestIdleCallback || ((f) => setTimeout(f, 600))
  idle(() => import('./lilly.js').then((m) => m.lilly(stage)).catch((e) => console.info('Zoop: Lilly is out.', e)))
}
