import {chromium} from '../frontend/node_modules/playwright/index.mjs'
import {execFileSync} from 'node:child_process'
import assert from 'node:assert/strict'
const origin='https://127.0.0.1:3443'
const browser=await chromium.launch({args:['--enable-unsafe-swiftshader']})
const failures=[], errors=new Set()
async function step(label,fn) {
  try {await fn(); console.log('PASS', label)}
  catch(e){failures.push(label);console.log('FAIL',label,e.message.slice(0,290))}
}
async function session(width,uid=0) {
 const context=await browser.newContext({ignoreHTTPSErrors:true,viewport:{width,height:width===390?844:950},extraHTTPHeaders:{'X-R2Archive-Test':'1'},
    storageState:{cookies:[],origins:[{origin,localStorage:['CVE-2026-114938','nginx-http2-2026-11-19','nginx-traefik-2026-11-20'].map(id=>({name:'r2archive:notice:'+id,value:'1'}))}]}})
 if(uid){
   const value=execFileSync('docker',['exec','-w','/app/backend','api','python','-c',
     "from auth import issue_session_cookie; from fastapi import Response; from http.cookies import SimpleCookie; r=Response();issue_session_cookie(r,"+uid+");print(SimpleCookie(r.headers['set-cookie'])['r2b_session'].value)"],{encoding:'utf8'}).trim()
   await context.addCookies([{url:origin,name:'r2b_session',value,httpOnly:true}])
 }

 const page=await context.newPage()
 const cdp=await context.newCDPSession(page)
 await cdp.send('Network.enable')
 await cdp.send('Network.setBlockedURLs',{urls:['*://*.googleapis.com/*','*://*.gstatic.com/*','*://*.youtube.com/*','*.ogg','*.mp3']})
 page.setDefaultTimeout(4200)
 page.on('pageerror',e=>errors.add(e.message.slice(0,140)))
 page.on('response',r=>{if(r.status()>=500)errors.add(r.status()+' '+new URL(r.url()).pathname)})
 return page
}
const shot=(page,name)=>page.screenshot({path:'proof/'+name+'.png',animations:'disabled'})
const row=p=>p.locator('[data-song-id]:visible').first()
const target=p=>p.locator('[data-song-id="75"]:visible').first()
const panel=p=>p.locator('.m-close:visible, .mob-detail.open:visible').first()
const paths={kr:'/music/',cn:'/xyx/',pm:'/music/pmang-songs'}

import fs from 'node:fs'
const kind=process.argv[2]
const trace=[]
const closeButton='.m-close:visible, .mob-detail-back:visible, .mob-detail [aria-label="뒤로"]:visible'
async function explore(page,tag,key,steps,dy,delay,opens){
 let alerts=0,active=0,peak=0,phase='entry',t=Date.now()
 const seen=new Map()
 page.on('dialog',async d=>{alerts++;console.log('ALERT',tag,d.message().slice(0,55));await d.dismiss()})
 page.on('request',req=>{
   const path=new URL(req.url()).pathname
   if(!req.url().startsWith(origin))return
   peak=Math.max(peak,++active)
   seen.set(req,{tag,phase,path,method:req.method(),type:req.resourceType(),start:Date.now()-t,active})
 })
 page.on('response',r=>{
    const o=seen.get(r.request()); if(!o)return
    o.status=r.status();o.retry=r.headers()['retry-after']??null
 })
 function finish(req){const o=seen.get(req);if(o){active--;o.end=Date.now()-t;o.failure=req.failure()?.errorText}}
 page.on('requestfinished',finish);page.on('requestfailed',finish)
 try{
  await page.goto(origin+paths[key],{waitUntil:'domcontentloaded'})
  await row(page).waitFor()
  await row(page).hover()
  phase='scroll'
  for(let i=0;i<steps;i++){await page.mouse.wheel(0,dy);await page.waitForTimeout(delay)}
  for(let j=0;j<opens;j++){
    phase='open'+j
    const ids=await page.evaluate(()=>Array.from(document.querySelectorAll('[data-song-id]')).filter(e=>{const r=e.getBoundingClientRect();return r.width&&r.top>210&&r.bottom<innerHeight-25}).map(e=>e.dataset.songId))
    const id=ids[j%ids.length]
    if(!id)throw Error('no visible song in viewport')
    await page.locator('[data-song-id="'+id+'"]:visible').first().click()
    await panel(page).waitFor({timeout:1800})
    await page.waitForTimeout(300)
    if(j===1&&key!=='pm'){await page.getByText("댓글",{exact:true}).first().click();await page.getByText("개요",{exact:true}).first().click()}
    if(j===0)await shot(page,kind+'-'+tag)
    await page.locator(closeButton).first().click()
    await panel(page).waitFor({state:'hidden',timeout:1600})
  }
  phase='search-sort'
  const input=page.getByPlaceholder(/검색어 입력/).first()
  await input.fill('한글')
  await target(page).waitFor()
  await input.fill('')
  if(page.viewportSize().width>768)await page.getByRole('columnheader',{name:/^곡명 기준/}).first().click()
  else {
   await page.getByRole('button',{name:key==='pm'?'필터':'상세 필터',exact:true}).click()
   await page.locator('.mob-sort-row').filter({hasText:'곡명'}).getByText('오름차순',{exact:true}).first().click()
   if(key!=='pm')await page.locator('.detailed-close').click()
  }
  await row(page).waitFor()
  phase='navigation'
  await page.goto(origin+'/music/rankings',{waitUntil:'domcontentloaded'})
  await page.locator('.tbl-row:visible, .mob-rk-card:visible').first().waitFor()
 }catch(e){console.log('NAV',tag,e.message.slice(0,180));if(kind==='split')failures.push(tag)}
 finally{
  await page.waitForTimeout(300)
  const reqs=[...seen.values()],limited=reqs.filter(o=>o.status===429)
  const api=reqs.filter(o=>o.path.startsWith('/api/'))
  const summary={tag,ms:Date.now()-t,total:reqs.length,images:reqs.filter(o=>o.type==='image').length,peak,api:api.length,aborted:reqs.filter(o=>o.failure).length,alerts,limited:limited.length,api429:limited.filter(o=>o.type==='xhr'||o.type==='fetch').map(o=>[o.path,o.retry]),first:limited[0]?.path}
  console.log('SESSION',JSON.stringify(summary))
  trace.push({summary,reqs})
  if(kind==='split'&&key!=='pm'){
    const initial=api.filter(o=>o.phase==='open0')
    if(initial.filter(o=>o.path.endsWith('/perceived/stats')).length!==1)failures.push(tag+' stats')
    if(key==='kr'&&initial.filter(o=>o.path.endsWith('/practice-sections')).length!==1)failures.push(tag+' practice')
  }
  if(kind==='split'&&(alerts||limited.length||api.some(o=>o.status>=500)))failures.push(tag+' limits')
  page.removeAllListeners('request');page.removeAllListeners('response');page.removeAllListeners('dialog')
  page.removeAllListeners('requestfinished');page.removeAllListeners('requestfailed')
 }
}
for(const [width,user,key,speed] of [[1440,0,'kr','fast'],[390,2,'cn','fast'],[390,0,'kr','fast'],[1440,2,'pm','fast'],[1440,2,'kr','slow']]){
 const page=await session(width,user)
 await page.waitForTimeout(3200)
 await explore(page,key+width+speed,key,...(speed==='fast'?[10,1010,90,3]:[12,200,260,3]))
 if(!user&&width===1440){await page.waitForTimeout(3200);await explore(page,'warm','kr',7,920,110,2)}
 await page.context().close()
}
const a=await session(1440,2),b=await session(390,90)
await a.waitForTimeout(3200)
await Promise.all([explore(a,'shared1','kr',7,770,120,2),explore(b,'shared2','cn',7,700,120,2)])
fs.writeFileSync('proof/'+kind+'.json',JSON.stringify(trace))
if(kind==='split')await step('excess traffic remains bounded',async()=>{
  await a.waitForTimeout(3200)
  const probe=()=>a.request.get(origin+'/api/health/live',{failOnStatusCode:false})
  const results=[]
  for(let i=0;i<12;i++)results.push(...await Promise.all(Array.from({length:8},probe)))
  const limited=results.filter(r=>r.status()===429)
  assert.ok(limited.length>0)
  const wait=limited[0].headers()['retry-after']
  console.log('EXCESS',limited.length,'of',results.length,'Retry-After',wait)
  assert.ok(Number(wait)>=1)
  await a.waitForTimeout(Math.max(1100,Number(wait||0)*1000+150))
  assert.equal((await probe()).status(),200)
})
console.log('RESULT',kind,failures,[...errors])
await browser.close()
process.exitCode=Number(kind==='split'&&(failures.length>0||errors.size>0))
