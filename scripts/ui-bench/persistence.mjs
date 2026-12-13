/** Debug-only Tauri smoke. Uses the real IPC and a fresh SQLite database, with workers paused. */
import {createServer} from "node:http";
import {createRequire} from "node:module";
import {readFileSync,mkdtempSync,mkdirSync,writeFileSync,realpathSync} from "node:fs";
import {spawn,execFileSync} from "node:child_process";
import {once} from "node:events";
import {resolve,extname} from "node:path";
import {tmpdir} from "node:os";
import {pathToFileURL} from "node:url";
import assert from "node:assert/strict";
const root=resolve("../../app");
const vite=await import(pathToFileURL(createRequire(resolve(root,"package.json")).resolve("vite")));
const dir=mkdtempSync(resolve(realpathSync(tmpdir()),"sonata-flow-"));
const data=dir+"/data",bots=dir+"/bots";
mkdirSync(data);mkdirSync(bots);
let web=dir+"/web";
const executable=resolve("../../target/debug/sonata");
console.log("Isolated smoke directory",dir);
await vite.build({root,configFile:root+"/vite.config.ts", logLevel:"error", plugins:[{
  name:"isolated-persistence",enforce:"pre",
  load(id){if(id.endsWith("/solid/main.tsx"))return readFileSync("persistence.tsx","utf8").replace("EXPECTED_ROOT",JSON.stringify(dir))}
}],build:{outDir:web}});
const reference=process.argv[2]&&resolve(process.argv[2])
const original=dir+"/original"
if(reference){
 const revision=execFileSync('git',['-C',reference,'rev-parse','HEAD'],{encoding:'utf8'}).trim()
 assert(revision.startsWith('de25fbf'))
 assert(!execFileSync('git',['-C',reference,'status','--porcelain','--','.'],{encoding:'utf8'}).trim())
 const base=await import(pathToFileURL(createRequire(resolve(reference,"package.json")).resolve("vite")))
 await base.build({root:reference,logLevel:'error',plugins:[{
   name:'rollback-assertions',enforce:'pre',transform(code,id){
    if(id===resolve(reference,'src/main.tsx'))return code+'\n'+readFileSync('rollback.js','utf8').replace('EXPECTED_ROOT',JSON.stringify(dir))
   }
 }],build:{outDir:original}})
}
let done,phase="write";
const server=createServer((req,res)=>{
 if(req.headers.host!=="localhost:1420"){res.writeHead(403).end();return}
 if(req.url==="/result" && req.method==="POST"){
   let body="";
   req.on("data",chunk=>body+=chunk);
   req.on("end",()=>{res.end("ok");done(JSON.parse(body))});
   return;
 }
 if(req.url==="/execution"){res.end(readFileSync(dir+"/execution.json"));return}
 if(req.url==="/phase"){res.end(phase);return}
 const path=req.url==="/" ? "/index.html":req.url;
 if(!/^\/[A-Za-z0-9._/-]+$/.test(path)||path.includes("..")){res.writeHead(404).end();return}
 try{
   const body=readFileSync(web+path);
   res.writeHead(200,{"content-type":{".js":"application/javascript",".css":"text/css",".html":"text/html"}[extname(path)]||"application/octet-stream"});
   res.end(body);
 }catch{res.writeHead(404).end()}
});
server.listen(1420,"localhost");
await once(server,"listening");
async function launch(){
 const child=spawn(executable,[],{env:{...process.env,SONATA_DATA_DIR:data,SONATA_BOTS_ROOT:bots},stdio:["ignore","inherit","inherit"]});
 const exit=once(child,"exit");
 let timeout;
 try{
   const result=await Promise.race([new Promise(resolve=>done=resolve),exit.then(([code])=>({error:"exit "+code})),new Promise(resolve=>timeout=setTimeout(()=>resolve({error:"timeout"}),25000))]);
   console.log(phase,JSON.stringify(result));
   writeFileSync(dir+"/"+phase+".json",JSON.stringify(result,null,2));
   assert(!result.error,JSON.stringify(result.error));
   return result;
 }finally{
   clearTimeout(timeout);
   if(child.exitCode===null)child.kill("SIGTERM");
   await exit;
 }
}
try{
 const before=await launch();
 phase="read";
 const after=await launch();
 assert.deepEqual(before.workflow,after.workflow);
 assert.equal(before.item,after.item);
 assert(before.events.includes("workflows_changed"));
 execFileSync("cargo",["test","--locked","-p","sonata-core","--test","solid_workflow","--","--ignored","--exact","execute_saved_workflow"],{
   cwd:resolve("../.."),stdio:"inherit",env:{...process.env,CARGO_PROFILE_TEST_DEBUG:"0",SONATA_PROBE_ROOT:dir,SONATA_DATA_DIR:data,SONATA_BOTS_ROOT:bots}
 })
 if(reference){
   web=original; phase="rollback"
   const reopened=await launch()
   assert.deepEqual(reopened.workflow,before.workflow)
   assert.equal(reopened.item,before.item)
   assert(reopened.messages>0)
 }
}finally{server.close()}
