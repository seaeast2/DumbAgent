// M14. Real local inference on synthetic files. No approval responses or user project.
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, readdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';

const [cliPath, runnerPath, configPath, model, count='3'] = process.argv.slice(2);
assert(process.platform === 'win32' && model && /^[1-9]$/.test(count),
  'Windows: node measure-local-delegate.mjs CLI RUNNER CONFIG MODEL [PAIRS]');
const [cli, runner, config] = [cliPath, runnerPath, configPath].map(p=>realpathSync.native(p));
const digest = p=>createHash('sha256').update(readFileSync(p)).digest('hex');
const hashes = ()=>({cli:digest(cli),runner:digest(runner),config:digest(config)});
const initial = hashes();
const target = fileURLToPath(new URL('../../target/',import.meta.url));
mkdirSync(target,{recursive:true});
const root = mkdtempSync(join(target,'local-delegate-'));
console.log(root);
const jobs = ['amber','jade','indigo'].map((marker,i)=>{
  const path = 'record'+i+'.txt';
  return {path, marker, task:'read_file 도구로 '+path+' 파일만 읽어. 첫 줄의 값을 경로:줄번호와 함께 그대로 답해.'};
});
const save = (name,obj)=>writeFileSync(join(root,name),JSON.stringify(obj,null,2)+'\n',{flag:'wx'});
save('inputs.json',{...initial,model,jobs,pairs:Number(count)});

async function trial(pair,mode) {
  assert.deepEqual(hashes(),initial);
  const label = pair+'-'+mode;
  const folder = join(root,label);
  const workspace = join(folder,'project');
  mkdirSync(workspace,{recursive:true});
  for(const {path,marker} of jobs) writeFileSync(join(workspace,path),marker+'\n',{flag:'wx'});
  const tasks = jobs.map(j=>j.task);
  const groups = mode==='parallel' ? [tasks] : tasks.map(task=>[task]);
  const start = performance.now();
  const proc = spawn(cli,['--workspace',workspace,'--runner',runner,'--runner-config',config,
    '--model',model,'--read-only','--json','chat'],{cwd:folder,windowsHide:true,
    env:{...process.env,DUMBAGENT_HOME:join(folder,'home')},stdio:['pipe','pipe','inherit']});
  const closed = once(proc,'close');
  const timeout = setTimeout(()=>proc.kill(),360000);
  const lines = createInterface({input:proc.stdout,crlfDelay:Infinity})[Symbol.asyncIterator]();
  const reports = [];
  let delegateMs = 0;
  try {
    for(const tasks of groups) {
      let started, finished;
      proc.stdin.write('/tool delegate '+JSON.stringify({tasks})+'\n');
      for (;;) {
        const row = await lines.next();
        assert(!row.done,'CLI closed before turn_ended');
        const event = JSON.parse(row.value);
        assert(!['approval_requested','question_asked'].includes(event.type));
        if(event.type==='tool_started') {
          assert(!started);
          assert.deepEqual(event.call,{name:'delegate',args:{tasks}});
          started = event;
        } else if(event.type==='tool_finished') {
          assert(started && !finished && started.call_id===event.call_id);
          assert(event.result.success,event.result.output);
          delegateMs += event.timestamp_ms-started.timestamp_ms;
          const children = JSON.parse(event.result.output);
          assert.deepEqual(children.map(c=>c.task),tasks);
          assert(children.every(c=>c.parent_task_id===event.turn_id));
          reports.push(...children);
          finished = true;
        } else if(event.type==='turn_ended') {
          assert(finished && event.status==='success',event.message);
          break;
        }
      }
    }
    const wallMs = performance.now()-start;
    const ps = join(process.env.SystemRoot,'System32/WindowsPowerShell/v1.0/powershell.exe');
    const peakCliBytes = Number(execFileSync(ps,['-NoProfile','-NonInteractive','-Command',
      '(Get-Process -Id '+proc.pid+' -ErrorAction Stop).PeakWorkingSet64'],
      {encoding:'utf8',windowsHide:true,timeout:15000}).trim());
    assert(peakCliBytes>0);
    proc.stdin.end('/exit\n');
    assert.equal((await closed)[0],0);
    assert.deepEqual(readdirSync(workspace).sort(),jobs.map(j=>j.path));
    assert.equal(new Set(reports.map(c=>c.child_task_id)).size,3);
    const outcomes = jobs.map(({path,marker},i)=>{
      assert.equal(readFileSync(join(workspace,path),'utf8'),marker+'\n');
      const c = reports[i];
      assert(c.role==='research' && c.mode==='read_only' && c.calls<=c.max_tools);
      const citation = new RegExp('\\b'+path.replace('.', '\\.')+':1(?![0-9])');
      const value = new RegExp('\\b'+marker+'\\b');
      return Boolean(c.ok && c.accounted && c.tokens>0 && c.tokens<=c.max_tokens &&
        c.model_responses>0 && c.evidence.includes(path+':1: '+marker+'\n') &&
        value.test(c.answer) && citation.test(c.answer) &&
        !jobs.some(other=>other!==jobs[i] && c.answer.includes(other.marker)));
    });
    // A missing usage or timing report is not a zero-length wait.
    const sum = key=>reports.every(c=>Number.isFinite(c[key]) && c[key]>=0)
      ? reports.reduce((total,c)=>total+c[key],0) : null;
    const result = {pair,mode,wallMs,delegateMs,peakCliBytes,passed:outcomes.filter(Boolean).length,
      clientQueueMs:sum('client_queue_ms'),serverQueueMs:sum('server_queue_ms')};
    save(label+'.json',{...result,outcomes,reports});
    console.log(JSON.stringify(result));
    return result;
  } finally {
    clearTimeout(timeout);
    if(proc.exitCode===null && proc.signalCode===null) proc.kill();
  }
}

const runs = [];
for(let pair=1;pair<=Number(count);pair++) {
  for(const mode of pair%2 ? ['serial','parallel'] : ['parallel','serial']) {
    runs.push(await trial(pair,mode));
  }
}
assert.deepEqual(hashes(),initial);
save('results.json',runs);
if(runs.some(r=>r.passed!==3 || r.clientQueueMs===null)) process.exitCode=1;
