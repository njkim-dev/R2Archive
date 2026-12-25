import {text} from './shop.mjs'
const seq=(n,f)=>Array.from({length:n},(_,i)=>f(i))
function reader(bytes){
 let at=0
 const take=n=>{
  if(n<0||at+n>bytes.length)throw Error('truncated data')
  at+=n;return bytes.subarray(at-n,at)
 }
 const u32=()=>take(4).readUInt32LE(),u16=()=>take(2).readUInt16LE(),byte=()=>take(1)[0]
 return {take,u32,u16,byte,str:(wide=true)=>wide?new TextDecoder('utf-16le',{fatal:true}).decode(take(byte()*2)):text(take(byte())),
  floats:n=>seq(n,()=>take(4).readFloatLE()),done(){if(at!==bytes.length)throw Error('trailing data')}}
}
export function aif(bytes){
 const r=reader(bytes),magic=r.u32(),v=r.u16(),count=r.u32()
 if(magic!==0x51523daf||![2,3].includes(v)||count>256)throw Error('attachment header')
 const rows=seq(count,()=>{
  const file=r.str(),animation=r.str(),bone=r.str(false),[start,end,...rest]=r.floats(8)
  if(![start,end,...rest].every(Number.isFinite)||Math.min(start,end)<0||Math.max(start,end)>100000)throw Error('attachment transform')
  return {file,animation,bone,start,end,position:rest.slice(0,3),rotation:rest.slice(3),flags:[...r.take(v===2?6:7)]}
 })
 r.done();return rows
}
function binary(bytes){
 const r=reader(bytes),magic=r.u32(),v=r.u16(),system=r.byte(),count=r.u32()
 if(magic!==0x81523daf||v!==3||count>128)throw Error('particle header')
 const rows=seq(count,()=>{
  const name=r.str(),texture=r.str(),b=r.take(372),u=o=>b.readUInt32LE(o),f=(o,n=3)=>seq(n,i=>b.readFloatLE(o+i*4)),n=u(368)
  if(n<1||n>256)throw Error('sprite count')
  return {name,texture,format:'binary-v3',count:u(96),interval:f(100,1)[0],position:f(0),min_position:f(12),max_position:f(24),
   position_scale:f(36),min_direction:f(52),max_direction:f(64),gravity:f(84),lifetime:f(108,2),velocity:f(116,2),
   colors:[124,140,156].map(o=>f(o,4)),sizes:[176,192,208].map(o=>f(o,4)),midpoint:f(284,1)[0],uv_fps:u(288),
   uv:seq(n,()=>r.floats(4)),additive:u(360)===1,angular_velocity:f(276,1)[0],acceleration:[0,0,0],
   source_flags:{system,loop:u(104),render:u(356),sprite:u(364)},
   approximations:['binary emission interval uses source ticks','engine random-mode, axis and render flags']}
 })
 r.done();return rows
}
function xml(bytes){
 let source
 try{source=new TextDecoder('utf8',{fatal:true}).decode(bytes)}catch{source=text(bytes)}
 if(/<!DOCTYPE|<!ENTITY/i.test(source))throw Error('unsupported XML')
 const parts=[...source.replace(/<!--.*?-->/gs,'').matchAll(/<Particle\b[^>]*>(.*?)<\/Particle>/gs)]
 if(!parts.length||parts.length>128)throw Error('particle layers')
 return parts.map(([,body],i)=>{
  const read=name=>new RegExp('<'+name+'>([^<]*)</'+name+'>').exec(body)?.[1]?.trim()??''
  function vec(name,def=[0,0,0]){return read(name).match(/[-+]?(?:\d*\.\d+|\d+)(?:[eE][-+]?\d+)?/g)?.map(Number)??def}
  const val=(key,d=0)=>vec(key,[d])[0],size=a=>[a[0],a[0],a[1],a[1]]
  const start=vec('MinColor',[1,1,1,1]),end=vec('MaxColor',[1,1,1,1]),s=vec('StartSize',[.03,.03,.03]),t=vec('EndSize',[.03,.03,.03])
  return {name:'Particle'+i,texture:read('Texture').replaceAll('&amp;','&'),format:'xml',count:Math.trunc(val('Num',1)),interval:val('Term',.1),
   legacy_loop:Math.trunc(val('Loop')),position:vec('Translate'),min_position:vec('MinPos'),max_position:vec('MaxPos'),position_scale:[1,1,1],
   min_direction:vec('MinDir'),max_direction:vec('MaxDir'),gravity:vec('Gravity'),lifetime:[val('MinLifetime',1),val('MaxLifetime',1)],
   velocity:[val('MinVelocity'),val('MaxVelocity')],colors:[start,end,val('FadeOut',1)?[...end.slice(0,3),0]:end],
   sizes:[size(s),size(s.map((x,k)=>(x+t[k])/2)),size(t)],midpoint:.5,uv_fps:10,uv:[[0,0,1,1]],additive:Math.trunc(val('DestBlend',2))===2,
   axis:vec('Axis'),angular_velocity:val('LocalAngle'),acceleration:vec('Accel'),approximations:['legacy axis orbit and random-mode flags']}
 })
}
export function pfx(bytes){
 const rows=bytes.subarray(0,512).toString().trimStart().startsWith('<')?xml(bytes):binary(bytes)
 for(const r of rows){
  if(r.count<0||r.count>100000||!r.texture||Math.min(...r.lifetime)<=0||!Number.isFinite(r.interval)||r.interval<0)throw Error('invalid parameters')
  for(const key of ['position','min_position','max_position','position_scale','min_direction','max_direction','gravity','lifetime','velocity','acceleration','colors','sizes','uv']){
   if(!r[key].flat().every(n=>Math.abs(n)<1e7))throw Error('nonfinite parameter')
  }
 }
 return rows
}
