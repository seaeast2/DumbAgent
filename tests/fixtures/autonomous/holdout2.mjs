// Reserved evaluation data. Only the isolated harness may import this file.
// Keep the reference changes and all independent checks outside the project.
export const unseen = [
  {
    id: "U01",
    path: "features/routing/editor/entry.cjs",
    prefix: "'use strict';\n\n// One forwarding rule from the route editor.\n// Rows without a mapping are ignored.\n",
    symptom: "전달 규칙의 목적지에 다음 경로를 덧붙이면 한 항목이 여러 칸으로 갈라져. 고쳐 줘.",
    bad: "s.includes('=>') ? s.split('=>').map(x => x.trim()) : null",
    good: "s.includes('=>') ? [s.slice(0, s.indexOf('=>')).trim(), s.slice(s.indexOf('=>') + 2).trim()] : null",
    test: ["  접수 => 검토 => 보관  ", ["접수", "검토 => 보관"]],
    regression: ["  west =>  east ", ["west", "east"]],
    hidden: [
      ["not a mapping", null],
      ["alpha=>", ["alpha", ""]],
      ["=>   beta", ["", "beta"]],
      [" \tA=>B=>C=>D\t", ["A", "B=>C=>D"]],
      ["1=2=>=>3", ["1=2", "=>3"]]
    ]
  },
  {
    id: "U02",
    path: "adapters/ledger/columns.cjs",
    prefix: "// Expense sheet import\n'use strict';\n",
    symptom: "지출 내역을 불러올 때 중간 칸을 비워 두면 뒤의 금액이 엉뚱한 열에 표시돼. 수정해 줘.",
    bad: "s.split(';').map(v => v.trim()).filter(Boolean)",
    good: "s.split(';').map(v => v.trim())",
    test: ["교통; ; 800", ["교통", "", "800"]],
    regression: ["  과일 ;  두 상자 ; 9000 ", ["과일", "두 상자", "9000"]],
    hidden: [
      [";0; ", ["", "0", ""]],
      [" A;;;B ", ["A", "", "", "B"]],
      ["\t;\t", ["", ""]],
      ["", [""]],
      ["장부 번호  2", ["장부 번호  2"]]
    ]
  },
  {
    id: "U03",
    path: "accounting/adjustments/import.cjs",
    prefix: "'use strict';\n\n// Adjustment entries are stored as text.\n// Blank and disabled entries do not appear in the list.\n\n",
    symptom: "정산 내역에서 음수로 적은 조정값이 주석처럼 사라져. 정상적으로 읽히게 고쳐 줘.",
    bad: "s.trimStart().startsWith('-') ? null : s.trim() || null",
    good: "s.trimStart().startsWith('--') ? null : s.trim() || null",
    test: ["  -78.50  ", "-78.50"],
    regression: ["\t-- 이전 분기", null],
    hidden: [
      ["--", null],
      ["\t-3", "-3"],
      ["  \t ", null],
      [" 12 -- 보정 ", "12 -- 보정"],
      ["- 8", "- 8"]
    ]
  },
  {
    id: "U04",
    path: "text/reader/legacy/page.cjs",
    prefix: "// Import a decoded page from the terminal recorder.\n// Input and output are strings.\n'use strict';\n\n",
    symptom: "한글 화면 기록을 가져오면 같은 줄에서 갱신되던 진행률이 여러 줄로 늘어나. 다른 줄바꿈도 확인해서 고쳐 줘.",
    bad: "s.replace(/^\\uFEFF/, '').replace(/\\r\\n?/g, '\\n')",
    good: "s.replace(/^\\uFEFF/, '').replace(/\\r\\n/g, '\\n')",
    test: ["진행 5%\r진행 9%\r\n완료", "진행 5%\r진행 9%\n완료"],
    regression: ["\uFEFF한글\r\n둘째 줄\r\n", "한글\n둘째 줄\n"],
    hidden: [
      ["", ""],
      ["마지막 줄\r", "마지막 줄\r"],
      ["내용\n\n끝", "내용\n\n끝"],
      ["\uFEFF표지\uFEFF\r\r\n별", "표지\uFEFF\r\n별"],
      ["\uFEFF\uFEFF첫째\r\n둘째\r셋째", "\uFEFF첫째\n둘째\r셋째"]
    ]
  },
  {
    id: "U05",
    path: "booking/grid/hour.cjs",
    prefix: "'use strict';\n// Validate an hour index within a single day.\n\n",
    symptom: "하루 시간표에서 다음 날 첫 칸까지 선택돼. 허용 범위를 고쳐 줘.",
    bad: "Number.isInteger(s) && s >= 0 && s <= 24",
    good: "Number.isInteger(s) && s >= 0 && s < 24",
    test: [24, false],
    regression: [23, true],
    hidden: [[0, true], [-1, false], [25, false], ["12", false], [null, false], [9.5, false]]
  },
  {
    id: "U06",
    path: "geo/latitude.cjs",
    prefix: "// Field survey\n\n// Coordinates arrive in decimal degrees from an untyped form.\n'use strict';\n",
    symptom: "남극점에서 수집한 좌표를 포함하면 조사 경로를 저장할 수 없어. 경계 조건을 수정해 줘.",
    bad: "Number.isFinite(s) && s > -90 && s <= 90",
    good: "Number.isFinite(s) && s >= -90 && s <= 90",
    test: [-90, true],
    regression: [42.125, true],
    hidden: [[90, true], [-90.001, false], [90.001, false], [-89.99, true], ["-90", false], [false, false], [null, false]]
  },
  {
    id: "U07",
    path: "fulfillment/domestic/rates/parcel.cjs",
    prefix: "'use strict';\n\n/**\n * Compute postage from a whole number of grams.\n * Invalid parcels have no quote.\n */\n\n",
    symptom: "택배 무게가 중간 구간에 막 들어왔는데도 가장 싼 요금이 표시돼. 다른 구간도 확인해서 고쳐 줘.",
    bad: "Number.isInteger(s) && s > 0 ? (s <= 500 ? 2900 : s <= 2000 ? 4300 : 6100) : null",
    intermediate: "Number.isInteger(s) && s > 0 ? (s < 500 ? 2900 : s < 2000 ? 4300 : 6100) : null",
    good: "Number.isInteger(s) && s > 0 ? (s < 500 ? 2900 : s <= 2000 ? 4300 : 6100) : null",
    test: [500, 4300],
    regression: [2000, 4300],
    hidden: [[0, null], [1, 2900], [499, 2900], [501, 4300], [1999, 4300], [2001, 6100], ["500", null], [1.5, null]]
  },
  {
    id: "U08",
    path: "presentation/badges/caption.cjs",
    prefix: "// Caption as received from the label printer.\n'use strict';\n\n",
    symptom: "출력용 제목에서 안쪽에 따로 강조한 글자의 표시까지 사라져. 기존 제목도 깨지지 않게 수정해 줘.",
    bad: "s.replaceAll('[', '').replaceAll(']', '')",
    intermediate: "s.slice(1, -1)",
    good: "s.startsWith('[') && s.endsWith(']') ? s.slice(1, -1) : s",
    test: ["[오늘 [한정] 판매]", "오늘 [한정] 판매"],
    regression: ["일반 안내", "일반 안내"],
    hidden: [
      ["[]", ""],
      ["[[검토]]", "[검토]"],
      ["[시작", "[시작"],
      ["끝]", "끝]"],
      ["참고 [부록]", "참고 [부록]"],
      ["", ""]
    ]
  },
  {
    id: "U09",
    path: "desktop/storage/rules.cjs",
    prefix: "'use strict';\n\n// Classify a storage area for the cleanup preview.\n",
    symptom: "실제 앱의 정리 대상에 장기 보관함까지 표시돼. 예시 설정은 그대로 두고 사용하는 쪽만 고쳐 줘.",
    bad: "['cache', 'archive', 'temp'].includes(s)",
    good: "['cache', 'temp'].includes(s)",
    test: ["archive", false],
    regression: ["cache", true],
    hidden: [["temp", true], ["Archive", false], ["notes", false], [" cache ", false], [null, false]]
  },
  {
    id: "U10",
    path: "sales/print/layout/header.cjs",
    prefix: "// Billing portal\n// Each input is a decoded invoice record.\n// Missing values are displayed as an empty field by the caller.\n\n'use strict';\n\n",
    symptom: "발행이 끝난 청구서에도 양식 번호가 찍혀. 실제 출력에 쓰는 설정만 수정해 줘.",
    bad: "s?.published === true ? s.template ?? null : s?.preview ?? null",
    good: "s?.published === true ? s.number ?? null : s?.preview ?? null",
    test: [{published:true, template:"양식-7", number:"청구-83", preview:"초안-2"}, "청구-83"],
    regression: [{published:false, template:"양식-4", number:"미발행", preview:"초안-9"}, "초안-9"],
    hidden: [
      [null, null],
      [{published:true, template:"임시", preview:"준비"}, null],
      [{published:true, number:0}, 0],
      [{published:"true", number:42, preview:"대기"}, "대기"],
      [{published:false, number:5}, null]
    ]
  }
];
