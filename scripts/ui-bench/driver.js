const ipc=window.__TAURI_INTERNALS__?.invoke,report=data=>ipc?ipc('report',{data}):console.log(JSON.stringify(data))
const fail=e=>report({end:1,error:String(e),trace:e?.stack,ui:document.body.innerText.slice(0,200)})
window.onerror=(m,s,l,c,e)=>fail(e||m)
window.onunhandledrejection=e=>fail(e.reason)
const frame=()=>new Promise(requestAnimationFrame),delay=ms=>new Promise(r=>setTimeout(r,ms)),q=s=>document.querySelector(s)
async function wait(f){for(let i=0;i<140;i++){if(f())return;await frame()}throw Error('timed out '+f)}
async function test(){
 const [name,n,duration]=ipc?await ipc('config'):location.search.slice(1).split(',')
 window.size=+n; window.cards=window.execs=0
 window.phase=name; const start=performance.now()
 const html=await (await fetch(name+'/index.html')).text()
 const doc=new DOMParser().parseFromString(html,'text/html')
 for(const link of doc.querySelectorAll('link')){
   const el=document.createElement('link')
   el.rel=link.rel
   el.href=name+'/'+link.getAttribute('href')
   document.head.append(el)
 }
 const script=document.createElement('script')
 script.type='module'
 script.src=name+'/'+doc.querySelector('script[type=module]').getAttribute('src')
 script.onerror=()=>fail('load '+name)
 document.head.append(script)
 if(location.hash==='#capture')return
 const board=()=>q('button.rail-board')
 await wait(board);board().click()
 const count=()=>document.querySelectorAll('.task-card').length
 await wait(()=>count()===size)
 const startup=performance.now()-start
 const area=()=>q('.composer textarea'),open=()=>q('.task-title').click(),close=()=>q('.drawer [aria-label="Close"]').click()
 open();await wait(area);await delay(220)
 const sample=()=>ipc?ipc('sample'):{}
 const stages={}
 async function measure(label,k,action,check){
   window.phase=label; window.cards=window.execs=0;let times=[],frames=[],first=await sample()
   for(let j=0;j<k;j++){
     await frame();const t=performance.now();action(j);await delay(0);document.body.offsetHeight;times.push(performance.now()-t)
     await frame();frames.push(performance.now()-t)
     if(!check(j))throw Error('check '+label+' '+j)
   }
   const last=await sample()
   stages[label]={times,frames,first,last,cards,execs}
 }
 let draft=''
 const type=()=>{draft+='x'; const a=area();Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype,'value').set.call(a,draft);a.dispatchEvent(new Event('input',{bubbles:true}))}
 const valid=()=>area()?.value===draft&&!q('.composer button.primary').disabled
 const switchTo=async p=>{
 const sel=q('select[aria-label="Project"]');sel.value=p;sel.dispatchEvent(new Event('change',{bubbles:true}));await frame()
 await wait(board);board().click()
 await wait(()=>count()===size&&q('.task-title').textContent.includes(p))
 open();await wait(area)
 }
 if(duration){
   window.memoryMode=true
   const samples=[],begin=performance.now()
   for(let cycle=0; ; cycle++){
     type()
     send(1000+cycle)
     send(2000+cycle,'second')
     await frame()
     await wait(()=>valid()&&q('.messages').textContent.includes('Update number '+(1000+cycle)))
     close();await wait(()=>!area())
     if(cycle%5===4){
       await switchTo('second')
       if(area().value!=='')throw Error('leaked memory workload draft')
       await switchTo('default')
     }else{
       open();await wait(area)
     }
     await wait(valid)
     await delay(250)
     samples.push({...await sample(),elapsed:performance.now()-begin})
     if(samples.at(-1).elapsed>=Number(duration)*1000)break
     await delay(Math.max(0,begin+(cycle+1)*2500-performance.now()))
   }
   await report({name,size,samples,end:1})
   return
 }
 await measure('warm',3,type,valid)
 await measure('type',30,type,valid)
 await measure('mixed',20,j=>{type();send(100+j)},j=>valid()&&q('.messages').textContent.includes('Update number '+(100+j)))
 await measure('background',10,j=>send(200+j,'second'),j=>valid()&&!q('.messages').textContent.includes('Update number '+(200+j)))
 await measure('drawer',10,j=>j%2?open():close(),j=>j%2?valid():!area())
 await switchTo('second');if(area().value!=='')throw Error('leaked draft')
 await switchTo('default');if(!valid())throw Error('lost draft')
 await report({name,size,stages,startup,end:1,project:true})
}
test().catch(fail)
