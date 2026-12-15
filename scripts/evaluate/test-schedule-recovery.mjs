// Offline developer check. Every CLI invocation gets a fresh process; only
// the synthetic schedule ledger under target/ receives a failure trigger.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, readdirSync } from 'node:fs';
import { basename, join, resolve } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

const paths = process.argv.slice(2).map(path => resolve(path));
assert(paths.length === 1 || paths.length === 2, 'usage: node test-schedule-recovery.mjs NEW_CLI [PREVIOUS_CLI]');
const [cli, previous = cli] = paths;
const digest = path => createHash('sha256').update(readFileSync(path)).digest('hex');
const hashes = () => paths.map(digest);
const original = hashes();
const base = fileURLToPath(new URL('../../target/schedule-tests/', import.meta.url));
mkdirSync(base, { recursive: true });
const dir = mkdtempSync(join(base, 'recovery-'));
const project = join(dir, '프로젝트');
const home = join(dir, 'home');
mkdirSync(project);

function invoke(exe, args, failure = false, store = home) {
    const result = spawnSync(exe, ['--json', '--workspace', project, ...args], {
        cwd: project, encoding: 'utf8', windowsHide: true, timeout: 60000,
        env: { ...process.env, DUMBAGENT_HOME: store },
    });
    if (result.error) throw result.error;
    assert.equal(result.status, failure ? 1 : 0, result.stderr);
    if (failure) {
        assert.match(result.stderr + result.stdout, /fixture abort/);
        return;
    }
    return result.stdout.trim().split(/\r?\n/).filter(Boolean).map(line => JSON.parse(line));
}

const [job] = invoke(previous, ['schedule', 'add', '--at', new Date().toISOString(),
    '--every-secs', '86400', '--max-runs', '2', '/tool list_files {}']);
assert.equal(job.state, 'ready');
const ledger = join(home, 'schedule', 'ledger.sqlite3');
const db = new DatabaseSync(ledger);
const once = ['schedule', 'worker', '--once'];
let session, occurrence, hadRecoveryTable;
try {
    const count = table => db.prepare('SELECT count(*) n FROM ' + table).get().n;
    assert.equal(count('jobs'), 1);
    assert.equal(count('log'), 1);
    hadRecoveryTable = !!db.prepare("SELECT 1 FROM sqlite_master WHERE type='table' AND name='pending_turns'").get();
    db.exec(`CREATE TRIGGER fail_finish BEFORE INSERT ON log
             WHEN json_extract(NEW.body,'$.state')='completed'
             BEGIN SELECT RAISE(ABORT,'fixture abort'); END;`);
    for (let attempt = 0; attempt < 2; attempt++) {
        invoke(cli, once, true);
        assert.equal(count('claims'), 1);
        assert.equal(count('log'), 2);
        assert.equal(count('pending_turns'), 1);
        const link = db.prepare('SELECT * FROM pending_turns').get();
        session ??= link.session;
        occurrence ??= link.occurrence;
        assert.equal(link.session, session);
        assert.equal(link.occurrence, occurrence);
        const [pending] = invoke(cli, ['schedule', 'list']);
        assert.equal(pending.state, 'running');
        assert.equal(pending.occurrence, link.occurrence);
        assert.equal(pending.runs, 1);
    }
    db.exec('DROP TRIGGER fail_finish');
} finally { db.close(); }

// Snapshot only after the failed workers and the fixture writer have exited.
// The first successful recovery must not modify the original or the backup.
const backup = join(dir, '백업');
const restored = join(dir, '복원');
const databaseHashes = root => ['schedule/ledger.sqlite3', 'sessions.sqlite3']
    .map(file => digest(join(root, file)));
const sourceHashes = databaseHashes(home);
invoke(cli, ['data', 'backup', '--home', home, '--to', backup]);
const backupHashes = databaseHashes(join(backup, 'data'));
invoke(cli, ['data', 'restore', '--from', backup, '--to', restored]);

function verifyRecovery(store) {
    const run = args => invoke(cli, args, false, store);
    const [before] = run(['schedule', 'list']);
    assert.equal(before.state, 'running');
    assert.equal(before.occurrence, occurrence);
    const history = run(['history', session]);
    assert.equal(history.filter(e => e.type === 'tool_started').length, 1);
    assert.equal(history.at(-1).status, 'success');
    const recovered = run(once);
    assert.equal(recovered.length, 1);
    assert.equal(recovered[0].state, 'completed');
    assert.equal(recovered[0].session_id, session);
    assert.deepEqual(run(once), []);
    const [next] = run(['schedule', 'list']);
    assert.equal(next.state, 'ready');
    assert.equal(next.runs, 1);
    assert.equal(Date.parse(next.due) - Date.parse(job.due), 86400000);
    const logs = run(['schedule', 'logs', job.id]);
    assert.deepEqual(logs.map(row => row.state), ['ready', 'running', 'completed']);
    assert.equal(logs[1].occurrence, occurrence);
    assert.equal(logs[2].occurrence, occurrence);
    const schedule = new DatabaseSync(join(store, 'schedule', 'ledger.sqlite3'), { readOnly: true });
    try {
        assert.equal(schedule.prepare('SELECT count(*) n FROM pending_turns').get().n, 0);
        assert.deepEqual(schedule.prepare('SELECT id FROM claims').all().map(row => row.id), [occurrence]);
    } finally { schedule.close(); }
    const sessions = new DatabaseSync(join(store, 'sessions.sqlite3'), { readOnly: true });
    try {
        assert.equal(sessions.prepare('SELECT count(*) n FROM sessions').get().n, 1);
    } finally { sessions.close(); }
    assert.deepEqual(run(['history', session]), history);
    return {toolStarts: 1, sessions: 1, claims: 1, recovered: recovered[0].state,
        next: next.state, runs: next.runs, pendingLinks: 0, historyUnchanged: true};
}

const copy = verifyRecovery(restored);
assert.deepEqual(databaseHashes(home), sourceHashes);
const source = verifyRecovery(home);
assert.deepEqual(source, copy);
assert.deepEqual(databaseHashes(join(backup, 'data')), backupHashes);
assert.deepEqual(readdirSync(project), []);
assert.deepEqual(hashes(), original);
console.log(JSON.stringify({ directory: basename(dir), cli: original[0], previous: original[1],
    hadRecoveryTable, abortedCommits: 2, ...source, restored: copy,
    sourceUnchangedBeforeRecovery: true, backupUnchanged: true }, null, 2));
