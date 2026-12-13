// Developer PC only. Verify the synthetic databases left by test-draft-upgrade.ps1
// independently of CLI status strings. Never open the user's live data directory.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import { lstatSync, readFileSync } from 'node:fs';
import { join } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

const [log] = process.argv.slice(2);
assert(log && process.argv.length === 3, 'Expected the JSON report from test-draft-upgrade.ps1');
const report = JSON.parse(readFileSync(log, 'utf8').replace(/^\uFEFF/, ''));
assert.match(report.test_id, /^[a-f0-9]{32}$/);
assert.equal(report.provider, 'local-mock');
assert.equal(report.first_applied, 1);
assert.equal(report.reconciled, 3);
assert.equal(report.checked_histories, 10);
assert.equal(report.original_ledger_unchanged, true);
const root = fileURLToPath(new URL('../target/package/draft-upgrade/', import.meta.url));
const dir = join(root, report.test_id);
const sha = bytes => createHash('sha256').update(bytes).digest('hex');
assert(lstatSync(dir).isDirectory());
for (const [exe, expected] of [['previous.exe', report.legacy_sha256], ['current.exe', report.current_sha256]]) {
  const path = join(dir, exe);
  assert(lstatSync(path).isFile());
  assert.equal(sha(readFileSync(path)), expected.toLowerCase());
}
let request, canonical;
for (const [index, folder] of ['이전 데이터', '이전 후', '다시 복원'].entries()) {
  const data = join(dir, folder);
  const dbFile = join(data, 'drafts.sqlite3');
  assert(lstatSync(data).isDirectory() && lstatSync(dbFile).isFile());
  const db = new DatabaseSync(dbFile, {readOnly: true});
  try {
    const single = sql => {
      const rows = db.prepare(sql).all();
      assert.equal(rows.length, 1, 'Expected exactly one row');
      return rows[0];
    };
    assert.equal(single('PRAGMA integrity_check').integrity_check, 'ok');
    const intent = single('SELECT request,state FROM delivery');
    const receipt = single('SELECT request FROM mock_receipts');
    assert.equal(intent.state, 'sent');
    assert.equal(intent.request, receipt.request);
    const row = single('SELECT project,body FROM drafts');
    const stored = JSON.parse(row.body);
    assert.equal(stored.status, 'confirmed');
    assert.equal(stored.id, 'local-upgrade');
    assert.deepEqual(stored.files, {});
    const {body, kind, subject, to} = stored.draft;
    assert.equal(kind, 'email');
    assert.deepEqual(to, ['test@example.org']);
    assert.equal(subject, 'fixture');
    assert.match(body, /^LOCAL_MOCK_BODY_[a-f0-9]{32}$/);
    const sorted = sha(JSON.stringify({
      draft: {body, kind, subject, to}, files: {}, project: row.project,
      provider: 'local-mock', status: 'confirmed',
    }));
    if (!index) {
      request = intent.request;
      canonical = sorted;
      const oldOrder = sha(JSON.stringify({
        provider: 'local-mock', project: row.project, status: 'confirmed',
        draft: stored.draft, files: stored.files,
      }));
      assert(request === oldOrder || request === canonical, 'Unexpected legacy request identity');
    } else {
      assert.equal(intent.request, request);
      assert.equal(sorted, canonical);
      assert.equal(typeof stored.revision, 'string');
      const aliases = db.prepare('SELECT canonical,legacy FROM mock_aliases').all();
      assert.equal(aliases.length, request === canonical ? 0 : 1);
      if (aliases.length) {
        assert.equal(aliases[0].canonical, canonical);
        assert.equal(aliases[0].legacy, request);
      }
    }
  } finally {
    db.close();
  }
}
console.log(JSON.stringify({databases:3, intentsPerDatabase:1, receiptsPerDatabase:1,
  legacyKeyPreserved:true, aliasRequired:request !== canonical}));
