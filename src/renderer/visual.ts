import { videoEncoder } from './videoEncoder';
import { encodeMovie } from './avc';
import type { HarborApi } from '../preload/preload';

const el=<T extends HTMLElement=HTMLElement>(id:string)=>document.getElementById(id) as T;
export function initVisual(api:HarborApi) {
  const toggle=el<HTMLInputElement>('a-share');
  const allow=el<HTMLInputElement>('a-video');
  const sound=el<HTMLInputElement>('a-audio');
  const mic=el<HTMLInputElement>('a-mic');
  const audioRows=(hidden:boolean)=>{el('a-audio-row').hidden=el('a-mic-row').hidden=hidden;};
  const hasAudio=()=>sound.checked||mic.checked;
  const audioLabel=()=>mic.checked?(sound.checked?'Recording · Mic + computer':'Recording · Mic on'):sound.checked?'Recording · Computer sound':'Recording · Turn off to stop';
  let switching=false;
  let audioVersion=0;
  function clearAudio(){
    audioVersion++;
    sound.checked=mic.checked=false;
    audioRows(true);
    releaseAudio();
  }
  async function watchSound(listen:boolean){
    const token=epoch,version=audioVersion;
    const active=()=>!switching && token===epoch && version===audioVersion && !held && !starting && toggle.checked && view.checked && hasAudio();
    if(!active())return {};
    try{
      const pcm=await pullAudio(listen);
      if(active())return {sound:true as const,pcm};
    }catch{
      if(active())message('Live audio unavailable. Check your audio devices and permissions.');
    }
    return {};
  }
  const readAudio=(api.visual as typeof api.visual & {nativeAudio?:(live?:boolean)=>Promise<{rate:number;pcm:string}>}).nativeAudio;
  async function configure(token:number){
    if(mic.checked)await api.visual.micPermission();
    if(token===epoch && !held)await api.visual.sources(sound.checked,mic.checked);
  }
  function releaseAudio(){}
  async function pullAudio(on:boolean){
    if(!on || !readAudio)return;
    return (await readAudio(true)).pcm;
  }
  const view=el<HTMLInputElement>('a-view');
  const label=el('video-label');
  const control=el<HTMLButtonElement>('video-control');
  const note=el('video-result');
  let active=false;
  let clock:number|undefined;
  function showResult(text:string){
    note.textContent=text;
    note.hidden=!text;
  }
  function display(state:{recording:boolean;paused?:boolean;elapsedMs:number;path?:string;interrupted?:boolean}){
    clearInterval(clock);
    active=state.recording;
    control.classList.toggle('recording',active);
    const start=Date.now()-state.elapsedMs;
    const tick=()=>{
      const seconds=Math.floor((Date.now()-start)/1000);
      control.textContent=active?'■  Stop recording · '+Math.floor(seconds/60)+':'+String(seconds%60).padStart(2,'0'):'Record session';
    };
    tick();
    if(state.paused)control.textContent='Recording paused';
    else if(active)clock=window.setInterval(tick,1000);
    showResult(active?'':state.path?(state.interrupted?'Interrupted · Partial video in History':'Video saved in History'):state.interrupted?'No video saved.':'');
  }
  api.visual.onStatus(display);
  control.onclick=async event=>{
    if(!event.isTrusted)return;
    control.disabled=true;
    const stopping=active;
    try{display(await api.visual.command(stopping?'stop':'start'));}
    catch(error){
      // A storage, transfer or encoder error does not mean permission was revoked.
      const reason=error instanceof Error ? error.message : '';
      if(stopping)showResult('Could not confirm the stop. Check recording status.');
      else if(reason.includes('Ask the owner to turn on Allow recording'))
        showResult('Ask them to turn on Allow recording.');
      else if(reason.includes('Ask the owner to choose Share screens'))
        showResult('Ask them to turn on Share screens and Allow recording.');
      else if(/History|ENOSPC|EACCES/i.test(reason))
        showResult('Check available space and access to History.');
      else showResult('Could not start recording. Check the connection and recording status.');
    }
    finally{control.disabled=false}
  };
  allow.onchange=async event=>{
    if(!event.isTrusted)return;
    if(!allow.checked && held){
      allow.disabled=true;
      message('Give back resumes screen sharing.');
    }
    if (allow.checked && !toggle.checked) {
      void begin(true);
      return;
    }
    if (starting) return; // begin() reads the final choice after the OS prompt.
    try{await api.visual.allowVideo(allow.checked,hasAudio());}
    catch{allow.checked=false;message('Turn on Share screens first.');}
  };
  sound.onchange=mic.onchange=async event=>{
    if(!event.isTrusted)return;
    const input=event.currentTarget as HTMLInputElement;
    if(held || movie || recorder || cancelClip || starting || switching){
      if(!input.checked){stop();return;}
      input.checked=false;
      message('Choose audio before recording starts.');
      return;
    }
    const token=epoch;
    audioVersion++;
    switching=true;
    try{
      await configure(token);
      if(token===epoch)message('Sharing all screens');
    }catch{
      // Turn off only the switch macOS refused; screens keep sharing.
      if(token===epoch){
        input.checked=false;
        try{
          await configure(token);
          message(input===mic?'Microphone is off for Zoop in System Settings. Turn it on there, then try again.':'Computer sound is unavailable. Check audio permissions, then try again.');
        }catch{
          stop();
          message('Sharing stopped. Check audio permissions or try without sound.');
        }
      }
    }finally{switching=false;}
  };
  let movie:{id:string;stop:()=>void;dispose:()=>void;hold:(held:boolean)=>void}|undefined;
  let held=false;
  let resuming:Promise<void>|undefined;
  let layout:import('../shared/screens').ScreenLayout|undefined;
  // The Rust runtime obtains pixels only through the native session authority.
  const native=(api.visual as typeof api.visual & {nativeFrame?:()=>Promise<string>}).nativeFrame;
  let latest:ImageBitmap|undefined;
  let fetching:Promise<void>|undefined;
  async function updateNative(){
    if(!native)return;
    if(fetching)return fetching;
    const token=epoch;
    fetching=(async()=>{
      const data=Uint8Array.from(atob(await native()),c=>c.charCodeAt(0));
      // Unlike an image's decode(), this also ends while the window is hidden or covered.
      const image=await createImageBitmap(new Blob([data],{type:'image/jpeg'}));
      if(token===epoch){latest?.close();latest=image;}
      else image.close();
    })();
    try{await fetching}finally{fetching=undefined}
  }
  const videos:HTMLVideoElement[]=[];
  let renderTimer:number|undefined;
  let epoch=0;
  let starting=false;
  let last:HTMLCanvasElement|undefined;
  let recorder: MediaRecorder|undefined;
  let cancelClip:(()=>void)|undefined;
  function message(text='',warning=false){
    el('pick-status').classList.toggle('warn',warning);
    el('pick-status').hidden=!text;
    el('pick-status').textContent=text;
  }
  function reset(){
    epoch++;latest?.close();latest=undefined;
    if(!el('owner-note').hidden)toggle.disabled=allow.disabled=true;
    held=false;
    resuming=undefined;
    movie?.dispose();
    movie=undefined;
    clearAudio();
    allow.checked=false;
    starting=false;
    label.textContent='Allow recording';
    last=undefined;
    cancelClip?.();
    if(recorder?.state==='recording')recorder.stop();
    recorder=undefined;
    clearInterval(renderTimer);
    for (const video of videos.splice(0)) {
      (video.srcObject as MediaStream|null)?.getTracks().forEach(track=>track.stop());
      video.srcObject=null;
    }
    layout=undefined;
    toggle.checked=false;
    message();
  }
  const stop=()=>{reset(); void api.visual.stop();};
  // The helper asked to see the screen, and the person here said yes to that.
  api.visual.onAuto(()=>{if(!toggle.checked && !starting)void begin();});
  api.visual.onEnded(()=>{
    // A native stop acknowledgement may arrive after we displayed the failure.
    if(layout || starting || toggle.checked)reset();
  });
  // Retain only the sources the owner already picked. Disable each track and
  // suspend both drawing and encoding. Discard screenshots and short clips.
  api.visual.onHold(pause=>{
    if(!layout)return;
    if(switching || starting){stop();return;}
    const token=++epoch;latest?.close();latest=undefined;
    last=undefined;
    held=true;
    if(pause){
      resuming=undefined;
      movie?.hold(true);
      clearInterval(renderTimer);
      cancelClip?.();
      if(recorder?.state==='recording')recorder.stop();
      for(const v of videos){
        v.pause();
        (v.srcObject as MediaStream).getVideoTracks()[0].enabled=false;
      }
      if(movie)label.textContent='Recording paused';
      message(movie?'Give back resumes sharing and recording.':'Give back resumes screen sharing.');
      return;
    }
    resuming=(async()=>{
      if(native){await fetching?.catch(()=>{});await updateNative();}
      // Reattach to flush any old decoded frame before the first new draw.
      const fresh=videos.map(v=>{
        const media=v.srcObject as MediaStream;
        const track=media.getVideoTracks()[0];
        if(track.readyState!=='live')throw Error('Display ended');
        v.srcObject=null;
        track.enabled=true;
        v.srcObject=media;
        return v.play();
      });
      let timer:number|undefined;
      try{
        await Promise.race([Promise.all(fresh),new Promise((_,reject)=>{timer=window.setTimeout(reject,4000)})]);
      }finally{clearTimeout(timer);}
      if(token!==epoch)return;
      held=false;
      movie?.hold(false);
      if(movie)label.textContent=audioLabel();
      message('Sharing all screens');
    })().catch(()=>{
      if(token===epoch)stop();
    });
  });
  api.visual.onRunning(text=>{
    el('run-now').hidden=!text;
    el('run-now').textContent=text?'Running · '+text:'';
  });
  toggle.onchange=event=>{
    if(!event.isTrusted)return;
    if(!toggle.checked){stop();return;}
    void begin();
  };
  async function begin(record=false,audio=false,microphone=false){
    if(toggle.disabled || starting)return;
    const current=++epoch;
    starting=true;
    if(!view.checked){view.checked=true;view.dispatchEvent(new Event('change'));}
    allow.checked=record;
    audioRows(false);
    sound.checked=audio;
    mic.checked=microphone;
    toggle.checked=true;
    message('Starting screen sharing…');
    try {
      const next=await api.visual.arm();
      if(current!==epoch)return;
      layout=next;
      if(native)await updateNative();
      else for (const _tile of next.tiles) {
        const media=await navigator.mediaDevices.getDisplayMedia({audio:false,video:{frameRate:{ideal:12,max:15},width:{max:1920},height:{max:1080}}});
        if(current!==epoch){media.getTracks().forEach(t=>t.stop());return;}
        const video=document.createElement('video');
        videos.push(video);
        video.muted=true;
        video.srcObject=media;
        const track=media.getVideoTracks()[0];
        if(!track||track.getSettings().displaySurface==='window')throw Error();
        track.onended=()=>{if(videos.includes(video))stop();};
      }
      await Promise.all(videos.map(v=>v.play()));
      if(current!==epoch)return;
      await api.visual.started();
      if(current===epoch && hasAudio())await configure(current);
      if(current!==epoch)return;
      starting=false;
      if(allow.checked)await api.visual.allowVideo(true,hasAudio());
      if(current===epoch){
        el('a-screen-permission').hidden=true;
        message('Sharing all screens');
      }
    }catch{
      if(current!==epoch)return;
      const withSound=hasAudio();
      reset();
      const token=epoch;
      await api.visual.stop().catch(()=>{});
      if(token!==epoch || !el('owner-note').hidden)return;
      const mac=(await api.config().catch(()=>undefined))?.platform==='darwin';
      const missing=mac && await api.accessibility.screen().catch(()=>'unknown')!=='granted';
      if(token!==epoch || !el('owner-note').hidden)return;
      el('a-screen-permission').hidden=!missing;
      if(missing){
        message();
        el('a-screen-permission').scrollIntoView({block:'nearest'});
      }else{
        message(withSound?'Check audio permissions or try sharing without sound.'
          :!view.checked?'Turn on See your windows first.'
          :'Could not start sharing. Check your displays and try again.',true);
      }
    }
  }
  function frame(c=document.createElement('canvas')){
    if(held||!layout||(!native&&videos.length!==layout.tiles.length))throw Error();
    if(c.width!==layout.width)c.width=layout.width;
    if(c.height!==layout.height)c.height=layout.height;
    const ctx=c.getContext('2d')!;
    ctx.fillStyle='black';ctx.fillRect(0,0,c.width,c.height);
    if(native){
      if(!latest)throw Error();
      ctx.drawImage(latest,0,0);
      const token=epoch;
      if(!fetching)void updateNative().catch(()=>{if(token===epoch)stop()});
      return c;
    }
    for(const [i,t] of layout.tiles.entries()){
      const video=videos[i];
      if(video.readyState<2 || !video.videoWidth || (video.srcObject as MediaStream).getVideoTracks()[0].muted)throw Error();
      ctx.drawImage(video,t.x,0,t.width,t.height);
    }
    return c;
  }
  function same(before:HTMLCanvasElement,after:HTMLCanvasElement,x:number,y:number){
    if(before.width!==after.width||before.height!==after.height||x>=before.width||y>=before.height)return false;
    const region=(c:HTMLCanvasElement)=>c.getContext('2d')!.getImageData(x-20,y-20,41,41).data;
    const a=region(before),b=region(after);
    let changed=0;
    for(let i=0;i<a.length;i+=4)
      if(Math.abs(a[i]-b[i])+Math.abs(a[i+1]-b[i+1])+Math.abs(a[i+2]-b[i+2])>36)changed++;
    return changed<34;
  }
  // One encoder stays alive across a handoff. Photo/point use separate canvases,
  // so video never consumes or replaces the last clickable frame.
  api.visual.onVideo(({action,id,format})=>{
    if(action!=='start'){
      if(movie?.id!==id)return;
      if(action==='stop')movie.stop();
      else {
        movie.dispose();movie=undefined;
        // Never turn a switch back on here. The owner may already have revoked it.
        if(action==='reset'){
          allow.checked=false;
          if(held)allow.disabled=true;
        }
        label.textContent='Allow recording';
      }
      return;
    }
    if(held&&resuming){void resuming.then(()=>{if(!held)startMovie(id,format);else void api.visual.videoData(id,'failed');});return;}
    // A newly requested movie must never begin with a cached frame from an earlier capture.
    if(native){
      const token=epoch;
      void refresh().then(()=>{
        if(token===epoch&&!held)startMovie(id,format);
        else void api.visual.videoData(id,'failed');
      }).catch(()=>api.visual.videoData(id,'failed'));
    }else startMovie(id,format);
  });
  function startMovie(id:string,format?:'avc1'|'mp4'){
    if(held||switching||!allow.checked||!layout||movie){void api.visual.videoData(id,'failed');return;}
    let stream:MediaStream|undefined;
    try{
      const canvas=frame();
      if(native && (format==='avc1'||hasAudio())){
        movie={id,...encodeMovie(canvas,()=>frame(canvas),data=>{
          if(data==='failed' && hasAudio())message('Recording stopped. Check audio permissions or try without sound.');
          return api.visual.videoData(id,data);
        },Infinity,hasAudio()?readAudio:undefined)};
        label.textContent=audioLabel();
        return;
      }
      stream=canvas.captureStream(12);
      const encoder=videoEncoder(stream,format==='mp4');
      let disposed=false;
      const stop=()=>{if(encoder.state!=='inactive')encoder.stop();};
      const dispose=()=>{
        disposed=true;
        clearInterval(draw);
        stop();
        stream?.getTracks().forEach(track=>track.stop());
      };
      const fail=()=>{
        if(disposed)return;
        dispose();
        void api.visual.videoData(id,'failed').catch(()=>{});
      };
      const draw=setInterval(()=>{if(!held)try{frame(canvas)}catch{fail()}},1000/12);
      movie={id,stop,dispose,hold(pause){
        if(disposed)return;
        if(pause && encoder.state==='recording')encoder.pause();
        if(!pause && encoder.state==='paused'){
          frame(canvas);
          encoder.resume();
        }
      }};
      label.textContent=audioLabel();
      let pending=Promise.resolve();
      let queued=0;
      encoder.onstart=()=>{if(!disposed)void api.visual.videoData(id,'started').catch(fail);};
      encoder.ondataavailable=event=>{
        if(disposed||!event.data.size)return;
        queued+=event.data.size;
        if(queued>3*1024*1024){fail();return;}
        pending=pending.then(async()=>{
          if(disposed)return;
          const data=new Uint8Array(await event.data.arrayBuffer());
          if(!disposed && !await api.visual.videoData(id,data))dispose();
          queued-=data.length;
        }).catch(fail);
      };
      encoder.onerror=fail;
      encoder.onstop=()=>{
        clearInterval(draw);
        stream?.getTracks().forEach(track=>track.stop());
        void pending.then(()=>{if(!disposed)return api.visual.videoData(id,'done');}).catch(fail);
      };
      encoder.start(750);
    }catch{
      stream?.getTracks().forEach(track=>track.stop());
      movie?.dispose();
      if(hasAudio())message('Recording failed. Check audio permissions or try without sound.');
      allow.checked=false;
      label.textContent='Allow recording';
      void api.visual.videoData(id,'failed');
    }
  }
  function avcClip(seconds:number){
    return new Promise<Uint8Array>((resolve,reject)=>{
      const canvas=frame();
      const packets:Uint8Array<ArrayBuffer>[]=[];
      let total=0;
      let end:number,timeout:number;
      const close=()=>{
        clearTimeout(end);clearTimeout(timeout);
        encoder.dispose();
        cancelClip=undefined;
      };
      const abort=()=>{close();reject(Error('Clip interrupted'));};
      const encoder=encodeMovie(canvas,()=>frame(canvas),async data=>{
        if(data==='done'){
          close();
          resolve(new Uint8Array(await new Blob(packets).arrayBuffer()));
        }else if(data==='failed')abort();
        else if(typeof data!=='string'){
          total+=data.length;
          if(total>4194304){abort();return false;}
          packets.push(new Uint8Array(data));
        }
        return true;
      },seconds*1000,hasAudio() && allow.checked?readAudio:undefined);
      cancelClip=abort;
      end=window.setTimeout(()=>encoder.stop(),seconds*1000);
      timeout=window.setTimeout(abort,seconds*1000+4000);
    });
  }
  async function clip(seconds:number,format?:string){
    const canvas=frame();
    const stream=canvas.captureStream(12);
    const r=recorder=videoEncoder(stream,format==='mp4');
    const timerId=renderTimer=window.setInterval(()=>{
      try{frame(canvas);}catch{if(r.state==='recording')r.stop();}
    },1000/12);
    try {
    const blobs:Blob[]=[];
    await new Promise<void>((resolve,reject)=>{
      let bytes=0;
      const finish=()=>{if(r.state==='recording')r.stop();};
      const timer=setTimeout(finish,seconds*1000);
      r.ondataavailable=e=>{
        bytes+=e.data.size;
        if(bytes>4194304){finish();reject(Error());return;}
        blobs.push(e.data);
      };
      r.onerror=()=>{clearTimeout(timer);reject(Error());};
      r.onstop=()=>{clearTimeout(timer);resolve();};
      r.start(250);
    });
    return new Uint8Array(await new Blob(blobs).arrayBuffer());
    } finally {
      clearInterval(timerId);
      stream.getTracks().forEach(t=>t.stop());
      if(recorder===r)recorder=undefined;
    }
  }
  // After a focus change the track can still be displaying the previous app.
  // Wait at most two video ticks; static desktops may not emit a new frame.
  async function refresh() {
    if(native){await fetching;await updateNative();return;}
    await Promise.all(videos.map(video=>new Promise<void>(resolve=>{
      const handle=video.requestVideoFrameCallback(()=>{clearTimeout(timer);resolve();});
      const timer=setTimeout(()=>{video.cancelVideoFrameCallback(handle);resolve();},160);
    })));
  }
  api.visual.onTake(async req=>{
    const current=epoch;
    const previous=last;
    last=undefined;
    let result:unknown=null;
    try {
      if(switching)throw Error('Audio changing');
      if(resuming)await resuming;
      if(held||current!==epoch)return;
      if(native||req.action==='photo' || (req.action==='point'||req.action==='gesture'))await refresh();
      if(current!==epoch)return;
      if(req.action==='photo'){
        const c=frame();
        let blob:Blob|null=null;
        for(const quality of [0.84,0.68,0.48,0.32]){
          blob=await new Promise<Blob|null>(resolve=>c.toBlob(resolve,'image/jpeg',quality));
          if(blob&&blob.size<=600000)break;
        }
        if(!blob)throw Error();
        result={bytes:new Uint8Array(await blob.arrayBuffer()),width:c.width,height:c.height};
        if(current===epoch)last=c;
      }else if((req.action==='point'||req.action==='gesture')&&previous){
        const currentFrame=frame();
        result={match:same(previous,currentFrame,req.x,req.y) &&
          ((req.gesture!=='drag'&&req.gesture!=='drop')||same(previous,currentFrame,req.toX,req.toY))};
      }else if(req.action==='clip'){
        result=native&&(req.format==='avc1'||(allow.checked && hasAudio()))
          ? {bytes:await avcClip(req.seconds),format:allow.checked && hasAudio()?'mp4':'avc1'}
          : {bytes:await clip(req.seconds,req.format)};
      }
    }catch{result=null;}
    if(current===epoch)await api.visual.deliver(req.id,result);
  });
  // One small, disposable image from the already authorized display tracks.
  // Never invalidate the agent's last clickable photo or use the video encoder.
  async function watch(width:number){
    const token=epoch;
    const allowed=()=>token===epoch && !held && !starting && toggle.checked && view.checked && !!layout;
    if(!allowed())return;
    if(native){
      const read=(api.visual as typeof api.visual & {nativeWatch:(width:number)=>Promise<string|null>}).nativeWatch;
      const jpeg=await read(width);
      return allowed() && jpeg ? jpeg : undefined;
    }
    const lease=await api.visual.watchEpoch();
    if(lease===null || !allowed() || !layout)return;
    const canvas=document.createElement('canvas');
    const scale=Math.min(1,width/layout.width);
    canvas.width=Math.max(1,Math.round(layout.width*scale));
    canvas.height=Math.max(1,Math.round(layout.height*scale));
    const ctx=canvas.getContext('2d',{alpha:false})!;
    ctx.scale(scale,scale);
    for(const [i,t] of layout.tiles.entries()){
      const v=videos[i];
      if(!v || v.readyState<2 || (v.srcObject as MediaStream).getVideoTracks()[0].muted)throw Error();
      ctx.drawImage(v,t.x,0,t.width,t.height);
    }
    for(const quality of [0.64,0.35]){
      const blob=await new Promise<Blob|null>(resolve=>canvas.toBlob(resolve,'image/jpeg',quality));
      if(!allowed())return;
      if(!blob || blob.size>98304)continue;
      const bytes=new Uint8Array(await blob.arrayBuffer());
      let raw='';
      for(let i=0;i<bytes.length;i+=8192)raw+=String.fromCharCode(...bytes.subarray(i,i+8192));
      if(await api.visual.watchEpoch()!==lease || !allowed())return;
      return btoa(raw);
    }
    throw Error('Live frame too large');
  }
  return Object.assign(begin,{watch,watchSound});
}
