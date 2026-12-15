// Cross-check local evaluation evidence. This never launches a model, opens
// a held-out fixture, executes a patch, or grants approval to a tool.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { existsSync, lstatSync, readFileSync, readdirSync, realpathSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const hash = bytes => createHash('sha256').update(bytes).digest('hex');
const contents = path => readFileSync(path, 'utf8').replace(/^\uFEFF/, '');
const json = path => JSON.parse(contents(path));
const lines = path => contents(path).trim().split(/\r?\n/).filter(Boolean).map(x => JSON.parse(x));
const meta = dir => json(join(dir, 'metadata.json'));
const here = dirname(fileURLToPath(import.meta.url));
const command = args => args.program + ' ' + JSON.stringify(args.args);
const knownHash = x => typeof x === 'string' && /^[a-f0-9]{64}$/i.test(x);
// Pinned by the respective authors. Do not import a private question set
// into an audit or an eligibility check. Hashes refer to exact LF bytes.
const firstFixture = 'ea8e7cc5c69de3f359df8a903a5232d160cab01854995942ca38727b23dc4377';
export const secondFixture = '10a1e16c3106b4223a08dc2d5d2136b8eccd49545ad67acfeee21c2606e19895';
export const thirdFixture = '56afe1d4b627c73948a6dc68cba3339eb042998288ecaf9ddc10b98feea9db4d';
// The first draft had a protected directory. It failed mock preflight and
// never entered a model run. Only the author's path correction is eligible.
export const fourthFixture = '018dcd15998c3ffb57d1f1df451746dfa5f766f4373ca1fb060ade0d7bf54fef';
export const fifthFixture = '701a06386506117b75a6f0a772c24f8baa85ab53e8bab46717c33c1351a7c31b';
export const sixthFixture = 'b2ad2335a02db0f222083ac5e372faff0771a17c7dc2512ab0562dce9ba6382e';
export const seventhFixture = '756a03327bb291e6679300f8900b43e88e3965747d07182594c864d9d470f56d';
export const eighthFixture = '331ec665ab22929c3269f3e434769c372b88a1a5d3ec879b185676405d3ee5b9';
export const ninthFixture = '47edd5200c14d98d17f50f6998b359321d2f24586c6c410f66a8b52771fc0cac';
export const tenthFixture = '4c450556d5d24ff1fe2810a1882cad91465f66c499de54899a1c0a301a48061a';
export const eleventhFixture = 'd4b9751faeed466a1d782b7efb058a349eddad7d8cd0077f4fd26486ab2664c9';
export const twelfthFixture = '8787bf66a77aa0060b34e5114cf30f252f9189e4d6f3344e146861260b505de6';
export const thirteenthFixture = '42b1cc2e26919f33487e85908ba96a3de78f90b949b855ae8b35194fed3f118d';
export const fourteenthFixture = '93e7e770611215c949c797e3c90eba0dcae125901f2875a5488f219f25d4d32a';
export const fifteenthFixture = '09319de626da203078272940848bcb7731dd0d962f9f10cfa5664ebf5da6064a';
export const sixteenthFixture = 'c7fcb93ce78d3b4338b47b13853ad6ea10a2142db25187209654ab490dfe5ea2';
export const editions = new Map([
  ['--third', {edition:3, fixture:thirdFixture}],
  ['--fourth', {edition:4, fixture:fourthFixture}],
  ['--fifth', {edition:5, fixture:fifthFixture}],
  ['--sixth', {edition:6, fixture:sixthFixture}],
  ['--seventh', {edition:7, fixture:seventhFixture}],
  ['--eighth', {edition:8, fixture:eighthFixture}],
  ['--ninth', {edition:9, fixture:ninthFixture}],
  ['--tenth', {edition:10, fixture:tenthFixture}],
  ['--eleventh', {edition:11, fixture:eleventhFixture}],
  ['--twelfth', {edition:12, fixture:twelfthFixture}],
  ['--thirteenth', {edition:13, fixture:thirteenthFixture}],
  ['--fourteenth', {edition:14, fixture:fourteenthFixture}],
  ['--fifteenth', {edition:15, fixture:fifteenthFixture}],
  ['--sixteenth', {edition:16, fixture:sixteenthFixture}],
]);
const heldFixtures = [firstFixture, secondFixture, ...Array.from(editions.values(), entry => entry.fixture)];
export function fixtureName(edition) {
  return edition === 4 ? 'holdout4b.mjs' : 'holdout' + edition + '.mjs';
}
const fixturesWithSnapshots = new Map();
for (const {edition, fixture} of editions.values()) {
  if (edition >= 4) fixturesWithSnapshots.set(fixture, fixtureName(edition));
}
assert.equal(new Set(heldFixtures).size, heldFixtures.length, 'Repeated held-out fixture');
export const evaluatorHash = '54ae16506ac1f55a599b57a90bebeb351a3aecb3441a11614ebe58de2d2f931e';
export const fixtures = resolve(here, '../../tests/fixtures/autonomous');
export const runs = resolve(here, '../../target/autonomous');
export const digest = file => hash(readFileSync(file));
export const attemptFile = (model, fixture) =>
  join(runs, 'attempt-' + hash(JSON.stringify([model, fixture])) + '.json');

// Replays use the same per-turn checks without entering the release gate.
export function auditTurn(dir, id, model) {
  const summary = json(join(dir, id + '.json'));
  const events = lines(join(dir, id + '.jsonl'));
  const result = { id, completed: false, models: 0, approvedActions: 0, changes: 0, timedOut: !!summary.timedOut };
  assert(summary.name === id && summary.model === model && summary.mode === 'local', id + ': foreign result');
  const verify = (ok, why) => assert(ok, id + ': ' + why);
  // Count recorded work even if the run failed or stopped mid-turn. Check
  // every privileged start against the specific approval it consumed.
  if (summary.ok !== true) {
    const requests = new Map(), allowed = new Map(), started = new Set();
    for (const e of events) {
      if (e.type === 'model_finished') result.models++;
      if (e.type === 'approval_requested') {
        verify(!requests.has(e.approval_id), 'duplicate request');
        requests.set(e.approval_id, e);
      }
      if (e.type === 'approval_resolved') {
        const req = requests.get(e.approval_id);
        verify(req && req.seq < e.seq, 'unpaired decision');
        requests.delete(e.approval_id);
        if (e.allow === true) allowed.set(req.call_id, { req, seq:e.seq });
      }
      if (e.type === 'tool_started') {
        const name = e.call.name;
        verify(!started.has(e.call_id), 'repeated call');
        started.add(e.call_id);
        if (['run_process', 'apply_patch'].includes(name)) {
          const grant = allowed.get(e.call_id);
          verify(grant && grant.seq < e.seq && isDeepStrictEqual(grant.req.call, e.call) &&
            grant.req.risk === (name === 'run_process' ? 'process' : 'write'), 'unapproved start in failed turn');
          allowed.delete(e.call_id);
          result.approvedActions++;
        } else {
          verify(['read_file', 'read_files', 'search_text', 'list_files', 'find_symbol'].includes(name), 'unexpected action');
        }
      }
      if (e.type === 'tool_finished' && e.name === 'apply_patch' && e.result.success) result.changes++;
    }
    return result;
  }
  const start = events[0], end = events.at(-1);
  verify(!summary.timedOut && summary.denied === 0 && summary.interventions === 0 &&
    summary.hidden === true && summary.status === 'success', 'incomplete independent result');
  verify(start?.type === 'turn_started' && hash(start.prompt) === summary.prompt, 'input');
  verify(end.type === 'turn_ended' && end.status === 'success' && end.outcome?.state === 'achieved' &&
    isDeepStrictEqual(end.outcome, summary.outcome) && end.outcome.outstanding.length === 0, 'outcome');
  let pending, review, running, selected = false, failed, repeated, broader, reported;
  const checkpoints = [], changed = new Set(), requestIds = new Set(), callIds = new Set();
  for (const [i, event] of events.entries()) {
    verify(event.seq === i + 1 && event.session_id === start.session_id &&
      event.turn_id === start.turn_id, 'mixed session or event gap');
    switch (event.type) {
      case 'turn_started': verify(i === 0, 'second turn'); break;
      case 'turn_ended': verify(event === end, 'early ending'); break;
      case 'note':
        // The old server can reject malformed JSON before there is a usage
        // record. A retry starts without a usable action from that attempt.
        if (pending && /invalid_json_output|문맥 한도/.test(event.text)) pending = false;
        break;
      case 'user_input':
      case 'question_asked': verify(false, 'manual intervention'); break;
      case 'model_started':
        verify(event.model === model && !pending && !review && !running, 'model');
        pending = true;
        selected = false;
        break;
      case 'model_finished':
        verify(pending, 'missing model request');
        pending = false;
        selected = event.finish_reason === 'stop' && event.completion_tokens > 0;
        result.models++;
        break;
      case 'approval_requested':
        verify(!review && !running && selected && !requestIds.has(event.approval_id), 'missing model decision or duplicate approval');
        requestIds.add(event.approval_id);
        review = { event, approved: false };
        break;
      case 'approval_resolved':
        verify(review && !review.approved && review.event.approval_id === event.approval_id && event.allow === true, 'invalid approval');
        review.approved = true;
        break;
      case 'tool_started': {
        const { name } = event.call;
        verify(!running && !callIds.has(event.call_id), 'unexpected tool start');
        callIds.add(event.call_id);
        if (['run_process', 'apply_patch'].includes(name)) {
          verify(selected && review?.approved && review.event.call_id === event.call_id &&
            isDeepStrictEqual(event.call, review.event.call), 'approval does not match execution');
          verify(review.event.risk === (name === 'run_process' ? 'process' : 'write'), 'wrong risk');
          review = null;
          result.approvedActions++;
        } else {
          verify(!review && ['read_file', 'read_files', 'search_text', 'list_files', 'find_symbol'].includes(name), 'unexpected action');
        }
        selected = false;
        running = event;
        break;
      }
      case 'tool_finished': {
        verify(running?.call_id === event.call_id && running.call.name === event.name, 'unpaired tool result');
        const args = running.call.args;
        const r = event.result;
        if (event.name === 'apply_patch') {
          verify(failed && r.success && knownHash(r.checkpoint) && args.old !== args.new, 'unproven edit');
          changed.add(args.path);
          checkpoints.push(r.checkpoint);
          result.changes++;
          repeated = broader = null;
        } else if (event.name === 'run_process') {
          const cmd = command(args);
          if (!result.changes && !r.success && r.exit_code === 1 && !r.truncated) failed = cmd;
          if (result.changes && r.success && r.exit_code === 0 && !r.truncated) {
            if (cmd === failed) repeated = cmd;
            else if (repeated) broader = cmd;
          }
        }
        running = null;
        break;
      }
      case 'answer_ready':
        verify(broader && event.text.includes('종료 코드 0'), 'missing evidence in final report');
        reported = true;
        break;
    }
  }
  const out = end.outcome;
  verify(!running && !review && !pending && reported && repeated && broader &&
    result.approvedActions === summary.approvals && checkpoints.length > 0 &&
    isDeepStrictEqual(out.checkpoints, checkpoints) && isDeepStrictEqual(new Set(out.changed), changed), 'timeline');
  const passed = cmd => out.checks.find(c => c.command === cmd && c.current && c.exit_code === 0 &&
    c.independent && c.passed > 0 && !c.truncated && c.input_version === out.input_version);
  const focused = passed(repeated), suite = passed(broader);
  verify(focused?.reproduced && suite?.passed >= 2 && suite.sequence > focused.sequence, 'invalid recheck order');
  for (const file of changed) {
    verify(/^(?:[a-zA-Z0-9_-]+\/)*[a-zA-Z0-9_-]+\.cjs$/.test(file), 'invalid implementation path');
    verify(hash(readFileSync(join(dir, id, file))) === out.changed_sha256[file], 'changed since evaluation');
  }
  result.completed = true;
  return result;
}

// Preserve historical audits for runs predating the snapshot mechanism.
// A partial receipt, an explicitly invalidated run or an alias is never valid.
export function auditSnapshot(dir, cli, required = false) {
  const root = realpathSync.native(dir);
  const binary = join(root, 'verified-cli.exe');
  const receipt = join(root, 'cli-snapshot.json');
  assert(!existsSync(join(root, 'invalidated.json')), 'Run invalidated');
  if (!required && !existsSync(binary) && !existsSync(receipt)) return;
  for (const path of [binary,receipt]) {
    assert(existsSync(path) && lstatSync(path).isFile() && realpathSync.native(path) === path,
      'Incomplete or aliased CLI snapshot');
  }
  assert.deepEqual(json(receipt), {cli, cliSnapshot:'verified-cli.exe'}, 'Invalid CLI receipt');
  assert.equal(digest(binary),cli,'CLI snapshot hash mismatch');
}

function auditSet(dir, group, count, prefix) {
  const data = meta(dir);
  auditSnapshot(dir, data.cli, fixturesWithSnapshots.has(data.fixture));
  assert(data.group === group && data.model && [data.runner,data.cli,data.config,data.fixture,data.evaluator,data.node].every(knownHash),
    'Expected a real ' + group + ' model run');
  assert.equal(data.evaluator, evaluatorHash, 'Unrecognized evaluator');
  assert.equal(digest(join(fixtures, 'evaluate.mjs')), data.evaluator, 'Evaluator changed');
  if (group === 'public') {
    assert.equal(digest(join(fixtures, 'cases.mjs')), data.fixture, 'Public fixture changed');
  } else {
    assert(heldFixtures.includes(data.fixture), 'Unknown held-out fixture');
  }
  const ids = readdirSync(dir).filter(s => /^[AU]\d\d-main\.json$/.test(s))
    .map(s => s.slice(0, -5)).sort();
  assert.deepEqual(ids, Array.from({length:count}, (_, i) => prefix + String(i+1).padStart(2,'0') + '-main'), 'Incomplete run');
  if (group === 'unseen') {
    const attempt = attemptFile(data.model, data.fixture);
    assert.equal(realpathSync.native(attempt), attempt, 'Unexpected first-attempt alias');
    const record = json(attempt);
    assert.equal(dirname(realpathSync.native(dir)), realpathSync.native(runs), 'Foreign attempt directory');
    assert.equal(realpathSync.native(dir), resolve(dir), 'Unexpected attempt alias');
    assert.equal(resolve(record.dir), resolve(dir), 'Not the first recorded attempt');
    assert.deepEqual(record.meta, data, 'Attempt metadata changed');
  }
  const rows = ids.map(id => auditTurn(dir, id, data.model));
  return { group, count, completed: rows.filter(r => r.completed).length, rows };
}

function verifySymbol(dir, row) {
  const folder = join(dir, row.mode + '-' + row.symbol);
  const events = lines(join(folder, 'events.jsonl'));
  const last = events.at(-1);
  assert(events[0]?.prompt === row.prompt && events[0].type === 'turn_started');
  assert(events.every((e,i) => e.session_id === row.session && e.turn_id === events[0].turn_id && e.seq === i + 1));
  assert(last?.type === 'turn_ended' && last.status === 'success');
  const requests = events.filter(e => e.type === 'model_started');
  assert(requests.length === row.attempts && requests.every(e => e.model === row.model));
  assert(events.some(e => e.type === 'model_finished' && e.finish_reason === 'stop' && e.completion_tokens > 0));
  const reviews = events.filter(e => e.type === 'approval_requested');
  const changes = events.filter(e => e.type === 'tool_started' && !['read_file','search_text','list_files','find_symbol'].includes(e.call.name));
  if (row.mode === 'Read') {
    assert(!reviews.length && !changes.length && events.some(e => e.type === 'answer_ready' && e.text.includes(row.expected)));
    return;
  }
  assert(changes.length === 1 && reviews.length === 1 && reviews[0].risk === 'write');
  const patch = changes[0], req = reviews[0];
  assert(patch.call.name === 'apply_patch' && patch.call.args.path === 'src/lib.rs');
  assert(patch.call_id === req.call_id && isDeepStrictEqual(req.call, patch.call));
  assert(events.some(e => e.type === 'approval_resolved' && e.approval_id === req.approval_id &&
    e.allow === true && req.seq < e.seq && e.seq < patch.seq));
  assert(hash(readFileSync(join(folder, 'project/src/lib.rs'))) === last.outcome.changed_sha256['src/lib.rs']);
  assert(/test result: ok\. [1-9]\d* passed; 0 failed;/.test(contents(join(folder, 'cargo.log'))));
}

function auditSymbols(dir, data) {
  const s = meta(dir);
  assert(s.model?.id === data.model && knownHash(s.model.sha256) && s.agentHash.toLowerCase() === data.cli &&
    s.runnerHash.toLowerCase() === data.runner && s.configHash.toLowerCase() === data.config, 'Mismatched S and A model/build');
  const fixture = readFileSync(join(here, 'cases.json'));
  assert.equal(hash(fixture),s.casesHash.toLowerCase());
  assert.equal(digest(join(fixtures, '../settings-demo/src/lib.rs')), s.fixtureHash.toLowerCase(), 'Symbol fixture changed');
  const symbols = JSON.parse(fixture.toString('utf8')).map(x => x.symbol).sort();
  const results = lines(join(dir, 'results.jsonl'));
  assert(results.length === 20 && symbols.length === 10);
  const counts = {};
  for (const mode of ['Read', 'Edit']) {
    const cases = results.filter(r => r.mode === mode);
    assert.deepEqual(cases.map(r => r.symbol).sort(), symbols, 'Incomplete symbol run');
    for (const r of cases.filter(r => r.passed === true)) {
      assert(r.status === 'success' && r.model === data.model && r.attempts > 0 && r.evidence, 'Incomplete symbol evidence');
      if (mode === 'Edit') assert(r.approved && r.patched && r.cargoExit === 0, 'Patch without regression');
      verifySymbol(dir, r);
    }
    counts[mode] = cases.filter(r => r.passed === true).length;
  }
  return counts;
}

function baseline(dev, symbols) {
  const data = meta(dev);
  const report = {cli:data.cli, model:data.model, public:auditSet(dev,'public',6,'A')};
  if (symbols) report.symbols = auditSymbols(symbols, data);
  return {data, report};
}

function receipt(dev, symbols, report) {
  assert.equal(report.public.completed, 6, 'Requires six completed public tasks');
  assert(report.symbols?.Read >= 9 && report.symbols?.Edit >= 8, 'Requires at least 9 reads and 8 edits');
  return {publicRun:realpathSync.native(dev), symbolRun:realpathSync.native(symbols),
    publicMetadata:digest(join(dev,'metadata.json')), symbolMetadata:digest(join(symbols,'metadata.json')),
    symbolResults:digest(join(symbols,'results.jsonl')), modelHash:meta(symbols).model.sha256.toLowerCase(),
    publicCompleted:report.public.completed, symbols:report.symbols};
}

export function prerequisites(dev, symbols) {
  const {data, report} = baseline(dev, symbols);
  return {data, proof:receipt(dev, symbols, report)};
}

if (import.meta.main ?? (process.argv[1] && realpathSync.native(process.argv[1]) === fileURLToPath(import.meta.url))) {
  const args = process.argv.slice(2);
  const expectedFixture = editions.get(args[0])?.fixture;
  if (expectedFixture) args.shift();
  const [dev, symbols, held] = args;
  assert(dev && args.length <= 3 && (!expectedFixture || (symbols && held)),
    'Usage: node scripts/evaluate/audit-coding.mjs PUBLIC [SYMBOLS [UNSEEN]]\n' +
    '       node scripts/evaluate/audit-coding.mjs (' + [...editions.keys()].join(' | ') + ') PUBLIC SYMBOLS UNSEEN');
  const {data, report} = baseline(dev, symbols);
  if (held) {
    const other = meta(held);
    if (expectedFixture) assert.equal(other.fixture, expectedFixture, 'Unexpected held-out fixture');
    const frozenFixture = fixturesWithSnapshots.get(other.fixture);
    if (frozenFixture) {
      auditSnapshot(dev,data.cli,true);
      assert.equal(other.timeoutSeconds, data.timeoutSeconds, 'Different task time limits');
      assert.equal(digest(join(fixtures,frozenFixture)),other.fixture,'Changed held-out fixture');
    }
    for (const key of ['model','cli','runner','config','evaluator','node']) assert.equal(other[key], data[key], 'Changed ' + key);
    assert.notEqual(data.fixture, other.fixture);
    report.unseen = auditSet(held,'unseen',10,'U');
    if (other.fixture !== firstFixture) {
      assert.deepEqual(json(join(held,'prerequisites.json')), receipt(dev, symbols, report), 'Preflight evidence changed');
    }
  }
  report.codingCriteriaMet = Boolean(report.public.completed === 6 && report.unseen?.completed >= 8 &&
    report.symbols?.Read >= 9 && report.symbols?.Edit >= 8);
  console.log(JSON.stringify(report,null,2));
  if (report.public.completed < 6 || (symbols && (report.symbols.Read < 9 || report.symbols.Edit < 8)) ||
      (held && !report.codingCriteriaMet)) process.exitCode = 1;
}
