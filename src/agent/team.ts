// One board belongs to the helper workspace, shared across CLI and MCP clients.
// Names coordinate cooperative callers. Only the host can grant access.
type Obj = Record<string, unknown>;
type Lease = {agent:string; task?:string; idle:number; until:number; active:number};
const WINDOW = /^(?!screen$|job:)[A-Za-z0-9][A-Za-z0-9_.:-]{0,127}$/;
const RESOURCE = /^(?:screen|job:[A-Za-z0-9_.-]{1,48})$/;
export function worker(value: unknown): string {
  if (value === undefined) return '';
  if (typeof value !== 'string' || !/^[A-Za-z0-9][A-Za-z0-9_.-]{0,31}$/.test(value))
    throw Error('Use a short agent name with letters, digits, dots, underscores or hyphens.');
  return value;
}
/** A window stays with an agent for so long after its last step. */
const REST = 20_000;
/** A rule of the user runs because of what they did just now. It does not wait until an agent that
 * does nothing in the window at the moment has rested. What one claimed stays its own. */
const first = (agent:string,l:Lease) => /^(?:[\w-]+\.[0-9a-f]{3}\.)?routine$/.test(agent) && !l.active && l.idle<=REST;
export class TeamBusy extends Error {}
export class Team {
  private leases = new Map<string,Lease>();
  /** When each agent last used a window. */
  private used = new Map<string,Map<string,number>>();
  private waiting = new Set<()=>void>();
  private epoch = 0;
  constructor(private now = ()=>performance.now()) {}
  reset(){
    this.epoch++;
    this.leases.clear();
    this.used.clear();
    this.notify();
  }
  private notify(){ for(const wake of [...this.waiting]) wake(); }
  private expire(){
    const now = this.now();
    for(const [key,l] of this.leases) if(!l.active && l.until<=now)this.leases.delete(key);
  }
  private info(resource:string,l:Lease){
    return {resource,agent:l.agent||'unlabelled',task:l.task,busy:l.active>0,
      expiresInMs:l.active?null:Math.max(0,Math.ceil(l.until-this.now()))};
  }
  owner(key:string){
    this.expire();
    const l=this.leases.get(key)??this.leases.get('screen');
    return l && this.info(this.leases.has(key)?key:'screen',l);
  }
  private conflict(agent:string,keys:string[]){
    this.expire();
    for(const [key,l] of this.leases){
      if(l.agent===agent||first(agent,l))continue;
      if(keys.includes(key) || (key==='screen' && keys.some(k=>WINDOW.test(k))) ||
        (keys.includes('screen') && WINDOW.test(key))) return this.info(key,l);
    }
  }
  /** What other agents hold right now. */
  others(agent:string){
    this.expire();
    return [...this.leases].filter(([,l])=>l.agent!==agent).map(([k])=>k);
  }
  /** Windows another agent used a while ago. Pages in them can be of its work. */
  shared(agent:string){
    const since=this.now()-600_000;
    return [...this.used].filter(([,by])=>[...by].some(([a,at])=>a!==agent&&at>since)).map(([k])=>k);
  }
  /** Lets go of everything this agent does not use this very moment. */
  free(agent:string){
    for(const [k,by] of this.used)if(by.delete(agent)&&!by.size)this.used.delete(k);
    for(const [k,l] of this.leases)if(l.agent===agent&&!l.active)this.leases.delete(k);
    this.notify();
  }
  checkFocus(agent:string){
    this.expire();
    const l=this.leases.get('screen');
    if(l && l.agent!==agent && !first(agent,l))this.busy(this.info('screen',l));
  }
  private busy(owner:ReturnType<Team['info']>):never{
    const who=owner.agent!=='unlabelled'?`Another agent (${owner.agent})`:'Another agent';
    throw new TeamBusy(JSON.stringify({ok:false,code:'RESOURCE_BUSY',delivered:false,owner,
      error:{code:'RESOURCE_BUSY',message:`${who} is using ${owner.resource}. Nothing was sent.`},
      next:'Nothing was sent. Work elsewhere or claim with waitMs. Take a fresh snapshot after handoff.'}));
  }
  private reserve(agent:string,keys:string[],manual:boolean,task?:string){
    const owner=this.conflict(agent,keys);
    if(owner)this.busy(owner);
    if(this.leases.size+keys.filter(k=>!this.leases.has(k)).length>64)throw Error('Team full. Release unused claims.');
    return keys.map(k=>{
      const had=this.leases.get(k);
      const l:Lease=had?.agent===agent?had:{agent,idle:agent?REST:0,active:0,until:0};
      if(manual)l.idle=90_000;
      if(task)l.task=task;
      if(!manual)l.active++;
      l.until=this.now()+l.idle;
      this.leases.set(k,l);
      return l;
    });
  }
  // Pin every target through the entire compound request, including verification.
  scope(agent:string){
    const held=new Map<string,Lease>();
    const epoch=this.epoch;
    return {
      use:(ids:string[])=>{
        if(this.epoch!==epoch)throw Error('Session changed. Nothing was sent.');
        const fresh=[...new Set(ids)].filter(k=>!held.has(k));
        if(!fresh.length)return;
        if(fresh.some(k=>k!=='screen'&&!WINDOW.test(k)))throw Error('Invalid window ID.');
        this.reserve(agent,fresh,false).forEach((l,i)=>held.set(fresh[i],l));
        for(const k of fresh){
          const by=this.used.get(k)??new Map<string,number>();
          this.used.delete(k);
          this.used.set(k,by.set(agent,this.now()));
        }
        while(this.used.size>64)this.used.delete(this.used.keys().next().value!);
      },
      done:()=>{
        if(this.epoch!==epoch)return;
        for(const [k,l] of held){
          if(--l.active===0){
            l.until=this.now()+l.idle;
            if(!l.idle)this.leases.delete(k);
          }
        }
        if(held.size)this.notify();
      }
    };
  }
  async command(agent:string,r:Obj){
    const status=()=>{
      this.expire();
      return {ok:true,agent:agent||undefined,claims:[...this.leases].map(([k,l])=>this.info(k,l))};
    };
    if(r.team==='status')return status();
    if(!agent || (r.team!=='claim' && r.team!=='release'))throw Error('Use an agent name with claim or release.');
    const resources=r.resources===undefined?[]:r.resources;
    if(!Array.isArray(resources)||resources.length>12||!resources.every(k=>typeof k==='string'&&(WINDOW.test(k)||RESOURCE.test(k))))
      throw Error('Use up to 12 window IDs, screen or job:<label>.');
    const keys=[...new Set<string>(resources)];
    if(r.team==='release'){
      if(r.waitMs!==undefined||r.task!==undefined)throw Error('Release takes only resources.');
      const owned=[...this.leases].filter(([k,l])=>l.agent===agent&&(!keys.length||keys.includes(k)));
      if(owned.some(([,l])=>l.active))throw Error('Finish outstanding actions before release.');
      for(const [k] of owned)this.leases.delete(k);
      this.notify();
      return status();
    }
    const wait=r.waitMs??0;
    if(!keys.length||typeof wait!=='number'||!Number.isInteger(wait)||wait<0||wait>60000)throw Error('Claim needs a resource and optional waitMs from 0 to 60000.');
    const task=r.task;
    if(task!==undefined && (typeof task!=='string'||task.length>80||/[\p{C}\p{Zl}\p{Zp}]/u.test(task)))throw Error('Use a short, single-line task.');
    const until=this.now()+wait, epoch=this.epoch;
    for(;;){
      const owner=this.conflict(agent,keys);
      if(!owner)break;
      const left=until-this.now();
      if(left<=0)this.busy(owner);
      if(this.waiting.size>=8)throw Error('Too many team waiters.');
      await new Promise<void>(resolve=>{
        const wake=()=>{clearTimeout(timer);this.waiting.delete(wake);resolve();};
        const timer=setTimeout(wake,Math.min(Math.ceil(left),owner.expiresInMs??Infinity));
        this.waiting.add(wake);
      });
      if(epoch!==this.epoch)throw Error('Session changed. Claim cancelled. Recheck control and assignments.');
    }
    this.reserve(agent,keys,true,task);
    return status();
  }
}
