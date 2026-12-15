// Inspect completed mock replays or only the archives. Never launch a model or CLI.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { attemptFile, digest, editions, evaluatorHash, runs } from './audit-coding.mjs';
import { checkEvidence, checkLock, snapshotCli, verifySnapshot } from './replay-coding.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(runs,'../autonomous-regression');
const json = path => JSON.parse(readFileSync(path,'utf8'));
const inputs = process.argv.slice(2);
const archiveOnly = inputs.length === 1 && inputs[0] === '--archives';
const archives = [
  ['first','run-o9pDgE','run-FH0sow','bf6cdb00823b43fdaee5df03175e3b9b'],
  ['second','run-PYFcxr','run-QLiKe7','08946cb661bc4bd3b240aede7f15d616'],
  ['third','run-xidlKi','run-mjhxqm','347370f35047467ca8c0265d02188118'],
  ['fifth','run-yF0QFp','run-kJAuVO','01d5b9725e614208816e31153d2b1dd9'],
  ['sixth','run-sXuvfj','run-t02RCH','8afd5c45d3054a32b907deb9adc4a6eb'],
  ['eighth','run-5oEPi0','run-cSn8sl','70011d5a657f4249b32abb51f36db8fe'],
  ['ninth','run-bHJvyE','run-aVhPhM','f33136f11fb24e899727f771f8336f6f'],
  ['tenth','run-33Ad1d','run-y9R0kF','64dcfb0fd2fa4c4f913e10dc83ffdc0f'],
  ['eleventh','run-etnqBX','run-Fx5PYY','1337afc62cb544eb92bae49ee05c9d0e'],
  ['twelfth','run-YcJiDT','run-9Stt62','bdc0653e83a64ad1aef2cade28905d1d'],
  ['thirteenth','run-2wcoZ9','run-nEvku5','42bfba8354f648418f4ec7b9fcbefdff'],
  ['fourteenth','run-OdbbXS','run-aWTvh0','b8173cc525d8421497799dec245cb742'],
  ['fifteenth','run-duN784','run-WVmBW2','724e23d440844fc694196f19237fc0aa'],
  ['sixteenth','run-Ui3uNa','run-wPzN60','e8bbf035da7546d18ce02be5f6d5691c'],
];
assert(archiveOnly || (inputs.length >= 2 && inputs.length <= archives.length),
  'Usage: node scripts/evaluate/test-replay-coding.mjs --archives | MOCK_FIRST MOCK_SECOND [more in order: ' +
  archives.slice(2).map(([set]) => set).join(', ') + ']');
const sets = archiveOnly ? archives : archives.slice(0, inputs.length);

// Synthetic bytes only. A rebuild must not change the executable of a run.
const sample = mkdtempSync(join(root,'snapshot-test-'));
const original = join(sample,'test.input');
writeFileSync(original,'initial build',{flag:'wx'});
const firstHash = digest(original);
const saved = snapshotCli(sample,original,firstHash);
writeFileSync(original,'later build');
assert.equal(verifySnapshot(sample,firstHash),saved);
assert.throws(()=>snapshotCli(sample,original,digest(original)),/EEXIST/);
writeFileSync(saved,'changed snapshot');
assert.throws(()=>verifySnapshot(sample,firstHash),/CLI snapshot changed/);
assert.throws(()=>snapshotCli(mkdtempSync(join(root,'race-test-')),original,firstHash),/CLI snapshot changed/);

function reject(script, args, why) {
  const result = spawnSync(process.execPath, [join(here,script), ...args], {
    encoding:'utf8', windowsHide:true, timeout:30000,
  });
  assert.equal(result.status,1,result.stderr);
  assert.match(result.stderr,why);
}

function approvals(events, count) {
  const changes = events.filter(e => e.type === 'tool_started' &&
    ['apply_patch','run_process'].includes(e.call.name));
  assert.equal(changes.length, count);
  assert(count >= 4 && changes.some(e => e.call.name === 'apply_patch'));
  for (const e of changes) {
    const req = events.find(r => r.type === 'approval_requested' && r.call_id === e.call_id);
    const decision = events.find(r => r.type === 'approval_resolved' && r.approval_id === req?.approval_id);
    assert(req && decision?.allow && req.seq < decision.seq && decision.seq < e.seq, 'Unapproved start');
    assert.equal(req.risk, e.call.name === 'apply_patch' ? 'write' : 'process');
    assert.deepEqual(req.call,e.call);
  }
}

function verifyMock(path, set, source, evidence) {
  const dir = resolve(path);
  const meta = json(join(dir,'metadata.json'));
  const report = json(join(dir,'regression.json'));
  assert.equal(dirname(dir),root);
  assert(!readdirSync(dir).some(s => s === '.harness' || s.startsWith('attempt-')));
  if (meta.cliSnapshot) verifySnapshot(dir,meta.cli);
  for (const result of [meta,report]) {
    assert(result.group === 'regression' && result.releaseEligible === false && result.set === set &&
      result.runnerBuild === 'mock' && result.runId === basename(dir) &&
      result.sourceRun === source && result.sourceEvidence === evidence);
  }
  assert(meta.originalEvaluator === evaluatorHash && meta.evaluator !== evaluatorHash &&
    meta.timeoutSeconds === json(join(runs,source,'metadata.json')).timeoutSeconds);
  assert(report.completed === 10 && report.attempted === 10);
  for (let n = 1; n <= 10; n++) {
    const path = join(dir,'U'+String(n).padStart(2,'0')+'-main');
    const row = json(path+'.json');
    assert.equal(row.prompt,json(join(runs,source,basename(path)+'.json')).prompt);
    assert(row.mode === 'mock' && row.ok && row.hidden && !row.manualApprovals && !row.denied);
    const events = readFileSync(path+'.jsonl','utf8').trim().split(/\r?\n/).map(s=>JSON.parse(s));
    approvals(events,row.approvals);
    events.find(e=>e.type === 'approval_resolved').allow = false;
    assert.throws(()=>approvals(events,row.approvals),/Unapproved start/);
  }
}

for (const [i,[set,source,dev,symbols]] of sets.entries()) {
  const original = join(runs,source);
  const evidence = checkEvidence(original,set);
  const meta = json(join(original,'metadata.json'));
  const lock = json(attemptFile(meta.model,meta.fixture));
  checkLock(set,lock,meta);
  if (!archiveOnly) verifyMock(inputs[i],set,source,evidence);

  // Mutate only a temporary copy. The actual attempt file stays untouched.
  // --archives also works before the first regression directory is created.
  const copy = mkdtempSync(join(dirname(runs),'replay-checks-'+set+'-'));
  assert.throws(()=>checkLock(set,{...lock,dir:copy},meta),/Wrong first attempt/);
  assert.throws(()=>checkLock(set,{...lock,meta:{...meta,timeoutSeconds:1}},meta),/First attempt changed/);
  const duplicate = name => copyFileSync(join(original,name),join(copy,name));
  duplicate('metadata.json');
  for (const name of readdirSync(original).filter(s => /^U\d\d-main\.jsonl?$/.test(s))) {
    if (name !== 'U10-main.jsonl') duplicate(name);
  }
  assert.throws(()=>checkEvidence(copy,set),/Incomplete question records/);
  duplicate('U10-main.jsonl');
  if (set !== 'first') {
    writeFileSync(join(copy,'prerequisites.json'),'{}\n');
    assert.throws(()=>checkEvidence(copy,set),/Preflight evidence changed/);
    duplicate('prerequisites.json');
  }
  checkEvidence(copy,set);
  assert.throws(()=>checkEvidence(copy,set === 'first' ? 'second':'first'),/Original evidence changed/);
  writeFileSync(join(copy,'U10-main.jsonl'),'{}\n');
  assert.throws(()=>checkEvidence(copy,set),/Original evidence changed/);
  duplicate('U10-main.jsonl');

  // The official auditor rejects even an exact copy outside the locked path.
  const audit = [join(runs,dev),resolve(runs,'../evaluation',symbols),copy];
  const edition = editions.get('--'+set);
  if (set !== 'first' && set !== 'second') {
    assert(edition && edition.fixture === meta.fixture, 'Missing or mismatched edition in auditor');
    audit.unshift('--'+set);
  }
  if (edition?.edition >= 4) {
    duplicate('verified-cli.exe');
    duplicate('cli-snapshot.json');
  }
  reject('audit-coding.mjs',audit,/Foreign attempt directory/);
  writeFileSync(join(copy,'metadata.json'),JSON.stringify({...meta,group:'regression',releaseEligible:false}));
  reject('audit-coding.mjs',audit,/Expected a real unseen model run/);
  assert.throws(()=>checkEvidence(copy,set),/Original evidence changed/);
}
reject('replay-coding.mjs',['fourth',process.execPath,process.execPath,process.execPath,'--check'],/Expected an archived first attempt/);
reject('replay-coding.mjs',['first',process.execPath,process.execPath,process.execPath,'--cpu-check'],/Wrong runner build/);
reject('replay-coding.mjs',['second',process.execPath,'--review'],/Usage:/);
console.log(`Verified ${sets.length} archives, first-attempt locks and release exclusions.`);
if (!archiveOnly) console.log(`Verified ${sets.length*10} mock approval trails and rejected denied starts.`);
