import fs from 'fs'
const {instance:{exports:e}}=await WebAssembly.instantiate(fs.readFileSync(new URL('./public/run.wasm',import.meta.url)),{})
e.__wasm_call_ctors?.()
const F=n=>{const p=e.blood_alloc(n*4,16)>>>0;return{p,n,get a(){return new Float32Array(e.memory.buffer,p,n)},get u(){return new Uint32Array(e.memory.buffer,p,n)}}}
const inp=F(400),fin=F(16),raw=F(8*24000),pts=F(13*5000),parts=F(32*160),st=F(256),balls=F(8*320),inst=F(16*640),text=F(16*80),tv=F(8*25*5000),ti=F(6*25*5000),sv=F(6*520),si=F(3200)
for(const b of [inp,fin,raw,pts,parts,st,balls,inst,text])b.a.fill(0)
const W=1440,H=900,doc=9300
const R=[[60,110,1320,420],[60,1750,1320,540],[0,0,0,0],[760,3900,600,560],[60,4800,640,450],[760,5700,600,560],[60,2700,640,1100],[800,1100,520,520],[740,6800,104,104],[740,7000,104,104],[740,7300,104,104],[0,8800,1440,480],[80,760,240,64],[340,760,260,64],[60,7950,240,64],[320,7950,260,64]]
const a=inp.a;a[0]=W;a[1]=H;a[3]=doc;a[4]=doc-H
R.forEach((r,i)=>a.set(r,16+i*4)); for(let i=0;i<24;i++)a.set([0,0,1,1,4],160+i*5)
console.log('shape',e.z_shape(sv.p,sv.n,si.p,si.n))
let t=performance.now();const n=e.z_build(inp.p,inp.n,raw.p,raw.n,pts.p,pts.n,parts.p,parts.n,st.p,st.n,balls.p,balls.n);console.log('points',n,'build ms',performance.now()-t)
t=performance.now();console.log('track idx',e.z_track(pts.p,pts.n,st.p,st.n,tv.p,tv.n,ti.p,ti.n),performance.now()-t,'ms')
console.log('parts',st.a[7],'knots',st.a[8],'balls',st.a[200],Array.from(st.a.slice(80,80+3*st.a[8])).map(x=>x|0).join(' '))
let active;for(let i=0;i<260;i++){fin.a[0]=0;fin.a[1]=1/60;active=e.z_frame(inp.p,inp.n,fin.p,fin.n,pts.p,pts.n,parts.p,parts.n,balls.p,balls.n,st.p,st.n,inst.p,inst.n,text.p,text.n)}
console.log('after intro active',active,'s',st.a[0],'ball',Array.from(st.a.slice(214,217)),'inst',st.a[210],'text',st.a[211])
for(let y=0;y<=doc-H;y+=(doc-H)/16){for(let i=0;i<40;i++){fin.a[0]=y;active=e.z_frame(inp.p,inp.n,fin.p,fin.n,pts.p,pts.n,parts.p,parts.n,balls.p,balls.n,st.p,st.n,inst.p,inst.n,text.p,text.n)}
console.log(y|0,'ball on screen y',(st.a[215]-y)|0,'x',st.a[214]|0,'z',st.a[216]|0,'on',st.a[213],'inst',st.a[210],'active',active)}
t=performance.now();for(let i=0;i<120;i++){fin.a[10]=1;fin.a[3]=300+i*5;fin.a[4]=doc-150;e.z_frame(inp.p,inp.n,fin.p,fin.n,pts.p,pts.n,parts.p,parts.n,balls.p,balls.n,st.p,st.n,inst.p,inst.n,text.p,text.n)}console.log('pit frame ms',(performance.now()-t)/120, 'trap', e.__blood_last_trap_ptr?.())
