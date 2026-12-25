import fs from 'node:fs'
import path from 'node:path'
import { createHash } from 'node:crypto'
import { parseArgs } from 'node:util'
import { pathToFileURL } from 'node:url'

const dec = new TextDecoder('euc-kr',{fatal:true})
const fallback = new TextDecoder('gbk',{fatal:true})
function requireSafe(name) {
  const local = name.replaceAll('\\','/')
  if (!local || local.includes(':') || local.includes('\0') || local.split('/').some(x => !x || x==='.' || x==='..' || /[. ]$/.test(x))) throw Error('invalid resource name')
  return local
}
function child(root,name,make=false) {
  let out=fs.realpathSync(root)
  const dir=requireSafe(name).split('/')
  for(const part of dir.slice(0,-1)){
    out=path.join(out,part)
    if(make && !fs.existsSync(out)) fs.mkdirSync(out)
    if(fs.existsSync(out) && !fs.lstatSync(out).isDirectory())throw Error('invalid directory')
  }
  out=path.join(out,dir.at(-1))
  if(fs.existsSync(out) && !fs.lstatSync(out).isFile())throw Error('invalid file')
  return out
}
function bytes(fd,at,n) {
  const data=Buffer.alloc(n)
  for(let p=0;p<n;){
    const count=fs.readSync(fd,data,p,n-p,at+p)
    if(!count) throw Error('truncated resource')
    p+=count
  }
  return data
}
export function archiveIndex(file) {
  const size=fs.statSync(file).size
  if(size<9)return []
  const fd=fs.openSync(file,'r')
  try{
    const end=bytes(fd,size-9,9),hint=end.readUInt32LE(0),count=end.readUInt32LE(4),marker=end[8]
    if(![0,18].includes(marker)||hint>size-9)throw Error('invalid footer')
    const origin=marker===0?hint:Math.max(hint-256,0)
    if(size-9-origin>64*1024*1024)throw Error('large index')
    const data=bytes(fd,origin,size-9-origin)
    const roots=data.toString('latin1').matchAll(/([\x01-\xff])\x02\x00{12}([A-Za-z0-9_]+)\0/g)
    let start=-1
    for(const m of roots){if(m[1].charCodeAt(0)===m[2].length){start=m.index;break}}
    if(start<0||(!marker&&start!==0)){if(size<=32)return [];throw Error('resource root')}
    let entries=0
    const result=[]
    for(let at=start;at<data.length;){
      const len=data[at],kind=data[at+1],offset=data.readUInt32LE(at+2),packed=data.readUInt32LE(at+6),length=data.readUInt32LE(at+10)
      at+=14;entries++
      if(!len||data[at+len]!==0||![0,1,2].includes(kind))throw Error('invalid resource entry')
      const raw=data.subarray(at,at+len)
      at+=len+1
      let name
      try{name=dec.decode(raw)}catch{name=fallback.decode(raw)}
      if(kind===2){requireSafe(name.replace(/[\\/]$/,''));continue}
      name=requireSafe(name)
      if(offset+packed>origin+start||Math.max(packed,length)>256*1024*1024)throw Error('invalid resource bounds')
      result.push({file,name,kind,offset,packed,length})
    }
    if(!marker&&entries!==count)throw Error('invalid count')
    return result
  }finally{fs.closeSync(fd)}
}
export function unpack(data,size) {
  if(!Number.isSafeInteger(size)||size<0||size>256*1024*1024)throw Error('invalid size')
  const out=Buffer.alloc(size)
  let pos=0
  for(let i=0;i<data.length;){
    const flags=data[i++]
    for(let bit=0;bit<8&&i<data.length;bit++){
      if(flags&(1<<bit)){
        const token=data.readUInt16LE(i)
        i+=2
        const d=token&4095,n=(token>>12)+2
        if(!d||d>pos||pos+n>size)throw Error('invalid block')
        for(let j=0;j<n;j++){out[pos]=out[pos-d];pos++}
      }else{
        if(pos>=size)throw Error('expansion')
        out[pos++]=data[i++]
      }
    }
  }
  if(pos!==size)throw Error('invalid size')
  return out
}
export class Archive {
  constructor(root){
    this.root=fs.realpathSync(root)
    this.map=new Map()
    this.errors=[]
    const scan=folder=>{
      for(const entry of fs.readdirSync(folder,{withFileTypes:true}).sort((a,b)=>a.name<b.name?-1:1)){
        const f=path.join(folder,entry.name)
        if(entry.isDirectory())scan(f)
        if(!entry.isFile()||!entry.name.toLowerCase().endsWith('.pak'))continue
        try{for(const x of archiveIndex(f))this.map.set(x.name.toLowerCase(),x)}catch{this.errors.push(path.relative(this.root,f))}
      }
    }
    scan(this.root)
  }
  read(name){
    const local=child(this.root,name)
    if(fs.existsSync(local))return fs.readFileSync(local)
    const e=this.map.get(requireSafe(name).toLowerCase())
    if(!e)return null
    const fd=fs.openSync(e.file,'r')
    try{
      let data=bytes(fd,e.offset,e.packed)
      if(e.kind)data=unpack(data,e.length)
      if(data.length!==e.length)throw Error('invalid directory size')
      return data
    }finally{fs.closeSync(fd)}
  }
  export(name,directory){
    const data=this.read(name)
    if(!data)return null
    const target=child(directory,name,true)
    if(!fs.existsSync(target))fs.writeFileSync(target,data,{flag:'wx'})
    else if(!fs.readFileSync(target).equals(data))throw Error('output conflict')
    return target
  }
}
export function categories(root){
  const hashes={},inputs={}
  function nodes(file,tag){
    if(!(file in inputs)){
      const data=fs.readFileSync(child(root,'rnr_script/'+file))
      hashes[file]=createHash('sha256').update(data).digest('hex')
      inputs[file]=new TextDecoder('euc-kr').decode(data).replace(/<!--[^]*?-->/g,'')
    }
    return Array.from(inputs[file].matchAll(new RegExp('<'+tag+'\\b([^>]*)>','g')),m=>Object.fromEntries(Array.from(m[1].matchAll(/(\w+)\s*=\s*"([^"]*)"/g),v=>[v[1],v[2]])))
  }
  const ids=(file,tag,key)=>nodes(file,tag).flatMap(r=>/^\d+$/.test(r[key])?[Number(r[key])]:[])
  const items={best_friend:ids('ring.txt','Together','Index'),pet_growth:ids('growpet.xml','pet','petindex'),
    background:[...ids('slotpack.txt','SlotPack','ItemIndex'),...ids('slotpack.txt','Dynamic','ItemIndex'),...ids('bgskin.xml','bgskin','itemcode'),...ids('bgskin.xml','dynamic','itemcode')],
    nickname:[...ids('namecard.xml','namecard','itemcode'),...ids('bgskin.xml','namebg','itemcode')],wedding:ids('wd_item.xml','WdItem','ItemCode')}
  for(const row of nodes('shop.txt','Item'))if(row.ShopIndex==='0'&&/예식장|웨딩홀/.test(row.Name))items.wedding.push(Number(row.Index))
  for(const k of Object.keys(items))items[k]=[...new Set(items[k])].sort((a,b)=>a-b)
  return {schema:1,source_sha256:hashes,items}
}
if(process.argv[1]&&process.argv[1]!=='-'&&import.meta.url===pathToFileURL(fs.realpathSync(process.argv[1])).href){
  const {values:v}=parseArgs({options:{'game-root':{type:'string'},output:{type:'string'},entry:{type:'string'}}})
  const dir=v['game-root']
  if(!dir||!v.output)throw Error('supply --game-root and --output')
  if(v.entry){if(!new Archive(dir).export(v.entry,v.output))throw Error('resource unavailable')}
  else fs.writeFileSync(v.output,JSON.stringify(categories(dir))+'\n',{flag:'wx'})
}
