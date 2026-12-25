import {readFileSync,writeFileSync,existsSync,readdirSync,mkdirSync,lstatSync,realpathSync} from 'node:fs'
import path from 'node:path'
import {createHash} from 'node:crypto'
import {gzipSync} from 'node:zlib'
import {parseArgs} from 'node:util'
import {pathToFileURL} from 'node:url'
import {core} from './assets.mjs'
import {Archive} from './archive.mjs'
export const sha=x=>createHash('sha256').update(x).digest('hex')
export const write=(file,bytes)=>{
  mkdirSync(path.dirname(file),{recursive:true})
  if(!existsSync(file))writeFileSync(file,bytes,{flag:'wx'})
  else if(!lstatSync(file).isFile()||!readFileSync(file).equals(Buffer.from(bytes)))throw Error('output conflict')
}
export const json=(file,value)=>write(file,JSON.stringify(value))
export const text=data=>new TextDecoder('euc-kr',{fatal:true}).decode(data)
const fixed=b=>text(b.subarray(0,b.includes(0)?b.indexOf(0):b.length))
const f64=v=>{const raw=Buffer.alloc(v.length*8);v.forEach((x,i)=>raw.writeDoubleLE(x,i*8));return raw}
const nums=(b,n,at=0)=>Array.from({length:n},(_,i)=>b.readDoubleLE(at+i*8))
const range=n=>Array.from({length:n},(_,i)=>i)
export const eye=range(16).map(i=>Number(i%5===0))
export const mul=(a,b)=>range(16).map(k=>range(4).reduce((n,i)=>n+a[(k&12)+i]*b[4*i+k%4],0))
export function inverse(a){
 const t=range(4).map(i=>[...a.slice(4*i,4*i+4),...eye.slice(4*i,4*i+4)])
 for(let i=0;i<4;i++){
  let k=i
  for(let j=i+1;j<4;j++)if(Math.abs(t[j][i])>Math.abs(t[k][i]))k=j
  if(Math.abs(t[k][i])<1e-10)throw Error('singular matrix')
  const row=t[k].map(x=>x/t[k][i])
  t[k]=t[i];t[i]=row
  for(let j=0;j<4;j++)if(j!==i)t[j]=t[j].map((v,m)=>v-row[m]*t[j][i])
 }
 return t.flatMap(r=>r.slice(4))
}
export function side(side,sex){
 if(!['left','right'].includes(side)||!['male','female'].includes(sex))throw Error('actor side')
 const sign=side==='left'?1:-1
 return [0,0,sign,0,0,1,0,0,-sign,0,0,0,-65*sign-(sex==='male'?-65:65),0,0,1]
}
export function animation(raw,duplicates=false){
 const count=raw.readUInt32LE(0),duration=raw.readFloatLE(4),tracks=new Map()
 if(count<1||count>=400||!Number.isFinite(duration)||duration<0||duration>100000)throw Error('animation header')
 let off=8
 for(let i=0;i<count;i++){
  const len=raw[off++]
  if(!len)throw Error('bone name')
  const name=text(raw.subarray(off,off+len))
  off+=len
  let key=name
  for(let s=2;tracks.has(key);s++){if(!duplicates)throw Error('duplicate bone');key=name+'#'+s}
  const counts=range(3).map(n=>raw.readUInt32LE(off+4*n)),channels={}
  off+=12
  for(const [n,field] of ['position','rotation','scale'].entries()){
   const rotation=n===1,end=off+(rotation?20:16)*counts[n]
   if(counts[n]>100000||end>raw.length)throw Error('truncated keys')
   channels[field]=end===off?[]:JSON.parse(core('keys',{duration,rotation},raw.subarray(off,end)));off=end
  }
  tracks.set(key,channels)
 }
 if(off!==raw.length)throw Error('animation length')
 return {duration,tracks}
}
export function sample(track,bind,time){
 if(!track)return bind
 return JSON.parse(core('pose',{...track,time,bind:range(4).map(i=>bind.slice(4*i,4*i+4))})).flat()
}
export function geometry(raw,duplicates=false){
 const modern=raw.readUInt32LE(0)===0xffffffff,n=raw.readUInt32LE(modern?4:0)
 if(!n||n>=200)throw Error('materials')
 let off=modern?8:4
 const materials=range(n).map(()=>{
   const value={name:fixed(raw.subarray(off+68,off+100)),color:range(4).map(i=>raw.readFloatLE(off+4*i))}
   off+=modern?116:100;return value
 })
 const table=JSON.parse(core('md9',{offset:off,materials:n},raw));off+=4
 const bones=table.map(([nv,nf,mat,parent],idx)=>{
  const b={name:fixed(raw.subarray(off,off+32)),matrix:range(16).map(i=>raw.readFloatLE(off+32+i*4)),nv,nf,mat,parent,idx}
  off+=136;return b
 })
 const used=new Set(),parents=new Set(bones.map(b=>b.parent))
 const rank=b=>!b.nf&&!parents.has(b.idx)?1:0
 for(const b of [...bones].sort((a,b)=>rank(a)-rank(b))){
  const id=b.name
  for(let s=2;used.has(b.name);s++){if(!duplicates)throw Error('bone name');b.name=id+'#'+s}
  used.add(b.name)
 }
 off+=8
 for(const b of bones){b.vertices=raw.subarray(off,off+b.nv*32);off+=b.nv*32}
 for(const b of bones){b.indices=range(b.nf*3).map(i=>raw.readUInt16LE(off+i*2));off+=b.nf*6}
 return {materials,bones}
}
export function world(model,base,pose){
 const by=new Map(base?.bones.map(b=>[b.name,b])??[]),all=new Map(by)
 for(const b of model.bones)all.set(b.name,b)
 const order=[...all.keys()],parents=[],locals=[]
 for(const [id,b] of all){
  const bb=by.get(id),parent=bb??b
  let local=b.matrix
  if(bb&&pose)local=mul(mul(local,inverse(bb.matrix)),pose.locals.get(id)??bb.matrix)
  else if(base&&!pose&&['LeftArm1','RightArm1'].includes(id)){
   const r=(id==='LeftArm1'?-72:72)*Math.PI/180,c=Math.cos(r),s=Math.sin(r)
   local=mul([c,s,0,0,-s,c,0,0,0,0,1,0,0,0,0,1],local)
  }
  parents.push(parent.parent<0?-1:order.indexOf((bb?base:model).bones[parent.parent].name))
  locals.push(...local)
 }
 const raw=core('world',{parents,floor:pose?.floor??0},f64(locals))
 return new Map(order.map((k,i)=>[k,nums(raw,16,i*128)]))
}
export function meshes(model,worlds){
 return model.bones.filter(b=>b.nf).map(b=>{
  const transformed=core('transform',{},Buffer.concat([f64(worlds.get(b.name)),b.vertices]))
  return {name:b.name,vertices:nums(transformed,b.nv*8),indices:b.indices,material:model.materials[b.mat]}
 })
}
const floor=meshes=>meshes.reduce((lo,m)=>m.vertices.reduce((z,x,i)=>i%8===1?Math.min(z,x):z,lo),Infinity)
const sources=['rnr_script/shop.txt','rnr_script/shop.bin','rnr_script/item.csv','rnr_script/pet.xml','rnr_script/growpet.xml','rnr_script/face.txt','rnr_script/config/face_tbface.json','rnr_script/roomfx.txt']
export const bodies={male:'rnr_char/boy/boi.md9',female:'rnr_char/girl/girl.md9'}
const motions={male:'rnr_ani/stand_boy_0.ani',female:'rnr_ani/stand_girl_0.ani'}
const poseTimes={male:80,female:0}
export class Input {
 constructor(root,poses){
  this.root=realpathSync(root)
  this.archive=new Archive(this.root)
  this.files=new Map();this.hashes=new Map()
  const walk=dir=>{for(const ent of readdirSync(dir,{withFileTypes:true})){
    const abs=path.join(dir,ent.name)
    if(ent.isDirectory())walk(abs)
    if(ent.isFile()){const k=path.relative(this.root,abs).split(path.sep).join('/');this.files.set(k.toLowerCase(),[k,abs])}
  }}
  walk(this.root)
  for(const f of Object.values(motions))if(poses&&existsSync(path.join(poses,f)))this.files.set(f,[f,path.join(poses,f)])
 }
 find(value){
  if(!value)return null
  const name=value.trim().replaceAll('\\','/').toLowerCase()
  if(name.startsWith('/')||name.includes(':')||name.split('/').includes('..'))return null
  return this.files.get(name)?.[0]??this.archive.map.get(name)?.name??null
 }
 read(value){
  const name=this.find(value)
  if(!name)throw Error('missing source')
  const file=this.files.get(name.toLowerCase())?.[1]
  const data=file?readFileSync(file):this.archive.read(name)
  this.hashes.set(name,{relative_path:name,sha256:sha(data),size:data.length})
  return data
 }
 texture(model,name){
  const stem=path.posix.join(path.posix.dirname(model),name.replaceAll('\\','/'))
  return this.find(stem)??['.dds','.tga','.bmp'].map(ext=>this.find(stem.replace(/\.[^.]+$/,'')+ext)).find(Boolean)
 }
}
function attrs(text){return Object.fromEntries(Array.from(text.matchAll(/(\w+)\s*=\s*"([^"]*)"/g),m=>[m[1],m[2]]))}
function csv(raw){
 let q=false,line=[],field='',rows=[]
 for(let i=0;i<raw.length;i++){
  let c=raw[i]
  if(c==='"'){if(q&&raw[i+1]==='"'){field+='"';i++}else q=!q}
  else if(!q&&(c===','||c==='\n')){line.push(field);field='';if(c==='\n'){rows.push(line);line=[]}}
  else if(c!=='\r')field+=c
 }
 if(q)throw Error('CSV quotes')
 return [...rows,[...line,field]]
}
export function items(source){
 const [txt,bin,effect,pet,,face,faceJson,room]=sources.map((name,i)=>i===1?source.read(name):text(source.read(name)))
 const rows=txt.split(/\r?\n/).filter(r=>r.trim()).map(attrs)
 const models=new Map(),count=bin.readUInt32LE(0)
 let p=4
 for(let i=0;i<count;i++){
  const values=range(3).map(()=>{let n=bin[p++];const s=text(bin.subarray(p,p+n));p+=n;return s})
  models.set(bin.readUInt32LE(p+8),values);p+=77
 }
 if(p!==bin.length||models.size!==rows.length)throw Error('shop index mismatch')
 const effects=csv(effect),pets=new Map(Array.from(pet.matchAll(/<Pet\b([^>]*)>/g),m=>attrs(m[1])).map(p=>[p.Id,p.Model]))
 const faces=new Map(),defs=JSON.parse(faceJson)
 for(const m of face.matchAll(/<Face\b([^>]*)>/g)){
  const f=attrs(m[1]);if(!f.ItemEffect||!f.Index)continue
  const key=f.ItemEffect+'/'+(f.CharType??'0')
  if(faces.has(key)&&faces.get(key)!==f.Index)throw Error('face mapping')
  faces.set(key,f.Index)
 }
 const summons=new Map()
 for(const m of room.replace(/<!--[^]*?-->/g,'').matchAll(/<Fx\b([^>]*)>/g)){
  const name=attrs(m[1]).File??''
  for(const id of name.match(/(?<!\d)\d{6,12}(?!\d)/g)??[]){
   if(!summons.has(+id))summons.set(+id,new Set())
   summons.get(+id).add(name)
  }
 }
 const unique=new Set(),slots={1:'hair',2:'top',3:'bottom',4:'shoes',6:'face'},labels={P:'단품',PN:'단품',PH:'기타 가격',PI:'무기한'}
 const items=rows.map((r,sort)=>{
  const id=+r.Index,cat=+(r.ShopIndex??0),family=Math.floor(cat/100)
  if(!Number.isSafeInteger(id)||!models.has(id)||unique.has(id)||r.Name==null||r.Show==null)throw Error('invalid shop row')
  unique.add(id)
  const [img,original]=models.get(id)
  let file=id>=600000&&id<700000?(pets.get(String(id-600000))??original):original
  let slot=null,department='other',sex=/[BM]$/i.test(path.parse(file).name)?'male':/[GF]$/i.test(path.parse(file).name)?'female':'common'
  if(family>=1&&family<=4&&slots[cat%100]){department='wearable';slot=slots[cat%100];if(sex==='common')sex=family%2?'male':'female'}
  else if(cat===505&&((id>=600000&&id<700000)||(id>=4000000&&id<4100000))){department='wearable';slot='pet';sex='common'}
  else if([503,506,509,601,1301,2211,6701].includes(cat)||(id>=4100000&&id<4300000)){department='functional';sex='common'}
  let preview=[105,205,305,405].includes(cat)?'accessory':cat===1007?'summon':slot
  if(preview==='accessory'){sex=family%2?'male':'female';if(cat<300)file=null}
  if(preview==='summon')file=summons.get(id)?.size===1?[...summons.get(id)][0]:null
  if(slot==='face'){
   const index=faces.get((r.ItemEffect??'0')+'/'+(cat<300?1:0)),d=defs[index]??{}
   file=index?'rnr_char/face/'+(d.resPath??index.padStart(2,'0'))+'/'+(d.normalText??'nor')+'.dds':null
  }
  const description=[(r.Text??'').replaceAll('\\n','\n').trim(),effects[Number(r.ItemEffect)-1]?.join('\n').trim()].filter(Boolean).join('\n\n')
  const prices=Object.entries(r).filter(([k,v])=>/^P(?:\d+|I|N|H)?$/.test(k)&&/^\d+$/.test(v)).map(([key,v])=>({key,label:labels[key]??key.slice(1)+'일',amount:+v,currency:r.Cash==='1'?'cash':r.Cash==='0'?'coin':'unknown'}))
  return {id,name:r.Name.trim(),name_key:r.Name.normalize('NFKC').trim().replace(/\s*\((남|여|M|F)\)\s*$/i,'').replace(/\s+/g,' ').toLowerCase(),category:String(r.ShopIndex??0),department,slot,sex,show:r.Show==='1',description,prices,thumbnail:null,model:null,preview_available:false,counterpart_id:null,attributes:r,sort,_thumbnail_source:source.find(img)??source.find('rnr_item/'+id+'.tga')??source.find('rnr_item/'+id+'.bmp'),_model_source:preview?source.find(file):null,_preview_slot:preview}
 })
 const groups=new Map()
 for(const item of items){
  if(!item.show||![...Object.values(slots),'accessory'].includes(item._preview_slot)||!['male','female'].includes(item.sex))continue
  const key=JSON.stringify([+item.category<300,item._preview_slot,item.name_key])
  if(!groups.has(key))groups.set(key,{male:[],female:[]})
  groups.get(key)[item.sex].push(item)
 }
 let ambiguous=0
 for(const {male,female} of groups.values()){
  if(male.length===1&&female.length===1){male[0].counterpart_id=female[0].id;female[0].counterpart_id=male[0].id}
  else if(male.length&&female.length)ambiguous++
 }
 return {items,ambiguous_pair_groups:ambiguous}
}

export function plan(source,output,all=false){
 const data=items(source),errors=[]
 const models=new Set(Object.values(bodies))
 for(const name of Object.values(motions))source.read(name)
 for(const row of data.items){
  if(!all&&!row.show&&!['507','508'].includes(row.category))continue
  if(row._thumbnail_source)source.read(row._thumbnail_source)
  const file=row._model_source
  if(file&&file.toLowerCase().endsWith('.md9'))models.add(file)
  else if(file)source.read(file)
 }
 for(const name of models){
  try{
   const model=geometry(source.read(name),true)
   for(const m of model.materials){
    if(!m.name)continue
    const texture=source.texture(name,m.name)
    if(texture)source.read(texture);else errors.push({path:name,error:'missing texture: '+m.name})
   }
  }catch{errors.push({path:name,error:'invalid mesh'})}
 }
 const files=[...source.hashes.values()].sort((a,b)=>a.relative_path<b.relative_path?-1:1)
 const schema='shop-assets-v4-static-stand-m80-f0'
 const ascii=JSON.stringify(files).replace(/[^\x00-\x7f]/g,c=>'\\u'+c.charCodeAt(0).toString(16).padStart(4,'0'))
 const revision=sha(schema+ascii).slice(0,20)
 const dir=path.join(output,'catalogs',revision)
 const manifest={schema,revision,files,pose_times:poseTimes,bytes:files.reduce((s,x)=>s+x.size,0)}
 json(path.join(dir,'plan.json'),{revision,...data,source_errors:errors})
 json(path.join(dir,'source-manifest.json'),manifest)
 json(path.join(output,'source-manifest.json'),manifest)
 return manifest
}
function ready(rev){if(!/^[\da-f]{20}$/.test(rev))throw Error('invalid revision');return rev}
export class Builder {
 constructor(source,output,manifest){
  this.source=source;this.output=output;this.revision=ready(manifest.revision);this.models=new Map();this.cache=new Map()
  this.dest=path.join(output,'assets',this.revision)
  this.errors=[];this.bases={};this.poses={}
  for(const f of manifest.files)if(sha(source.read(f.relative_path))!==f.sha256)throw Error('source changed after plan')
  for(const sex of Object.keys(bodies)){
   const model=geometry(source.read(bodies[sex]))
   this.bases[sex]=model
   const ani=animation(source.read(motions[sex]))
   const locals=new Map(model.bones.map(b=>[b.name,sample(ani.tracks.get(b.name),b.matrix,poseTimes[sex])]))
   const orig=world(model,model),pose={locals},target=world(model,model,pose)
   pose.floor=floor(meshes(model,orig))-floor(meshes(model,target))
   if(!Number.isFinite(pose.floor)||!orig.has('Waist'))throw Error('invalid base pose')
   pose.attachment_pose=mul(inverse(orig.get('Waist')),world(model,model,pose).get('Waist'))
   this.poses[sex]=pose
  }
 }
 asset(folder,bytes,suffix){
  const name=sha(bytes)+suffix
  write(path.join(this.dest,folder,name),bytes)
  return name
 }
 image(name,folder){
  if(!name)throw Error('missing texture')
  const key=folder+':'+name
  if(this.cache.has(key))return this.cache.get(key)
  const data=this.source.read(name)
  const webp=core('webp',{format:path.extname(name).slice(1).toLowerCase(),limit:folder==='thumbnails'?256:8192},data)
  const filename=this.asset(folder,webp,'.webp')
  this.cache.set(key,filename)
  return filename
 }
 model(name,sex,slot){
  const key=JSON.stringify([name,sex,slot])
  if(this.cache.has(key))return this.cache.get(key)
  const face=slot==='face',base=this.bases[sex],pose=this.poses[sex]
  const model=face?base:geometry(this.source.read(name),true)
  const roots=new Set(model.bones.map(b=>b.parent))
  if(base&&slot!=='accessory'&&model.bones.some(b=>b.parent<0&&(b.nf||roots.has(b.idx))&&!base.bones.some(x=>x.name===b.name)))throw Error('base mismatch')
  let list=meshes(model,world(model,base,pose))
  if(face){
    list=list.filter(b=>b.name==='Face')
    if(list.length!==1)throw Error('face mesh required')
  }
  if(!list.length)throw Error('empty model')
  const min=[Infinity,Infinity,Infinity],max=min.map(x=>-x)
  for(const m of list)for(let i=0;i<m.vertices.length;i+=8)for(let j=0;j<3;j++){
    const v=m.vertices[i+j]
    min[j]=Math.min(min[j],v);max[j]=Math.max(max[j],v)
  }
  if(slot==='summon'&&[...min,...max].some(x=>Math.abs(x)>1000))throw Error('summon bounds')
  const shift=slot==='pet'?[-92-(min[0]+max[0])/2,15-min[1],5-(min[2]+max[2])/2]:[0,0,0]
  const serial=list.map(m=>{
   let label=m.name
   if(slot==='accessory'&&!['LeftHand','RightHand'].includes(label))label='Accessory-'+label
   if(slot==='pet'||slot==='summon')label=(slot==='pet'?'Pet-':'Summon-')+label
   const texture=face?name:this.source.texture(name,m.material.name)
   let encoded
   if(!texture&&!m.material.name.trim()&&m.material.color.every(n=>n>=0&&n<=1)){
    const tga=Buffer.alloc(22)
    tga[2]=2;tga[12]=1;tga[14]=1;tga[16]=32;tga[17]=40
    for(const [i,k] of [2,1,0,3].entries())tga[18+i]=Math.round(m.material.color[k]*255)
    encoded=this.asset('textures',core('webp',{format:'tga',limit:1},tga),'.webp')
   }else encoded=this.image(texture,'textures')
   return {name:label,vertices:m.vertices.map((x,k)=>Number((x+(shift[k%8]??0)).toFixed(k%8<3?3:k%8<6?4:5))),indices:m.indices,texture:encoded}
  })
  const record={meshes:serial}
  if(name===bodies[sex])record.attachment_pose=pose.attachment_pose
  const result=this.asset('models',gzipSync(JSON.stringify(record),{level:6}),'.json.gz')
  this.cache.set(key,result)
  return result
 }
 item(raw,include=false){
  const {_preview_slot:slot,_thumbnail_source:thumbnail,_model_source:model,...row}=raw
  const problem=(kind,e)=>this.errors.push({id:row.id,name:row.name,kind,error:e.message.slice(0,170)})
  if(row.show||include||['507','508'].includes(row.category)){
    try{row.thumbnail=this.image(thumbnail,'thumbnails')}catch(e){problem('thumbnail',e)}
    if(slot)try{
     if(!model||(+row.category<300&&slot!=='pet'))throw Error('missing model or unsupported base')
     row.model=this.model(model,['pet','summon'].includes(slot)?null:row.sex,slot)
     row.preview_available=true
    }catch(e){problem('model',e)}
  }
  return row
 }
 build(hidden=false){
  const dir=path.join(this.output,'catalogs',this.revision)
  const planned=JSON.parse(readFileSync(path.join(dir,'plan.json')))
  const bases=Object.fromEntries(Object.keys(bodies).map(sex=>[sex,this.model(bodies[sex],sex)]))
  const pending=hidden?planned.items.filter(x=>!x.show&&(x.department==='wearable'||['105','205','305','405','1007'].includes(x.category))):planned.items
  if(hidden){
    const pairs=new Map()
    for(const item of pending){
     item.department='wearable'
     if(!['male','female'].includes(item.sex))continue
     const k=JSON.stringify([item.name_key,item._preview_slot,+item.category<300])
     if(!pairs.has(k))pairs.set(k,{male:[],female:[]})
     pairs.get(k)[item.sex].push(item)
    }
    for(const {male,female} of pairs.values())if(male.length===1&&female.length===1){male[0].counterpart_id=female[0].id;female[0].counterpart_id=male[0].id}
  }
  const rows=pending.map(r=>this.item(r,hidden)),visible=rows.filter(r=>r.show)
  const report={items:rows.length,visible:visible.length,thumbnails:visible.filter(r=>r.thumbnail).length,models:visible.filter(r=>r.model).length,departments:{},counterpart_pairs:visible.filter(v=>v.counterpart_id!=null).length/2,ambiguous_pair_groups:planned.ambiguous_pair_groups,errors:this.errors,source_errors:planned.source_errors}
  for(const a of visible)report.departments[a.department]=(report.departments[a.department]??0)+1
  const files=[]
  const add=f=>{const data=readFileSync(f);files.push({relative_path:path.relative(this.output,f).split(path.sep).join('/'),sha256:sha(data),size:data.length})}
  for(const entry of readdirSync(this.dest,{recursive:true,withFileTypes:true}))if(entry.isFile())add(path.join(entry.parentPath,entry.name))
  if(hidden){
    json(path.join(this.output,'unreleased-catalog.json'),{revision:this.revision,items:rows,assets:files,source_files:[...this.source.hashes.values()],errors:this.errors})
  }else{
    json(path.join(dir,'catalog.json'),{revision:this.revision,bases,items:rows,report})
    json(path.join(dir,'report.json'),report)
    for(const name of ['catalog.json','report.json'])add(path.join(dir,name))
    json(path.join(this.output,'asset-manifest.json'),{revision:this.revision,files,bytes:files.reduce((n,f)=>n+f.size,0)})
  }
  return {revision:this.revision,items:rows.length,errors:this.errors.length}
 }
}
export function merge(previous,current,images={},pairs=[]){
 const before=new Map(previous.map(x=>[+x.id,x])),ids=new Set(current.map(x=>+x.id))
 if(ids.size!==current.length||[...before.keys()].some(id=>!ids.has(id)))throw Error('removed or duplicate item')
 const result=current.map((src,sort_order)=>{
  const row=structuredClone(before.get(+src.id)??Object.fromEntries(Object.entries(src).filter(([k])=>!k.startsWith('_'))))
  for(const key of ['name','name_key','category','sex','show','description','prices','attributes'])row[key]=structuredClone(src[key])
  row.sort_order=sort_order;delete row.sort
  if(src.slot!=null)row.slot=src.slot
  if(src.counterpart_id!=null)row.counterpart_id=src.counterpart_id
  if(images[src.id])row.thumbnail=images[src.id]
  return row
 })
 const by=new Map(result.map(x=>[+x.id,x]))
 for(const [a,b] of pairs){
  const m=by.get(+a),f=by.get(+b)
  if(m?.sex!=='male'||f?.sex!=='female'||!m.slot||m.slot!==f.slot||(+m.category<300)!==(+f.category<300))throw Error('invalid pair')
  m.counterpart_id=+b;f.counterpart_id=+a
 }
 return result
}
if(process.argv[1]&&process.argv[1]!=='-'&&import.meta.url===pathToFileURL(realpathSync(process.argv[1])).href){
 const options=Object.fromEntries(['source','output','pose-source','previous','pairs'].map(k=>[k,{type:'string'}]))
 for(const k of ['plan','build','unreleased','metadata'])options[k]={type:'boolean'}
 const {values:v}=parseArgs({options})
 if(!v.output||!v.source)throw Error('explicit source and output required')
 const src=new Input(v.source,v['pose-source'])
 if(v.metadata){
  const previous=JSON.parse(readFileSync(v.previous))
  const rows=merge(previous.items,items(src).items,{},v.pairs?JSON.parse(readFileSync(v.pairs)):[])
  json(path.join(v.output,'metadata.json'),{...previous,items:rows})
 }else{
  if(!v.plan&&!v.build)throw Error('select --plan or --build')
  const manifest=v.plan?plan(src,v.output,v.unreleased):JSON.parse(readFileSync(path.join(v.output,'source-manifest.json')))
  if(v.build)console.log(JSON.stringify(new Builder(src,v.output,manifest).build(v.unreleased)))
 }
}
