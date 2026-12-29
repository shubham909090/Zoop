// Carves Lilly away from the page, so that scrolling never waits for it. The coarse shape comes
// first and is good enough to start with; finer ones follow.
const LEVELS = [1, 1.7, 2.7, 4.2] // how rough; the first is the finest

async function carve() {
  const { instance: { exports: run } } = await WebAssembly.instantiateStreaming(fetch('lilly.wasm'), {})
  run.__wasm_call_ctors?.()
  const V = 14 * 40000, O = 240000, verts = run.blood_alloc(V * 4, 16) >>> 0, order = run.blood_alloc(O * 4, 16) >>> 0
  for (const level of [3, 2, 1, 0]) {
    const count = run.z_carve(LEVELS[level], verts, V, order, O)
    const used = Uint16Array.from(new Uint32Array(run.memory.buffer, order, count)), v = new Float32Array(run.memory.buffer, verts, V)
    let n = 0
    for (const i of used) if (i >= n) n = i + 1
    // 20 bytes a corner in place of 56: place (and whether it is a whisker), the way it faces, bones, shares.
    const data = new ArrayBuffer(n * 20), s16 = new Int16Array(data), s8 = new Int8Array(data), u8 = new Uint8Array(data)
    for (let i = 0; i < n; i++) {
      const o = i * 14, long = Math.hypot(v[o + 3], v[o + 4], v[o + 5]) || 1
      for (let k = 0; k < 3; k++) { s16[i * 10 + k] = Math.round(v[o + k] / 2 * 32767); s8[i * 20 + 8 + k] = Math.round(v[o + 3 + k] / long * 127) }
      s16[i * 10 + 3] = long > 1.5 ? 32767 : 0
      for (let k = 0; k < 4; k++) { u8[i * 20 + 12 + k] = v[o + 6 + k]; u8[i * 20 + 16 + k] = Math.round(v[o + 10 + k] * 255) }
    }
    postMessage({ level, corners: data, order: used.buffer }, [data, used.buffer])
  }
}
carve().catch((e) => postMessage({ error: String(e) }))
