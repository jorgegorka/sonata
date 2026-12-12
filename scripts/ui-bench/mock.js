import {data} from './data'
const {projects,bots,sessions,items,msg,messages}=data(window.size),listeners=new Set()
let setup=!location.search.includes('fresh')
let progress={profile:{job:'',tasks:''},stage:'profile',project:null,selected:[],skip:false}
export async function invoke(cmd,a={}){
 switch(cmd){
 case 'update_workflow':return {...a.input,id:a.workflowId}
 case 'get_onboarding':return {progress,status:'idle'}
 case 'save_onboarding':progress=a.progress;return {progress,status:'idle'}
 case 'finish_project_setup':setup=true;return projects[0]
 case 'herdr_status':return {error:null,version:'test',protocol:1}
 case 'session_terminal':return 'test'
 case 'get_settings':return {setup_done:setup,language:'en',hop_limit:3,language_system:'en',automatic_updates:true,bots_root:'/test',language_resolved:window.language||'en'}
 case 'omarchy_theme':return window.palette??null
 case 'list_projects':return projects
 case 'list_bots':return bots
 case 'list_sessions':return sessions
 case 'list_work_items':return items.filter(w=>w.project_id===a.projectId)
 case 'get_session_messages':return messages(a.sessionId)
 case 'get_paused':return false
 case 'project_overview':return {deliveries:[],earlier:[],needs_you:[],waiting:[]}
 case 'lessons':case 'problems':case 'workflow_history':return []
 case 'project_hub':return {runs:[],specs:[],reviews:[],plans:[]}
 case 'project_roadmap':return {features:[],milestones:[],deliveries:[]}
 default:return cmd.startsWith('list_')||['session_activity','session_glances','detect_providers','usage_limits'].includes(cmd)?[]:null
 }
}
const registered=new Set()
export async function listen(name,cb){
 registered.add(cb)
 if(name==='ui-event')listeners.add(cb)
 return ()=>{registered.delete(cb);listeners.delete(cb)}
}
export const getCurrentWebview=()=>({onDragDropEvent:async()=>()=>()=>{}})
export const open=async()=>setup?null:"/test/work",ask=async()=>false,openUrl=async()=>{}
window.refreshHub=()=>listeners.forEach(f=>f({payload:{type:'work_items_changed',project_id:'default'}}))
window.subscriptions=()=>listeners.size
window.registered=()=>registered.size
window.send=(j,p='default')=>{
 const post=payload=>listeners.forEach(f=>f({payload}))
 post({type:'session_status',session_id:p+'-'+(1+j%(size-1)),status:'starting',project_id:p})
 post({type:'message_added',message:msg(j,p+'-0'),project_id:p})
}
export const save=open,getVersion=open
