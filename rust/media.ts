import { VideoStream } from '../src/main/videoStream';

type Emit = (channel: string, payload: unknown) => void;
const CHUNK = 192 * 1024;
function encode(data: Uint8Array) {
  let s = '';
  for (let i = 0; i < data.length; i += 8192) s += String.fromCharCode(...data.subarray(i, i + 8192));
  return btoa(s);
}
export class Media {
  private format?: 'avc1' | 'mp4';
  private stream: VideoStream;
  private pending?: { id: string; finish: (data: any) => void };
  private clip?: { frame: string; bytes: Uint8Array; index: number };
  constructor(
    private emit: Emit,
    changed: () => void,
  ) {
    this.stream = new VideoStream((action, id) => emit('visual:video', { action: action==='start-mp4'?'start':action, id, format: this.format }), changed);
  }
  hold(held: boolean) {
    this.pending?.finish(null);
    this.clip = undefined;
    this.stream.handoff(held);
  }
  stop() {
    this.hold(true);
    this.stream.reset();
  }
  private audio=false;
  sources(on:boolean){ this.audio=on; }
  allow(on: boolean, audio=false) {
    this.audio=on && audio;
    this.stream.allow(on);
  }
  push(id: string, data: unknown) {
    return this.stream.push(id, data);
  }
  deliver(id: string, data: unknown) {
    if (this.pending?.id === id) this.pending.finish(data);
  }
  async run(r: any) {
    const format = this.audio && this.stream.allowed ? 'mp4' : r.format === 'mp4' ? (r.avcSamples === true ? 'avc1' : 'mp4') : undefined;
    if (r.action === 'beginVideo') {
      if (this.pending || this.stream.recording) throw Error('Already recording');
      this.format = format;
      return {...await this.stream.run(r), format: this.format};
    }
    if (r.action === 'readVideo' || r.action === 'endVideo') {
      const result = await this.stream.run(r);
      return 'done' in result && result.done ? {...result, clean:this.stream.allowed} : result;
    }
    if (this.pending) throw Error('Capture busy');
    if (r.action === 'part') {
      const c = this.clip;
      if (!c || r.frame !== c.frame || r.index !== c.index) throw Error('Stale clip');
      const offset = c.index++ * CHUNK;
      if (offset + CHUNK >= c.bytes.length) this.clip = undefined;
      return { ok: true, data: encode(c.bytes.subarray(offset, offset + CHUNK)) };
    }
    this.clip = undefined;
    const id = crypto.randomUUID().replaceAll('-', '');
    const data: any = await new Promise((resolve) => {
      const timer = setTimeout(() => this.pending?.finish(null), 20000);
      this.pending = {
        id,
        finish: (data) => {
          clearTimeout(timer);
          this.pending = undefined;
          resolve(data);
        },
      };
      this.emit('visual:take', { ...r, format, id, seconds: r.seconds ?? 5 });
    });
    if (!data) throw Error('Capture failed');
    if (!(data.bytes instanceof Uint8Array) || !data.bytes.length || data.bytes.length > 4194304)
      throw Error('Invalid capture');
    this.clip = { frame: id, bytes: data.bytes, index: 1 };
    return {
      ok: true,
      frame: id,
      format: data.format,
      parts: Math.ceil(data.bytes.length / CHUNK),
      data: encode(data.bytes.subarray(0, CHUNK)),
    };
  }
}
