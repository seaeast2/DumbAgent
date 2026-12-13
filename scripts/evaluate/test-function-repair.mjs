// Independent regression fixtures. No evaluation data or external model is used.
// Run with: node scripts/evaluate/test-function-repair.mjs <path-to-dumbagent>
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {once} from 'node:events';
import {mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {join, toNamespacedPath} from 'node:path';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';

assert.equal(process.argv.length, 3, 'Supply one CLI executable path');
const cli = realpathSync.native(process.argv[2]);
const target = fileURLToPath(new URL('../../target/', import.meta.url));
mkdirSync(target, {recursive:true});
const root = mkdtempSync(join(target, 'function-repair-'));
const nodeDigest = createHash('sha256').update(readFileSync(process.execPath)).digest('hex');
const model = 'function-repair-fixture';
const unit = ['--test', '--test-reporter=tap', 'unit.cjs'];
const all = ['--test', '--test-reporter=tap', 'all.cjs'];
const source = 'lookup.cjs';

// All test inputs and both permitted versions of the module are fixed here.
// Nothing received from the CLI or the model is evaluated by this harness.
function suite(examples) {
  return "const test = require('node:test');\n" +
    "const assert = require('node:assert/strict');\n" +
    "const lookup = require('./lookup.cjs');\n" +
    examples.map(([input, expected], i) =>
      'test("example ' + i + '", () => assert.equal(lookup(' + JSON.stringify(input) +
      '), ' + JSON.stringify(expected) + '));\n').join('');
}

async function check({kind, param, before, after, examples, regression, wrong}) {
  const base = join(root, kind);
  const project = join(base, 'project');
  mkdirSync(project, {recursive:true});
  const fragment = expression => 'return ' + expression + ';';
  const moduleText = expression =>
    "'use strict';\nfunction lookup(" + param + ") {\n" +
    "  // Keep this declaration, indentation and export intact.\n" +
    "  " + fragment(expression) + "\n}\nmodule.exports = lookup;\n";
  const entries = {
    'README.md': 'Reproduce with node ' + unit.join(' ') + '\nRun all regression tests with node ' + all.join(' ') + '\n',
    'unit.cjs': suite(examples),
    'all.cjs': suite([...examples, ...regression]),
    [source]: moduleText(before),
  };
  for (const [name, text] of Object.entries(entries))
    writeFileSync(join(project, name), text, {flag:'wx'});
  function assertFiles(changed) {
    for (const [name, text] of Object.entries(entries)) {
      const expected = changed && name === source ? moduleText(after) : text;
      assert.equal(readFileSync(join(project, name), 'utf8'), expected, name);
    }
  }

  const retries = wrong ? 1 : 0;
  const steps = [
    {name:'run_process', args:{program:'node', args:unit}, exit:1},
    {name:'apply_patch', args:{path:source, old:fragment(before), new:fragment(after)}},
    {name:'run_process', args:{program:'node', args:unit}, exit:0},
    {name:'run_process', args:{program:'node', args:all}, exit:0},
  ];
  const approved = new Set();
  let done = 0, repairs = 0, pending, modelError;
  function reply(input) {
    if (input.available) {
      assert(input.available.length);
      return {test:input.available[0].test};
    }
    assert.equal(done, 1, 'repair must follow the observed failure and precede review');
    assert.equal(approved.size, 1, 'no edit approval before the accepted proposal');
    assertFiles(false);
    assert.equal(input.source_path, source);
    assert.equal(input.old, param + ' => ' + before);
    assert.equal(input.options.length, 1);
    assert.equal(input.options[0].edit, 1);
    assert.equal(input.options[0].proposed, param + ' => ' + after);
    assert(repairs <= retries, 'unexpected extra proposal');
    if (repairs === 0) assert.equal(input.feedback, '');
    else assert.match(input.feedback, /이미 확인한 예시 1의 기대값과 다릅니다/);
    repairs++;
    return wrong && repairs === 1 ? {new:wrong} : {edit:1};
  }
  const server = createServer(async (req, res) => {
    const send = (data, status = 200) => {
      res.writeHead(status, {'content-type':'application/json', connection:'close'});
      res.end(JSON.stringify(data));
    };
    try {
      if (req.url === '/health') return send({ready:true, status:'ok'});
      if (req.url === '/v1/models')
        return send({data:[{id:model, role:'text', context:32768, backend:'test', ready:true, resident:true}]});
      assert.equal(req.url, '/v1/chat/completions');
      let raw = '';
      req.setEncoding('utf8');
      for await (const part of req) {
        raw += part;
        assert(raw.length < 65536);
      }
      const input = JSON.parse(JSON.parse(raw).messages.at(-1).content);
      const content = JSON.stringify(reply(input));
      send({model, choices:[{message:{role:'assistant', content}, finish_reason:'stop'}],
        usage:{prompt_tokens:360, completion_tokens:24}});
    } catch (error) {
      modelError ??= error;
      send({error:{code:'fixture_failed'}}, 400);
    }
  });
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  const child = spawn(cli, ['chat', '--workspace', project, '--edit', '--json', '--model', model,
    '--endpoint', 'http://127.0.0.1:' + server.address().port],
    {cwd:base, windowsHide:true, env:{...process.env, DUMBAGENT_HOME:join(base, 'home'), NODE_OPTIONS:'', NODE_PATH:''}});
  const closed = once(child, 'close');
  const timeout = setTimeout(() => child.kill(), 120000);
  child.stderr.resume();
  let end;
  try {
    child.stdin.write('함수 오류를 재현하고 원인을 찾아 수정한 뒤 같은 검사와 기존 회귀 시험을 실행해 결과를 알려 줘.\n');
    for await (const line of createInterface({input:child.stdout, crlfDelay:Infinity})) {
      const e = JSON.parse(line);
      const step = steps[done];
      if (e.type === 'approval_requested') {
        assert(step && !pending && e.approval_id && !approved.has(e.approval_id));
        assertFiles(done >= 2);
        assert.equal(e.call.name, step.name);
        assert.deepEqual(e.call.args, step.args);
        if (step.name === 'run_process') {
          assert.equal(e.risk, 'process');
          assert(e.preview.includes(nodeDigest) && e.preview.includes(toNamespacedPath(project)));
        } else {
          assert.equal(e.risk, 'write');
          assert.equal(repairs, retries + 1);
        }
        approved.add(e.approval_id);
        pending = {id:e.approval_id, call:e.call, phase:'requested'};
        child.stdin.write('y\n');
      } else if (e.type === 'approval_resolved') {
        assert.equal(pending?.phase, 'requested');
        assert.equal(e.approval_id, pending.id);
        assert.equal(e.allow, true);
        pending.phase = 'allowed';
      } else if (e.type === 'tool_started' && ['run_process', 'apply_patch'].includes(e.call.name)) {
        assert.equal(pending?.phase, 'allowed');
        assert.deepEqual(e.call, pending.call);
        pending.phase = 'started';
      } else if (e.type === 'tool_finished' && ['run_process', 'apply_patch'].includes(e.name)) {
        assert.equal(pending?.phase, 'started');
        assert.equal(e.name, step.name);
        if (e.name === 'run_process') assert.equal(e.result.exit_code, step.exit);
        assert.equal(e.result.success, step.exit !== 1);
        pending = undefined;
        done++;
        assertFiles(done >= 2);
      } else if (e.type === 'question_asked' || e.type === 'turn_ended') {
        if (!child.stdin.writableEnded) child.stdin.end('/exit\n');
        if (e.type === 'turn_ended') end = e;
      }
    }
    const [code] = await closed;
    if (modelError) throw modelError;
    assert.equal(code, 0);
    assert.equal(end?.status, 'success', JSON.stringify(end)?.slice(-480));
    assert.equal(end.outcome.format_retries, 0);
    assert.equal(end.outcome.edit_retries, retries);
    assert.equal(repairs, retries + 1);
    assert.equal(done, steps.length);
    assert.equal(approved.size, done);
    assertFiles(true);
    console.log(JSON.stringify({kind, repairs, retries, approvals:done, exits:[1, 0, 0]}));
  } finally {
    clearTimeout(timeout);
    if (child.exitCode === null) child.kill();
    server.close();
  }
}

console.log(root);
await check({
  kind:'visible', param:'items',
  before:'items.every(row => row.visible)', after:'items.some(row => row.visible)',
  examples:[[[{visible:true}, {visible:false}], true], [[{visible:false}, {visible:false}], false]],
  regression:[[[], false], [[{visible:true}], true], [[{visible:false}, {visible:true}], true]],
});
await check({
  kind:'first-match', param:'list',
  before:"list.lastIndexOf('X')", after:"list.indexOf('X')",
  wrong:"list => list.indexOf('no')",
  examples:[[["X","other","X"], 0], [["other","X"], 1]],
  regression:[[["other"], -1], [["other","X","X"], 1], [[], -1]],
});
