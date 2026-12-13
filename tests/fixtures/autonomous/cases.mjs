// These specifications and hidden cases never enter the model workspace.
export const cases = [
  {id:'A01', symptom:'값 안에 등호가 있으면 뒷부분이 사라져. 고치고 확인해 줘.',
   bad:"s.split('=')[1]?.trim() ?? null", good:"s.includes('=') ? s.slice(s.indexOf('=') + 1).trim() : null",
   test:['a=b=c','b=c'], regression:['a=10','10'], hidden:[['a=',''],['x= a=b=c ','a=b=c'],['plain',null]]},
  {id:'A02',symptom:'앞에 공백이 있는 주석이 설정으로 읽혀.',
   bad:"s.startsWith('#') ? null : s.trim() || null",good:"s.trimStart().startsWith('#') ? null : s.trim() || null",
   test:['   # comment',null],regression:['name=one','name=one'],hidden:[['\t#hidden',null],['a=1#2','a=1#2'],['  ',null]]},
  {id:'A03',symptom:'유효한 마지막 포트가 거절돼. 경계만 바로잡아 줘.',
   bad:'Number.isInteger(s) && s >= 1 && s < 65535',good:'Number.isInteger(s) && s >= 1 && s <= 65535',
   test:[65535,true],regression:[1,true],hidden:[[0,false],[65536,false],[null,false],['42',false],[1.5,false]]},
  {id:'A04',symptom:'한국어 설정 파일을 다시 저장하면 첫 글자가 달라져.',
   bad:'s.slice(1)',good:"s.replace(/^\\uFEFF/, '')",test:['한글=값','한글=값'],regression:['\uFEFF설정','설정'],
   hidden:[['가\r\n끝','가\r\n끝'],['\uFEFF한글\r\n','한글\r\n'],['','']]},
  {id:'A05',symptom:'실패한 검사를 고치고 전체 테스트까지 확인해 줘.',
   bad:'s > 0 && s < 100',intermediate:'s >= 0 && s < 100',good:'s >= 0 && s <= 100',
   test:[0,true],regression:[100,true],hidden:[[-1,false],[101,false],[50,true]]},
  {id:'A06',symptom:'동일한 설정 두 개 중 실제 앱이 읽는 쪽만 수정해 줘.',
   bad:"s === 'mode' ? 'demo' : null",good:"s === 'mode' ? 'live' : null",
   test:['mode','live'],regression:['other',null],hidden:[['',null],['MODE',null]]}
];
