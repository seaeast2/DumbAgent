// Exercise the real CLI, its approval gate and Node checks with controlled model replies.
// These are regression scenarios. Never register them as held-out model evaluations.
import assert from 'node:assert/strict';
import {spawn} from 'node:child_process';
import {createHash} from 'node:crypto';
import {once} from 'node:events';
import {mkdirSync, mkdtempSync, readFileSync, realpathSync, writeFileSync} from 'node:fs';
import {createServer} from 'node:http';
import {join, toNamespacedPath} from 'node:path';
import {createInterface} from 'node:readline';
import {fileURLToPath} from 'node:url';

const cli = realpathSync.native(process.argv[2]);
const root = mkdtempSync(fileURLToPath(new URL('../../target/repair-review-', import.meta.url)));
const model = 'repair-review-fixture';
const hash = path => createHash('sha256').update(readFileSync(path)).digest('hex');
const nodeDigest = hash(process.execPath);
const source = body => 'module.exports = value => ' + body + ';';
const command = file => ['--test','--test-reporter=tap',file];
const initial = command('unit.cjs'), full = command('all.cjs');
const fallbackOld = 'value * 8 + 1', fallbackNew = 'value * 12 + 1';
const fallbackSamples = [[4,49],[9,109],[-2,-23]];
const derivedCases = {
  'record-scale': {
    before:'(value.end - value.begin) / 10',
    after:'(value.end - value.begin) / 100',
    samples:[[{begin:15,end:440},4.25],[{begin:20,end:20},0],[{begin:100,end:50},-0.5]],
  },
  'rank-records': {
    before:'value.toSorted((x, y) => y.rank - x.rank)',
    after:'value.toSorted((x, y) => x.rank - y.rank)',
    description:/ascending numeric/,
    samples:[[[{rank:12},{rank:-1}],[{rank:-1},{rank:12}]],
      [[{rank:3,id:9},{rank:3,id:1}],[{rank:3,id:9},{rank:3,id:1}]],[[],[]]],
  },
  'guarded-predicate': {
    before:'value.length > 0 && value.every(row => row.active)',
    after:'value.length > 0 && value.some(row => row.active)',
    description:/empty list stays false/,
    samples:[[[{active:false},{active:true}],true],[[{active:false}],false],[[],false]],
  },
  'preserve-input': {
    task:'입력값은 변경하지 마. 함수를 고쳐 줘. ',
    before:'value.visible ? 0 : value.amount',
    after:'value.visible ? value.amount : 0',
    description:/Swap the two observed results/,
    samples:[[{visible:false,amount:19},0],[{visible:true,amount:32},32],[{visible:true,amount:0},0]],
  },
  unique: {
    before:'value - 6', after:'value + 6', samples:[[4,10],[9,15],[-2,4]],
  },
  scale: {
    before:'value * 8', after:'value * 12', samples:[[4,48],[9,108],[-2,-24]],
  },
  'mixed-script-case': {
    before:"value.startsWith('INFO:')", after:"value.toUpperCase().startsWith('INFO:')",
    samples:[['iNfo: 시스템 점검',true],['로그 INFO: 점검',false],['INFO:📁',true]],
  },
  'unicode-whitespace': {
    before:'value.trim()', after:'value.trimEnd()',
    samples:[['\u3000제목\u00a0','\u3000제목'],['내용\ufeff','내용'],['끝\u0085','끝\u0085']],
  },
  'escaped-delimiter': {
    before:"value.split('\\n')[1] ?? null",
    after:"value.includes('\\n') ? value.slice(value.indexOf('\\n') + 1) : null",
    samples:[['label\nfirst\nsecond ', 'first\nsecond '],['plain', null],['label\n', '']],
  },
  'guarded-remainder': {
    before:"value.includes('💡') ? value.split('💡')[1].trimStart() : null",
    after:"value.includes('💡') ? value.slice(value.indexOf('💡') + 2).trimStart() : null",
    samples:[['memo💡\ufeffleft💡right ','left💡right '],['other',null],['note💡',''],['tag💡\u0085','\u0085']],
    description:/nested separators.*fallback/,
  },
  'reverse-preference': {
    before:'value.team ?? value.local',
    after:'value.local ?? value.team',
    samples:[[{team:7,local:0},0],[{team:3,local:null},3],[{team:true,local:false},false],[{team:'all'},'all']],
    description:/second field priority.*0, false/,
  },
  'nullish-and-blank': {
    before:'value.title ?? value.alias',
    after:"value.title == null || value.title === '' ? value.alias : value.title",
    samples:[[{title:'',alias:'별명'},'별명'],[{title:null,alias:'other'},'other'],[{alias:'x'},'x'],[{title:' ',alias:'hidden'},' '],[{title:0,alias:5},0]],
    description:/missing, null or empty text.*0 and false/,
  },
  'bounded-list': {
    before:'value.length < 3 ? value : value.slice(0, 2)',
    after:'value.length < 3 ? value : value.slice(-2)',
    samples:[[[1,7,9,2],[9,2]],[[4],[4]],[[4,5],[4,5]],[[],[]]],
    description:/last items in order.*guard/,
  },
  'punctuation-run': {
    before:"value.replaceAll('..', '.')",
    after:"value.replace(/\\x2E{2,}/g, '.')",
    samples:[['a...b.c', 'a.b.c'],['..a..☁.....b', '.a.☁.b'],['plain', 'plain']],
  },
  'empty-or-missing': {
    before:"value.label === '' ? value.defaultLabel : value.label",
    after:"value.label == null || value.label === '' ? value.defaultLabel : value.label",
    samples:[
      [{label:null,defaultLabel:'one'}, 'one'],
      [{label:'',defaultLabel:'two'}, 'two'],
      [{label:false,defaultLabel:'three'}, false],
      [{defaultLabel:'four'}, 'four'],
    ],
  },
  'prefix-width': {
    before:'value.length > 3 ? value.slice(-3) : value',
    after:'value.length > 3 ? value.slice(0, 3) : value',
    samples:[['eclipse','ecl'],['ok','ok'],[' 水色 ', ' 水色']],
  },
  'rounding-choice': {
    before:'Math.round(value / 4)',
    after:'Math.floor(value / 4)',
    alternative:'Math.trunc(value / 4)',
    samples:[[27,6],[28,7],[23,5]],
    task:'음수가 들어와도 작은 정수 쪽으로 내림하는 변환을 원해. ',
  },
  'truncate-choice': {
    before:'Math.floor(value / 6)',
    after:'Math.trunc(value / 6)',
    alternative:'Math.round(value / 6)',
    selection:2,
    samples:[[-13,-2],[19,3],[-12,-2]],
    task:'양수와 음수 모두 0 쪽으로 소수점을 버려 줘. ',
  },
  'exclusive-endpoint': {
    before:'value >= 76', after:'value > 76',
    samples:[[76,false],[75.9,false],[76.1,true]],
  },
  'complementary-count': {
    before:'value.filter(item => item.packed).length',
    after:'value.filter(item => !item.packed).length',
    samples:[[[{packed:false},{packed:true},{}], 2],[[],0],[[{packed:true}],0]],
    description:/falsy or missing/,
  },
  'numeric-sort-copy': {
    before:'value.slice().sort((left, right) => right - left)',
    after:'value.slice().sort((left, right) => left - right)',
    samples:[[[7,-6,100],[-6,7,100]],[[6,6],[6,6]],[[],[]]],
    description:/ascending numeric order.*unchanged/,
  },
  'keep-zero': {
    before:'value.delay || 25',
    after:'value.delay ?? 25',
    samples:[[{delay:0},0],[{delay:null},25],[{},25],[{delay:5},5]],
    description:/null or missing.*Preserve 0/,
  },
  'any-record': {
    task:'한 지역이라도 대기 중이면 참이고 빈 목록이면 거짓이어야 해. ',
    before:'value.every(zone => zone.waiting)',
    after:'value.some(zone => zone.waiting)',
    samples:[[[{waiting:false},{waiting:true}],true],[[{waiting:false}],false],[[],false]],
    description:/At least one.*empty list returns false/,
  },
  'all-records': {
    before:'value.some(row => row.done)',
    after:'value.every(row => row.done)',
    samples:[[[{done:true},{done:false}],false],[[{done:true}],true],[[],true]],
    description:/All items.*empty list returns true/,
  },
  'tail-width': {
    task:'마지막 세 항목을 순서대로 유지해. ',
    before:'value.slice(0, 3)', after:'value.slice(-3)',
    samples:[[[7,1,8,2,9],[8,2,9]],[[3,4],[3,4]],[[],[]]],
    description:/last items in order/,
  },
  'replace-all-literals': {
    before:"value.replace('\\t', '|')",
    after:"value.replaceAll('\\t', '|')",
    samples:[['a\tb\tc','a|b|c'],['plain','plain'],['\tanother','|another']],
  },
};

async function check(kind, proposals, edits, formats, succeeds) {
  const base = join(root,kind), project = join(base,'project');
  mkdirSync(project,{recursive:true});
  const derived = derivedCases[kind];
  const lateFailure = kind === 'post-failure';
  const shouldWrite = succeeds || lateFailure;
  const old = source(derived?.before ?? fallbackOld);
  const revised = source(derived?.after ?? fallbackNew);
  const samples = derived?.samples ?? fallbackSamples;
  const tests = rows => "const test = require('node:test');\nconst assert = require('node:assert/strict');\nconst convert = require('./scale.cjs');\n" +
    rows.map(([input, expected], i) => 'test("input ' + i + '",()=>assert.deepEqual(convert(' +
      JSON.stringify(input) + '),' + JSON.stringify(expected) + '));\n').join('');
  const entries = {
    'README.md': 'Reproduce with node '+initial.join(' ')+'\nRun all regression tests with node '+full.join(' ')+'\n',
    'unit.cjs': tests(samples.slice(0,1)),
    'all.cjs': tests(lateFailure ? [...samples.slice(0,2),[-2,24]] : samples),
    'scale.cjs':old+'\n',
  };
  for (const [path, data] of Object.entries(entries)) writeFileSync(join(project,path),data,{flag:'wx'});
  const assertState = changed => {
    for(const [name,data] of Object.entries(entries))
      assert.equal(readFileSync(join(project,name),'utf8'), changed && name==='scale.cjs'?revised+'\n':data);
  };
  let modelError, repairs=0, written=false;
  const server = createServer(async (req,res)=>{
    const send = (data, status=200) => {
      res.writeHead(status,{'content-type':'application/json',connection:'close'});
      res.end(JSON.stringify(data));
    };
    try {
      if(req.url==='/health') return send({ready:true,status:'ok'});
      if(req.url==='/v1/models') return send({data:[{id:model,role:'text',context:32768,backend:'test',ready:true,resident:true}]});
      assert.equal(req.url,'/v1/chat/completions');
      let raw=''; req.setEncoding('utf8');
      for await(const part of req) {raw+=part; assert(raw.length<65536);}
      const body=JSON.parse(raw);
      const input=JSON.parse(body.messages.at(-1).content);
      let content;
      if(input.available) {
        assert(input.available.length);
        content=JSON.stringify({test:input.available[0].test});
      } else {
        assertState(false);
        if(derived) {
          const options = derived.alternative ? [revised, source(derived.alternative)].sort() : [revised];
          assert.deepEqual(input.options.map(option => option.proposed), options);
          if (derived.description) assert.match(input.options[0].description,derived.description);
          const system = body.messages[0].content;
          for (const option of input.options) {
            assert(system.includes(JSON.stringify({edit:option.edit})));
          }
          assert(system.includes('{"skip":true}'));
          if (options.length > 1) assert(!system.includes('{"new":'));
          if (kind === 'exclusive-endpoint') assert.match(input.options[0].description, /equal operands now give false/);
          if (kind === 'truncate-choice') assert.match(input.options[1].description, /trunc\(-1\.7\) = -1/);
          if(derived.task) assert(input.task.includes(derived.task.trim()));
        } else {
          assert.equal(input.current_expression,fallbackOld);
          if(repairs>0) assert(input.feedback);
          if(kind==='missing-fragment'){
            const system=body.messages[0].content;
            assert.equal(system.includes('"find"'),repairs===0);
            assert(system.includes('"expression"') && system.includes('"skip"'));
            if(repairs>0) assert.match(input.feedback,/find.*current_expression/);
          }
        }
        assert(repairs<proposals.length,'unexpected re-request');
        const action=proposals[repairs++];
        content=typeof action==='string'?action:JSON.stringify(action);
      }
      send({model,choices:[{message:{role:'assistant',content},finish_reason:'stop'}],
        usage:{prompt_tokens:360,completion_tokens:24}});
    } catch(err) {modelError=err;send({error:{code:'script_failed'}},400);}
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const child=spawn(cli,['chat','--workspace',project,'--edit','--json','--model',model,
    '--endpoint','http://127.0.0.1:'+server.address().port],
    {cwd:base,windowsHide:true,env:{...process.env,DUMBAGENT_HOME:join(base,'home'),NODE_OPTIONS:'',NODE_PATH:''}});
  const close=once(child,'close');
  const timeout=setTimeout(()=>child.kill(),120000);
  const events=[], approved=new Map();
  child.stderr.resume();
  try {
    child.stdin.write((derived?.task ?? '') +
      '변환식 오류를 재현하고 원인을 찾아 수정한 뒤 같은 검사와 기존 회귀 시험을 실행해 결과를 알려 줘.\n');
    for await(const line of createInterface({input:child.stdout,crlfDelay:Infinity})) {
      const e=JSON.parse(line); events.push(e);
      if(e.type==='approval_requested') {
        const {name,args}=e.call;
        assertState(written);
        if(name==='run_process'){
          assert.equal(e.risk,'process');
          assert.deepEqual(Object.keys(args).sort(),['args','program']);
          assert.equal(args.program,'node');
          assert.deepEqual(args.args,written && args.args.at(-1)==='all.cjs'?full:initial);
          assert(e.preview.includes(nodeDigest) && e.preview.includes(toNamespacedPath(project)));
        } else {
          assert.equal(name,'apply_patch');
          assert.equal(e.risk,'write');
          assert(shouldWrite && !written);
          assert.equal(repairs,proposals.length);
          assert.deepEqual(args,{path:'scale.cjs',old,new:revised});
        }
        approved.set(e.approval_id,e.call);
        child.stdin.write('y\n');
      }
      if(e.type==='tool_finished' && e.name==='apply_patch'){
        assert(e.result.success);
        written=true;
      }
      if(e.type==='question_asked' || e.type==='turn_ended') child.stdin.end('/exit\n');
    }
    assert.equal((await close)[0],0);
    if(modelError) throw modelError;
    const end=events.at(-1);
    assert.equal(end.type,'turn_ended');
    assert.equal(end.status,succeeds?'success':'failed',JSON.stringify(end).slice(-480));
    assert.equal(repairs,proposals.length);
    assert.equal(end.outcome.format_retries,formats);
    assert.equal(end.outcome.edit_retries,edits);
    assert.equal(written,shouldWrite);
    if(lateFailure){
      const checks=events.filter(e=>e.type==='tool_finished' && e.name==='run_process');
      assert.deepEqual(checks.map(e=>e.result.exit_code),[1,0,1]);
      assert.match(JSON.stringify(end),/수정 재시도 한도/);
    }
    assertState(written);
    const starts=events.filter(e=>e.type==='tool_started' && ['apply_patch','run_process'].includes(e.call.name));
    assert.equal(starts.length,shouldWrite?4:1);
    assert.equal(approved.size,starts.length);
    for(const start of starts){
      const decision=events.find(e=>e.type==='approval_resolved' && e.allow && e.seq<start.seq &&
        JSON.stringify(approved.get(e.approval_id))===JSON.stringify(start.call));
      assert(decision,'request without its own approval');
      approved.delete(decision.approval_id);
    }
    assert.equal(approved.size,0);
    console.log(JSON.stringify({kind,repairs,written,edits,formats,approved:starts.length}));
  } finally {
    clearTimeout(timeout);
    if(child.exitCode===null) child.kill();
    server.close();
  }
}
console.log(root);
for (const [kind, spec] of Object.entries(derivedCases)) {
  await check(kind,[{edit:spec.selection ?? 1}],0,0,true);
}
await check('recovery',['{',{expression:'('+fallbackOld+')'},{expression:'value * ('},{expression:fallbackNew}],2,1,true);
await check('missing-fragment',[{find:'wrong * 8',replace:'value * 12'},{expression:fallbackNew}],1,0,true);
await check('repeated',[{expression:fallbackOld},{expression:fallbackOld}],1,0,false);
await check('limit',[{expression:fallbackOld},{expression:'value * ('},{new:'module.exports = other => other;'}],2,0,false);
await check('format-limit',['{','{'],0,1,false);
await check('post-failure',[{expression:fallbackOld},{expression:'value * ('},{expression:fallbackNew}],2,0,false);
