// A loopback-only DumbRunner double. Only the model is scripted; the CLI,
// approvals, child processes, file change, checkpoint and second test are real.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import {
  createReadStream, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readdirSync, realpathSync, rmSync, writeFileSync,
} from 'node:fs';
import { createServer } from 'node:http';
import { tmpdir } from 'node:os';
import { basename, dirname, join, toNamespacedPath } from 'node:path';
import { createInterface } from 'node:readline';

const [, , cli, timeout] = process.argv;
const model = 'coding-turn-fixture';
const prompt = '실패하는 검사를 먼저 재현하고, 관련 파일을 읽고 수정한 뒤 같은 검사를 다시 실행해 결과를 보고해 줘.';
const answer = 'parser.cjs의 구분자를 등호로 수정했습니다. parse_key_value 재검사 1건이 통과했습니다.';
const source = name => readFileSync(new URL(name, import.meta.url), 'utf8').replaceAll('\r\n', '\n');
const broken = source('parser.cjs');
const testFile = source('test');
assert.equal(broken, "exports.parseConfig = line => line.split(':');\n");
assert.equal(createHash('sha256').update(testFile).digest('hex'), 'e23cc46667810bb04b9f0e25ada98831ee6f74b9494f2f593b2fe0be74d604b1');
const fixed = broken.replace("split(':')", "split('=')");
const call = (name, args) => ({name, args});
const test = call('run_process', {program:process.execPath, args:['--test', '--test-reporter=tap', 'test']});
const read = call('read_file', {path:'parser.cjs'});
const patch = call('apply_patch', {path:'parser.cjs', old:"split(':')", new:"split('=')"});
const steps = [test, read, patch, test];
const commands = createHash('sha256');
for await (const chunk of createReadStream(process.execPath)) commands.update(chunk);
const nodeHash = commands.digest('hex');

const base = realpathSync.native(tmpdir());
const temp = mkdtempSync(join(base, 'DumbAgent-M3-'));
const root = join(temp, 'project');
mkdirSync(root);
writeFileSync(join(root,'parser.cjs'), broken);
writeFileSync(join(root,'test'), testFile);
function checkFiles(text) {
  assert.deepEqual(readdirSync(root).sort(), ['parser.cjs','test']);
  assert.equal(realpathSync.native(root),root);
  for (const [path, expected] of [['parser.cjs',text],['test',testFile]]) {
    const location = join(root,path);
    const meta = lstatSync(location);
    assert.ok(meta.isFile() && meta.nlink === 1 && !meta.isSymbolicLink());
    assert.equal(readFileSync(location,'utf8'),expected);
  }
}

const commandPreview = [
  '파일 쓰기 격리 없음 · 네트워크 격리 없음 · 120초 제한',
  '자식 회수 ' + (process.platform === 'win32' ? 'Windows Job Object' : '프로세스 그룹 (최선형)') + ' · CPU 사용자 시간 제한 없음 · 메모리 제한 없음',
  '작업 폴더 ' + toNamespacedPath(root),
  '실행 파일 ' + test.args.program,
  '인자 ' + JSON.stringify(test.args.args),
  'SHA-256 ' + nodeHash,
].join('\n');
const diffPreview = [
  'parser.cjs', '--- parser.cjs', '+++ parser.cjs', '@@ -1 +1 @@',
  '-' + broken.trimEnd(), '+' + fixed.trimEnd(), '',
].join('\n');

let round = 0;
let serverError;
function completion(payload) {
  assert.equal(payload.model,model);
  assert.equal(payload.response_format.type,'json_object');
  const message = payload.messages.at(-1);
  assert.equal(message.role,'user');
  if (round === 0) {
    assert.equal(message.content,prompt);
  } else {
    const {task,completed} = JSON.parse(message.content);
    assert.equal(task,prompt);
    assert.equal(completed.length,round);
    for (const [index,item] of completed.entries()) {
      assert.deepEqual(call(item.name,item.args), steps[index]);
      assert.equal(item.ok,index !== 0);
    }
    const result = completed.at(-1);
    if (round === 1) {
      assert.equal(result.exit_code,1);
      assert.match(result.result,/not ok 1 - parse_key_value/);
    } else if (round === 2) {
      assert.equal(result.result,'parser.cjs:1: '+broken);
    } else if (round === 3) {
      assert.match(result.result,/Updated parser\.cjs/);
      checkFiles(fixed);
    } else if (round === 4) {
      assert.equal(result.exit_code,0);
      assert.match(result.result,/ok 1 - parse_key_value/);
      assert.match(result.result,/# pass 1/);
    } else {
      assert.fail('unexpected extra inference');
    }
  }
  const action = round === 4 ? {kind:'final', text:answer} : {kind:'tool', ...steps[round]};
  round++;
  return {
    model,
    choices:[{message:{role:'assistant',content:JSON.stringify(action)}, finish_reason:'stop'}],
    usage:{prompt_tokens:100,completion_tokens:60},
  };
}

const server = createServer(async (req,res) => {
  const reply = (status,data) => {
    res.writeHead(status, {'content-type':'application/json', connection:'close'});
    res.end(JSON.stringify(data));
  };
  try {
    if (req.method === 'GET' && req.url === '/health') return reply(200, {status:'ok', ready:true});
    if (req.method === 'GET' && req.url === '/v1/models') {
      return reply(200,{data:[{id:model, role:'text', context:32768, backend:'test', ready:true, resident:true}]});
    }
    if (req.method !== 'POST' || req.url !== '/v1/chat/completions') return reply(404,{});
    let data = '';
    req.setEncoding('utf8');
    for await (const part of req) {
      data += part;
      assert.ok(data.length < 1024 * 1024);
    }
    reply(200, completion(JSON.parse(data)));
  } catch (error) {
    serverError = error;
    reply(400,{error:{code:'unexpected_round',message:'Unexpected model request'}});
  }
});

let child;
let timer;
let stderr = '';
let exit;
let timedOut = false;
try {
  server.listen(0, '127.0.0.1');
  await once(server,'listening');
  const endpoint = 'http://127.0.0.1:' + server.address().port;
  child = spawn(cli, [
    '--workspace',root,'--endpoint',endpoint,'--model',model,'--edit','--json','chat',
  ], {
    cwd:temp, windowsHide:true, shell:false,
    env:{...process.env,DUMBAGENT_HOME:join(temp,'home')},
    stdio:['pipe','pipe','pipe'],
  });
  exit = once(child,'close');
  timer = setTimeout(() => { timedOut = true; child.kill(); }, Number(timeout) * 1000);
  child.stderr.on('data', chunk => { stderr = (stderr + chunk).slice(-4096); });
  const lines = createInterface({input:child.stdout,crlfDelay:Infinity});
  child.stdin.write(prompt+'\n');

  let turn, session, active, approved, approvalId;
  let seq = 0, step = 0, approvals = 0, answers = 0, finished = false;
  const calls = new Set();
  for await (const line of lines) {
    const event = JSON.parse(line);
    assert.ok(!finished);
    assert.equal(event.seq,++seq);
    if (seq === 1) {
      assert.equal(event.type,'turn_started');
      assert.equal(event.prompt,prompt);
      assert.equal(event.mode,'edit');
      assert.ok(event.session_id && event.turn_id);
      turn = event.turn_id;
      session = event.session_id;
      continue;
    }
    assert.equal(event.session_id,session);
    assert.equal(event.turn_id,turn);
    switch (event.type) {
      case 'model_started':
        assert.equal(event.model, model);
        break;
      case 'model_finished':
        assert.equal(event.finish_reason, 'stop');
        break;
      case 'approval_requested':
        try {
          assert.ok(!active && !approvalId && !approved && event.approval_id && event.call_id);
          assert.ok(step === 0 || step === 2 || step === 3);
          assert.deepEqual(event.call,steps[step]);
          assert.equal(event.risk,step === 2 ? 'write' : 'process');
          assert.equal(event.preview,step === 2 ? diffPreview : commandPreview);
          checkFiles(step === 3 ? fixed : broken);
        } catch (error) {
          child.stdin.write('n\n');
          throw error;
        }
        approvalId = event.approval_id;
        approved = event.call_id;
        child.stdin.write('y\n');
        break;
      case 'approval_resolved':
        assert.ok(approvalId);
        assert.equal(event.approval_id,approvalId);
        assert.equal(event.allow,true);
        approvals++;
        approvalId = undefined;
        break;
      case 'tool_started':
        assert.ok(!active && !approvalId && event.call_id && !calls.has(event.call_id));
        assert.deepEqual(event.call,steps[step]);
        if (step !== 1) assert.equal(event.call_id,approved);
        approved = undefined;
        active = event.call_id;
        calls.add(active);
        break;
      case 'tool_finished':
        assert.ok(active);
        assert.equal(event.call_id,active);
        assert.equal(event.name,steps[step].name);
        assert.equal(event.result.success,step !== 0);
        assert.equal(event.result.truncated,false);
        if (step === 0 || step === 3) assert.equal(event.result.exit_code,step === 0 ? 1 : 0);
        if (step === 2) assert.match(event.result.checkpoint,/^[a-f0-9]{64}$/);
        checkFiles(step < 2 ? broken : fixed);
        console.log('M3',step+1,event.name,event.result.exit_code ?? 'ok');
        active = undefined;
        step++;
        break;
      case 'answer_ready':
        assert.equal(step,4);
        assert.equal(event.text,[
          answer,'','적용한 파일  parser.cjs',
          '테스트 명령  ' + test.args.program + ' ' + JSON.stringify(test.args.args) + ' · 종료 코드 0 · 1건 통과'
        ].join('\n'));
        answers++;
        break;
      case 'turn_ended':
        if (serverError) throw serverError;
        assert.equal(event.status,'success',event.message);
        assert.equal(answers,1);
        assert.equal(approvals,3);
        assert.equal(round,5);
        finished = true;
        child.stdin.end('/exit\n');
        break;
      default:
        assert.fail('Unexpected event ' + event.type);
    }
  }
  const [code] = await exit;
  assert.ok(!timedOut,'coding turn timeout');
  assert.equal(code,0);
  assert.ok(finished);
  checkFiles(fixed);
  assert.equal(source('parser.cjs'),broken);
  assert.equal(source('test'),testFile);
  console.log('M3 PASS: 1 turn, 3 reviewed approvals, 4 real tool calls, 5 mock model responses.');
} catch (error) {
  console.error(stderr);
  throw serverError ?? error;
} finally {
  clearTimeout(timer);
  if (child && child.exitCode === null) {
    child.kill();
    await exit.catch(() => {});
  }
  server.close();
  server.closeAllConnections();
  // Only remove the unique scratch directory created by this run.
  const owned = realpathSync.native(temp);
  assert.equal(owned,temp);
  assert.equal(dirname(owned),base);
  assert.match(basename(owned),/^DumbAgent-M3-[a-zA-Z0-9]{6}$/);
  rmSync(owned,{recursive:true,force:true,maxRetries:3});
}
