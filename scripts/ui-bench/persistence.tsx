import {render} from "@solidjs/web";
import {api,projectApi} from "../api";
import {ProjectContext} from "./context";
import {createProjectStore} from "./stores";
import WorkflowEditor from "./WorkflowEditor";
import "../styles.css";
const expected=EXPECTED_ROOT;
const report=result=>fetch("/result",{method:"POST",body:JSON.stringify(result)});
const fail=e=>report({error:e instanceof Error?e.message:e});
const check=(condition,message)=>{if(!condition)throw Error(message)};
// Wall time in the real debug WebView, including IPC and deserialization.
// Keep these small SQLite profile measurements separate from the release fixture.
async function measure(read){
 const samples=[];
 for(let i=0;i<20;i++){
   const start=performance.now();
   const rows=await read();
   check(Array.isArray(rows)&&rows.length>0,"Expected populated profile");
   samples.push(performance.now()-start);
 }
 return samples;
}
async function run(){
 const mode=await (await fetch("/phase")).text();
 const settings=await api.getSettings();
 check(settings.bots_root===expected+"/bots" && settings.logs_dir===expected+"/data/logs","Unexpected data roots");
 const events=[];
 const stop=await api.onUiEvent(e=>events.push(e.type));
 const backend=projectApi("default");
 if(mode==="write"){
   check(!settings.setup_done&&!settings.bots_exist,"Expected pristine profile");
   await api.setPaused(true);
   await api.setAutomaticUpdates(false);
   await api.finishSetup(null);
   await api.finishOnboarding();
 }
 check(await api.getPaused(),"Worker not paused");
 const bots=await backend.listBots();
 const name="Offline migration probe";
 if(mode==="write")await backend.createWorkflow({name,when_to_use:"Smoke only",def:{version:1,start:"draft",start_pos:null,done_pos:null,
   steps:[{id:"draft",name:"Draft",bot_id:bots[0].id,instructions:"Write a note",arrows:[{to:"done",outcome:null}],pos:null}]}});
 const workflow=(await backend.listWorkflows()).find(w=>w.name===name);
 check(workflow,"Missing workflow");
 let save;
 const saved=new Promise(r=>save=r);
 const dispose=render(()=><ProjectContext value={createProjectStore("default",fail,backend)}>
   <main class="main" style={{height:"100vh"}}>
     <WorkflowEditor workflow={workflow} bots={bots} otherNames={[]} onCancel={()=>{}} onSaved={save}/>
   </main>
 </ProjectContext>,document.getElementById("root"));
 const wait=()=>new Promise(r=>setTimeout(r,60));
 for(let n=0;n<40&&!document.querySelector(".wf-step");n++)await wait();
 const step=document.querySelector(".wf-step");
 check(step,"Missing step");
 step.click();
 await wait();
 const field=document.querySelector(".wf-panel input");
 check(field,"Missing inspector");
 if(mode==="write"){
   field.value="Edited step";
   field.dispatchEvent(new Event("input",{bubbles:true}));
   await wait();
   document.querySelector(".wf-toolbar .primary").click();
   await saved;
   await backend.createWorkItem({title:"Isolated task",instructions:"Offline test",executor:{kind:"workflow",name},parent_id:null,manual_start:true,depends_on:[],files:[]});
   await wait();
 }
 check(field.value==="Edited step","Missing saved change");
 const record=(await backend.listWorkflows()).find(w=>w.id===workflow.id);
 check(record.def.steps[0].name==="Edited step","Change missing from database");
 const item=(await backend.listWorkItems()).find(w=>w.title==="Isolated task");
 check(item?.state==="pending","Task missing or unexpectedly started");
 stop();dispose();
 const ipcMs=mode==="read"?{
   listWorkflows:await measure(backend.listWorkflows),
   listWorkItems:await measure(backend.listWorkItems),
 }:undefined;
 await report({workflow:record,item:item.id,events,ipcMs});
}
window.addEventListener("error",event=>fail(event.message));
window.addEventListener("unhandledrejection",event=>fail(event.reason));
run().catch(fail);
