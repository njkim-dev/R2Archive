import {chromium} from '../frontend/node_modules/playwright/index.mjs'
import {execFileSync} from 'node:child_process'
import assert from 'node:assert/strict'
const origin='http://127.0.0.1:3000'
const browser=await chromium.launch({args:['--enable-unsafe-swiftshader']})
const failures=[], errors=new Set()
async function step(label,fn) {
  try {await fn(); console.log('PASS', label)}
  catch(e){failures.push(label);console.log('FAIL',label,e.message.slice(0,1100))}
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
   await step(tag+' filters',async()=>{
      await search.fill('')
      const channel=page.locator('[data-channel="moon"]:visible').first()
      await channel.click()
      await row(page).waitFor()
      await search.fill('한글')
      await target(page).waitFor({state:'hidden'})
      await page.locator('[data-channel="sun"]:visible').first().click()
      await target(page).waitFor()
   })
   await step(tag+' detail + link + back',async()=>{
     await search.fill('한글')
     await target(page).click()
     await panel(page).waitFor()
     if(key!=='pm')await page.getByText('BPM 변속 타임라인',{exact:true}).first().waitFor()
     const url=page.url()
     console.log('HASH',tag,new URL(url).hash)
     await page.context().grantPermissions(['clipboard-read','clipboard-write'],{origin})
     await page.getByRole('button',{name:'링크 복사',exact:true}).first().click()
     await page.waitForFunction(value=>navigator.clipboard.readText().then(text=>text===value),url)
     if(key!=='pm'){
       if(width>768)await page.getByRole('button',{name:'테이블로 보기'}).click()
       const timeline=page.locator('.bpm-table-val:visible,.mob-bpm-val:visible')
       await timeline.first().waitFor()
       assert.deepEqual(await timeline.allTextContents(),['131.5','142.3','171.5','189.5','120.3'])
       assert.deepEqual(await page.locator('.bpm-table-time:visible,.mob-bpm-time:visible').allTextContents(),['시작','1초','1초','1초','2초'])
       await timeline.nth(2).evaluate(el=>el.scrollIntoView({block:'center'}))
     }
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
await step('group standings',async()=>{
    const response=member.waitForResponse(r=>r.url().includes('rankings/songs')&&r.url().includes('group_id=7'))
    response.catch(()=>{})
    await member.getByText(/Fixture Seven 그룹 성과 목록/).first().click()
    assert.ok((await (await response).json()).some(row=>row.group_top))
    await member.locator('.tbl-row:visible').first().waitFor()
    await shot(member,'group-seven')
})
await step('member favorite and vote',async()=>{
    await member.goto(origin+'/music/')
    await row(member).waitFor()
    await member.getByPlaceholder(/검색어 입력/).first().fill('한글')
    const fav=target(member).getByRole('button',{name:'즐겨찾기 추가'})
    await fav.waitFor()
    await target(member).hover()
    await shot(member,'before-favorite')
    const ack=member.waitForResponse(r=>r.url().endsWith('/me/favorites/75')&&r.request().method()==='POST')
    ack.catch(()=>{})
    await fav.click()
    const remove=target(member).getByRole('button',{name:'즐겨찾기 해제'})
    await remove.waitFor()
    assert.equal((await ack).status(),201)
    await member.reload()
    await row(member).waitFor()
    await member.getByPlaceholder(/검색어 입력/).first().fill('한글')
    await remove.waitFor()
    await remove.click()
    await fav.waitFor()
    const ready=member.waitForResponse(r=>r.url().includes('/75/perceived/stats'))
    ready.catch(()=>{})
    await target(member).click()
    assert.equal((await ready).status(),200)
    await member.locator('.perceived-step').filter({hasText:/^8\.5$/}).first().click()
    await member.locator('.perceived-form-block').getByText('등록',{exact:true}).click()
    await member.locator('.perceived-avg .big').filter({hasText:'8.5'}).first().waitFor()
    await member.locator('.perceived-avg').evaluate(el=>el.scrollIntoView({block:'center'}))
    await member.waitForTimeout(200)
    await shot(member,'voted')
    await member.goto(origin+'/xyx/#song=75')
    await member.locator('.perceived-avg .big').filter({hasText:'8.5'}).first().waitFor()
    assert.equal((await member.request.delete(origin+'/api/xyx/songs/75/perceived',{headers:{Origin:origin},data:{}})).status(),200)
})
for(const uid of [0,2,1])await step('browser private access '+uid,async()=>{
    const page=await session(1440,uid)
    for(const key of ['kr','cn']){
        await page.goto(origin+paths[key]+'removed-songs')
        if(uid===1)await row(page).waitFor()
        else{
          await page.getByText(uid===2?/관리자 권한이 필요/:/로그인이 필요/).first().waitFor()
          assert.equal(await row(page).count(),0)
        }
        await shot(page,'private-'+key+uid)
    }
    await page.context().close()
})
await step('Pmang favorite live count and restore',async()=>{
    await member.goto(origin+paths.pm)
    await row(member).waitFor()
    await member.getByPlaceholder(/검색어 입력/).first().fill('한글')
    const item=target(member)
    const last=item.locator('.td.num').last()
    assert.equal((await last.innerText()).trim(),'1')
    for(const [method,action,expected] of [['POST','추가','2'],['DELETE','해제','1']]){
       await item.hover()
       const ack=member.waitForResponse(r=>r.url().endsWith('pmang-favorites/75')&&r.request().method()===method)
       ack.catch(()=>{})
       await item.getByRole('button',{name:'즐겨찾기 '+action}).click()
       assert.ok((await ack).ok())
       assert.equal((await last.innerText()).trim(),expected)
       if(method==='POST')await shot(member,'pmang-favorite')
    }
})
await step('shop image API malformed image, order, no matches and unavailable',async()=>{
    const pixels=await member.evaluate(()=>{
        const canvas=document.createElement('canvas');canvas.width=300;canvas.height=300
        const ctx=canvas.getContext('2d');ctx.fillStyle='#476fa4';ctx.fillRect(0,0,300,300)
        return canvas.toDataURL().split(',')[1]
    })
    for(const [sex,slot,mode,status] of [['male','bad','cpu',422],['female','top','cpu',200],['male','top','cpu',200],['male','hair','cpu',200],['male','all','terra',503],['male','top','cpu',200]]){
      const r=await member.request.post(origin+'/api/shop/image-search',{headers:{Origin:origin},multipart:{sex,slot:slot==='bad'?'top':slot,mode,image:{name:'outfit.png',mimeType:'image/png',buffer:slot==='bad'?Buffer.from('broken'):Buffer.from(pixels,'base64')}}})
      console.log('SHOP',sex,slot,mode,r.status())
      assert.equal(r.status(),status)
      if(status===200)assert.deepEqual((await r.json()).items.map(i=>i.id),sex==='female'?[]:slot==='hair'?['41000']:Array.from({length:12},(_,i)=>String(41001+i)))
    }
})
for(const width of [1440,390])await step('render outfit '+width,async()=>{
    const page=await session(width)
    let models=0,textures=0
    page.on('response',r=>{if(r.ok()){if(r.url().includes('/models/'))models++;if(r.url().includes('/textures/'))textures++}})
    await page.goto(origin+'/shop?sex=male')
    await page.locator('[data-item-id="41000"] .shop-card-select').click()
    await page.locator('[data-item-id="41001"] .shop-card-select').click()
    if(width===390)await page.getByRole('button',{name:'아이템 현황',exact:true}).click()
    await page.locator('.shop-panel').getByRole('button',{name:'선택한 아이템 미리보기',exact:true}).click()
    const preview=page.locator('.shop-outfit-dialog')
    await preview.locator('canvas').first().waitFor({timeout:9000})
    await page.waitForTimeout(1100)
    const canvas=preview.locator('canvas').first()
    const angle=()=>canvas.getAttribute('data-view-angle')
    const old=await angle(),box=await canvas.boundingBox()
    for(let i=0;i<4;i++){
      await page.mouse.move(box.x+box.width/2-60,box.y+box.height/2)
      await page.mouse.down();await page.mouse.move(box.x+box.width/2+20,box.y+box.height/2,{steps:6});await page.mouse.up()
    }
    await page.waitForTimeout(300)
    console.log('ROTATION',width,old,await angle())
    assert.notEqual(await angle(),old)
    await shot(page,'outfit-'+width)
    console.log('RENDER',width,models,textures,await preview.locator('.shop-stage-status').allTextContents())
    assert.ok(models>=3&&textures>=3)
    assert.ok(!(await preview.locator('.shop-stage-status').allTextContents()).join('').trim())
    await page.context().close()
})
console.log('ERRORS',[...errors])
console.log('FAILED',failures)
await browser.close()
process.exitCode=Number(failures.length>0||errors.size>0)
