// End-to-end M14 exercise. All inputs (including both changes and all
// commands) are fixed here. Only the model is a scripted loopback server.
// No worktree or commit is created in the caller's Git repository.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, readdirSync, realpathSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const cli = realpathSync.native(process.argv[2]);
const target = resolve(dirname(fileURLToPath(import.meta.url)), '../../target');
const folder = mkdtempSync(join(target, 'alternatives-'));
const root = join(folder, 'sample');
const home = join(folder, 'data');
const hooks = join(folder, 'empty');
for (const p of [root, home, hooks]) mkdirSync(p);
const env = { ...process.env, DUMBAGENT_HOME:home, NODE_OPTIONS:'', NODE_PATH:'' };
for (const key of Object.keys(env)) if (/^GIT_/i.test(key)) delete env[key];
Object.assign(env,{GIT_CONFIG_NOSYSTEM:'1', GIT_CONFIG_GLOBAL:join(hooks,'empty.gitconfig')});
const text = path => readFileSync(path, 'utf8');
const digest = path => createHash('sha256').update(readFileSync(path)).digest('hex');
const git = (...args) => {
  const p = spawnSync('git', ['-c','core.hooksPath='+hooks,...args],
    {env, cwd:root, encoding:'utf8', windowsHide:true, timeout:20000});
  assert.equal(p.status, 0, p.error?.message || p.stderr);
  return p.stdout.trim();
};
const filename = 'price.cjs';
const test = 'price.test.cjs';
const source = 'module.exports = cents => Math.floor(cents / 100);\n';
const suite = [
  "const test = require('node:test');",
  "const assert = require('node:assert/strict');",
  "const price = require('./price.cjs');",
  "test('round positive cents up', () => assert.equal(price(114),2));",
  "test('exact and zero cents', () => { assert.equal(price(100),1); assert.equal(price(0),0) });",
  '',
].join('\n');
const alternatives = [
  ['Use ceiling for cents', 'Math.ceil(cents / 100)'],
  ['Use integer division for cents', 'Math.floor((cents + 99) / 100)'],
].map(([task,replacement])=>({
  task, changed:source.replace('Math.floor(cents / 100)',replacement),
  proposal:{files:[{path:filename,edits:[{old:'Math.floor(cents / 100)',new:replacement}]}]},
}));
git('init','--quiet','--template=','-b','main');
assert.equal(realpathSync.native(git('rev-parse','--show-toplevel')),realpathSync.native(root));
git('config','--local','core.autocrlf','false');
git('config','--local','core.hooksPath',hooks);
writeFileSync(join(root,filename),source);
writeFileSync(join(root,test),suite);
git('add','--',filename,test);
git('-c','user.name=Isolated test','-c','user.email=test@example.invalid','-c','commit.gpgsign=false',
  'commit','-q','-m','Synthetic baseline');
const base = git('rev-parse','HEAD');
function verify(dir,expected){
  assert.deepEqual(readdirSync(dir).sort(),['.git',filename,test].sort());
  assert.equal(text(join(dir,filename)),expected);
  assert.equal(text(join(dir,test)),suite);
}
const testArgs=['--test','--test-reporter=tap',test];
const initial=spawnSync(process.execPath,testArgs,{cwd:root,env,windowsHide:true,timeout:20000,encoding:'utf8'});
assert.equal(initial.status,1);
assert.match(initial.stdout,/not ok 1/);
verify(root,source);
const model='fixed-alternatives';
const counts=[0,0];
let mockError;
const server=createServer(async(req,res)=>{
  const send = data => {
    res.setHeader('content-type','application/json');
    res.end(JSON.stringify(data));
  };
  try {
    if(req.url==='/health') return send({ready:true,status:'ok'});
    if(req.url==='/v1/models') return send({data:[{id:model,role:'text',context:32768,ready:true,resident:true,backend:'test'}]});
    assert.equal(req.url,'/v1/chat/completions');
    let raw='';
    for await(const chunk of req){ raw+=chunk; assert(raw.length < 2**20); }
    const body=JSON.parse(raw);
    assert.equal(body.model,model);
    const messages=JSON.stringify(body.messages);
    const ids=alternatives.map((a,i)=> messages.includes(a.task) ? i:-1).filter(i=>i>=0);
    assert.equal(ids.length,1,'Child prompt mixed or missing tasks');
    const i=ids[0];
    const step=counts[i]++;
    assert(step<3,'Unexpected additional model request');
    const action=[
      {kind:'tool',name:'read_file',args:{path:filename}},
      {kind:'tool',name:'suggest_changes',args:alternatives[i].proposal},
      {kind:'final',text:filename+':1 proposed for review'},
    ][step];
    send({model,choices:[{message:{role:'assistant',content:JSON.stringify(action)},finish_reason:'stop'}],
      usage:{prompt_tokens:90,completion_tokens:10}});
  } catch(e) { mockError=e; res.statusCode=400; send({error:{message:'Unexpected child request'}}); }
});
server.listen(0,'127.0.0.1');
await once(server,'listening');
const cliArgs=['--workspace',root,'--endpoint','http://127.0.0.1:'+server.address().port,
  '--model',model,'--edit','--json','chat'];
const proc=spawn(cli,cliArgs,{cwd:folder,env,windowsHide:true,stdio:['pipe','pipe','pipe']});
const closed=once(proc,'close');
const timer=setTimeout(()=>proc.kill(),120000);
const iterator=createInterface({input:proc.stdout,crlfDelay:Infinity})[Symbol.asyncIterator]();
let errors='';
proc.stderr.on('data',c=>{ errors=(errors+c).slice(-2048); });
const reviews=[];
const traces=[];
const trees=[];
const originals=()=>verify(root,source);
async function call(name,args,risk,accept=true){
  let approval, output, started, resolved;
  proc.stdin.write('/tool '+name+' '+JSON.stringify(args)+'\n');
  for (;;) {
    const row=await iterator.next();
    assert(!row.done,errors || 'CLI closed unexpectedly');
    const e=JSON.parse(row.value);
    traces.push(e);
    if(e.type==='approval_requested'){
      assert(risk && !approval && !started);
      assert.deepEqual(e.call,{name,args});
      assert.equal(e.risk,risk);
      assert(e.preview);
      originals();
      approval=e;
      if (name==='worktree_check') {
        assert(e.preview.includes(digest(process.execPath)));
        assert(e.preview.includes(test));
      }
      if (name==='worktree_apply'||name==='worktree_edit') {
        const idx=trees.findIndex(t=>t.id===args.id);
        assert(idx>=0 && e.preview.includes('+'+alternatives[idx].changed.trim()));
      }
      reviews.push({name,accept});
      proc.stdin.write(accept?'y\n':'n\n');
    }
    if (e.type==='approval_resolved') {
      assert.equal(e.approval_id,approval.approval_id);
      assert.equal(e.allow,accept);
      resolved=true;
    }
    if (e.type==='tool_started'){
      assert(accept && !started && (!risk || resolved));
      assert.deepEqual(e.call,{name,args});
      started=e.call_id;
    }
    if(e.type==='tool_finished'){
      assert.equal(e.call_id,started);
      assert.equal(e.result.success,true,e.result.output.slice(-500));
      output=e.result;
    }
    assert.notEqual(e.type,'question_asked');
    if (e.type==='turn_ended'){
      if(mockError) throw mockError;
      assert.equal(e.status, accept?'success':'denied', e.message);
      assert.equal(Boolean(output),accept);
      assert.equal(Boolean(approval),Boolean(risk));
      if (!accept) assert(!started);
      return output;
    }
  }
}

try {
  for(let i=0;i<2;i++){
    const created=JSON.parse((await call('worktree_create',{},'process')).output);
    assert.equal(created.base,base);
    assert.deepEqual(created.uncommitted_at_start,[]);
    const path=join(home,'worktrees',created.id,'repo');
    assert.equal(realpathSync.native(created.workspace),realpathSync.native(path));
    verify(path,source);
    trees.push({id:created.id,path});
  }
  assert.notEqual(trees[0].id,trees[1].id);
  const reports=JSON.parse((await call('delegate',{
    tasks:alternatives.map(a=>a.task),roles:['implementation','implementation'],trees:trees.map(t=>t.id)
  },null)).output);
  assert.deepEqual(counts,[3,3]);
  assert.equal(reports.length,2);
  assert.equal(reports[0].parent_task_id,reports[1].parent_task_id);
  assert.notEqual(reports[0].child_task_id,reports[1].child_task_id);
  for(const t of trees) verify(t.path,source);
  originals();
  for(const [i,{id,path}] of trees.entries()){
    const child=reports[i];
    assert(child.ok && child.accounted && child.role==='implementation' && child.mode==='read_only');
    assert.equal(child.tree,id);
    assert.equal(child.calls,2);
    assert.equal(child.tokens,300);
    assert.deepEqual(child.proposals,[alternatives[i].proposal]);
    assert(child.evidence.some(s=>s.includes(filename+':1:')));
    await call('worktree_edit',{id,...child.proposals[0]},'write');
    verify(path,alternatives[i].changed);
    const check=await call('worktree_check',{id,program:'node',args:testArgs},'process');
    assert.equal(check.exit_code,0);
    assert.match(check.output,/# pass 2\b/);
    const review=JSON.parse((await call('worktree_review',{id},'process')).output);
    assert.equal(review.base,base);
    assert(review.check.current && review.check.success && review.verified);
    assert.equal(review.check.passed,2);
    assert.equal(review.check.independent,true);
    assert.deepEqual(review.changed_tests,[]);
    assert.deepEqual(review.verified_paths,[filename]);
    originals();
  }
  const apply=i=>({id:trees[i].id,paths:[filename],verified:true});
  await call('worktree_apply',apply(0),'write',false);
  originals();
  const accepted=await call('worktree_apply',apply(1),'write');
  assert(accepted.checkpoint);
  verify(root,alternatives[1].changed);
  assert.equal(git('diff','--name-only'),filename);
  assert.equal(git('rev-parse','HEAD'),base);
  for(const [i,t] of trees.entries()) verify(t.path,alternatives[i].changed);
  const final=spawnSync(process.execPath,testArgs,{cwd:root,env,windowsHide:true,timeout:20000,encoding:'utf8'});
  assert.equal(final.status,0);
  assert.match(final.stdout,/# pass 2\b/);
  proc.stdin.write('/exit\n');
  assert.equal((await closed)[0],0,errors);
  const result={cliSha256:digest(cli),mode:'scripted model, two detached checkouts',base,
    children:reports.map(r=>({id:r.child_task_id,tree:r.tree,calls:r.calls,tokens:r.tokens,passed:2})),
    approvals:reviews.filter(r=>r.accept).length,denials:reviews.filter(r=>!r.accept).length,
    selected:trees[1].id,checkpoint:accepted.checkpoint,originalTestPasses:2};
  writeFileSync(join(folder,'result.json'),JSON.stringify(result,null,2),{flag:'wx'});
  console.log(folder);
  console.log(JSON.stringify(result));
} catch(e) {
  console.error(folder,errors);
  throw e;
} finally {
  clearTimeout(timer);
  if(proc.exitCode===null && !proc.killed) proc.kill();
  server.close();
  server.closeAllConnections();
  writeFileSync(join(folder,'events.jsonl'),traces.map(e=>JSON.stringify(e)).join('\n')+'\n',{flag:'wx'});
}
