export function data(n){
 const now=location.hash==='#capture'?'2026-01-01T10:00:00Z':new Date().toISOString(),projects=['default','second'].map(id=>({id,name:id,archived_at:null,default_provider:'claude'}))
 const bots=projects.flatMap(({id:p})=>Array.from({length:6},(_,i)=>({id:p+i,project_id:p,handle:'bot'+i,display_name:'Bot '+i,status:'working',provider:'claude',color:'#542abb',skill_ids:[],config_version:1})))
 const sessions=projects.flatMap(({id:p})=>Array.from({length:n},(_,i)=>({id:p+'-'+i,project_id:p,bot_id:p+(i%6),title:p+' task '+i,number:i+1,status:'working',created_at:now,last_activity_at:now,opened_by:null,waiting_since:null,waiting_options:[],archived_at:null,seen_at:null})))
 const items=sessions.map(s=>({id:s.id,project_id:s.project_id,parent_id:null,title:s.title,instructions:'Implement the feature',state:'working',primary_session_id:s.id,session_ids:[s.id],archived_at:null,created_at:now,depends_on:[],outcome:null,execution:null,orchestration_id:null,manual_start:false}))
 const msg=(j,id='default-0')=>({id:'msg'+j,thread_id:id,sender:'default0',sender_session:id,recipient:'user',recipient_session:null,kind:'text',body:'Update number '+j,attachments:[],system_code:null,status:'delivered',created_at:now})
 const messages=id=>Array.from({length:20},(_,i)=>msg(i,id))
 return {projects,bots,sessions,items,msg,messages}
}
