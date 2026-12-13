// The original evaluator owns approvals, scoring, and the exclusive first
// attempt. Supply a fixed corpus to its unchanged relative import.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { createHash } from 'node:crypto';
import { once } from 'node:events';
import { createInterface } from 'node:readline';
import {
  constants, copyFileSync, createReadStream, existsSync, lstatSync, mkdirSync, mkdtempSync, readFileSync,
  readdirSync, realpathSync, rmdirSync, unlinkSync, writeFileSync,
} from 'node:fs';
import { basename, dirname, join, resolve } from 'node:path';
import {
  attemptFile, auditSnapshot, digest, evaluatorHash, fixtures, prerequisites, runs,
  secondFixture, editions, fixtureName,
} from './audit-coding.mjs';
import { snapshotCli, verifySnapshot } from './replay-coding.mjs';

const json = file => JSON.parse(readFileSync(file, 'utf8').replace(/^\uFEFF/, ''));
const args = process.argv.slice(2);
const baseline = args[0] === '--baseline';
const {edition, fixture} = editions.get(args[0]) ?? {edition:2, fixture:secondFixture};
if (baseline || edition > 2) args.shift();
const corpus = fixtureName(edition);
const mode = baseline ? '--baseline' : args.pop();
const mock = mode === '--self-test';

function checkedSource(source, expected) {
  const file = join(fixtures, source);
  assert(lstatSync(file).isFile() && realpathSync.native(file) === file, 'Expected fixed fixture path');
  assert.equal(digest(file), expected, 'Changed ' + source);
  return file;
}

async function preflight() {
  if (baseline) {
    // Test-AutonomousCoding.ps1 supplies the original argument vector plus
    // the hash captured before handing the shared Cargo path to Node.
    const [path, cliHash, which, timeout, ...rest] = args;
    assert([4,7,8].includes(args.length) && (args.length !== 8 || rest[3] === '--review') &&
      /^(All|Unseen|A0[1-6])$/.test(which) && /^\d+$/.test(timeout) &&
      +timeout >= 30 && +timeout <= 3600, 'Use Test-AutonomousCoding.ps1 for baseline runs');
    assert.match(cliHash, /^[a-f0-9]{64}$/);
    return {cliHash, argv:[realpathSync.native(path),which,timeout,...rest]};
  }
  assert(mock ? args.length === 1 : args.length === 6 && ['--check', '--run'].includes(mode),
    'Usage: node scripts/evaluate/run-holdout2.mjs [' + [...editions.keys()].join('|') + '] CLI --self-test\n' +
    '       node scripts/evaluate/run-holdout2.mjs [' + [...editions.keys()].join('|') + '] PUBLIC SYMBOLS CLI RUNNER CONFIG MODEL (--check | --run)');
  assert.match(fixture, /^[a-f0-9]{64}$/, 'Missing pinned fixture SHA-256');
  if (mock) {
    assert(lstatSync(args[0]).isFile(), 'Expected CLI file');
    return {cliHash:digest(args[0]), argv:[realpathSync.native(args[0]), 'Unseen', '600']};
  }
  const [dev, symbols, cliPath, runnerPath, configPath, model] = args;
  const {data, proof} = prerequisites(dev, symbols);
  if (edition >= 4) auditSnapshot(dev,data.cli,true);
  assert.equal(model, data.model, 'Changed model');
  const attempt = attemptFile(model, fixture);
  assert(!existsSync(attempt), 'First attempt already recorded. Do not retry this model and corpus.');
  const [cli, runner, config] = [cliPath, runnerPath, configPath].map(path => realpathSync.native(path));
  for (const [key, file] of Object.entries({cli, runner, config, node:process.execPath})) {
    assert.equal(digest(file), data[key], 'Changed ' + key);
  }
  const text = json(config).text;
  assert(text?.id === model && text.sha256?.toLowerCase() === proof.modelHash, 'Changed model weights in config');
  const weights = createHash('sha256');
  for await (const chunk of createReadStream(resolve(dirname(config), text.path))) weights.update(chunk);
  assert.equal(weights.digest('hex'), proof.modelHash, 'Changed model weights on disk');
  const timeout = data.timeoutSeconds;
  assert(Number.isInteger(timeout) && timeout >= 30 && timeout <= 3600, 'Invalid public timeout');
  checkedSource(corpus, fixture);
  return {data, proof, attempt, cliHash:data.cli, argv:[cli, 'Unseen', String(timeout), runner, config, model]};
}

// The fixed evaluator announces a fresh run directory only after hashing the
// CLI and registering the attempt. Preserve that hash and its exact bytes in
// sidecars, without rewriting a single evaluator file, lock or result.
function archiveCli(stage, dir, cliHash) {
  try {
    const source = verifySnapshot(stage,cliHash);
    assert.equal(json(join(dir,'metadata.json')).cli,cliHash,'Evaluator used a different CLI');
    const target = snapshotCli(dir,source,cliHash);
    writeFileSync(join(dir,'cli-snapshot.json'),
      JSON.stringify({cli:cliHash,cliSnapshot:basename(target)}), {flag:'wx'});
  } catch (error) {
    writeFileSync(join(dir,'invalidated.json'),
      JSON.stringify({reason:'cli-snapshot-verification-failed',cli:cliHash}), {flag:'wx'});
    throw error;
  }
}

async function run({data, proof, attempt, cliHash, argv}) {
  // The evaluator resolves ../../../target/autonomous/ from its own directory.
  // Keep this staging folder at the same depth as tests/fixtures/autonomous.
  mkdirSync(runs, {recursive:true});
  assert.equal(realpathSync.native(runs), runs, 'Unexpected results directory alias');
  const stage = mkdtempSync(join(runs, baseline ? '.baseline-' : '.holdout' + edition + '-'));
  const copies = [];
  try {
    assert.equal(resolve(stage, '../../../target/autonomous'), runs, 'Wrong attempt root');
    const sources = [
      ['evaluate.mjs', 'evaluate.mjs', evaluatorHash],
      ['cases.mjs', 'cases.mjs', data?.fixture ?? digest(join(fixtures, 'cases.mjs'))],
    ];
    if (argv[1] === 'Unseen') sources.push(baseline
      ? ['unseen.mjs','unseen.mjs',digest(join(fixtures,'unseen.mjs'))]
      : [corpus,'unseen.mjs',fixture]);
    for (const [source, name, expected] of sources) {
      const file = checkedSource(source, expected);
      const copy = join(stage, name);
      copyFileSync(file, copy, constants.COPYFILE_EXCL);
      copies.push(copy);
      assert.equal(digest(copy), expected, 'Staging mismatch for ' + source);
    }
    const before = new Set(readdirSync(runs));
    // Register the private copy for cleanup even if a concurrent rebuild
    // changed the shared path between preflight and the copy.
    const localCli = join(stage,'verified-cli.exe');
    const sourceCli = argv[0];
    assert(lstatSync(sourceCli).isFile() && realpathSync.native(sourceCli) === sourceCli, 'Unexpected CLI alias');
    copyFileSync(sourceCli,localCli,constants.COPYFILE_EXCL);
    copies.push(localCli);
    argv[0] = verifySnapshot(stage,cliHash);
    const child = spawn(process.execPath, [join(stage,'evaluate.mjs'), ...argv], {
      windowsHide:true, stdio:[baseline ? 'inherit':'ignore','pipe','inherit'], env:{...process.env, NODE_OPTIONS:'', NODE_PATH:''},
    });
    const closed = once(child,'close');
    let launched;
    for await (const line of createInterface({input:child.stdout, crlfDelay:Infinity})) {
      launched ??= line;
      console.log(line);
    }
    const [status] = await closed;
    assert(launched && /^run-[A-Za-z0-9]{6}$/.test(basename(launched)) &&
      !before.has(basename(launched)) && dirname(launched) === runs &&
      realpathSync.native(launched) === launched, 'Expected a new evaluator directory');
    archiveCli(stage, launched, cliHash);
    if (!baseline && !mock) {
      // Also retain prerequisites when one or more questions failed. Never
      // clear, rewrite or invent the evaluator's attempt record.
      assert(launched, 'Evaluator did not register a new attempt');
      const record = json(attempt);
      const expected = {...data, group:'unseen', fixture};
      assert.equal(record.dir, launched, 'Another invocation owns the first attempt');
      assert.equal(dirname(realpathSync.native(record.dir)), runs, 'Unexpected attempt location');
      assert.deepEqual(record.meta, expected, 'First attempt did not use the checked build');
      assert.deepEqual(json(join(record.dir,'metadata.json')), expected, 'Attempt metadata differs');
      writeFileSync(join(record.dir,'prerequisites.json'), JSON.stringify(proof), {flag:'wx'});
    }
    process.exitCode = status ?? 1;
  } finally {
    for (const file of copies) unlinkSync(file);
    rmdirSync(stage);
  }
}

const checked = await preflight();
if (mode === '--check') {
  // Hash bytes only. No import of a fixture, staging, model call or attempt registration.
  console.log(JSON.stringify({eligible:true, fixture, model:checked.data.model, cli:checked.data.cli, ...checked.proof}, null, 2));
} else {
  await run(checked);
}
