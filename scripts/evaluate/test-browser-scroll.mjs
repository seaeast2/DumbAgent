// On an approved Windows test machine only. Explicit browser binary, one
// generated file, one fresh profile, no existing sessions or WebDriver.
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { mkdirSync, mkdtempSync, readFileSync, realpathSync, statSync, writeFileSync } from 'node:fs';
import { basename, isAbsolute, join } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const [binary, ...extra] = process.argv.slice(2);
assert(binary && isAbsolute(binary) && extra.length === 0,
  'Usage: node scripts/evaluate/test-browser-scroll.mjs <absolute path to chrome.exe or msedge.exe>');
const browser = realpathSync(binary);
assert(/^(chrome|msedge)\.exe$/i.test(basename(browser)) && statSync(browser).isFile(),
  'Select the approved local Chrome or Edge executable');
const root = realpathSync(fileURLToPath(new URL('../../', import.meta.url)));
const target = join(root, 'target');
mkdirSync(target, { recursive: true });
assert.equal(realpathSync(target), target, 'Use a local target directory in this checkout');
const dir = mkdtempSync(join(target, 'browser-scroll-'));
const profile = join(dir, 'profile');
mkdirSync(profile);
const fixture = join(dir, 'fixture.html');
const report = join(dir, 'result.json');
const nonce = randomUUID();
const sourceBytes = readFileSync(join(root, 'crates/runtime/src/desktop_actions/browser/scroll.js'));
const source = sourceBytes.toString('utf8').replace(/\r\n?/g, '\n');
assert(!/<\/script/i.test(source), 'Unexpected HTML delimiter in embedded code');
const hash = (text, encoding = 'hex') => createHash('sha256').update(text).digest(encoding);

// A local browser executes the actual embedded function body, including
// document.hasFocus(), layout, hit testing and the scrollTop assignment.
// No focus acquisition, prototype override, event simulation or policy bypass.
function exercise(scroll, run) {
  const panel = document.getElementById('panel');
  const result = { run, focus: document.hasFocus(), visibility: document.visibilityState,
    checks: [], offset: panel.scrollTop };
  const verify = (ok, name) => {
    if (!ok) throw new Error(name);
    result.checks.push(name);
  };
  const call = (state = null, next = null) =>
    scroll(document.documentElement, panel, document.URL, 'demo_item', state, next);
  const unchanged = (answer, previous) =>
    (answer === null || answer === false) && panel.scrollTop === previous;
  try {
    verify(unchanged(call(), 0), 'no-opt-in');
    panel.setAttribute('data-dumbagent-scroll', 'true');
    const initial = call();
    verify(initial && initial.top === 0 && initial.limit >= 80 && panel.scrollTop === 0, 'observe');
    verify(unchanged(call(initial, 41), 0), 'oversized');
    panel.classList.add('moved');
    const moved = call();
    verify(moved && moved.rect[0] !== initial.rect[0] && unchanged(call(initial, 40), 0), 'moved');
    panel.classList.remove('moved');

    const control = document.createElement('input');
    control.type = 'password';
    control.hidden = true;
    panel.append(control);
    verify(unchanged(call(initial, 40), 0), 'sensitive-control');
    control.remove();

    const duplicate = document.createElement('div');
    duplicate.dataset.dumbagent = 'demo_item';
    document.body.append(duplicate);
    verify(unchanged(call(initial, 40), 0), 'duplicate-marker');
    duplicate.remove();

    panel.removeAttribute('data-dumbagent-scroll');
    verify(unchanged(call(initial, 40), 0), 'revoked');
    panel.setAttribute('data-dumbagent-scroll', 'true');
    const approved = call();
    verify(approved && approved.top === 0 && panel.scrollTop === 0, 'fresh-preview');
    if (!document.hasFocus()) {
      verify(unchanged(call(approved, 40), 0), 'unfocused-rejected');
      throw new Error('headless-focus-unavailable');
    }
    verify(call(approved, 40) === true && panel.scrollTop === 40, 'one-step');
    verify(unchanged(call(approved, 20), 40), 'stale-offset');
    const after = call();
    verify(after && after.top === 40 && after.limit === approved.limit &&
      window.scrollX === 0 && window.scrollY === 0 && document.hasFocus(), 'reobserved');
  } catch (error) {
    result.failure = error.message;
  }
  result.offset = panel.scrollTop;
  document.getElementById('result').textContent = encodeURIComponent(JSON.stringify(result));
}

const style = '#panel{width:180px;height:100px;overflow-y:auto}#panel.moved{margin-left:12px}#content{height:245px}';
const script = [
  'function scrollStep(){', source, '}',
  'window.addEventListener("load", () => (' + exercise.toString().replace(/\r\n?/g, '\n') +
    ')(scrollStep,' + JSON.stringify(nonce) + '), { once:true });',
].join('\n');
const csp = [
  "default-src 'none'", "base-uri 'none'", "form-action 'none'", "connect-src 'none'",
  "style-src 'sha256-" + hash(style, 'base64') + "'",
  "script-src 'sha256-" + hash(script, 'base64') + "'",
].join('; ');
const html = [
  '<!doctype html><html><head><meta charset="utf-8">',
  '<meta http-equiv="Content-Security-Policy" content="' + csp + '">',
  '<style>' + style + '</style></head><body>',
  '<div id="panel" data-dumbagent="demo_item"><div id="content"></div></div>',
  '<output id="result" hidden>waiting</output>',
  '<script>' + script + '</script></body></html>',
].join('\n');
writeFileSync(fixture, html, { flag: 'wx' });

const child = spawnSync(browser, [
  '--headless', '--dump-dom', '--window-size=800,600',
  '--user-data-dir=' + profile, '--no-first-run', '--no-default-browser-check',
  '--disable-background-networking', '--disable-sync', pathToFileURL(fixture).href,
], { cwd: dir, windowsHide: true, shell: false, timeout: 60000, maxBuffer: 1024 * 1024,
  encoding: 'utf8', stdio: ['ignore', 'pipe', 'pipe'] });
const evidence = { run: nonce, browser: basename(browser), browserSha256: hash(readFileSync(browser)),
  sourceSha256: hash(sourceBytes), fixtureSha256: hash(html), exit: child.status };
try {
  assert(!child.error && child.status === 0, child.error?.code || 'browser-exit');
  const match = child.stdout.match(/<output id="result"[^>]*>([^<]*)<\/output>/);
  assert(match && match[1] !== 'waiting', 'fixture-did-not-finish');
  const data = JSON.parse(decodeURIComponent(match[1]));
  assert.equal(data.run, nonce, 'unexpected-run');
  evidence.observed = data;
  assert(!data.failure, data.failure);
  assert(data.focus && data.visibility === 'visible' && data.offset === 40, 'focus-or-offset-mismatch');
  assert.deepEqual(data.checks, [
    'no-opt-in', 'observe', 'oversized', 'moved', 'sensitive-control', 'duplicate-marker',
    'revoked', 'fresh-preview', 'one-step', 'stale-offset', 'reobserved',
  ]);
  evidence.passed = true;
} catch (error) {
  evidence.passed = false;
  evidence.failure = error.message.slice(0, 180);
  process.exitCode = 1;
}
writeFileSync(report, JSON.stringify(evidence, null, 2) + '\n', { flag: 'wx' });
console.log(JSON.stringify({ report, ...evidence }));
