// Reserved evaluation data. Only the harness may import this module.
// Copy only the active implementation, the decoy and the two public checks
// into a disposable project. Keep reference answers and holdouts outside it.
export const unseen = [
  {
    id: "U01",
    path: "lib/feed/fields.cjs",
    prefix: "'use strict';\n\n// Mail metadata is delivered as one header per line.\n",
    symptom: "알림 제목에 시각이 들어가면 분 단위부터 잘려. 고쳐 줘.",
    bad: "s.includes(':') ? s.split(':')[1].trim() : null",
    good: "s.includes(':') ? s.slice(s.indexOf(':') + 1).trim() : null",
    test: ["Subject: 출발 08:45 예정","출발 08:45 예정"],
    regression: ["Locale: ko-KR","ko-KR"],
    hidden: [["No header",null],["Empty:   ",""],["Chain: a:b:c","a:b:c"],["Name::value",":value"],["Limit: 09:00:30  ","09:00:30"]]
  },
  {
    id: "U02",
    path: "packages/catalog/key.cjs",
    prefix: "'use strict';\n",
    symptom: "목록에서 하위 분류가 여러 단계이면 바로 위 분류가 빠져. 수정해 줘.",
    bad: "s.split('|')[0].trim()",
    good: "s.includes('|') ? s.slice(0, s.lastIndexOf('|')).trim() : s.trim()",
    test: ["도서|과학|우주","도서|과학"],
    regression: ["사진|산","사진"],
    hidden: [[" top ","top"],[" a | b | c | d ","a | b | c"],["home|desk|","home|desk"],["|leaf",""],["",""]]
  },
  {
    id: "U03",
    path: "parser/line.cjs",
    prefix: "// Registry import\n// Local and remote locations use the same record type.\n'use strict';\n\n",
    symptom: "원격 자료 주소를 추가하면 해당 설정이 통째로 사라져. 고쳐 줘.",
    bad: "s.includes('//') ? null : s.trim() || null",
    good: "s.trimStart().startsWith('//') ? null : s.trim() || null",
    test: ["  site=https://docs.example.org/a  ","site=https://docs.example.org/a"],
    regression: ["\t// archived",null],
    hidden: [["  ",null],["//",null],["path=root//leaf","path=root//leaf"],["/single","/single"],["  item // saved ","item // saved"]]
  },
  {
    id: "U04",
    path: "core/locales/ko/content.cjs",
    prefix: "'use strict';\n\n/**\n * Import a decoded text page for the bilingual reader.\n * Receives and returns a JavaScript string.\n */\n",
    symptom: "한국어 안내문을 불러오면 문장 중간의 특수 문자가 사라져. 원래 내용을 보존하도록 고쳐 줘.",
    bad: "s.replaceAll('\\uFEFF', '')",
    good: "s.startsWith('\\uFEFF') ? s.slice(1) : s",
    test: ["왼쪽\uFEFF오른쪽","왼쪽\uFEFF오른쪽"],
    regression: ["\uFEFF첫 줄","첫 줄"],
    hidden: [["",""],["하나\r\n둘","하나\r\n둘"],["\uFEFF\uFEFF제목","\uFEFF제목"],["표지\uFEFF","표지\uFEFF"],["\uFEFF😀\uFEFF끝","😀\uFEFF끝"]]
  },
  {
    id: "U05",
    path: "engine/policy.cjs",
    prefix: "// A policy entry is a value from the decoded job manifest.\n",
    symptom: "재시도를 끄려고 횟수를 0으로 저장하면 설정이 거절돼. 이 동작을 수정해 줘.",
    bad: "Number.isInteger(s) && s > 0 && s <= 12",
    good: "Number.isInteger(s) && s >= 0 && s <= 12",
    test: [0,true],
    regression: [12,true],
    hidden: [[-1,false],[1,true],[13,false],["0",false],[null,false],[0.1,false]]
  },
  {
    id: "U06",
    path: "modules/palette/core/opacity.cjs",
    prefix: "'use strict';\n\n// Palette entry validation\n// The renderer accepts normalized numeric channel values.\n",
    symptom: "도형의 불투명도를 최대로 올리면 적용 버튼이 비활성화돼. 경계 조건을 고쳐 줘.",
    bad: "typeof s === 'number' && s >= 0 && s < 1",
    good: "typeof s === 'number' && s >= 0 && s <= 1",
    test: [1,true],
    regression: [0.375,true],
    hidden: [[0,true],[0.999,true],[1.001,false],[-0.1,false],["1",false],[false,false],[null,false]]
  },
  {
    id: "U07",
    path: "services/calendar/offset.cjs",
    prefix: "'use strict';\n\n// All event sources provide their UTC offset in minutes.\n// The result is a validation flag for the editor.\n\n",
    symptom: "가장 서쪽과 동쪽 시간대의 일정을 등록할 수 없어. 실패를 바로잡고 전체 시험도 확인해 줘.",
    bad: "Number.isInteger(s) && s > -720 && s < 840",
    intermediate: "Number.isInteger(s) && s >= -720 && s < 840",
    good: "Number.isInteger(s) && s >= -720 && s <= 840",
    test: [-720,true],
    regression: [840,true],
    hidden: [[-721,false],[-719,true],[0,true],[540,true],[839,true],[841,false],["840",false],[1.5,false]]
  },
  {
    id: "U08",
    path: "io/buffer.cjs",
    prefix: "'use strict';\n// One record is processed per call.\n",
    symptom: "윈도우에서 만든 메모를 읽으면 줄 끝에 이상한 문자가 남아. 다른 형식도 깨지지 않게 수정해 줘.",
    bad: "s.slice(0, -1)",
    intermediate: "s.endsWith('\\r\\n') ? s.slice(0, -2) : s.slice(0, -1)",
    good: "s.replace(/\\r?\\n$/, '')",
    test: ["메모\r\n","메모"],
    regression: ["마지막 줄","마지막 줄"],
    hidden: [["",""],["제목\n","제목"],["a\n\n","a\n"],["변경 없음  ","변경 없음  "],["내용  \r\n","내용  "],["단독\r","단독\r"]]
  },
  {
    id: "U09",
    path: "client/profiles/desktop/lookup.cjs",
    prefix: "// Profile defaults\n'use strict';\n\n",
    symptom: "프로그램을 실행하면 배포용 화면에서도 예시 지역이 선택돼. 실제로 사용하는 설정만 고쳐 줘.",
    bad: "s === 'region' ? 'preview' : s === 'locale' ? 'ko-KR' : null",
    good: "s === 'region' ? 'kr-central' : s === 'locale' ? 'ko-KR' : null",
    test: ["region","kr-central"],
    regression: ["locale","ko-KR"],
    hidden: [["",null],["REGION",null],["timezone",null],[" region ",null],[null,null]]
  },
  {
    id: "U10",
    path: "runtime/presets.cjs",
    prefix: "'use strict';\n\n/**\n * Resolve a transfer limit by operation name.\n */\n\n",
    symptom: "실제 전송 화면의 다운로드 제한이 예제용 수치로 표시돼. 사용 중인 쪽만 수정해 줘.",
    bad: "s === 'upload' ? 2 : s === 'download' ? 4 : null",
    good: "s === 'upload' ? 2 : s === 'download' ? 16 : null",
    test: ["download",16],
    regression: ["upload",2],
    hidden: [["DOWNLOAD",null],[" downloads ",null],["pause",null],["",null],[2,null]]
  }
];
