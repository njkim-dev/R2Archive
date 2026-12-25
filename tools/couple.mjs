import {readFileSync,realpathSync} from 'node:fs'
import path from 'node:path'
import {pathToFileURL} from 'node:url'
import {parseArgs} from 'node:util'
import {gzipSync,gunzipSync} from 'node:zlib'
import {isDeepStrictEqual as same} from 'node:util'
import {core} from './assets.mjs'
import {Input,Builder,sha,write,json,text,animation,side,geometry,world,inverse,eye,mul,bodies} from './shop.mjs'

export const load=f=>JSON.parse(readFileSync(f))
export function encode(data){
 return Buffer.from(JSON.stringify(data,(_,v)=>{
  if(typeof v==='number'&&!Number.isFinite(v))throw Error('nonfinite')
  return v
 }))
}
export function version(id){if(!/^[a-f0-9]{20}$/.test(id))throw Error('revision');return id}
export function filename(id){if(!/^[a-f0-9]{64}\.json\.gz$/.test(id))throw Error('resource');return id}
export function bundle(dir,entries){
 const revision=sha(encode(entries.map(([folder,bytes,suffix])=>[folder,sha(bytes),suffix]))).slice(0,20)
 const files=entries.map(([folder,bytes,suffix])=>{
  const hash=sha(bytes),relative_path=['assets',revision,folder,hash+suffix].join('/')
  write(path.join(dir,relative_path),bytes)
  return {relative_path,sha256:hash,size:bytes.length}
 })
 return {revision,files}
}
export function saver(entries,folder,data,ext='.json.gz'){
 const bytes=ext==='.json.gz'?gzipSync(encode(data)):data
 entries.push([folder,bytes,ext])
 return sha(bytes)+ext
}
export function script(input,name){
 const raw=input.read('rnr_script/'+name)
 try{return new TextDecoder('utf8',{fatal:true}).decode(raw)}catch{return text(raw)}
}
export function tags(input,file,tag){
 return Array.from(script(input,file).replace(/<!--.*?-->/gs,'').matchAll(new RegExp('<'+tag+'\\b([^>]*)>','g')),m=>
 Object.fromEntries([...m[1].matchAll(/(\w+)\s*=\s*"([^"]*)"/g)].map(a=>[a[1],a[2]])))
}
const actors={male:'boy',female:'girl'}
const body=/^(Hip|Waist|Neck|Face|Hair|(Left|Right)(Arm[12]|Hand|Leg[12]|Foot|Shoe))$/
function clip(input,id){
 const a=animation(input.read(id),true)
 for(const [name,t] of a.tracks){
  const n=name.replace(/#\d+$/,'')
  if(n===name||!a.tracks.has(n))continue
  if(same(t,a.tracks.get(n)))a.tracks.delete(name)
  else if(body.test(n))throw Error('conflicting actor tracks')
 }
 return a
}
function role(a,choices,sex){
 const matches=Object.keys(choices).filter(k=>a.tracks.has('Hip')&&a.duration===choices[k].duration&&same(a.tracks.get('Hip'),choices[k].tracks.get('Hip')))
 return matches.length===1?matches[0]:sex==='male'?'left':'right'
}
function collect(input,catalog){
 const records={},unavailable={},aliases=new Map(),sounds=new Map(),audio=new Map()
 for(const [,file,key] of script(input,'animap.txt').matchAll(/^[ \t]*(\S+\.ani)[ \t]+(.+?)[ \t]*\r?$/gim))aliases.set(key.toLowerCase(),input.find(file))
 for(const a of tags(input,'effectid.txt','Action'))sounds.set(a.Name.toLowerCase(),Number(a.SndBoy1??-1))
 for(const a of tags(input,'effectsound.txt','Sound'))sounds.set(a.Name.toLowerCase(),Number(a.Id))
 for(const [,id,file] of script(input,'fxsound.txt').matchAll(/^\s*(\d+)\s+(\S+)/gm))audio.set(+id,input.find(file))
 const commands=tags(input,'emoticon2.txt','Emoticon')
 for(const row of catalog.items){
  if(+row.category!==507)continue
  const id=row.id
  if([30080,30090,30030,30078,30005,30006,30007].includes(+id)){unavailable[id]='no_motion';continue}
  for(const command of commands){
   if(command.ItemCode!==String(id))continue
   const key=command.Ani.toLowerCase(),file=audio.get(sounds.get(key)),paths={},roles={}
   if(!file)continue
   for(const [sex,actor] of Object.entries(actors)){
    const name=aliases.get(key+'_'+actor)??aliases.get(key+(sex==='male'?'_l_':'_r_')+actor)
    if(!name)continue
    paths[sex]=name
    const choices={}
    for(const k of ['left','right']){
     const p=aliases.get(key+'_'+k[0]+'_'+actor)
     if(p)choices[k]=clip(input,p)
    }
    roles[sex]=role(clip(input,name),choices,sex)
   }
   if(Object.keys(paths).length!==2)continue
   if(roles.male===roles.female)throw Error('role conflict')
   records[id]={actors:paths,name:row.name,audio:file,actor_roles:roles}
   break
  }
  if(!records[id])unavailable[id]='missing_assets'
 }
 return {records,unavailable}
}
export const round=(a,p=6)=>a.map(x=>Number(x.toFixed(p)))
function locals(track,bind,times){
 if(!track)return times.map(()=>bind)
 return JSON.parse(core('frames',{...track,bind:[0,4,8,12].map(i=>bind.slice(i,i+4)),times})).map(m=>m.flat())
}
export function frames(model,ani,times,floor=0){
 const local=model.bones.map(b=>locals(ani.tracks.get(b.name),b.matrix,times))
 return times.map((_,i)=>{
  const result=[],pending=new Set()
  function visit(j){
   if(result[j])return result[j]
   if(pending.has(j))throw Error('cyclic bone')
   pending.add(j)
   const p=model.bones[j].parent
   result[j]=p<0?[...local[j][i]]:mul(local[j][i],visit(p))
   pending.delete(j)
   return result[j]
  }
  model.bones.forEach((_,j)=>visit(j))
  for(const m of result)m[13]+=floor
  return result
 })
}
function actorFrames(builder,sex,ani,where,count,span,extra){
 const base=builder.bases[sex],pose=builder.poses[sex],scene=side(where,sex)
 const bones=base.bones.map(b=>b.name),rest=world(base,base,pose),inv=bones.map(n=>inverse(rest.get(n)))
 const times=Array.from({length:count},(_,i)=>span*i/count),matrices=[],extras=Object.create(null)
 for(const frame of frames(base,ani,times,pose.floor))frame.forEach((m,i)=>matrices.push(...round(mul(mul(inv[i],m),scene))))
 if(extra)for(const [name,t] of ani.tracks)if(!bones.includes(name)){
  extras[name]={frames:round(locals(t,eye,times).flat()),position:!!t.position.length,rotation:!!t.rotation.length,scale:!!t.scale.length}
 }
 return {bones,frames:matrices,extras,side:where,source_duration:ani.duration}
}
export function binding(builder,name,sex,slot,filename){
 const result=Object.create(null),unresolved=[]
 if(!sex||slot==='face'||slot==='pet'||slot==='summon')return {result,unresolved}
 const model=geometry(builder.source.read(name),true),base=builder.bases[sex],known=new Set(base.bones.map(b=>b.name))
 let worlds
 for(const b of model.bones){
  const label=slot==='accessory'&&!['LeftHand','RightHand'].includes(b.name)?'Accessory-'+b.name:b.name
  if(!b.nf||known.has(label))continue
  const chain=[]
  let at=b
  while(at&&!known.has(at.name)){
   if(chain.length>=model.bones.length)throw Error('cyclic binding')
   chain.push(at);at=model.bones[at.parent]
  }
  if(!at){unresolved.push([filename,label]);result[label]='Waist';continue}
  if(!chain.some(j=>j.name==='Skirt')){result[label]=at.name;continue}
  worlds??=world(model,base,builder.poses[sex])
  result[label]={bone:at.name,parent:round(worlds.get(at.name),7),inverse:round(inverse(worlds.get(b.name)),7),
   chain:chain.reverse().map(x=>({name:x.name,bind:round(x.matrix,7)}))}
 }
 return {result,unresolved}
}
export function motion(input,dir,folder,info){
 const catalog=load(path.join(folder,'catalog.json')),schema='shop-couple-motion-v1'
 const {records,unavailable}=collect(input,catalog),entries=[],rings={},bindings={},unresolved=[]
 const revision=version(catalog.revision),plan={schema,catalog:revision,records,unavailable}
 json(path.join(dir,'couple-input/plan.json'),plan)
 if(!info)return plan
 const builder=new Builder(input,dir,load(path.join(folder,'source-manifest.json')))
 const source=new Map(load(path.join(folder,'plan.json')).items.map(i=>[i.id,i]))
 for(const item of catalog.items){
  if(!item.model)continue
  const row=source.get(item.id)
  if(!row)throw Error('missing model source')
  const b=binding(builder,row._model_source,item.sex,row._preview_slot,item.model)
  if(Object.keys(b.result).length)bindings[item.model]=b.result
  unresolved.push(...b.unresolved)
 }
 const file=saver(entries,'motions',{schema,bindings})
 for(const [id,record] of Object.entries(records)){
  const duration=Number(info[id].duration),frame_count=Math.max(2,Math.ceil(duration*30))
  if(!(duration>0&&duration<=180))throw Error('duration')
  const clips=Object.fromEntries(Object.entries(record.actors).map(([sex,name])=>[sex,clip(input,name)]))
  const source_duration=Math.max(...Object.values(clips).map(a=>a.duration))
  const payload={schema,duration,frame_count,bases:catalog.bases,actors:{},source_duration}
  for(const [sex,a] of Object.entries(clips))payload.actors[sex]=actorFrames(builder,sex,a,record.actor_roles[sex],frame_count,source_duration,true)
  const ext=path.extname(record.audio).toLowerCase()
  if(!/^\.(ogg|mp3|wav|opus|m4a|wma)$/.test(ext))throw Error('audio suffix')
  rings[id]={motion:saver(entries,'motions',payload),audio:saver(entries,'audio',input.read(record.audio),ext),duration}
 }
 const built=bundle(dir,entries)
 json(path.join(dir,'couple-input/binding-audit.json'),{models:Object.keys(bindings).length,unresolved})
 const result={schema,revision:built.revision,base_catalog:revision,bindings:file,rings,unavailable}
 json(path.join(dir,'couple-catalog.json'),result)
 return built
}
export function paired(input,dir,base,manifest){
 const catalog=load(path.join(base,'couple-catalog.json')),entries=[],builder=new Builder(input,dir,load(manifest))
 const items=['30855','30854','30846']
 for(const item of items){
  const row=catalog.rings[item],file=path.join(base,'assets',version(catalog.revision),'motions',filename(row.motion))
  const {schema,duration,frame_count,bases}=JSON.parse(gunzipSync(readFileSync(file),{maxOutputLength:128*1024*1024}))
  if(!Number.isInteger(frame_count)||frame_count<2||frame_count>5400)throw Error('frames')
  row.actor_roles={};row.same_sex={}
  for(const [sex,actor] of Object.entries(actors)){
   const read=s=>animation(input.read('rnr_room_fx/cp'+item+'_'+s+actor+'.ani'))
   const pair={left:read('l'),right:read('r')}
   const primary=role(read(''),pair,sex)
   row.actor_roles[sex]=primary
   const data={schema,duration,frame_count,bases,actor_sexes:{a:sex,b:sex},actors:{}}
   for(const [id,where] of Object.entries({a:primary,b:primary==='left'?'right':'left'})){
    const a=pair[where]
    data.actors[id]=actorFrames(builder,sex,a,where,frame_count,a.duration,false)
   }
   row.same_sex[sex]={motion:saver(entries,'motions',data)}
  }
 }
 const result=bundle(dir,entries)
 for(const id of items)for(const target of Object.values(catalog.rings[id].same_sex))target.revision=result.revision
 json(path.join(dir,'couple-catalog.json'),catalog)
 json(path.join(dir,'same-sex-assets.json'),{...result,items})
 return result
}
if(process.argv[1]&&process.argv[1]!=='-'&&import.meta.url===pathToFileURL(realpathSync(process.argv[1])).href){
 const options=Object.fromEntries(['source','output','catalog','audio-info','paired','manifest'].map(k=>[k,{type:'string'}]))
 const {values:v}=parseArgs({options}),input=new Input(v.source)
 const built=v.paired?paired(input,v.output,v.paired,v.manifest):motion(input,v.output,v.catalog,v['audio-info']&&load(v['audio-info']))
 console.log(JSON.stringify({revision:built.revision,items:built.files?.length??Object.keys(built.records).length}))
}
