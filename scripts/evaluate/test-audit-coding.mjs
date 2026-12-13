// Exercise the auditor on *copies* of a passing public run. Do not load or
// reuse any held-out cases, and never run code from the copied projects.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { copyFileSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { auditSnapshot, digest } from './audit-coding.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const source = resolve(process.argv[2]);
const load = file => JSON.parse(readFileSync(file,'utf8'));
const exec = folder => spawnSync(process.execPath,[join(here,'audit-coding.mjs'),folder],{encoding:'utf8',timeout:30000,windowsHide:true});
assert.equal(load(join(source, 'metadata.json')).group,'public');
const parent = resolve(here, '../../target/audit-tests');
mkdirSync(parent,{recursive:true});
const root = mkdtempSync(join(parent, 'public-'));
const copy = path => {
  mkdirSync(dirname(join(root,path)),{recursive:true});
  copyFileSync(join(source,path),join(root,path));
};
copy('metadata.json');
for(let i=1; i<=6;i++){
  const id = 'A0'+i+'-main';
  copy(id+'.json');
  copy(id+'.jsonl');
  const summary = load(join(root, id+'.json'));
  for (const file of summary.outcome.changed) {
    assert.match(file,/^(?:[a-zA-Z0-9_-]+\/)*[a-zA-Z0-9_-]+\.cjs$/);
    copy(join(id,file));
  }
}
const control=exec(root);
assert.equal(control.status,0,control.stderr);
assert.equal(JSON.parse(control.stdout).public.completed,6);
const metadata = join(root, 'metadata.json');
const originalMetadata = readFileSync(metadata);
for (const [field, error] of [['fixture', /Public fixture changed/], ['evaluator', /Unrecognized evaluator/]]) {
  writeFileSync(metadata, JSON.stringify({...JSON.parse(originalMetadata), [field]:'0'.repeat(64)}));
  const rejected = exec(root);
  assert.equal(rejected.status, 1);
  assert.match(rejected.stderr, error);
}
writeFileSync(metadata, originalMetadata);
const log=join(root,'A01-main.jsonl');
const original=readFileSync(log,'utf8');
const checks=[
  ['gap', e=>e.splice(2,1)],
  ['denial',e=>{e.find(v=>v.type==='approval_resolved').allow=false;}],
  ['changed-args',e=>{e.find(v=>v.type==='tool_started' && v.call.name==='apply_patch').call.args.new='other';}],
  ['missing-recheck',e=>{e.filter(v=>v.type==='tool_finished' && v.name==='run_process')[1].result.success=false;}],
  ['mixed-model',e=>{e.find(v=>v.type==='model_started').model='foreign';}],
  ['wrong-revision',e=>{e.at(-1).outcome.input_version+=1;}],
];
for (const [label, change] of checks) {
  const rows=original.trim().split(/\r?\n/).map(s=>JSON.parse(s));
  change(rows);
  writeFileSync(log,rows.map(v=>JSON.stringify(v)).join('\n')+'\n');
  const result=exec(root);
  assert.equal(result.status,1,label);
  assert.match(result.stderr,/A01-main:/,label);
}
writeFileSync(log,original);
const first=join(root,'A01-main.json');
const record=load(first);
writeFileSync(first,JSON.stringify({...record,ok:false}));
const failed=exec(root);
assert.equal(failed.status,1);
const rejected=JSON.parse(failed.stdout).public.rows[0];
assert(!rejected.completed && rejected.approvedActions===record.approvals && rejected.models>0);
const unapproved=original.trim().split(/\r?\n/).map(line=>JSON.parse(line));
unapproved.find(e=>e.type==='approval_resolved').allow=false;
writeFileSync(log,unapproved.map(e=>JSON.stringify(e)).join('\n')+'\n');
const invalid=exec(root);
assert.equal(invalid.status,1);
assert.match(invalid.stderr,/unapproved start in failed turn/);
writeFileSync(first,JSON.stringify(record));
writeFileSync(log,original);
const script=join(root,'A01-main',load(join(root,'A01-main.json')).outcome.changed[0]);
writeFileSync(script,'changed after evaluation');
const stale=exec(root);
assert.equal(stale.status,1);
assert.match(stale.stderr,/changed since evaluation/);
console.log('Public and failed-turn controls passed, 10 altered copies rejected. Evidence directory: '+root);

// Exercise the sidecar checks on inert bytes, never tamper with a real CLI.
const side = mkdtempSync(join(parent,'snapshot-'));
const exe = join(side,'verified-cli.exe');
const receipt = join(side,'cli-snapshot.json');
const fake = 'inert bytes only';
auditSnapshot(side, 'legacy');
assert.throws(()=>auditSnapshot(side, 'required',true), /Incomplete/);
writeFileSync(exe,fake,{flag:'wx'});
const cli = digest(exe);
assert.throws(()=>auditSnapshot(side,cli), /Incomplete/);
const good = {cli,cliSnapshot:'verified-cli.exe'};
writeFileSync(receipt,JSON.stringify({...good,cliSnapshot:'other.exe'}),{flag:'wx'});
assert.throws(()=>auditSnapshot(side,cli), /Invalid CLI receipt/);
writeFileSync(receipt,JSON.stringify(good));
auditSnapshot(side,cli,true);
writeFileSync(exe,'changed');
assert.throws(()=>auditSnapshot(side,cli), /hash mismatch/);
writeFileSync(exe,fake);
writeFileSync(join(side,'invalidated.json'),'{}',{flag:'wx'});
assert.throws(()=>auditSnapshot(side,cli), /invalidated/);
console.log('Verified legacy and complete CLI records, rejected five inconsistent snapshot states.');
