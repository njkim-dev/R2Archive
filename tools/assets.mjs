import {reuse,compatible} from './reuse.mjs'
import fs from 'node:fs'
import path from 'node:path'
import {spawnSync} from 'node:child_process'
import {createHash} from 'node:crypto'
import {crc32,gzipSync} from 'node:zlib'
import {fileURLToPath,pathToFileURL} from 'node:url'
import {parseArgs} from 'node:util'
export function core(command,args,payload=Buffer.alloc(0)){
  const bin=process.env.R2_ASSET_CORE??fileURLToPath(new URL('./asset-core/target/release/r2-asset-core'+(process.platform==='win32'?'.exe':''),import.meta.url))
  const proc=spawnSync(bin,[command],{input:Buffer.concat([Buffer.from(JSON.stringify(args)+'\n'),payload]),maxBuffer:128*1024*1024,timeout:120000})
  if(proc.status!==0)throw Error('asset operation failed: '+command)
  return proc.stdout
}
const hash=data=>createHash('sha256').update(data).digest('hex')
function npy(type,shape,data){
  const head="{'descr': '"+type+"', 'fortran_order': False, 'shape': ("+shape.join(', ')+(shape.length===1?',':'')+"), }"
  const size=64*Math.ceil((11+head.length)/64)-10
  const pre=Buffer.from('\x93NUMPY\x01\x00\x00\x00','latin1')
  pre.writeUInt16LE(size,8)
  return Buffer.concat([pre,Buffer.from(head.padEnd(size-1,' ')+'\n'),data])
}
function zip(entries){
  const list=[],records=[]
  let off=0
  for(const [name,data] of Object.entries(entries)){
    const h=Buffer.alloc(30),t=Buffer.from(name),cd=Buffer.alloc(46)
    h.writeUInt32LE(0x04034b50);h.writeUInt16LE(20,4);h.writeUInt16LE(33,12)
    h.writeUInt32LE(crc32(data),14);h.writeUInt32LE(data.length,18);h.writeUInt32LE(data.length,22);h.writeUInt16LE(t.length,26)
    cd.writeUInt32LE(0x02014b50);cd.writeUInt16LE(20,4);h.copy(cd,6,4,30);cd.writeUInt32LE(off,42)
    list.push(h,t,data);records.push(cd,t);off+=h.length+t.length+data.length
  }
  const directory=Buffer.concat(records),end=Buffer.alloc(22)
  end.writeUInt32LE(0x06054b50);end.writeUInt16LE(records.length/2,8);end.writeUInt16LE(records.length/2,10);end.writeUInt32LE(directory.length,12);end.writeUInt32LE(off,16)
  return Buffer.concat([...list,directory,end])
}
function unique(directory,name,data){
  const file=path.join(directory,name)
  if(fs.existsSync(file)){
    if(!fs.lstatSync(file).isFile()||!fs.readFileSync(file).equals(data))throw Error('output conflict')
  }else fs.writeFileSync(file,data,{flag:'wx'})
  return hash(data)
}
const f64=values=>{const b=Buffer.alloc(8*values.length);values.forEach((x,i)=>b.writeDoubleLE(x,8*i));return b}
export function preview(file,textureDir,out){
  const data=fs.readFileSync(file),modern=data.readUInt32LE(0)===0xffffffff
  let off=modern?4:0
  const count=data.readUInt32LE(off)
  if(!count||count>=200)throw Error('material count')
  off+=4
  const decode=b=>new TextDecoder('euc-kr',{fatal:true}).decode(b).split('\0')[0]
  const textures=[]
  for(let i=0;i<count;i++){
    const name=decode(data.subarray(off+68,off+100))
    if(!name||name.includes('/')||name.includes('\\')||name.includes(':')||name==='..')throw Error('texture name')
    const p=path.join(textureDir,name)
    if(!fs.lstatSync(p).isFile())throw Error('texture')
    const webp=core('webp',{format:path.extname(name).slice(1).toLowerCase(),limit:2048},fs.readFileSync(p))
    const texture=hash(webp)+'.webp'
    textures.push(texture)
    fs.mkdirSync(path.join(out,'textures'),{recursive:true})
    unique(path.join(out,'textures'),texture,webp)
    off+=modern?116:100
  }
  const table=JSON.parse(core('md9',{offset:off,materials:count},data)),mats=[],names=[]
  off+=4
  for(const _ of table){
    names.push(decode(data.subarray(off,off+32)))
    for(let i=0;i<16;i++)mats.push(data.readFloatLE(off+32+i*4))
    off+=136
  }
  const worlds=core('world',{parents:table.map(r=>r[3]),floor:0},f64(mats))
  off+=8
  let indexAt=off+table.reduce((a,r)=>a+r[0]*32,0)
  const meshes=[]
  for(let i=0;i<table.length;i++){
    const [nv,nf,mat]=table[i]
    if(nf){
      const out=core('transform',{},Buffer.concat([worlds.subarray(i*128,i*128+128),data.subarray(off,off+nv*32)]))
      const vertices=Array.from({length:nv*8},(_,k)=>Number(out.readDoubleLE(k*8).toFixed(k%8<3?3:k%8<6?4:5)))
      const indices=Array.from({length:nf*3},(_,k)=>data.readUInt16LE(indexAt+2*k))
      meshes.push({name:names[i],vertices,indices,texture:textures[mat]})
    }
    indexAt+=nf*6;off+=nv*32
  }
  const payload=gzipSync(Buffer.from(JSON.stringify({meshes})),{level:6})
  fs.mkdirSync(path.join(out,'models'),{recursive:true})
  const filename=hash(payload)+'.json.gz'
  unique(path.join(out,'models'),filename,payload)
  return filename
}
export function searchIndex(catalog,assets,model,output,opts={}){
  const shop=JSON.parse(fs.readFileSync(catalog)),files=new Map()
  for(const ver of fs.readdirSync(assets,{withFileTypes:true}).filter(x=>x.isDirectory())){
    const dir=path.join(assets,ver.name,'thumbnails')
    if(!fs.existsSync(dir)||!fs.lstatSync(dir).isDirectory())continue
    for(const f of fs.readdirSync(dir,{withFileTypes:true}))if(f.isFile()&&f.name.endsWith('.webp'))files.set(f.name,path.resolve(dir,f.name))
  }
  const select=({id,thumbnail,sex,slot})=>({id,thumbnail,sex,slot})
  const basic=shop.items.filter(x=>['hair','top'].includes(x.slot)&&['male','female','common'].includes(x.sex)&&x.thumbnail).map(select)
  const full=shop.items.filter(x=>x.department==='wearable'&&['hair','top','bottom','shoes'].includes(x.slot)&&x.thumbnail).map(select)
  if(!basic.length)throw Error('missing items')
  const names=[...new Set([...basic,...full].map(r=>r.thumbnail))].sort(),vectors=new Map()
  const first=new Set(basic.map(x=>x.thumbnail))
  const reused=reuse(opts['reuse-index'],'cls'),outfit=reuse(opts.reuse,'features')
  const sample=basic.find(x=>reused.has(x.thumbnail))?.thumbnail
  const other=full.find(x=>outfit.has(x.thumbnail))?.thumbnail
  if((reused.size&&!sample)||(outfit.size&&!other))throw Error('no matching cache sample')
  const previous=n=>first.has(n)?reused.get(n):outfit.get(n)
  const stride=(384+512+1+512)*4
  for(let i=0;i<names.length;i+=32){
    const batch=names.slice(i,i+32)
    if(batch.some(k=>!files.has(k)))throw Error('missing thumbnail')
    const b=core('embed',{model:path.resolve(model),paths:batch.map(n=>files.get(n)),raw:batch.map(n=>!first.has(n)),skip:batch.map(n=>n!==sample&&n!==other&&!!previous(n))})
    if(b.length!==batch.length*stride)throw Error('invalid embedding')
    batch.forEach((n,k)=>{
      const vec=b.subarray(k*stride,(k+1)*stride)
      if(n===sample)compatible(vec,reused.get(n))
      if(n===other)compatible(vec,outfit.get(n))
      previous(n)?.copy(vec)
      vectors.set(n,vec)
    })
  }
  fs.mkdirSync(output,{recursive:true})
  const write=(name,data)=>unique(output,name,Buffer.isBuffer(data)?data:Buffer.from(JSON.stringify(data)))
  const series=(rows,start,n)=>npy('<f4',n>1?[rows.length,n]:[rows.length],Buffer.concat(rows.map(r=>vectors.get(r.thumbnail).subarray(4*start,4*(start+n)))))
  const sha256={'encoder.onnx':write('encoder.onnx',fs.readFileSync(model)),'features.npy':write('features.npy',series(basic,0,384)),'items.json':write('items.json',basic)}
  const source=opts['model-info']?JSON.parse(fs.readFileSync(opts['model-info'])):{model:'local-onnx',model_revision:sha256['encoder.onnx']}
  if(![source.model,source.model_revision].every(x=>typeof x==='string'&&x.length&&x.length<=160))throw Error('model metadata')
  write('manifest.json',{schema:'shop-image-search-v1',model:source.model,model_revision:source.model_revision,dimension:384,catalog_revision:shop.revision,count:basic.length,sha256})
  if(!full.length)return
  const hair=full.filter(r=>r.slot==='hair')
  const width=Math.max(1,...hair.map(x=>String(x.id).length))
  if(width>32)throw Error('item id width')
  const ids=Buffer.alloc(hair.length*width*4)
  hair.forEach((r,i)=>{for(const [j,c] of Array.from(String(r.id)).entries())ids.writeUInt32LE(c.codePointAt(0),4*(i*width+j))})
  const hair_palettes=write('outfit-hair-palettes.npz',zip({'ids.npy':npy('<U'+width,[hair.length],ids),'palettes.npy':series(hair,897,512)}))
  for(const row of full)outfit.get(row.thumbnail)?.copy(vectors.get(row.thumbnail))
  const hashes={'outfit-items.json':write('outfit-items.json',full)}
  for(const [name,at,n] of [['features',0,384],['colors',384,512],['aspects',896,1]])hashes['outfit-'+name+'.npy']=write('outfit-'+name+'.npy',series(full,at,n))
  write('outfit-manifest.json',{schema:'shop-outfit-search-v1',catalog_revision:shop.revision,count:full.length,hair_palettes,sha256:hashes})
}
if(process.argv[1]&&process.argv[1]!=='-'&&import.meta.url===pathToFileURL(fs.realpathSync(process.argv[1])).href){
  const names=['catalog','assets','model','output','md9','textures','input','format','limit','model-info','reuse','reuse-index']
  const {values:v}=parseArgs({options:Object.fromEntries(names.map(k=>[k,{type:'string'}]))})
  if(v.md9)console.log(preview(v.md9,v.textures,v.output))
  else if(v.input)fs.writeFileSync(v.output,core('webp',{format:v.format,limit:Number(v.limit||256)},fs.readFileSync(v.input)),{flag:'wx'})
  else searchIndex(v.catalog,v.assets,v.model??path.join(v.output,'encoder.onnx'),v.output,v)
}
