const split=process.argv[2]==='split'
const limit=burst=>({rateLimit:{average:20,period:'1s',burst}})
const routes={entryPoints:['browser'],tls:{},service:'backend'}
const routers={web:{...routes,rule:'PathPrefix(`/`)',priority:10,middlewares:['web','concurrency']}}
const middlewares={web:limit(60),concurrency:{inFlightReq:{amount:40}}}
if(split){
 routers.covers={...routes,priority:21,rule:'(Method(`GET`) || Method(`HEAD`)) && (PathPrefix(`/static/rnr_image/`) || PathPrefix(`/static/xyx/rnr_image/`) || PathPrefix(`/static/pmang_image/`))',middlewares:['covers','concurrency']}
 middlewares.covers={rateLimit:{average:80,period:'1s',burst:160}}
}
const services={backend:{loadBalancer:{servers:[{url:'http://127.0.0.1:3000'}]}}}
console.log(JSON.stringify({http:{services,routers,middlewares}}))
