import {createRequire} from 'node:module'
import assert from 'node:assert/strict'
import {appendFileSync} from 'node:fs'

const {webkit}=createRequire(process.env.PLAYWRIGHT_ROOT?process.env.PLAYWRIGHT_ROOT+'/package.json':import.meta.url)('playwright')
const seconds=Number(process.argv[2]??1800)
const output=process.argv[3]??'results/soak.jsonl'
const browser=await webkit.launch()
try {
 const p=await browser.newPage({viewport:{width:1100,height:720}})
 p.setDefaultTimeout(7000)
 const errors=[]
 p.on('pageerror',e=>errors.push(e.message))
 p.on('console',m=>{if(m.type()==='error')errors.push(m.text())})
 await p.route('**/*',r=>{
   const url=new URL(r.request().url())
   return url.origin==='https://probe.test' && /^\/[\w./-]+$/.test(url.pathname)?r.fulfill({path:'dist'+url.pathname}):r.abort()
 })
 await p.addInitScript(()=>{
   const intervals=new Set()
   const active=new Set()
   const start=window.setInterval.bind(window)
   const clear=window.clearInterval.bind(window)
   window.setInterval=(...args)=>{const id=start(...args);intervals.add(id);return id}
   window.clearInterval=id=>{intervals.delete(id);clear(id)}
   const timeout=window.setTimeout.bind(window)
   const cancel=window.clearTimeout.bind(window)
   window.setTimeout=(fn,ms,...args)=>{
     const id=timeout(()=>{active.delete(id);fn(...args)},ms)
     active.add(id)
     return id
   }
   window.clearTimeout=id=>{active.delete(id);cancel(id)}
   window.openTerminals=0
   window.closedTerminals=0
   window.counts=()=>({intervals:intervals.size,timeouts:active.size,subscriptions:window.subscriptions(),registered:window.registered(),
     terminals:window.openTerminals,disposed:window.closedTerminals,attached:document.querySelectorAll('.xterm').length})
 })
 await p.goto('https://probe.test/index.html?solid,200#capture')
 const started=Date.now()
 const drafts=new Map()
 let i=0, baseline
 do{
   const project=i%2?'second':'default'
   await p.locator('.project-switcher select').selectOption(project)
   await p.locator('.rail-board').click()
   await p.locator('.task-title').first().waitFor()
   for(let j=0;j<2;j++){
     const index=(i+j+5)%6
     const key=project+index
     const title=p.locator('.task-title').nth(index)
     await title.scrollIntoViewIfNeeded()
     await title.click()
     if(!await p.locator('.composer textarea').count()){
       await p.waitForTimeout(300)
       if(!await p.locator('.composer textarea').count()){
         console.error(i,j,await title.textContent(),await p.locator('.drawer').allTextContents(),errors)
         await p.screenshot({path:output+'.png'})
       }
     }
     const box=p.locator('.composer textarea')
     assert.equal(await box.inputValue(),drafts.get(key)??'')
     const next='Draft '+i+'-'+j
     await box.fill(next)
     drafts.set(key,next)
     await p.evaluate(({project,i})=>{window.send(100+i,project);window.send(100+i,project==='second'?'default':'second')},{project,i})
     if(!j){
       await p.getByText('Terminal',{exact:true}).click()
       await p.locator('.xterm').waitFor({state:'attached'})
       await p.getByText('Hide terminal',{exact:true}).click()
       await p.locator('.drawer [aria-label="Close"]').click()
     }else{
       await p.locator('.drawer .panel-toggle').click()
       const address=p.locator('.browser-toolbar input')
       await address.fill('https://example.test/'+i)
       await address.press('Enter')
       await p.locator('.browser-header button').click()
       await p.locator('.rail-board').click()
     }
   }
   await p.locator('.task-title').first().waitFor()
   await p.waitForTimeout(600)
   const counts=await p.evaluate(()=>window.counts())
   assert.deepEqual(errors,[])
   assert.equal(counts.terminals,i+1)
   assert.equal(counts.terminals,counts.disposed)
   assert.equal(counts.attached,0)
   assert.equal(counts.subscriptions,1)
   baseline??=counts
   assert.equal(counts.registered,baseline.registered)
   assert.equal(counts.intervals,baseline.intervals)
   assert(counts.timeouts<=baseline.timeouts+2)
   const elapsed=(Date.now()-started)/1000
   const record={cycle:++i,project,elapsed,...counts}
   appendFileSync(output,JSON.stringify(record)+'\n',{flag:i===1?'wx':'a'})
   if(i===1||i%20===0||elapsed>=seconds)console.log(record)
   if(elapsed>=seconds)break
   await p.waitForTimeout(Math.min(4500,(seconds-elapsed)*1000))
 }while(true)
}finally{await browser.close()}
