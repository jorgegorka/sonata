import {createRequire} from 'node:module'
import {mkdirSync} from 'node:fs'
import assert from 'node:assert/strict'
const {chromium,webkit}=createRequire(process.env.PLAYWRIGHT_ROOT?process.env.PLAYWRIGHT_ROOT+'/package.json':import.meta.url)('playwright')
const name=process.argv[2]
assert(['base','solid','shell','flow'].includes(name))
const out='results/'+name
mkdirSync(out,{recursive:true})
const palette={mode:'dark',background:'#1a1b26',panel:'#24283b',text:'#c0caf5',muted:'#a9b1d6',border:'#414868',accent:'#7aa2f7',mine:'#283457',red:'#f7768e',green:'#9ece6a',yellow:'#e0af68',orange:'#ff9e64',console_bg:'#16161e',console_text:'#c0caf5'}
for(const [engine,browser] of [['chrome',chromium],['webkit',webkit]]){
 const b=await browser.launch(engine==='chrome'?{channel:'chrome'}:{})
 try {
 const errors=[]
 const p=await b.newPage({viewport:{width:1100,height:720}})
 console.log(engine,b.version())
 p.on('pageerror',e=>errors.push(e.message))
 p.on('console',m=>{if(m.type()==='error')errors.push(m.text())})
 await p.route('**/*',r=>{
   const url=new URL(r.request().url())
   return url.origin==='https://probe.test' && /^\/[\w./-]+$/.test(url.pathname)?r.fulfill({path:'dist'+url.pathname}):r.abort()
 })
 await p.addInitScript(()=>Object.assign(window,JSON.parse(sessionStorage.options??'{}')))
 if(name==='flow'){
   p.setDefaultTimeout(4500)
   p.on('pageerror',e=>console.log(e))
   await p.goto('https://probe.test/flow/index.html')
   await p.screenshot({path:out+"/"+engine+"-start.png"})
   await p.locator('.wf-step').first().waitFor()
   const draft=p.locator('.wf-step').filter({hasText:'Draft'})
   await draft.click()
   const input=p.locator('.wf-panel input').first()
   await input.focus()
   await input.press('End')
   await p.keyboard.type(' report',{delay:30})
   console.log('editor',await input.inputValue())
   assert.equal(await input.inputValue(),'Draft report')
   const pos=await draft.boundingBox()
   await p.mouse.move(pos.x+20,pos.y+20)
   await p.mouse.down()
   await p.mouse.move(pos.x+86,pos.y+21,{steps:10})
   await p.mouse.up()
   const node=draft.locator('..')
   await node.focus()
   const moved=await draft.boundingBox()
   await p.keyboard.press('ArrowRight')
   await p.waitForFunction(x=>Array.from(document.querySelectorAll('.wf-step')).find(n=>n.textContent.includes('Draft')).getBoundingClientRect().x>x,moved.x)
   await p.screenshot({path:out+'/'+engine+'-editor.png'})
   await p.locator('.wf-toolbar .primary').click()
   await p.waitForFunction(()=>document.title==='Saved')
   const saved=await p.evaluate(()=>JSON.parse(localStorage.flow))
   assert.equal(saved.def.steps[0].name,"Draft report")
   assert.notEqual(saved.def.steps[0].pos.x,saved.def.steps[1].pos.x)
   await p.reload()
   await p.getByText('Draft report',{exact:true}).waitFor()
   await p.locator('.wf-toolbar button').first().click()
   assert.equal(await p.locator('.wf-step').count(),3)
   await p.locator('.wf-head h1').click()
   await p.keyboard.press('Delete')
   assert.equal(await p.locator('.wf-step').count(),2)
   const source=await draft.locator('.source').boundingBox()
   const target=await p.locator('.wf-end .target').boundingBox()
   await p.mouse.move(source.x+5,source.y+5)
   await p.mouse.down()
   await p.mouse.move(target.x+5,target.y+5,{steps:20})
   await p.mouse.up()
   await p.locator('.wf-edge-label input').waitFor()
   await p.locator('.wf-edge-label input').fill('skip')
   await p.keyboard.press('Enter')
   assert.equal(await p.locator('.solid-flow__edge').count(),4)
   assert.deepEqual(errors,[])
   continue
 }
 if(process.argv[3]==='views'){
   p.setDefaultTimeout(6000)
   const path='results/views/'+name
   mkdirSync(path,{recursive:true})
   const capture=async (label,selector)=>{
     await p.locator(selector).first().waitFor()
     await p.mouse.move(0,0)
     await p.waitForTimeout(300)
     await p.screenshot({path:path+'/'+engine+'-'+label+'.png',animations:'disabled'})
     console.log(engine,label)
   }
   await p.goto('https://probe.test/index.html?'+name+',50#capture')
   await capture('dashboard','.hub-dashboard')
   for(const [index,label] of ['roadmap','specs','plans','runs','reviews','lessons','definitions'].entries()){
     await p.locator('.hub-nav button').nth(index+1).click()
     await capture(label,'.workflow-hub .hub-tools input[type=search]')
   }
   await p.locator('.sidebar > button').nth(2).click()
   await capture('bots','.bot-card')
   await p.locator('.project-header button').last().click()
   await capture('projects','.project-list')
   for(const [index,label] of ['recurring','archive','settings'].entries()){
     await p.locator('.sidebar-footer button').nth(index+1).click()
     await capture(label,'main h1')
   }
   await p.locator('#settings-tab-skills').click()
   await capture('skills','.tab-panel .primary')
   await p.locator('.rail-board').click()
   await p.locator('.board-header .primary').click()
   await capture('new-task','dialog textarea')
   assert.deepEqual(errors,[])
   continue
 }
 if(process.argv[3]==='admin'){
   p.setDefaultTimeout(5000)
   p.on('pageerror',e=>console.error(e))
   await p.goto('https://probe.test/index.html?'+name+',50,fresh#capture')
   await p.locator('#onboarding-job').pressSequentially('Writer')
   await p.locator('#onboarding-tasks').pressSequentially('Compare drafts')
   assert.equal(await p.locator('#onboarding-job').inputValue(),'Writer')
   await p.getByText('Skip personalization',{exact:true}).click()
   await p.getByText('Choose…',{exact:true}).click()
   await p.locator('.setup .primary').click()
   await p.locator('.sidebar > button').nth(2).click()
   await p.getByText('New bot',{exact:true}).click()
   await p.locator('.editor-title').fill('Writer')
   assert.equal(await p.locator('form select').first().inputValue(),'default')
   await p.locator('.sidebar-footer button').last().click()
   await p.locator('.updates-checkbox input').uncheck()
   await p.locator('#settings-tab-skills').click()
   await p.locator('.tab-panel .primary').click()
   await p.locator('.editor-title').fill('Summarize')
   await p.screenshot({path:out+'/'+engine+'-skill.png'})
   assert.deepEqual(errors,[])
   continue
 }
 if(process.argv[3]==='hub'){
   p.setDefaultTimeout(4500)
   p.on('pageerror',e=>console.error(e))
   await p.goto('https://probe.test/index.html?'+name+',50#capture')
   for(let page=1; page<8; page++){
     console.log(engine,page)
     await p.locator('.hub-nav button').nth(page).click()
     const search=p.locator('.hub-tools input[type=search]')
     await search.click()
     await p.keyboard.type('draft',{delay:30})
     assert.equal(await search.inputValue(),'draft')
     if(page===1){
       await p.locator('.hub-content .primary').first().click()
       const title=p.locator('.hub-form input[name=title]')
       const description=p.locator('.hub-form textarea')
       await title.click()
       await p.keyboard.type('Feature',{delay:30})
       await description.click()
       await p.keyboard.type('Acceptance',{delay:30})
       await p.locator('.hub-form select[name=priority]').selectOption('1')
       await p.locator('.hub-form select[name=position]').selectOption('later')
       await title.focus()
       await p.evaluate(()=>window.refreshHub())
       await p.waitForTimeout(500)
       assert.equal(await title.inputValue(),'Feature')
       assert(await title.evaluate(el=>document.activeElement===el))
       assert.equal(await description.inputValue(),'Acceptance')
       assert.equal(await p.locator('.hub-form select[name=priority]').inputValue(),'1')
       assert.equal(await p.locator('.hub-form select[name=position]').inputValue(),'later')
       await p.locator('.hub-close').click()
       await p.locator(".hub-back").click()
       assert.equal(await search.inputValue(),'draft')
     }
   }
   await p.locator('.hub-nav button').nth(1).click()
   assert.equal(await p.locator('.hub-tools input[type=search]').inputValue(),'draft')
   assert.deepEqual(errors,[])
   continue
 }
 if(process.argv[3]==='forms'){
   p.setDefaultTimeout(4500)
   p.on('pageerror',e=>console.error(e))
   await p.goto('https://probe.test/index.html?'+name+',50#capture')
   await p.locator('.rail-board').click()
   await p.locator('.board-header .primary').click()
   const description=p.locator('dialog textarea')
   await description.waitFor()
   assert(await description.evaluate(el=>el===document.activeElement))
   assert(await p.locator('dialog [type=submit]').isDisabled())
   await description.fill('Review draft')
   assert(await p.locator('dialog [type=submit]').isEnabled())
   await p.locator('dialog .property-control').first().click()
   await p.locator('dialog fieldset').waitFor()
   await p.keyboard.press('Escape')
   await p.locator('dialog fieldset').waitFor({state:'detached'})
   await description.fill('')
   await p.keyboard.press('Escape')
   await p.locator('dialog').waitFor({state:'detached'})
   await p.locator('.sidebar-footer button').nth(1).click()
   await p.locator('main .primary').click()
   await p.locator('dialog input[type=time]').waitFor()
   await p.locator('dialog [type=submit]').click()
   await p.locator('dialog [role=alert]').first().waitFor()
   await p.keyboard.press('Escape')
   await p.locator('dialog').waitFor({state:'detached'})
   assert.deepEqual(errors,[])
   continue
 }
 if(process.argv[3]==='board'){
   p.setDefaultTimeout(5000)
   p.on('pageerror',e=>console.error(e))
   await p.goto('https://probe.test/index.html?'+name+',200#capture')
   await p.locator('.rail-board').click()
   await p.locator('.task-title').first().waitFor()
   assert.equal(await p.locator('.task-card').count(),200)
   await p.screenshot({path:out+'/'+engine+'-board.png'})
   const post=project=>p.evaluate(async project=>{
     window.cards=window.execs=0
     for(let i=0;i<10;i++)window.send(200+i,project)
     await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)))
     return [window.cards,window.execs]
   },project)
   const background=await post("second")
   const active=await post("default")
   console.log({background,active})
   assert.deepEqual(background,[0,0])
   assert.equal(active[1],10)
   await p.locator('.task-title').first().click()
   await p.locator('.drawer').waitFor()
   await p.locator('.drawer [aria-label="Close"]').click()
   await p.locator('.drawer').waitFor({state:'detached'})
   assert.deepEqual(errors,[])
   continue
 }
 if(name==='shell'){
   p.setDefaultTimeout(4500)
   p.on("pageerror", e => console.error(e))
   for(const language of ['en','es','de','fr']){
     await p.goto('https://probe.test/index.html?shell,50,'+language+'#capture')
     await p.locator('.rail-board').waitFor()
     await p.locator('select').first().selectOption('second')
     await p.locator('.sidebar > button').nth(2).click()
     await p.locator('.bot-card').first().waitFor()
     assert.equal(await p.locator('.bot-card').count(),6)
     await p.locator('.project-header button').last().click()
     await p.locator('.project-list').waitFor()
     await p.locator('.project-header button').first().click()
     await p.locator('dialog input').first().waitFor()
     await p.keyboard.press('Escape')
     await p.locator('dialog').waitFor({state:'detached'})
     assert.equal(await p.locator('html').getAttribute('lang'),language)
     await p.screenshot({path:out+'/'+engine+'-'+language+'.png'})
     await p.evaluate(opts=>{sessionStorage.options=JSON.stringify(opts)},{language:({en:'es',es:'de',de:'fr',fr:'en'})[language],palette})
   }
   assert.deepEqual(errors,[])
   continue
 }
 const done=p.waitForEvent('console',{predicate:m=>m.text().startsWith('{"')&&JSON.parse(m.text()).end,timeout:25000})
 await p.goto('https://probe.test/index.html?'+name+',50')
 const result=JSON.parse((await done).text())
 assert(!result.error,JSON.stringify(result))
 console.log(Object.entries(result.stages).map(([k,v])=>[k,v.cards,v.execs]))
 for(const [width,height] of [[760,480],[1100,720],[1440,900]]){
   await p.setViewportSize({width,height})
   for(const theme of ['light','dark','omarchy']){
     await p.emulateMedia({colorScheme:theme==='light'?'light':'dark'})
     for(const language of ['en','es','de','fr']){
       await p.evaluate(opts=>{sessionStorage.options=JSON.stringify(opts)},{language,palette:theme==='omarchy'?palette:null})
       await p.goto('https://probe.test/index.html?'+name+',50,'+width+','+theme+','+language+'#capture')
       await p.locator('.rail-board').click({timeout:5000})
       await p.locator('.task-title').first().waitFor({timeout:5000})
       const path=out+'/'+[engine,width,height,theme,language].join('-')
       await p.screenshot({path:path+'-board.png',animations:'disabled'})
       await p.locator('.task-title').first().click()
       await p.mouse.move(0,0)
       await p.locator('.composer textarea').fill('Review the plan')
       await p.screenshot({path:path+'-drawer.png',animations:'disabled'})
     }
   }
 }
 assert.deepEqual(errors,[])
 } finally {await b.close()}
}
