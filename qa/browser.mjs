import {chromium} from '../frontend/node_modules/playwright/index.mjs'
import {execFileSync} from 'node:child_process'
import assert from 'node:assert/strict'
const origin='http://127.0.0.1:3000'
const browser=await chromium.launch({args:['--enable-unsafe-swiftshader']})
const failures=[], errors=new Set()
async function step(label,fn) {
  try {await fn(); console.log('PASS', label)}
  catch(e){failures.push(label);console.log('FAIL',label,e.message.slice(0,290))}
}
async function session(width,uid=0) {
 const context=await browser.newContext({viewport:{width,height:width===390?844:950},extraHTTPHeaders:{'X-R2Archive-Test':'1'},
    storageState:{cookies:[],origins:[{origin,localStorage:['CVE-2026-114938','nginx-http2-2026-11-19','nginx-traefik-2026-11-20'].map(id=>({name:'r2archive:notice:'+id,value:'1'}))}]}})
 if(uid){
   const value=execFileSync('docker',['exec','-w','/app/backend','api','python','-c',
     "from auth import issue_session_cookie; from fastapi import Response; from http.cookies import SimpleCookie; r=Response();issue_session_cookie(r,"+uid+");print(SimpleCookie(r.headers['set-cookie'])['r2b_session'].value)"],{encoding:'utf8'}).trim()
   await context.addCookies([{url:origin,name:'r2b_session',value,httpOnly:true}])
 }
 await context.route('**/*',r=>new URL(r.request().url()).origin===origin&&r.request().resourceType()!=='media'?r.continue():r.abort())
 const page=await context.newPage()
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
for(const width of [1440,390]){
 for(const [key,path] of Object.entries(paths)){
   const page=await session(width)
   const tag=key+'-'+width
   await step(tag+' entry + scroll',async()=>{
     const t=Date.now()
     await page.goto(origin+path,{waitUntil:'domcontentloaded'})
     await row(page).waitFor()
     console.log('VISIBLE',tag,Date.now()-t,'ms','FCP',await page.evaluate(()=>Math.round(performance.getEntriesByName('first-contentful-paint')[0]?.startTime)))
     await shot(page,tag+'-entry')
     const first=await row(page).getAttribute('data-song-id')
     await row(page).hover()
     await page.mouse.wheel(0,2400)
     await page.waitForFunction(()=>Array.from(document.querySelectorAll('*')).some(x=>x.scrollTop>100))
     console.log('SCROLL',tag,first,await row(page).getAttribute('data-song-id'))
   })
   const search=page.getByPlaceholder(/검색어 입력/).first()
   await step(tag+' search',async()=>{
     for(const q of ['한글','星河','リズム','C++','  한글  ','C++ & (A)']){
        await search.fill('NO_SUCH_6969')
        await row(page).waitFor({state:'hidden'})
        const start=Date.now()
        await search.fill(q)
        await target(page).waitFor()
        console.log('SEARCH',tag,q,Date.now()-start)
     }
   })
   await step(tag+' detail + link + back',async()=>{
     await search.fill('한글')
     await target(page).click()
     await panel(page).waitFor()
     if(key!=='pm')await page.getByText('BPM 변속 타임라인',{exact:true}).first().waitFor()
     const url=page.url()
     console.log('HASH',tag,new URL(url).hash)
     await shot(page,tag+'-detail')
     assert.ok(url.endsWith(key==='pm'?'#pmang-song=75':'#song=75'))
     await page.locator('.m-close:visible, .mob-detail-back:visible, .mob-detail [aria-label="뒤로"]:visible').first().click()
     await target(page).waitFor()
     await page.goto(origin+'/music/rankings',{waitUntil:'domcontentloaded'})
     await page.goto(url,{waitUntil:'domcontentloaded'})
     await panel(page).waitFor()
     if(width===390){await page.goBack();await panel(page).waitFor({state:'hidden'})}
     await page.goBack({waitUntil:'domcontentloaded'})
     await page.locator('.tbl-row:visible, .mob-rk-card:visible').first().waitFor()
   })
   await shot(page,tag+'-end')
   await page.context().close()
 }
}
const member=await session(1440,2)
await step('rankings',async()=>{
    await member.goto(origin+'/music/rankings')
    await member.locator('.tbl-row:visible').first().waitFor()
    await member.getByRole('button',{name:'보통만 보기'}).click()
    await shot(member,'member-ranking')
})
await step('OCR invalid followed by valid image',async()=>{
   const data=await member.evaluate(()=>{
     const c=document.createElement('canvas'); c.width=1200;c.height=900
     const g=c.getContext('2d');g.fillRect(0,0,1200,900);g.fillStyle='white';g.font='bold 65px Arial';g.fillText('98.765',848,595)
     return c.toDataURL().split(',')[1]
   })
   for(const valid of [false,true]){
      const r=await member.request.post(origin+'/api/parse-screenshot',{headers:{Origin:origin},multipart:{image:{name:'percent.png',mimeType:'image/png',buffer:valid?Buffer.from(data,'base64'):Buffer.from('bad')}}})
      assert.equal(r.status(),200)
      const result=await r.json()
      console.log('OCR',result)
      assert.equal(result.judgment_percent,valid?98.765:null)
      if(!valid)assert.ok(result.error)
   }
})
console.log('ERRORS',[...errors])
console.log('FAILED',failures)
await browser.close()
process.exitCode=Number(failures.length>0||errors.size>0)
