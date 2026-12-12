// Appended only to the reference checkout's in-memory Vite build.
import {api as referenceApi,projectApi as referenceProject} from "./api"
async function verifyRollback(){
 const expected=EXPECTED_ROOT
 const settings=await referenceApi.getSettings()
 if(settings.bots_root!==expected+"/bots" || settings.logs_dir!==expected+"/data/logs" ||
    settings.automatic_updates || !await referenceApi.getPaused()) throw Error("Unexpected profile or settings")
 const backend=referenceProject('default')
 const workflow=(await backend.listWorkflows()).find(w=>w.name==="Offline migration probe")
 const item=(await backend.listWorkItems()).find(w=>w.title==="Isolated task")
 const {session,run}=await (await fetch('/execution')).json()
 const history=await backend.getWorkflowRun(run)
 if(history.run.status!=="finished"||!history.visits.some(v=>v.session_id===session)) throw Error("Run missing")
 const messages=await backend.getSessionMessages(session)
 const wait=async f=>{
   for(let i=0;i<120;i++){const value=f();if(value)return value;await new Promise(r=>setTimeout(r,50))}
   throw Error("Timed out waiting for "+f+" "+document.body.innerText.slice(0,200))
 }
 const find=s=>document.querySelector(s)
 ;(await wait(()=>find('.rail-board'))).click()
 ;(await wait(()=>find('[aria-controls=work-pending]'))).click()
 await wait(()=>[...document.querySelectorAll('.task-title')].find(t=>t.textContent==='Isolated task'))
 find('.rail-overview').click()
 ;(await wait(()=>find('.hub-nav button:last-of-type'))).click()
 const row=await wait(()=>[...document.querySelectorAll('li.task-row')].find(t=>t.textContent.includes(workflow.name)))
 row.querySelectorAll('.actions button')[1].click()
 await wait(()=>find('.wf-step')?.textContent.includes('Edited step'))
 return {workflow,item:item.id,session,run,messages:messages.length,status:history.run.status}
}
verifyRollback().catch(e=>({error:String(e)})).then(result=>fetch('/result',{method:'POST',body:JSON.stringify(result)}))
