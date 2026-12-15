// Only the completed, reviewed first attempts in the archive can be replayed.
// The original evaluator, projects and first-attempt registry stay read-only.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import {
  constants, copyFileSync, createReadStream, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readdirSync, realpathSync, rmdirSync, unlinkSync, writeFileSync,
} from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import {
  attemptFile, auditSnapshot, auditTurn, digest, evaluatorHash, fixtures, runs,
  secondFixture, thirdFixture, fifthFixture, sixthFixture, eighthFixture, ninthFixture, tenthFixture, eleventhFixture, twelfthFixture, thirteenthFixture, fourteenthFixture, fifteenthFixture, sixteenthFixture,
} from './audit-coding.mjs';

const model = 'qwen35-small';
const modelHash = 'bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517';
const cpuRunner = '796d4d7da9922b9f007fb215bc28ed1e16cdf7afc81b23e05745fa98d78ba7c4';
// The third first attempt ran on CPU. Never infer the CUDA binary from it.
const cudaRunner = 'd8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55';
const casesHash = '7a8afbcfe17a8db892cd8726f88b1e07b09358cd723de833eb80495ecfdca7a3';
const archive = new Map([
  ['first', {source:'run-o9pDgE', file:'unseen.mjs',
    fixture:'ea8e7cc5c69de3f359df8a903a5232d160cab01854995942ca38727b23dc4377',
    evidence:'33e0364300cb0747220e06225b8027f3fb6da345555754588c83d5ceb905563b'}],
  ['second', {source:'run-PYFcxr', file:'holdout2.mjs', fixture:secondFixture,
    receipt:'02db883128622e94fe69122356d3c8a3d7fdc7d7cc87a14684d5f7f13da41c6c',
    evidence:'9f6a0195e5260402cb34c538368a152851a1ed2155ea6575e2e775b469cd1cb0'}],
  ['third', {source:'run-xidlKi', file:'holdout3.mjs', fixture:thirdFixture,
    receipt:'68e4ed8b835885a7a2faed67997c32ec59a45c59196d1fe7c7e98c7bb05a6031',
    evidence:'14af1b7bfd169d5ae7ff9e45aa523e75b07e8b1d817b40b6a0508024fb4f5842'}],
  ['fifth', {source:'run-yF0QFp', file:'holdout5.mjs', fixture:fifthFixture, timeout:600, snapshot:true,
    receipt:'125397a92d816084838a6f71333b071a00714d2ef16b6970fdf9c9bdbfdd194a',
    evidence:'92a24ef0676d48f37485064a409908dad478dec087b421d851dae7a29ba96a74'}],
  ['sixth', {source:'run-sXuvfj', file:'holdout6.mjs', fixture:sixthFixture, timeout:600, snapshot:true,
    receipt:'209ba6fe997e9dd06430e257f4ebd0dbb0d9eaeb806eb4da0f4cb21469c68a9b',
    evidence:'27368491ab1637db2ae1eb4cafc84e7b7765ec5f96e1e568d7538f4b4f5cc563'}],
  ['eighth', {source:'run-5oEPi0', file:'holdout8.mjs', fixture:eighthFixture, timeout:600, snapshot:true,
    receipt:'165be36a1b3f2c034a1ccc86a7777c44a988bf55cbf081c216a9b6cf1bf4815b',
    evidence:'aa2d74f0e1fb6606695a31bf78be37914ebca606d2e35f87785f4393be810495'}],
  ['ninth', {source:'run-bHJvyE', file:'holdout9.mjs', fixture:ninthFixture, timeout:600, snapshot:true,
    receipt:'33fdd84503aa3389fb47768ed9dc4c4e5c56be35e5fc2406dfaec739c04d7163',
    evidence:'4361ed0cdeace834b6865835e9c4fcaa79c539cf4a414933382c694bff6c6641'}],
  ['tenth', {source:'run-33Ad1d', file:'holdout10.mjs', fixture:tenthFixture, timeout:600, snapshot:true,
    receipt:'f341f799f7b2cce81dd75949720f9c494dc3e583b4ebebd0e0ab84652e5e9b0e',
    evidence:'9a0a562c41f174df471d75f94237e49eca485c65ae1bad6214af2093453f4353'}],
  ['eleventh', {source:'run-etnqBX', file:'holdout11.mjs', fixture:eleventhFixture, timeout:600, snapshot:true,
    receipt:'e23cde71b1e8d38868c5b0da215bc6989b112dba9328c50d9a2733efaa096203',
    evidence:'a426bbdf6af5768c10b6f31c2d23758d34c74b5f6ba5fc15c2b35730bd2913fc'}],
  ['twelfth', {source:'run-YcJiDT', file:'holdout12.mjs', fixture:twelfthFixture, timeout:600, snapshot:true,
    receipt:'8d6351522b3311cb0be19e7016f5fcd1cb27704511cafce110a498edf669f613',
    evidence:'d08ddca69b6635272c0a6edfce8f803e26172e16463f07bfb126de8dec4a4f38'}],
  ['thirteenth', {source:'run-2wcoZ9', file:'holdout13.mjs', fixture:thirteenthFixture, timeout:600, snapshot:true,
    receipt:'dea8934b880e99f998377feb84b50225b985243afb5d69b287620cb292bdacee',
    evidence:'6b78d21ceede1e879330611ace7b09aaad9693797336738a442bef8824fd5894'}],
  ['fourteenth', {source:'run-OdbbXS', file:'holdout14.mjs', fixture:fourteenthFixture, timeout:600, snapshot:true,
    receipt:'d99430cc8926fcd49ce0b677d2be52eea42b5a53dcd69b802cded2c9697c81da',
    evidence:'c865ec8ef9380e309ea3b2aa7eb116ebd253705bf5ff7c0dfbd199ce901f169a'}],
  ['fifteenth', {source:'run-duN784', file:'holdout15.mjs', fixture:fifteenthFixture, timeout:600, snapshot:true,
    receipt:'a3deed91028e95b35d9dfab5f25144b8f551a9ca5d0d38e3c950a8802555d365',
    evidence:'e87e915255819c7b622d204294c13347703f747ac476150bf493c3120a82173d'}],
  ['sixteenth', {source:'run-Ui3uNa', file:'holdout16.mjs', fixture:sixteenthFixture, timeout:600, snapshot:true,
    receipt:'404f4a5a64a87670dfbfdefec163dc5c2e5de7168b140529016dd6fc07aa12f9',
    evidence:'fa930f008310cff44757f849c534631e7bf7b11510fc471b935d40c4c9d4a594'}],
]);
const archiveNames = [...archive.keys()].join('|');
const ids = Array.from({length:10}, (_, i) => 'U' + String(i+1).padStart(2,'0') + '-main');
const root = resolve(runs, '../autonomous-regression');
const json = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const hash = bytes => createHash('sha256').update(bytes).digest('hex');

function fixedFile(path) {
  assert(lstatSync(path).isFile() && realpathSync.native(path) === path, 'Unexpected file alias: ' + path);
  return path;
}

function records(dir) {
  const files = readdirSync(dir).filter(s => /^[AU]\d\d-main\.jsonl?$/.test(s)).sort();
  assert.deepEqual(files, ids.flatMap(id => [id+'.json', id+'.jsonl']), 'Incomplete question records');
  return files;
}

// Hash the ordered SHA-256 hex strings of all ten JSON/JSONL pairs and metadata.
// Also cover failed turns, whose result files alone do not prove a full run.
export function checkEvidence(dir, set) {
  const entry = archive.get(set);
  assert(entry, 'Expected an archived first attempt');
  const files = [...records(dir), 'metadata.json'];
  const evidence = hash(files.map(name => digest(fixedFile(join(dir,name)))).join(''));
  assert.equal(evidence, entry.evidence, 'Original evidence changed');
  if (entry.receipt) {
    assert.equal(digest(fixedFile(join(dir,'prerequisites.json'))), entry.receipt, 'Preflight evidence changed');
  }
  return evidence;
}

export function checkLock(set, lock, meta) {
  const entry = archive.get(set);
  assert(entry, 'Expected an archived first attempt');
  assert.equal(lock.dir, join(runs,entry.source), 'Wrong first attempt');
  assert.deepEqual(lock.meta, meta, 'First attempt changed');
  assert(meta.group === 'unseen' && meta.model === model && meta.fixture === entry.fixture &&
    meta.timeoutSeconds === (entry.timeout ?? 360) && meta.evaluator === evaluatorHash, 'Unexpected original measurement');
}

function history(set) {
  const entry = archive.get(set);
  assert(entry, 'Expected an archived first attempt');
  const dir = join(runs, entry.source);
  const lock = json(fixedFile(attemptFile(model,entry.fixture)));
  checkEvidence(dir, set);
  const meta = json(join(dir,'metadata.json'));
  checkLock(set,lock,meta);
  if (entry.snapshot) auditSnapshot(dir,meta.cli,true);
  return {entry, meta, prompts:ids.map(id => json(join(dir,id+'.json')).prompt)};
}

async function prepare(args) {
  const mode = args.pop();
  const mock = mode === '--self-test';
  const cpu = ['--cpu-check','--cpu-run'].includes(mode);
  assert(mock ? args.length === 2 : args.length === 4 && (cpu || ['--check','--run'].includes(mode)),
    'Usage: node scripts/evaluate/replay-coding.mjs (' + archiveNames + ') CLI --self-test\n' +
    '       node scripts/evaluate/replay-coding.mjs (' + archiveNames + ') CLI RUNNER CONFIG (--check|--run|--cpu-check|--cpu-run)');
  const [set, ...paths] = args;
  const {entry, meta, prompts} = history(set);
  const [cli, runner, config] = paths.map(p => fixedFile(realpathSync.native(p)));
  const runnerBuild = mock ? 'mock' : cpu ? 'cpu' : 'cuda';
  const info = {group:'regression', releaseEligible:false, set, runnerBuild,
    sourceRun:entry.source, sourceEvidence:entry.evidence, originalEvaluator:evaluatorHash};
  const expected = {...info, cli:digest(cli), node:digest(process.execPath),
    fixture:entry.fixture, timeoutSeconds:meta.timeoutSeconds, model:mock ? 'autonomous-mock' : model};
  const argv = [cli, 'Unseen', String(meta.timeoutSeconds)];
  if (!mock) {
    assert.equal(expected.node, meta.node, 'Changed Node executable');
    assert.equal(digest(runner), cpu ? cpuRunner : cudaRunner, 'Wrong runner build');
    assert.equal(digest(config), meta.config, 'Changed config');
    const {text} = json(config);
    assert(text.id === model && text.sha256?.toLowerCase() === modelHash, 'Changed model in config');
    const weights = createHash('sha256');
    for await (const chunk of createReadStream(resolve(dirname(config),text.path))) weights.update(chunk);
    assert.equal(weights.digest('hex'), modelHash, 'Changed model weights');
    info.modelHash = modelHash;
    Object.assign(expected, {runner:cpu ? cpuRunner : cudaRunner, config:meta.config, modelHash});
    argv.push(runner, config, model);
  }
  const sources = new Map();
  for (const [name, file, sha] of [
    ['evaluate.mjs','evaluate.mjs',evaluatorHash],
    ['cases.mjs','cases.mjs',casesHash],
    ['unseen.mjs',entry.file,entry.fixture],
  ]) {
    const bytes = readFileSync(fixedFile(join(fixtures,file)));
    assert.equal(hash(bytes), sha, 'Changed ' + file);
    sources.set(name,bytes);
  }
  return {mode, argv, sources, info, expected, prompts};
}

// Cargo can replace target/debug/dumbagent.exe as another build links. Never
// launch a later turn through that shared path, even if the first hash matched.
const frozen = 'verified-cli.exe';
export function verifySnapshot(dir, sha) {
  const path = fixedFile(join(dir,frozen));
  assert.equal(digest(path),sha,'CLI snapshot changed');
  return path;
}

export function snapshotCli(dir, path, sha) {
  copyFileSync(fixedFile(path), join(dir,frozen), constants.COPYFILE_EXCL);
  return verifySnapshot(dir,sha);
}

// Adapt the output location and metadata of a hash-checked temporary copy.
// The evaluator never creates a first-attempt file, even if interrupted.
function regressionCopy(source, info) {
  const replace = (begin, end, value) => {
    const start = source.indexOf(begin), stop = source.indexOf(end, start);
    assert(start >= 0 && stop > start, 'Evaluator layout changed');
    source = source.slice(0,start) + value + source.slice(stop);
  };
  replace('const base=', 'const hash=', "const dir=realpathSync.native(fileURLToPath(new URL('../',import.meta.url)));\n");
  replace("group:holdout?", 'fixture:digest(', '...' + JSON.stringify(info) + ',');
  replace('if(holdout && runner){', "writeFileSync(join(dir,'metadata.json')", '');
  if (info.cliSnapshot) {
    const launch = 'const child=spawn(cli,';
    assert.equal(source.split(launch).length,2,'Evaluator invocation changed');
    source = source.replace(launch, "assert.equal(digest(cli),meta.cli,'CLI snapshot changed');\n "+launch);
  }
  assert(!source.includes('attempt-') && !source.includes('target/autonomous/'));
  return source;
}

async function replay({argv, sources, info, expected, prompts}) {
  assert.equal(realpathSync.native(dirname(root)), dirname(root), 'Unexpected target alias');
  mkdirSync(root,{recursive:true});
  assert.equal(realpathSync.native(root),root,'Unexpected regression directory alias');
  const dir = mkdtempSync(join(root,'regression-'+info.set+'-'));
  const stage = join(dir,'.harness');
  mkdirSync(stage);
  const runId = basename(dir);
  argv[0] = snapshotCli(dir, argv[0], expected.cli);
  info.cliSnapshot = expected.cliSnapshot = frozen;
  const evaluator = regressionCopy(sources.get('evaluate.mjs').toString('utf8'), {...info,runId});
  sources.set('evaluate.mjs',evaluator);
  const copies = [];
  try {
    for (const [file, bytes] of sources) {
      const dest = join(stage,file);
      writeFileSync(dest,bytes,{flag:'wx'});
      copies.push(dest);
      assert.equal(digest(dest),hash(bytes),'Staging mismatch for ' + file);
    }
    const child = spawn(process.execPath, [join(stage,'evaluate.mjs'), ...argv], {
      windowsHide:true, stdio:['ignore','inherit','inherit'], env:{...process.env,NODE_OPTIONS:'',NODE_PATH:''},
    });
    const [status] = await once(child,'close');
    verifySnapshot(dir,expected.cli);
    assert.deepEqual(json(join(dir,'metadata.json')), {...expected,runId,evaluator:hash(evaluator)});
    records(dir);
    let completed = 0;
    for (const [i,id] of ids.entries()) {
      const row = json(join(dir,id+'.json'));
      assert(row.name === id && row.model === expected.model && row.prompt === prompts[i] &&
        row.mode === (expected.runner ? 'local' : 'mock') && row.manualApprovals === 0 &&
        typeof row.ok === 'boolean', 'Unexpected measurement: ' + id);
      if (row.ok) {
        assert(row.hidden && !row.timedOut && !row.denied && !row.interventions, 'Invalid success: ' + id);
        completed++;
      }
    }
    assert.equal(status, completed === ids.length ? 0 : 1, 'Unexpected evaluator exit');
    const report = {...info,runId,dir,attempted:ids.length,completed};
    writeFileSync(join(dir,'regression.json'), JSON.stringify(report,null,2), {flag:'wx'});
    console.log(JSON.stringify(report));
    process.exitCode = status;
  } finally {
    for (const path of copies) unlinkSync(path);
    rmdirSync(stage);
  }
}

// Read-only verification of the recorded CPU/CUDA runs. No fixture imports,
// model invocation, staging, or registration as a first attempt.
function auditReplay(set, path) {
  const dir = realpathSync.native(path);
  assert.equal(dirname(dir), root, 'Expected a replay directory');
  assert(!existsSync(join(dir,'invalidated.json')), 'Replay invalidated: check invalidated.json');
  const {entry, meta:original, prompts} = history(set);
  const meta = json(fixedFile(join(dir,'metadata.json')));
  const report = json(fixedFile(join(dir,'regression.json')));
  const runnerBuild = meta.runnerBuild;
  assert(['cpu','cuda'].includes(runnerBuild), 'Expected a real replay');
  const common = {group:'regression', releaseEligible:false, set, runnerBuild,
    sourceRun:entry.source, sourceEvidence:entry.evidence, originalEvaluator:evaluatorHash,
    modelHash, ...(meta.cliSnapshot ? {cliSnapshot:frozen} : {}), runId:basename(dir)};
  if (entry.snapshot) assert.equal(meta.cliSnapshot, frozen, 'Missing replay CLI snapshot');
  if (meta.cliSnapshot) verifySnapshot(dir, meta.cli);
  const evaluator = fixedFile(join(fixtures,'evaluate.mjs'));
  assert.equal(digest(evaluator),evaluatorHash,'Evaluator changed');
  const expected = hash(regressionCopy(readFileSync(evaluator,'utf8'), common));
  assert.match(meta.cli, /^[a-f0-9]{64}$/);
  assert.deepEqual(meta,{...common, model, cli:meta.cli, fixture:entry.fixture, node:original.node,
    evaluator:expected, timeoutSeconds:original.timeoutSeconds, config:original.config,
    runner:runnerBuild === 'cpu' ? cpuRunner : cudaRunner});
  records(dir);
  const rows = ids.map((id,i) => {
    const result = json(fixedFile(join(dir,id+'.json')));
    fixedFile(join(dir,id+'.jsonl'));
    assert(result.prompt === prompts[i] && result.manualApprovals === 0 &&
      typeof result.ok === 'boolean', 'Changed replay case: ' + id);
    return auditTurn(dir,id,model);
  });
  const completed = rows.filter(r => r.completed).length;
  assert.deepEqual(report,{...common, dir, attempted:ids.length, completed});
  return {...report, cli:meta.cli, rows};
}

if (import.meta.main ?? (process.argv[1] && realpathSync.native(process.argv[1]) === fileURLToPath(import.meta.url))) {
  if (process.argv.at(-1) === '--audit') {
    assert.equal(process.argv.length,5,'Usage: replay-coding.mjs (' + archiveNames + ') RESULT --audit');
    const report = auditReplay(process.argv[2],process.argv[3]);
    console.log(JSON.stringify(report,null,2));
  } else {
    const checked = await prepare(process.argv.slice(2));
    if (checked.mode.endsWith('check')) console.log(JSON.stringify(checked.expected,null,2));
    else await replay(checked);
  }
}
