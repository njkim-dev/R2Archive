import path from 'node:path'
import {readFileSync,readdirSync} from 'node:fs'
import {gunzipSync} from 'node:zlib'
import {parseArgs} from 'node:util'
import {Input,geometry,side,eye,mul,sha,json,write,animation} from './shop.mjs'
import {core} from './assets.mjs'
import {aif,pfx} from './particles.mjs'
import {version,filename,load,tags,script,frames,encode,round,saver} from './couple.mjs'

const {values:v}=parseArgs({options:{source:{type:'string'},output:{type:'string'},base:{type:'string'},particles:{type:'boolean'}}})
const input=new Input(v.source),base=load(v.base),output=v.output
const folder=path.join(path.dirname(v.base),'assets',version(base.revision))
const lookup=(file,tag,key)=>new Map(tags(input,file+'.txt',tag).map(r=>[r[key]?.toLowerCase(),r]))
const rings=lookup('ring','Couple','Index'),effects=lookup('roomfx','Fx','Id'),actions=lookup('effectid','Action','Name'),commands=lookup('emoticon2','Emoticon','ItemCode')
const aliases=new Map([...script(input,'animap.txt').matchAll(/^[ \t]*(\S+\.ani)[ \t]+(.+?)[ \t]*\r?$/gim)].map(a=>[a[2].toLowerCase(),a[1]]))
const schema='shop-couple-effect-v1',particleSchema='shop-particles-v1'
const entries=[],audit={},notes={},groups=new Map(),stats={}
const suffix=(name,ext)=>name.replace(/\.[^./]+$/,'')+ext
function resource(fx,sex){
 const file=input.find(fx?.File)
 if(!file||!file.toLowerCase().endsWith('.md9'))throw Error('model')
 const ani=input.find(aliases.get(fx.Ani?.toLowerCase())??suffix(file,'.ani'))
 if(!ani)throw Error('animation')
 const model=geometry(input.read(file),true),clip=animation(input.read(ani),true),loop=fx.Loop==='1'
 const materials=model.materials.map(m=>m.name?input.texture(file,m.name):null)
 for(const name of materials)if(name)input.read(name)
 const omitted=model.bones.filter(b=>b.nf&&!materials[b.mat]).map(b=>b.name)
 return {file,sex,clip,model,materials,omitted,loop}
}
const leaf=f=>path.posix.basename(f.replaceAll('\\','/'))
function emitters(id,res){
 const {file,model}=res,local=path.posix.dirname(file)
 const head=suffix(file,'.aif'),hook=input.find(head)??input.find('rnr_effect/'+leaf(head))
 const items=hook?aif(input.read(hook)):[{file:suffix(leaf(file),'.pfx'),bone:'',start:0,end:0,position:[0,0,0],rotation:[0,0,0],flags:[]}]
 const list=[]
 for(const a of items){
  const name=leaf(a.file),src=input.find('rnr_effect/'+name)??input.find(local+'/'+name)
  if(!src){if(hook)notes[id].push({missing_particle:name});continue}
  for(const [i,part] of pfx(input.read(src)).entries()){
   const dirs=part.format==='xml'?[local,'rnr_effect/tex','rnr_effect']:['rnr_effect/tex','rnr_effect',local]
   const fileName=leaf(part.texture)
   const texture=dirs.flatMap(d=>[path.extname(fileName),'.tga','.dds','.bmp'].map(e=>d+'/'+suffix(fileName,e))).map(f=>input.find(f)).find(Boolean)
   if(!texture)throw Error('particle texture')
   input.read(texture)
   let anchor=a.bone.trim().toLowerCase()
   if(anchor==='none')anchor=''
   if(anchor&&!model.bones.some(b=>b.name.trim().toLowerCase()===anchor)){notes[id].push({missing_bone:a.bone,particle:name});continue}
   const seed=Buffer.from(sha(id+file+name+i+a.bone),'hex').readUInt32LE()
   list.push({...part,texture,seed,source_file:name,anchor,start_tick:a.start,end_tick:a.end,
    attachment_position:a.position,attachment_rotation:a.rotation,attachment_flags:a.flags})
  }
 }
 return list
}
for(const id of Object.keys(base.rings)){
 const list=[],n={action_models:[]},seen=new Set()
 try{
  const r=resource(effects.get(rings.get(id)?.RoomFx))
  n.ornament=r.file;n.omitted_untextured_meshes=r.omitted;list.push(r)
 }catch(e){n.ornament_error=e.message}
 const action=actions.get(commands.get(id)?.Ani?.toLowerCase())
 for(const [key,sex] of [['boy1','male'],['girl1','female']]){
  const f=effects.get(action?.[key])
  if(!f?.File||seen.has(f.File.toLowerCase()))continue
  seen.add(f.File.toLowerCase())
  try{const r=resource(f,sex);list.push(r);n.action_models.push(r.file)}
  catch(e){(n.effect_errors??=[]).push(e.message)}
 }
 audit[id]=n;notes[id]=[];stats[id]={emitters:0,systems:0}
 for(const r of list)r.particles=v.particles?emitters(id,r):[]
 groups.set(id,list)
}
const files=[...input.hashes.values()].sort((a,b)=>a.relative_path<b.relative_path?-1:1)
const revision=sha(encode([schema,!!v.particles,sha(readFileSync(new URL(import.meta.url))),base,files])).slice(0,20)
const dest=path.join(output,'assets',revision)
for(const e of readdirSync(folder,{recursive:true,withFileTypes:true})){
 if(e.isSymbolicLink())throw Error('asset symlink')
 if(!e.isFile())continue
 const name=path.join(e.parentPath,e.name),data=readFileSync(name)
 if(!e.name.startsWith(sha(data)+'.'))throw Error('content hash')
 write(path.join(dest,path.relative(folder,name)),data)
}
const result={...base,revision,effects_schema:schema}
if(v.particles)result.particles_schema=particleSchema
const textures=new Map()
function texture(name){
 if(!textures.has(name)){
  const args={format:path.extname(name).slice(1).toLowerCase(),limit:8192},raw=input.read(name)
  const blend=!!core('blend',args,raw)[0]
  textures.set(name,{texture:saver(entries,'textures',core('webp',args,raw),'.webp'),blend})
 }
 return textures.get(name)
}
for(const [id,item] of Object.entries(result.rings)){
 const raw=readFileSync(path.join(folder,'motions',filename(item.motion)))
 const actor=JSON.parse(gunzipSync(raw,{maxOutputLength:128*1024*1024}))
 if(!Number.isInteger(actor.frame_count)||actor.frame_count<2||actor.frame_count>5400||!(actor.source_duration>0))throw Error('actor timing')
 item.effects=[];delete item.ornament
 for(const {model,clip,sex,loop,materials,particles} of groups.get(id)){
  const selected=model.bones.filter(b=>b.nf&&materials[b.mat])
  if(!selected.length)throw Error('empty effect')
  const meshes=selected.map(b=>({name:b.name,indices:b.indices,...texture(materials[b.mat]),
    vertices:round(Array.from({length:b.nv*8},(_,k)=>b.vertices.readFloatLE(k*4)),5)}))
  const relative_duration=clip.duration/actor.source_duration
  const frame_count=sex?actor.frame_count:Math.max(2,Math.min(5400,Math.round(actor.frame_count*relative_duration)))
  const times=Array.from({length:frame_count},(_,i)=>{
   const tick=actor.source_duration*i/frame_count
   return !sex?clip.duration*i/frame_count:loop&&clip.duration?tick%clip.duration:Math.min(tick,clip.duration)
  })
  const pose=sex?side(actor.actors[sex].side,sex):eye
  const track=meshes.map(m=>({name:m.name,frames:[]})),min=Array(3).fill(Infinity),max=Array(3).fill(-Infinity)
  const anchors=Object.fromEntries(particles.map(p=>[p.anchor,[]]))
  for(const frame of frames(model,clip,times)){
   for(const [name,data] of Object.entries(anchors)){
    const j=model.bones.findIndex(b=>b.name.trim().toLowerCase()===name)
    data.push(...round(mul(name?frame[j]:eye,pose)))
   }
   selected.forEach((bone,i)=>{
    const w=mul(frame[bone.idx],pose),v=bone.vertices
    track[i].frames.push(...round(w))
    for(let k=0;k<v.length;k+=32)for(let a=0;a<3;a++){
     const p=v.readFloatLE(k)*w[a]+v.readFloatLE(k+4)*w[a+4]+v.readFloatLE(k+8)*w[a+8]+w[a+12]
     min[a]=Math.min(min[a],p);max[a]=Math.max(max[a],p)
    }
   })
  }
  const descriptor={model:saver(entries,'models',{meshes,texture_revision:revision}),
   animation:saver(entries,'motions',{schema,frame_count,source_duration:clip.duration,relative_duration,loop,bounds:[round(min,5),round(max,5)],meshes:track})}
  if(particles.length){
   const emitters=particles.map(p=>({...p,texture:texture(p.texture).texture}))
   descriptor.particles=saver(entries,'motions',{schema:particleSchema,texture_revision:revision,frame_count,source_duration:clip.duration,
    anchors,emitters,reconstruction:'Deterministic preview with approximated emission, orbit and render flags.'})
   stats[id].systems++;stats[id].emitters+=particles.length
  }
  if(sex)item.effects.push({...descriptor,sex})
  else item.ornament=descriptor
 }
}
for(const [group,bytes,ext] of entries)write(path.join(dest,group,sha(bytes)+ext),bytes)
for(const dir of v.particles?['couple-effect-input','particle-input']:['couple-effect-input']){
 const home=path.join(output,dir)
 for(const f of files)write(path.join(home,f.relative_path),input.read(f.relative_path))
 json(path.join(home,'source-manifest.json'),{revision,base_revision:base.revision,files})
 json(path.join(home,'audit.json'),dir==='particle-input'?{revision,items:stats,notes}:audit)
}
json(path.join(output,v.particles?'couple-particles-catalog.json':'couple-effects-catalog.json'),result)
console.log(JSON.stringify({revision,rings:Object.keys(result.rings).length}))
