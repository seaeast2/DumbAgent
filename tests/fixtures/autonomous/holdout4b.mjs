// Private evaluation data. Only the harness may import this module.
// Reference edits and independent checks stay outside the disposable app.
export const unseen = [
  {
    id: "U01",
    path: "extensions/forms/codec/pair.cjs",
    prefix: "'use strict';\n\n// Read one key and its expression from a calculated field definition.\n",
    symptom: "계산식에 비교 연산자가 들어가면 설정 한 줄 전체가 잘못된 형식으로 처리돼. 고쳐 줘.",
    bad: "s.match(/^([^=]+)=([^=]*)$/)?.slice(1).map(x => x.trim()) ?? null",
    good: "s.match(/^([^=]+)=(.*)$/)?.slice(1).map(x => x.trim()) ?? null",
    test: ["  할인 = 수량 >= 20 ", ["할인", "수량 >= 20"]],
    regression: ["  합계\t= 단가 * 수량 ", ["합계", "단가 * 수량"]],
    hidden: [
      ["분류", null],
      ["=42", null],
      ["색상=", ["색상", ""]],
      ["a==b", ["a", "=b"]],
      ["check = x==y && y==z\t", ["check", "x==y && y==z"]],
      ["\tlabel =  A  B =  C  ", ["label", "A  B =  C"]]
    ]
  },
  {
    id: "U02",
    path: "startup/records/read.cjs",
    prefix: "// Look up the first assignment in a list of unpadded KEY=value records.\n'use strict';\n\n",
    symptom: "비슷한 이름의 환경 설정을 여러 개 등록하면 짧은 이름으로 조회했을 때 다른 항목의 값이 나와.",
    bad: "s.lines.find(line => line.startsWith(s.key))?.slice(s.key.length + 1) ?? null",
    good: "s.lines.find(line => line.startsWith(s.key + '='))?.slice(s.key.length + 1) ?? null",
    test: [{key: "LOG", lines: ["LOG_DIR=records", "LOG=info"]}, "info"],
    regression: [{key: "APP", lines: ["ID=42", "APP=수집기"]}, "수집기"],
    hidden: [
      [{key: "FONT", lines: ["FONTS=three", "font=mono"]}, null],
      [{key: "X", lines: ["XY=e", "X="]}, ""],
      [{key: "DATA", lines: ["A_DATA=ignore", "DATA=a=b==", "DATA=b"]}, "a=b=="],
      [{key: "코드", lines: ["코드명=이름", "코드=  값  "]}, "  값  "],
      [{key: "A", lines: []}, null]
    ]
  },
  {
    id: "U03",
    path: "presets/colors/import-lines.cjs",
    prefix: "'use strict';\n\n// Return the active rows of a palette definition in source order.\n",
    symptom: "색상 설정에서 주석 기호 바로 뒤에 설명을 쓰면 그 줄이 색상 목록에 들어가. 값으로 쓴 색상 코드는 유지해 줘.",
    bad: "s.map(row => row.trim()).filter(row => row && !row.startsWith('# '))",
    good: "s.map(row => row.trim()).filter(row => row && !row.startsWith('#'))",
    test: [["  #보조색", " menu=#00aa22 "], ["menu=#00aa22"]],
    regression: [["\t# deprecated", "", " main=blue\t"], ["main=blue"]],
    hidden: [
      [["#", "  \t", "\t#\t설명"], []],
      [["x=#fff", "#x=red", " y=red #1 "], ["x=#fff", "y=red #1"]],
      [["a=#aaa", "  ##", " a=#aaa "], ["a=#aaa", "a=#aaa"]],
      [[], []]
    ]
  },
  {
    id: "U04",
    path: "toolbar/shortcuts/slot.cjs",
    prefix: "// Shortcut slots are numbered from one in the settings panel.\n'use strict';\n\n",
    symptom: "단축키를 도구 모음의 마지막 버튼에 배정하면 없는 번호라고 나와. 버튼 수가 바뀌어도 맞게 고쳐 줘.",
    bad: "Number.isInteger(s.slot) && s.slot >= 1 && s.slot < s.buttons.length",
    good: "Number.isInteger(s.slot) && s.slot >= 1 && s.slot <= s.buttons.length",
    test: [{slot: 3, buttons: ["열기", "편집", "인쇄"]}, true],
    regression: [{slot: 1, buttons: ["이전", "다음"]}, true],
    hidden: [
      [{slot: 1, buttons: ["취소"]}, true],
      [{slot: 1, buttons: []}, false],
      [{slot: 0, buttons: ["a"]}, false],
      [{slot: 3, buttons: ["a", "b"]}, false],
      [{slot: 1.5, buttons: ["a", "b"]}, false],
      [{slot: "1", buttons: ["a", "b"]}, false],
      [{slot: null, buttons: ["a"]}, false]
    ]
  },
  {
    id: "U05",
    path: "audio/mixer/config/block-size.cjs",
    prefix: "'use strict';\n\n// Validate the number of frames per audio block, in steps of 128.\n",
    symptom: "오디오 설정에서 지원하는 최소 크기인 128프레임을 선택할 수 없어. 기존 간격과 상한은 유지해 줘.",
    bad: "Number.isInteger(s) && s > 128 && s <= 4096 && s % 128 === 0",
    good: "Number.isInteger(s) && s >= 128 && s <= 4096 && s % 128 === 0",
    test: [128, true],
    regression: [384, true],
    hidden: [[0, false], [127, false], [129, false], [256.5, false], [4096, true], [4097, false], [4224, false], ["128", false], [null, false]]
  },
  {
    id: "U06",
    path: "migration/desktop/hotkeys/records.cjs",
    prefix: "// Read nonempty records from a decoded shortcut file. Spacing within a record is significant.\n'use strict';\n\n",
    symptom: "한글 단축키 설정을 옮기면 파일 끝에서 줄을 바꾸지 않은 마지막 단축키만 누락돼. 수정해 줘.",
    bad: "s.replace(/^\\uFEFF/, '').split(/\\r?\\n/).slice(0, -1).filter(Boolean)",
    good: "s.replace(/^\\uFEFF/, '').split(/\\r?\\n/).filter(Boolean)",
    test: ["\uFEFF열기=F2\r\n저장=F3", ["열기=F2", "저장=F3"]],
    regression: ["복사=F5\n\n붙이기=F6\n", ["복사=F5", "붙이기=F6"]],
    hidden: [
      ["", []],
      ["\uFEFF", []],
      ["한자=F9", ["한자=F9"]],
      ["\uFEFF검색=F1\r\n\r\n끝=F4\r\n", ["검색=F1", "끝=F4"]],
      ["  앞=F2 \n뒤=\uFEFF\r\n다음=F8 ", ["  앞=F2 ", "뒤=\uFEFF", "다음=F8 "]],
      ["\uFEFF\uFEFF메뉴=F7", ["\uFEFF메뉴=F7"]]
    ]
  },
  {
    id: "U07",
    path: "reports/export/recipients.cjs",
    prefix: "'use strict';\n// Group names from the report delivery preferences.\n\n",
    symptom: "보고서를 받을 그룹을 세미콜론으로 구분하면 한 그룹으로 인식해. 예전 형식도 계속 읽을 수 있게 고쳐 줘.",
    bad: "s.split(',').map(name => name.trim()).filter(Boolean)",
    intermediate: "s.split(/[,;\\s]+/).map(name => name.trim()).filter(Boolean)",
    good: "s.split(/[,;]/).map(name => name.trim()).filter(Boolean)",
    test: ["영업팀; 개발팀", ["영업팀", "개발팀"]],
    regression: [" 서울 지사, 부산 지사 ", ["서울 지사", "부산 지사"]],
    hidden: [
      ["A;B,C;D", ["A", "B", "C", "D"]],
      [" ;\t,;", []],
      ["\t하나  둘 ; ; 셋 , 넷\t", ["하나  둘", "셋", "넷"]],
      ["QA,QA;QA", ["QA", "QA", "QA"]],
      ["", []]
    ]
  },
  {
    id: "U08",
    path: "jobs/options/parallelism.cjs",
    prefix: "// Worker count text contains unsigned decimal digits with optional surrounding whitespace.\n// Blank or malformed fields have no numeric value.\n'use strict';\n\n",
    symptom: "작업자 수를 설정할 때 숫자 뒤에 단위가 붙은 잘못된 값도 저장돼. 기존에 쓰던 값은 계속 인식하게 해 줘.",
    bad: "Number.isInteger(parseInt(s, 10)) ? parseInt(s, 10) : null",
    intermediate: "Number.isInteger(Number(s)) ? Number(s) : null",
    good: "/^\\d+$/.test(s.trim()) ? Number(s) : null",
    test: ["12명", null],
    regression: ["  ", null],
    hidden: [["0", 0], [" 008 ", 8], ["15", 15], ["", null], ["-4", null], ["2.5", null], ["2e3", null], ["0x10", null], ["\t31\n", 31], ["no", null]]
  },
  {
    id: "U09",
    path: "shell/session/resolve.cjs",
    prefix: "'use strict';\n\n// A flat settings map for the current workspace.\n",
    symptom: "앱을 열면 작업 공간에서 바꾼 설정이 공통 기본값으로 돌아가. 실제 시작할 때 사용하는 쪽만 수정해 줘.",
    bad: "({ ...s.workspace, ...s.defaults })",
    good: "({ ...s.defaults, ...s.workspace })",
    test: [{defaults: {zoom: 100, lang: "ko"}, workspace: {zoom: 125}}, {zoom: 125, lang: "ko"}],
    regression: [{defaults: {wrap: true}, workspace: {theme: "dark"}}, {wrap: true, theme: "dark"}],
    hidden: [
      [{defaults: {grid: true, delay: 5}, workspace: {grid: false, delay: 0}}, {grid: false, delay: 0}],
      [{defaults: {title: "제목"}, workspace: {title: ""}}, {title: ""}],
      [{defaults: {font: "기본"}, workspace: {}}, {font: "기본"}],
      [{workspace: {a: 1}}, {a: 1}],
      [{defaults: {scale: 2}}, {scale: 2}]
    ]
  },
  {
    id: "U10",
    path: "builds/release/sidebar/tools.cjs",
    prefix: "// Return sidebar tool IDs in menu order from the decoded feature list.\n'use strict';\n\n",
    symptom: "배포 앱의 사이드바에 활성화 여부를 지정하지 않은 도구까지 나타나. 명시적으로 활성화한 도구만 보이게 실제 앱에서 읽는 설정만 고쳐 줘.",
    bad: "s.filter(tool => tool.enabled !== false).map(tool => tool.id)",
    good: "s.filter(tool => tool.enabled === true).map(tool => tool.id)",
    test: [[{id: "grid"}, {id: "notes", enabled: true}], ["notes"]],
    regression: [[{id: "edit", enabled: true}, {id: "stats", enabled: false}], ["edit"]],
    hidden: [
      [[], []],
      [[{id: "a", enabled: 1}, {id: "b", enabled: "true"}, {id: "c", enabled: null}], []],
      [[{id: "z", enabled: true}, {id: "x"}, {id: "a", enabled: true}], ["z", "a"]],
      [[{id: 0, enabled: true}, {id: 1, enabled: false}], [0]]
    ]
  }
];
