import {chromium} from '@playwright/test'
import assert from 'node:assert/strict'
const origin='https://r2archive.com'
const headers={'X-R2Archive-Test':'1','Cache-Control':'no-cache'}
const browser=await chromium.launch({args:['--use-angle=swiftshader','--enable-unsafe-swiftshader','--mute-audio']})
let failed=false
for (const width of [1440,390]) {
 const ctx=await browser.newContext({baseURL:origin,extraHTTPHeaders:headers,viewport:{width,height:900},isMobile:width<500,hasTouch:width<500,serviceWorkers:'block'})
 const page=await ctx.newPage()
 page.setDefaultTimeout(17000)
 const counts={requests:0,limited:0,server:0,alerts:0,tracking:0,external:0,errors:0,fixture:0,other:0}
 page.on('dialog',async d=>{counts.alerts++;await d.dismiss()})
 page.on('pageerror',e=>{counts.errors++;console.log('error',e.name)})
 page.on('response',r=>{counts.requests++;if(r.status()===429)counts.limited++;if(r.status()>=500)counts.server++
  if(r.status()>=400 && new URL(r.url()).pathname.startsWith('/api/'))console.log('status',r.status(),new URL(r.url()).pathname.replace(/\d+/g,'n').slice(0,60))})
 await ctx.route('**/*',async route=>{
  const r=route.request(),u=new URL(r.url()),p=u.pathname
  if(u.origin!==origin){counts.external++;console.log('external',u.hostname);return route.abort()}
  if(p.includes('/analytics/')){counts.tracking++;return route.fulfill({status:204})}
  if(!['GET','HEAD'].includes(r.method())||r.resourceType()==='media'||/\.(mp3|ogg|wav|mp4|webm)$/i.test(p))return route.abort()
  if(p.startsWith('/api/')&&/\/(rankings|ranking|comments|records|play-videos|practice-sections|personal-categories|xyx-categories|feedback|groups|achievements)(\/|$)/.test(p)){counts.fixture++;return route.fulfill({json:[]})}
  return route.continue()
 })
 const go=async path=>{const t=Date.now();const response=await page.goto(path,{waitUntil:'domcontentloaded'}); assert.equal(response.status(),200)
  if(await page.locator('dialog.security-notice[open]').count()) await page.keyboard.press('Escape')
  return t}
 const test=async (name,fn)=>{try{await fn();console.log(width,name,'pass')}catch(e){failed=true;console.log(width,name,'FAIL',e.name,e.message.split('\n')[0].slice(0,105))}}
 const snap=name=>page.screenshot({path:'guest-'+width+'-'+name+'.png',timeout:5000})
 await test('home',async()=>{
  await go('/');await page.locator('.services strong').first().waitFor()
  assert.deepEqual(await page.locator('.services strong').allTextContents(),['음악 둘러보기','의상 입어보기','내 옷장 열기'])
  await page.keyboard.press('Escape');await snap('home')
  if(width===1440)for(const p of ['status','manifest','admin/status','archive/qa','files/qa/empty.txt']){
    const r=await ctx.request.get('/api/game-repair/'+p);console.log('retired',p,r.status());assert.equal(r.status(),404)
  }
  await go(width===1440?'/game-repair':'/game-repair/admin')
  await page.waitForURL(origin+'/')
 })
 for (const path of ['/music/','/xyx/','/music/pmang-songs']) await test(path,async()=>{
  const start=await go(path)
  const rows=page.locator('[data-song-id]:visible')
  await rows.first().waitFor()
  console.log(width,path,'visible ms',Date.now()-start)
  await page.keyboard.press('Escape')
  const search=page.locator('input[placeholder*="검색어 입력"]:visible').first()
  await search.fill('가漢カ+__absent_7711')
  await rows.first().waitFor({state:'hidden'})
  await search.fill('');await rows.first().waitFor()
  await page.mouse.move(width*.61,410)
  for(const y of [520,790,380]){await page.mouse.wheel(0,y);await page.waitForTimeout(260)}
  await rows.first().waitFor()
  if(path.includes('pmang')){await snap('pmang');return}
  const row=rows.nth(2),id=await row.getAttribute('data-song-id')
  const t=Date.now()
  const [r]=await Promise.all([page.waitForResponse(r=>new URL(r.url()).pathname.endsWith('/songs/'+id)),row.click()])
  assert.equal(r.status(),200)
  await page.locator('.m-close:visible,.mob-detail.open:visible').first().waitFor()
  console.log(width,path,'detail ms',Date.now()-t)
  await snap(path.split('/')[1])
 })
 await test('rankings UI synthetic scores',async()=>{
  await go('/music/rankings')
  await page.locator('.tbl-row:visible,.mob-rk-card:visible').first().waitFor()
  await page.getByRole('button',{name:'보통만 보기'}).click()
  await snap('ranking')
 })
 await test('shop',async()=>{
  await go('/shop')
  const card=page.locator('.shop-card:visible').first()
  await card.waitFor({timeout:30000})
  const input=page.getByLabel('아이템 이름으로 검색',{exact:true})
  await input.fill('absent_7711');await card.waitFor({state:'hidden'})
  await input.fill('');await card.waitFor();await snap('shop')
 })
 console.log(width,JSON.stringify(counts))
 if(counts.alerts||counts.tracking||counts.limited||counts.server||counts.errors)failed=true
 await ctx.close()
}
await browser.close()
if(failed)process.exitCode=1
