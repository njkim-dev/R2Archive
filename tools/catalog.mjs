import {readFileSync,lstatSync,realpathSync} from 'node:fs'
import {parseArgs,isDeepStrictEqual} from 'node:util'
import path from 'node:path'
import {Input,Builder,merge,items,json,sha,write} from './shop.mjs'
import {binding,version,load,encode} from './couple.mjs'
import {core} from './assets.mjs'
const options=Object.fromEntries(['mode','catalog','source','output','plan','manifest','image-root','pairs','report'].map(k=>[k,{type:'string'}]))
const {values:v}=parseArgs({options})
const catalog=load(v.catalog),out=v.output,parent_revision=version(catalog.revision)
const rows=new Map(catalog.items.map(r=>[+r.id,r]))
if(rows.size!==catalog.items.length)throw Error('duplicate item')
const canonical=x=>JSON.stringify(x,(_,p)=>p&&typeof p==='object'&&!Array.isArray(p)?Object.fromEntries(Object.entries(p).sort(([a],[b])=>a<b?-1:1)):p)
const rev=x=>sha(canonical(x)).slice(0,20)
function publish(revision,items,manifest){
 const dir=path.join(out,'catalogs',revision)
 json(path.join(out,'assets',revision,'parent.json'),{schema:'shop-assets-parent-v1',revision:parent_revision})
 json(path.join(dir,'source-manifest.json'),{...manifest,revision,parent_revision})
 json(path.join(dir,'catalog.json'),{...catalog,revision,parent_revision,items})
 return dir
}
function thumbnail(src,name){
 const data=src.read(name)
 const bytes=core('webp',{format:path.extname(name).slice(1).toLowerCase(),limit:256},data)
 return [sha(bytes)+'.webp',bytes]
}
function icons(input){
 const best=new Set(load(new URL('../backend/data/shop_category_items.json',import.meta.url)).items.best_friend)
 const plan=load(v.plan),files=[],updates=[]
 if(plan.revision!==parent_revision)throw Error('wrong plan')
 for(const r of plan.items){
  if(r.show||!(+r.category===507||+r.category===508&&!best.has(r.id)))continue
  const [name,bytes]=thumbnail(input,r._thumbnail_source),relative_path='assets/'+parent_revision+'/thumbnails/'+name
  write(path.join(out,relative_path),bytes)
  files.push({relative_path,sha256:sha(bytes),size:bytes.length})
  updates.push({id:r.id,thumbnail:name,source:r._thumbnail_source})
  rows.get(+r.id).thumbnail=name
 }
 json(path.join(out,'catalogs',parent_revision,'catalog.json'),catalog)
 const data={revision:parent_revision,files,updates}
 json(path.join(out,'hidden-ring-assets.json'),data)
 return data
}
function refresh(input){
 const overlay=v['image-root']?new Input(v['image-root']):null
 const current=items(input).items,images={},content=new Map(),pairs=v.pairs?load(v.pairs):[]
 const fields=['name','name_key','category','sex','show','description','prices','attributes']
 const changed=current.filter(r=>!rows.has(+r.id)||fields.some(k=>!isDeepStrictEqual(r[k]??null,rows.get(+r.id)[k]??null)))
 for(const r of changed){
  const name=r._thumbnail_source
  if(!name)continue
  const [f,bytes]=thumbnail(overlay?.find(name)?overlay:input,name)
  images[r.id]=f;content.set(f,bytes)
 }
 const merged=merge(catalog.items,current,images,pairs)
 const schema='shop-metadata-refresh-v1',files=[...input.hashes.values(),...(overlay?.hashes.values()??[])]
 const revision=rev({schema,parent:parent_revision,items:merged,source_files:files})
 let asset_bytes=0
 for(const [name,bytes] of content){
  write(path.join(out,'assets',revision,'thumbnails',name),bytes);asset_bytes+=bytes.length
 }
 publish(revision,merged,{schema,files})
 const released=merged.filter(r=>r.show&&!rows.get(+r.id)?.show).map(({id,name,sex,slot,preview_available})=>({id,name,sex,slot,preview_available}))
 return {revision,parent_revision,changed:changed.length,items:merged.length,visible:merged.filter(r=>r.show).length,
  added:merged.filter(r=>!rows.has(+r.id)).length,released,reviewed_pairs:pairs,asset_bytes}
}
function previews(){
 const plan=load(v.plan),base=load(v.manifest),schema='shop-wearable-recovery-v1'
 if(!plan.items.length||plan.parent_revision!==parent_revision||new Set(plan.items.map(i=>+i.id)).size!==plan.items.length)throw Error('invalid plan')
 const revision=rev({catalog,plan,base:version(base.revision),schema,converter:sha(readFileSync(new URL(import.meta.url)))})
 const builder=new Builder(new Input(v.source),out,{...base,revision}),objects=realpathSync(path.join(v['image-root'],'objects'))
 const files=new Map(),bindings={},previews={}
 function checked(name){
  if(!/^[a-f0-9]{64}\.(md9|dds|tga|bmp|png)$/.test(name))throw Error('asset name')
  const file=path.join(objects,name)
  if(!lstatSync(file).isFile()||path.dirname(realpathSync(file))!==objects)throw Error('invalid object')
  const bytes=readFileSync(file),hash=sha(bytes)
  if(hash!==name.slice(0,64))throw Error('asset checksum')
  files.set(name,{relative_path:'objects/'+name,sha256:hash,size:bytes.length})
  return bytes
 }
 for(const e of plan.items){
  const r=rows.get(+e.id)
  if(!r||r.preview_available||r.model||+r.category<300||r.sex!==e.sex||!['male','female'].includes(e.sex)
   ||!['hair','top','bottom','shoes','accessory','face'].includes(e.slot)
   ||e.slot!==([105,205,305,405].includes(+r.category)?'accessory':r.slot))throw Error('incompatible preview')
  const leaf=sha(canonical([e.source,e.textures]))+path.extname(e.source)
  const source=checked(e.source)
  for(const name of Object.values(e.textures))checked(name)
  builder.source={read:n=>n===leaf?source:checked(n),texture:(_,k)=>Object.hasOwn(e.textures,k)?e.textures[k]:null}
  const model=builder.model(leaf,e.sex,e.slot)
  const b=binding(builder,leaf,e.sex,e.slot,model)
  if(b.unresolved.length)throw Error('unresolved binding')
  if(Object.keys(b.result).length)bindings[model]=b.result
  previews[e.id]={model,sex:e.sex,slot:e.slot}
 }
 const next=catalog.items.map(r=>previews[r.id]?{...r,model:previews[r.id].model,preview_available:true}:r)
 const dir=publish(revision,next,{schema,files:[...files.values()],recovered_item_ids:plan.items.map(r=>r.id).sort((a,b)=>a-b),character_base_revision:base.revision})
 json(path.join(dir,'recovered-inputs.json'),plan)
 return {revision,parent_revision,previews,bindings}
}
const modes=new Map([['icons',()=>icons(new Input(v.source))],['refresh',()=>refresh(new Input(v.source))],['previews',previews]])
if(!modes.has(v.mode))throw Error('mode required')
const report=modes.get(v.mode)()
if(v.report)write(v.report,encode(report))
console.log(JSON.stringify(report))
