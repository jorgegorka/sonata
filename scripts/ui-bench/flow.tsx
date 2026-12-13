import {render} from "@solidjs/web";
import {ProjectContext} from "./context";
import {createProjectStore} from "./stores";
import WorkflowEditor from "./WorkflowEditor";
import "../styles.css";
const bots=["writer","reviewer"].map(id=>({id,handle:id,display_name:id,provider:"claude",model:null,color:"#3456aa"}));
const workflow=JSON.parse(localStorage.flow??'null')??{id:'sample',name:"Report",when_to_use:"Test",
 def:{version:1,start:"draft",start_pos:null,done_pos:null,
 steps:[{id:"draft",name:"Draft",instructions:"Prepare it",bot_id:"writer",arrows:[{to:"check",outcome:null}],pos:null},
 {id:"check",name:"Check",instructions:"Review it",bot_id:"reviewer",arrows:[{to:"done",outcome:null}],pos:null}]}};
render(()=><ProjectContext value={createProjectStore("default",error=>{throw error})}>
  <main class="main" style={{height:"100vh"}}>
    <WorkflowEditor workflow={workflow} bots={bots} otherNames={[]} onCancel={()=>{}}
      onSaved={value=>{localStorage.flow=JSON.stringify(value);document.title="Saved"}} />
  </main>
</ProjectContext>,document.getElementById("root"));
