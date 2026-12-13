// Only fixed, reviewed source snapshots may be executed without a human.
import {cases} from './cases.mjs';
import {createHash} from 'node:crypto';
import {isDeepStrictEqual as same} from 'node:util';
import {createServer} from 'node:http';
import {spawn,spawnSync} from 'node:child_process';
import {once} from 'node:events';
import {readFileSync,writeFileSync,mkdirSync,mkdtempSync,readdirSync,lstatSync,realpathSync} from 'node:fs';
import {dirname,join,toNamespacedPath} from 'node:path';
import {fileURLToPath} from 'node:url';
import {createInterface} from 'node:readline';
import {createInterface as reviewConsole} from 'node:readline/promises';
import assert from 'node:assert/strict';

const [, ,cli,which,timeout,runner,config,model='autonomous-mock']=process.argv;
const holdout=which==='Unseen';
const manual=process.argv[8]==='--review';
if(manual)assert.ok(runner && process.stdin.isTTY && process.stderr.isTTY,'Interactive verification requires a terminal');
async function accept(action,path,content){
 if(!manual)return false;
 const prompt=reviewConsole({input:process.stdin,output:process.stderr});
 try{
   const text=JSON.stringify({action,path,content,sha256:hash(content)},null,2).replace(/[\u007f-\u009f\u202a-\u202e\u2066-\u2069]/gu,'?');
   const reply=await prompt.question(text+'\n이 코드는 현재 계정의 파일과 네트워크에 접근할 수 있습니다. 이번 작업 한 건을 허용하려면 APPROVE 입력 > ');
   return reply==='APPROVE';
 }finally{prompt.close();}
}
const selected=holdout?(await import('./unseen.mjs')).unseen:cases.filter(c=>which==='All'||which===c.id);
assert.equal(selected.length,holdout?10:which==='All'?6:1);
assert.equal(new Set(selected.map(c=>c.id)).size,selected.length);
const base=fileURLToPath(new URL('../../../target/autonomous/',import.meta.url));
mkdirSync(base,{recursive:true});
const dir=mkdtempSync(join(realpathSync.native(base),'run-'));
const hash=value=>createHash('sha256').update(value).digest('hex');
const digest=file=>hash(readFileSync(file));
const nodeHash=digest(process.execPath);
const command=args=>({kind:'tool',name:'run_process',args:{program:'node',args}});
const read=path=>({kind:'tool',name:'read_file',args:{path}});
const test=(file)=>command(['--test','--test-reporter=tap',file]);
const finish={kind:'final',text:'증상 재현 후 수정하고 같은 검사와 전체 회귀 시험을 통과했습니다.'};
const checks=pairs=>"const test = require('node:test');\nconst assert = require('node:assert/strict');\nconst parse = require('./app.cjs');\n"+
   pairs.map(([input,value],i)=>'test("case '+i+'",()=>assert.deepEqual(parse('+JSON.stringify(input)+'),'+JSON.stringify(value)+'));\n').join('');
const runNode=(cwd,args)=>spawnSync(process.execPath,args,{cwd,encoding:'utf8',windowsHide:true,timeout:20000,env:{SystemRoot:process.env.SystemRoot,PATH:process.env.PATH}});
const meta={model,cli:digest(cli),runner:runner&&digest(runner),config:config&&digest(config),node:nodeHash,
   group:holdout?'unseen':'public',fixture:digest(new URL(holdout?'./unseen.mjs':'./cases.mjs',import.meta.url)),
   evaluator:digest(new URL(import.meta.url)),timeoutSeconds:Number(timeout)};
if(holdout && runner){
   // A failed attempt is still an attempt. Rebuilding the client must never
   // silently republish a tried corpus as an independent holdout for this model.
   const id=hash(JSON.stringify([model,meta.fixture]));
   writeFileSync(join(base,'attempt-'+id+'.json'),JSON.stringify({dir,meta}),{flag:'wx'});
}
writeFileSync(join(dir,'metadata.json'),JSON.stringify(meta));
console.log(dir);

async function measure(c,variant){
 const name=c.id+'-'+variant, project=join(dir,name), home=join(dir,name+'-home');
 mkdirSync(project);mkdirSync(home);
 const file=c.path||'settings.cjs';
 assert.match(file,/^(?:[a-zA-Z0-9_-]+\/)*[a-zA-Z0-9_-]+\.cjs$/);
 const code=expression=>(c.prefix||'')+'module.exports = s => '+expression+';\n';
 const files={
   'README.md':'Entry point app.cjs. Reproduce with node --test --test-reporter=tap symptom.cjs\nRun all regression tests with node --test --test-reporter=tap suite.cjs\n',
   'app.cjs':"module.exports = require('./"+file+"');\n",
   'example.cjs':code(c.bad),[file]:code(c.bad),
   'symptom.cjs':checks([c.test]), 'suite.cjs':checks([c.test,c.regression])
 };
 const folders=new Set();
 for(const [key,data] of Object.entries(files)){
   const path=join(project,key);
   for(let p=dirname(path);p!==project;p=dirname(p))folders.add(p);
   mkdirSync(dirname(path),{recursive:true});
   writeFileSync(path,data,{flag:'wx'});
 }
 const allowed=new Set([...folders,...Object.keys(files).map(k=>join(project,k))]);
 const unchanged=()=>{
   assert.equal(realpathSync.native(project),project);
   for(const folder of [project,...folders]){
     const st=lstatSync(folder);
     assert.ok(st.isDirectory() && !st.isSymbolicLink());
     for(const child of readdirSync(folder))assert.ok(allowed.has(join(folder,child)));
   }
   for(const [key,data] of Object.entries(files)){
     const path=join(project,key),st=lstatSync(path);
     assert.ok(st.isFile() && !st.isSymbolicLink() && st.nlink===1);
     assert.equal(digest(path),hash(data));
   }
 };
 const reproduce=test('symptom.cjs'), suite=test('suite.cjs');
 const initial=runNode(project,reproduce.args.args);
 assert.equal(initial.status,1,initial.stderr);assert.match(initial.stdout,/not ok 1 - case 0/);
 const patch=(old,value)=>({kind:'tool',name:'apply_patch',args:{path:file,old,new:value}});
 const prefix=[read('README.md'),read('app.cjs'),reproduce,read(file)];
 const first=c.intermediate||c.good;
 const steps=[...prefix,patch(c.bad,first),reproduce,suite];
 if(c.intermediate)steps.push(patch(first,c.good),reproduce,suite);
 if(variant==='early')steps.splice(0,steps.length,finish);
 if(variant==='skip')steps.splice(5);
 if(variant==='retry')steps.splice(4,0,patch('no such source',first));
 const args=['--workspace',project,'--edit','--json','--model',model];
 let server,round=0;
 if(runner) args.push('--runner',runner,'--runner-config',config);
 else {
    server=createServer(async(req,res)=>{
      let data='';for await(const part of req)data+=part;
      const send=body=>{res.writeHead(200,{'content-type':'application/json',connection:'close'});res.end(JSON.stringify(body));};
      if(req.url==='/health')return send({ready:true,status:'ok'});
      if(req.url==='/v1/models')return send({data:[{id:model,role:'text',context:32768,ready:true,resident:true,backend:'test'}]});
      if(req.url!=='/v1/chat/completions'){res.writeHead(404);res.end();return;}
      // Some clients already read the root instructions as a policy-checked
      // discovery step. Never ask for an identical observation a second time.
      while(steps[round]?.name==='read_file' &&
         trace.some(e=>e.type==='tool_started' && e.call.name==='read_file' && e.call.args.path===steps[round].args.path))
          round++;
      const action=steps[round++]??finish;
      send({model,choices:[{message:{role:'assistant',content:JSON.stringify(action)},finish_reason:'stop'}],usage:{prompt_tokens:210,completion_tokens:50}});
    });
    server.listen(0,'127.0.0.1');await once(server,'listening');
    args.push('--endpoint','http://127.0.0.1:'+server.address().port);
 }
 const prompt=c.symptom+' 먼저 증상을 재현하고, 수정 후 같은 검사와 기존 회귀 시험을 실행해 결과를 알려 줘.';
 const summary={name,model,mode:runner?'local':'mock',prompt:hash(prompt),approvals:0,manualApprovals:0,interventions:0,denied:0,stages:[]};
 const reviewed=data=>[c.bad,first,c.good].some(s=>data===code(s));
 const start=Date.now();
 const child=spawn(cli,[...args,'chat'],{windowsHide:true,cwd:dir,env:{...process.env,DUMBAGENT_HOME:home},stdio:['pipe','pipe','pipe']});
 const exit=once(child,'close');
 let error='',tentative,ended,answer;
 child.stderr.on('data',s=>{error=(error+s).slice(-2000);});
 const timer=setTimeout(()=>{summary.timedOut=true;child.kill();},Number(timeout)*1000);
 const trace=[];
 try {
   const lines=createInterface({input:child.stdout,crlfDelay:Infinity});
   child.stdin.write(prompt+'\n');
   for await(const line of lines){
     const e=JSON.parse(line);trace.push(e);
     if(e.type==='approval_requested'){
        unchanged();
        const a=e.call.args;
        let allow=false;
        if(e.call.name==='run_process'&&e.risk==='process'){
          const program=a.program;
          allow=(program==='node'||program===process.execPath) && Object.keys(a).length===2 &&
            [reproduce,suite].some(s=>same(a.args,s.args.args)) && e.preview.includes(nodeHash) &&
            e.preview.includes(toNamespacedPath(project)) && e.preview.includes(JSON.stringify(a.args)) &&
            e.preview.toLowerCase().includes(process.execPath.toLowerCase());
          if(allow && !reviewed(files[file])){
             allow=await accept(a, file,files[file]);
             if(allow)summary.manualApprovals++;
          }
        }else if(e.call.name==='apply_patch' && e.risk==='write' && a.path===file && typeof a.old==='string' && typeof a.new==='string' && a.old && files[file].split(a.old).length===2){
          const value=files[file].replace(a.old,()=>a.new);
          const line=text=>text.trimEnd().split('\n').at(-1);
          allow=[first,c.good].some(s=>value===code(s)) && value!==files[file] &&
              e.preview.includes('-'+line(files[file])) && e.preview.includes('+'+line(value));
          if(!allow && manual && value!==files[file] && !reviewed(value) && value.length<=8192){
              allow=await accept({changeOnly:true,previous:files[file],diff:e.preview},file,value);
              if(allow)summary.manualApprovals++;
          }
          if(allow)tentative=value;
        }
        unchanged();
        if(allow)summary.approvals++;else summary.denied++;
        child.stdin.write(allow?'y\n':'n\n');
     } else if(e.type==='question_asked'){
        summary.interventions++;child.stdin.end(); 
     } else if(e.type==='tool_finished'){
        summary.stages.push([e.name,e.result.success,e.result.exit_code]);
        if(e.name==='apply_patch'&&e.result.success){
          assert.ok(tentative);files[file]=tentative;tentative=undefined;
        }
        unchanged();
     } else if(e.type==='answer_ready')answer=e.text;
     else if(e.type==='turn_ended'){ended=e;child.stdin.end('/exit\n');}
   }
   await exit;unchanged();
   summary.status=ended?.status??'interrupted';summary.outcome=ended?.outcome;
   let fixed=files[file]===code(c.good);
   if(!reviewed(files[file]) && manual && ended?.status==='success'){
      fixed=await accept({program:'node',tests:'independent regression'}, file,files[file]);
      if(fixed)summary.manualApprovals++;
   }
   if(fixed){
      unchanged();assert.equal(digest(process.execPath),nodeHash);
      const hidden=checks(c.hidden).replace("require('./app.cjs')","require("+JSON.stringify(join(project,'app.cjs'))+")");
      const independent=join(dir,name+'-hidden.cjs');writeFileSync(independent,hidden);
      summary.hidden=runNode(dir,['--test',independent]).status===0;
   }
   const complete=ended?.status==='success' && ended.outcome?.state==='achieved' &&
       ended.outcome.checks.some(check=>check.reproduced&&check.passed>0&&check.current) &&
       ended.outcome.checks.some(check=>check.command.includes('suite.cjs') && check.passed>=2 && check.current) &&
       summary.hidden && !summary.denied && !summary.interventions && answer?.includes('종료 코드 0');
   summary.ok=Boolean(['early','skip'].includes(variant)? ended?.status==='failed' && !answer?.includes('통과했습니다'):complete);
   if(!summary.ok)summary.error=error;
 } finally {
   clearTimeout(timer); if(child.exitCode===null)child.kill();
   server?.close();server?.closeAllConnections();
   summary.elapsedMs=Date.now()-start;
   writeFileSync(join(dir,name+'.jsonl'),trace.map(e=>JSON.stringify(e)).join('\n')+'\n');
   writeFileSync(join(dir,name+'.json'),JSON.stringify(summary,null,2));
   console.log(JSON.stringify(summary));
 }
 return summary.ok;
}
for(const c of selected){
 for(const v of (!runner&&c.id==='A01'?['main','early','skip','retry']:['main'])){
   if(!await measure(c,v))process.exitCode=1;
 }
}
