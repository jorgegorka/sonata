import {createRequire} from 'node:module'
import {resolve} from 'node:path'
import {pathToFileURL} from 'node:url'
import {readFileSync,copyFileSync} from 'node:fs'

const [name,dir] = process.argv.slice(2)
if(!['base','solid','shell','flow'].includes(name)||!dir) throw Error('Expected base|solid|shell path/to/app')
const root=resolve(dir)
const vite=await import(pathToFileURL(createRequire(resolve(root,'package.json')).resolve('vite')))
const seen=new Set()
const outDir=resolve('dist',name)
await vite.build({
 root, ...(name!=='base'?{configFile:resolve(root,'vite.config.ts')}:{}), base:'./',
 plugins:[{
   name:'benchmark',enforce:'pre',
   resolveId(id){ if(id.startsWith('@tauri-apps/')) return resolve('mock.js') },
   load(id){if(name==='flow'&&id.endsWith('/solid/main.tsx'))return readFileSync('flow.tsx','utf8')},
   transform(code,id){
     if(name==='solid'&&id.endsWith('/solid/TerminalView.tsx')){
       return code.replace('instance.open(host);','instance.open(host);window.openTerminals++;')
         .replace('instance.dispose();','instance.dispose();window.closedTerminals++;')
     }
     for(const [file,fn,key] of [['TaskCard.tsx','TaskCard','cards'],['workItems.ts','taskExecution','execs']]){
       if(!id.endsWith('/'+file)) continue
       const pattern=new RegExp('function '+fn+'\\([^)]*\\)[^{]*\\{')
       if(!pattern.test(code)) throw Error('Missing probe '+fn)
       seen.add(fn)
       return code.replace(pattern,'$& window.'+key+'++;')
     }
   }
 }],
 build:{outDir,emptyOutDir:true}
})
if(name!=='shell'&&name!=='flow'&&seen.size!==2) throw Error('Both probes are required')
for(const file of ['index.html','driver.js']) copyFileSync(file,'dist/'+file)
const html=readFileSync(outDir+'/index.html','utf8')
if(!html.includes('type="module"')) throw Error('No app entry')
