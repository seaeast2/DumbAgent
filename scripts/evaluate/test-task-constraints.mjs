// The CLI and workspace are real. A loopback model suggests an edit both
// inside and outside the path chosen in a clarification. No model code runs.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import { once } from 'node:events';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:http';
import { join, resolve } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const cli = realpathSync.native(process.argv[2]);
const target = fileURLToPath(new URL('../../target/', import.meta.url));
mkdirSync(target, {recursive:true});
const root = mkdtempSync(join(target, 'constraints-'));
const chosen = '문서 폴더/교정 자료.txt';
const other = '다른 자료.txt';
const source = 'before\n' + 'short text\n'.repeat(250);
const goal = '두 파일 중 하나만 고쳐 줘. 실행하지 마.';
const model = 'task-constraints-fixture';
const rules = 'keep this project rule';
const localRule = 'nested rule at end';
const patch = path => ({kind:'tool',name:'apply_patch',args:{path,old:'before',new:'after'}});

async function exercise(allowed) {
  const base = join(root,allowed?'allowed':'blocked');
  const project = join(base,'project');
  mkdirSync(join(project,'문서 폴더'), {recursive:true});
  for (const path of [chosen,other]) writeFileSync(join(project,path),source,{flag:'wx'});
  writeFileSync(join(project,'AGENTS.md'),'a'.repeat(1960)+ '\n' + rules);
  writeFileSync(join(project,'문서 폴더','AGENTS.md'),localRule);
  let count=0, size=0, fault;
  const server=createServer(async(req,res)=>{
    const send=(value,status=200)=>{
      res.writeHead(status,{'content-type':'application/json',connection:'close'});
      res.end(JSON.stringify(value));
    };
    try {
      if(req.url==='/health') return send({status:'ok',ready:true});
      if(req.url==='/v1/models') return send({data:[{id:model,role:'text',context:32768,
        backend:'test',ready:true,resident:true}]});
      assert.equal(req.url,'/v1/chat/completions');
      let raw='';
      req.setEncoding('utf8');
      for await(const part of req) { raw+=part; assert(raw.length<1000000); }
      const {messages}=JSON.parse(raw);
      const input=JSON.parse(messages.at(-1).content);
      assert(input.task.includes(goal) && input.task.includes(chosen));
      assert(input.project_guidance.includes(rules));
      assert(messages[0].content.includes('명령 실행 금지') && messages[0].content.includes(chosen));
      count++;
      if(count>1) {
        assert(input.project_guidance.includes(localRule));
        assert.equal(input.completed.at(-1).name,'read_file');
        if(count===2) {
          size=messages.at(-1).content.length;
          return send({error:{code:'context_length_exceeded'}},400);
        }
        assert.equal(count,3);
        assert(messages.at(-1).content.length<size);
      }
      const action=count===1 ? {kind:'tool',name:'read_file',args:{path:chosen}} : patch(allowed?chosen:other);
      return send({model,choices:[{finish_reason:'stop',message:{role:'assistant',
        content:JSON.stringify(action)}}],usage:{prompt_tokens:500,completion_tokens:35}});
    } catch(e) {
      fault=e;
      send({error:{code:'fixture_error'}},400);
    }
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const proc=spawn(cli,['chat','--json','--edit','--workspace',project,'--model',model,
    '--endpoint','http://127.0.0.1:'+server.address().port],
    {windowsHide:true,cwd:base,env:{...process.env,DUMBAGENT_HOME:resolve(base,'home')}});
  const exit=once(proc,'close');
  proc.stderr.resume();
  const timer=setTimeout(()=>proc.kill(),90000);
  try {
    const events=[];
    proc.stdin.write(goal+'\n');
    for await (const line of createInterface({input:proc.stdout,crlfDelay:Infinity})) {
      const e=JSON.parse(line);
      events.push(e);
      if(e.type==='question_asked') {
        assert.equal(count,0);
        assert.equal(events.filter(x=>x.type==='question_asked').length,1);
        proc.stdin.write('“'+chosen+'”\n');
      }
      if(e.type==='approval_requested') {
        assert(allowed);
        assert.equal(e.risk,'write');
        assert.equal(e.call.name,'apply_patch');
        assert.deepEqual(e.call.args,patch(chosen).args);
        proc.stdin.write('y\n');
      }
      if(e.type==='turn_ended') proc.stdin.end('/exit\n');
    }
    assert.equal((await exit)[0],0);
    if(fault) throw fault;
    const ofType=type=>events.filter(e=>e.type===type);
    assert.equal(count,3,JSON.stringify(events.at(-1)));
    assert.equal(ofType('question_asked').length,1);
    assert.equal(ofType('user_input')[0].contract.only_path,chosen);
    assert.equal(ofType('approval_requested').length,Number(allowed));
    assert.deepEqual(ofType('tool_started').map(e=>e.call.name),
      allowed?['read_file','apply_patch']:['read_file']);
    assert.equal(events.at(-1).status,allowed?'success':'denied');
    assert.equal(readFileSync(join(project,chosen),'utf8'),allowed?source.replace('before','after'):source);
    assert.equal(readFileSync(join(project,other),'utf8'),source);
    const summary=()=>{
      const result=spawnSync(cli,['summary',events[0].session_id,'--workspace',project],{
        windowsHide:true,cwd:base,env:{...process.env,DUMBAGENT_HOME:resolve(base,'home')},
        encoding:'utf8',timeout:30000,
      });
      assert.equal(result.status,0,result.stderr);
      const row=JSON.parse(result.stdout);
      assert.equal(row.turn_id,events[0].turn_id);
      assert.deepEqual(row.source,[events[0].session_id,1,events.at(-1).seq]);
      assert.equal(row.decisions[0].only_path,chosen);
      assert.equal(row.decisions.length,allowed?2:1);
      assert.equal(row.changes.length,Number(allowed));
      return row;
    };
    const before=summary();
    if(allowed) {
      assert.equal(before.decisions[1].allowed,true);
      assert.equal(before.changes[0].comparison,'matches');
      // Modify just this disposable fixture to invalidate its previous evidence.
      writeFileSync(join(project,chosen),source+'external edit\n');
      const after=summary();
      assert.equal(after.changes[0].comparison,'different');
      assert.deepEqual(before.outcome,after.outcome);
    } else {
      assert(before.failure_seqs.includes(events.at(-1).seq));
    }
    return {allowed,requests:count,approvals:ofType('approval_requested').length,status:events.at(-1).status,summaryChecked:true};
  } finally {
    clearTimeout(timer);
    if(proc.exitCode===null&&!proc.killed) proc.kill();
    server.close();
    server.closeAllConnections();
  }
}

console.log(JSON.stringify({root,blocked:await exercise(false),accepted:await exercise(true)}));
