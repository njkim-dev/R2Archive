import {readFileSync,lstatSync} from 'node:fs'
import {crc32,inflateRawSync} from 'node:zlib'
function array(data){
 if(data.subarray(0,6).toString('latin1')!=='\x93NUMPY'||![1,2].includes(data[6]))throw Error('array header')
 const v=data[6],offset=v===1?10:12,n=v===1?data.readUInt16LE(8):data.readUInt32LE(8)
 if(n>4096||offset+n>data.length)throw Error('header size')
 const s=data.subarray(offset,offset+n).toString('ascii')
 const shape=/'shape':\s*\((\d+),\s*(\d*)\)/.exec(s),dtype=/'descr':\s*'([^']+)'/.exec(s)?.[1]
 if(!shape||!dtype||!/'fortran_order':\s*False/.test(s))throw Error('index schema')
 return {dtype,rows:+shape[1],cols:+shape[2],bytes:data.subarray(offset+n)}
}
function unpack(file,wanted){
 const stat=lstatSync(file)
 if(!stat.isFile()||stat.size<22||stat.size>256*1024*1024)throw Error('cache size')
 const zip=readFileSync(file),e=zip.length-22,u32=n=>zip.readUInt32LE(n),u16=n=>zip.readUInt16LE(n)
 if(u32(e)!==0x06054b50||u16(e+10)>128||u16(e+4)||u16(e+6))throw Error('cache directory')
 let off=u32(e+16),total=0
 const output=new Map()
 for(let i=0;i<u16(e+10);i++){
  if(u32(off)!==0x02014b50)throw Error('missing entry')
  const k=zip.subarray(off+46,off+46+u16(off+28)).toString('utf8')
  if(wanted.includes(k)){
   const method=u16(off+10),length=u32(off+24),size=u32(off+20),pos=u32(off+42)
   total+=length
   if(output.has(k)||!length||total>224*1024*1024||u16(off+8)&1||![0,8].includes(method)||u32(pos)!==0x04034b50)throw Error('cache format')
   const begin=pos+30+u16(pos+26)+u16(pos+28)
   if(begin+size>u32(e+16))throw Error('cache length')
   const input=zip.subarray(begin,begin+size),raw=method===0?input:inflateRawSync(input,{maxOutputLength:length})
   if(raw.length!==length||crc32(raw)!==u32(off+16))throw Error('cache checksum')
   output.set(k,array(raw))
  }
  off+=46+u16(off+28)+u16(off+30)+u16(off+32)
 }
 return wanted.map(k=>output.get(k))
}
export function reuse(file,field){
 const map=new Map()
 if(!file)return map
 const [keys,features]=unpack(file,['thumbnails.npy',field+'.npy'])
 if(!keys||!features||keys.cols||features.dtype!=='<f4'||features.cols!==384||keys.rows!==features.rows||
   features.rows>100000||features.bytes.length!==features.rows*1536)throw Error('cache dimensions')
 const width=Number(/^<U(\d+)$/.exec(keys.dtype)?.[1])
 if(!(width>=1&&width<=256)||keys.bytes.length!==keys.rows*width*4)throw Error('cache keys')
 for(let i=0;i<keys.rows;i++){
  let name=''
  for(let j=0;j<width;j++){
   const cp=keys.bytes.readUInt32LE(4*(i*width+j))
   if(!cp)break
   name+=String.fromCodePoint(cp)
  }
  const value=features.bytes.subarray(i*1536,(i+1)*1536)
  if(!name||/[\\/]/.test(name))throw Error('cache name')
  for(let n=0;n<384;n++)if(!Number.isFinite(value.readFloatLE(n*4)))throw Error('invalid feature')
  map.set(name,value)
 }
 return map
}
export function compatible(current,prior){
 let a=0,b=0,c=0
 for(let i=0;i<1536;i+=4){
  const x=current.readFloatLE(i),y=prior.readFloatLE(i)
  a+=x*x;b+=y*y;c+=x*y
 }
 if(!(a>0&&b>0&&c/Math.sqrt(a*b)>=.9999)||Math.abs(a-b)>.001*Math.max(a,b))throw Error('cache model mismatch')
}
