// Watch v1 runs on the authenticated session only. Each request authorizes
// exactly one ephemeral JPEG. There is no background push queue to drain.
import {validPCM} from './listen';
type AudioReply={sound?:true;pcm?:string};
export type WatchMessage =
  | {t:'watch'; id:number; width:number; listen?:true}
  | {t:'watched'; id:number; jpeg:string; sound?:true; pcm?:string}
  | {t:'watched'; id:number; error:'busy'|'off'|'unavailable'};

export const MAX_JPEG = 131072;
export const widths = [640, 960, 1280];

export function watchRequest(m:Record<string,unknown>):m is Extract<WatchMessage,{t:'watch'}> {
  return m.t==='watch' && typeof m.id==='number' && Number.isInteger(m.id) &&
    m.id>0 && m.id<=2147483647 && typeof m.width==='number' && widths.includes(m.width) &&
    (m.listen===true ? Object.keys(m).length===4 : !('listen' in m) && Object.keys(m).length===3);
}

// Bound dimensions before invoking the platform decoder. Only baseline or
// progressive JPEG, with a single frame header before the first scan.
export function watchJPEG(value:unknown):value is string {
  if(typeof value!=='string' || value.length>MAX_JPEG || value.length%4 ||
     !/^\/9j[A-Za-z0-9+/]*={0,2}$/.test(value)) return false;
  const size=jpegSize(Uint8Array.from(atob(value),c=>c.charCodeAt(0)));
  return !!size && size[0]<=1280 && size[1]<=1080;
}
export function jpegSize(raw:Uint8Array):[number,number]|undefined{
  const end=raw.length;
  if(raw[0]!==0xff || raw[1]!==0xd8 || raw[end-2]!==0xff || raw[end-1]!==0xd9)return;
  const word=(i:number)=>raw[i]*256+raw[i+1];
  let found:[number,number]|undefined;
  for(let i=2;i+4<end;){
    if(raw[i++]!==255)return;
    while(raw[i]===255)i++;
    const marker=raw[i++];
    const length=word(i);
    if(length<2 || i+length>end)return;
    if(marker===0xda)return found;
    if(marker>=0xc0 && marker<=0xcf && marker!==0xc4){
      if(found || (marker!==0xc0 && marker!==0xc2) || length<8)return;
      const w=word(i+5),h=word(i+3);
      if(!w || !h)return;
      found=[w,h];
    }
    i+=length;
  }
}

export class WatchHost {
  private generation=0;
  private pending=false;
  private lastId=0;
  private nextAt=0;
  constructor(private capture:(width:number)=>Promise<string|undefined>,private congested=()=>false,private audio?:(listen:boolean)=>Promise<AudioReply>) {}
  cancel(){this.generation++;}
  async answer(message:Record<string,unknown>):Promise<WatchMessage|undefined>{
    if(!watchRequest(message) || message.id<=this.lastId)return;
    const {id,width}=message;
    this.lastId=id;
    if(this.pending || performance.now()<this.nextAt || this.congested())return {t:'watched',id,error:'busy'};
    const token=this.generation;
    this.pending=true;
    this.nextAt=performance.now()+100;
    try{
      const jpeg=await this.capture(width);
      if(token!==this.generation || !jpeg)return {t:'watched',id,error:'off'};
      if(this.congested())return {t:'watched',id,error:'busy'};
      if(jpeg.length<=MAX_JPEG){
        const extra=await this.audio?.(message.listen===true).catch(()=>undefined);
        if(token!==this.generation)return {t:'watched',id,error:'off'};
        if(this.audio && this.congested())return {t:'watched',id,error:'busy'};
        const reply:WatchMessage={t:'watched',id,jpeg};
        if(extra?.sound===true){
          reply.sound=true;
          if(message.listen===true && validPCM(extra.pcm))reply.pcm=extra.pcm;
        }
        return reply;
      }
    }catch{/* Never forward a local error, path or data. */}
    finally{this.pending=false;}
    return {t:'watched',id,error:'unavailable'};
  }
}
