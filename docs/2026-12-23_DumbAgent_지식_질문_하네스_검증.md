# DumbAgent 지식 질문 하네스 검증

2026-12-23 KST · [구현 계획](2026-12-23_DumbAgent_지식_질문_하네스_개선_계획.md) · [실행별 답변·토큰·시간·SHA-256](knowledge-2026-12-23/comparison.json)

**원래 실패한 빌보드 질문이 새 세션과 실패 직후 세션에서 모두 성공했다.** 초기 추정이 잘못돼도 원문에 있는 1983년 3월 5일의 곡명 Billie Jean과 가수 마이클 잭슨으로 바로잡았다. 고정 시험 4건은 기준판 0건에서 후보판 4건으로 개선됐다. 실시간 검색은 마지막 실행에서 3건이 모두 통과했다. 표본이 작고 질문이 일부 겹쳐 일반 지식 전체의 정답률을 추정할 수 없다.

## 같은 입력으로 비교한 결과

Ubuntu 호스트의 RTX 5060에서 Qwen3.5-9B-Q5_K_M을 로컬 CUDA로 실행했다. 문맥 16,384, Thinking 상한 256, 온도 0, 조회 모드, Agent Loop와 웹 자동 승인 설정 사용, 웹 캐시 0일이다. 고정 시험은 전송 계층에서만 공개 검색과 HTML 응답을 대체하고 임시 저장소와 실제 모델을 사용했다. 시험 코드가 허용된 조회 요청을 승인했다. 사용자 세션 DB는 사용하지 않았다.

기준판은 `3c818ee` 별도 복사본에 같은 평가 코드를 추가했다. 작업 전 미커밋 상태의 0.0.2 버전 변경과 Linux SearXNG 자동 시작 코드는 유지했다. 자동 시작은 연결이 이미 가능한 이번 성공 사례에 관여하지 않았다. 재계획 예약은 커밋의 96과 작업 트리의 8,096을 구분했다. 후보는 128을 상한으로 잔여 예산과 최종 답변 여유를 반영하며 짧은 교정 요청은 최대 96이다.

| 첫 요청 기준, 각 1회 | 기준판 ms | 후보판 ms | 4,096·Thinking 0 대조 ms | 후보판 결과 |
|---|---:|---:|---:|---|
| Q01 새 세션 빌보드 | 52,998 | 28,748 | 22,097 | 날짜·곡명·가수와 링크 |
| Q02 합성 실패 직후 같은 질문 | 48,204 | 27,003 | 20,524 | Q01과 같은 사실과 링크 |
| Q06 이어서 프랑스 수도 | 47,679 | 13,548 | 6,697 | 파리, 외부 호출 0회 |
| Q06 이어서 출처 요청 | 47,982 | 24,796 | 17,589 | 파리와 원문 링크 |
| 중앙값 | 48,093 | 25,899.5 | 19,056.5 | 승인 대기 제외 |
| 상위 95백분위 | 52,998 | 28,748 | 22,097 | 최근접 순위, n=4라 최댓값과 같음 |

- 기준판 Q01은 정답 행을 버리고 검색을 두 번 더 시도했다. Q02와 두 수도 질문은 각각 분류가 384토큰에서 두 번 잘렸다. 후보판은 분류 1/4 → 4/4, 실패 직후 같은 질문 성공 0/1 → 1/1, 올바른 표를 열고도 행을 버린 턴 1 → 0이다.
- Q01과 Q02의 후보판 분류는 모두 입력 275·출력 77토큰이다. 모의 모델에서도 직전 실패 유무에 따른 전송 직전 메시지와 한도 일치를 확인했다. 후보의 웹 검증 3건은 각각 검색, 원문, 출처 목록, 보고서 순으로 한 번씩만 호출했다. 같은 도구와 인자의 중복 실행은 관찰되지 않았다.
- 네 턴의 입력 합계는 2,703 → 2,386, 표시 출력은 2,516 → 370, Thinking은 2,560 → 1,024토큰이었다. 승인 대기 제외 중앙값은 46.1% 감소했다. 실패가 빨리 종료돼 얻은 시간 단축은 없다. 짧은 문맥 대조는 개발 중간 빌드에서 두 설정을 함께 바꾼 결과다.
- 따옴표가 있는 한국어 질문으로 실제 러너의 전용 출력 형식도 시험했다. 문맥 4,096·Thinking 0에서 분류 42토큰, 재계획 15토큰, 문맥 16,384·Thinking 256에서 분류 43토큰, 재계획 15토큰으로 모두 정상 종료했다. 전용 시험은 두 형식의 생성·파싱을 확인한다. 제품의 검색 재계획은 Thinking을 끈다.

구형 러너 대조에서도 새 하네스와 설치된 `/opt/dumbagent/runner/DumbRunner` 조합으로 같은 네 건을 모두 통과했다. 각 28,608 / 26,892 / 13,408 / 37,214 ms였다. 전용 형식을 지원하지 않아 `json_object`로 실행됐다. 출처를 요구한 수도 질문에서는 첫 분류가 384토큰에서 잘렸지만 입력을 268 → 118토큰으로 줄이고 Thinking을 끈 교정 요청이 26토큰에 정상 종료했다. 전용 제약을 지원한 후보 러너에서는 같은 질문이 첫 분류 30토큰에 끝났다. 생성 제약만의 정확도 향상 폭은 분리해 측정하지 않았다.

## 실제 웹과 데스크톱

세 문항을 같은 조회 세션에서 차례로 입력했다. 검색어·정답·URL을 입력에 넣는 기존 진단과 별도다. 세 건 모두 검색 1회, 원문 조회 1회, 출처 및 보고서 각 1회였다. 마지막 실행은 본문과 원문 인용에서 각각 정답을 확인했고 원문 주소와 조회 시각도 대조했다. 아래 시간은 자동 승인 처리를 포함한 경과 시간이다.

| 자연어 질문 | 원문에서 확인한 답 | 경과 ms |
|---|---|---:|
| 1983년 3월 1주차 빌보드 1위곡을 알려줘. | [3월 5일 Billie Jean, 마이클 잭슨](https://ko.wikipedia.org/wiki/1983년_빌보드_핫_100_차트_1위_목록) | 30,012 |
| 아폴로 11호의 달 착륙 날짜를 출처와 함께 알려줘. | [1969년 7월 20일](https://ko.wikipedia.org/wiki/아폴로_11호) | 27,285 |
| 일본의 도도부현은 모두 몇 개인지 출처와 함께 알려줘. | [총 47개](https://ko.wikipedia.org/wiki/도도부현) | 28,294 |

중간 실행에서는 검색 결과가 가리킨 위키 대문, 발사일, 일부 행정구역 수 때문에 실패하거나 추가 조회했다. 마지막 수정 전 실행에서도 위키 대문에서 1,024토큰을 소진한 사례가 있었다. 후보 순위에서 위키 대문과 특수 문서를 뒤로 보냈고, 날짜의 항목명과 개수에 연결된 명사를 확인했다. 모든 사이트에서 이 문제가 사라졌다는 보장은 없다.

격리된 앱 데이터와 Xvfb에서 실제 데스크톱에 세 질문을 연속 입력했다. [검색 금지와 출처 요구 충돌](knowledge-2026-12-23/abstain.png)은 외부 호출 없이 보류했다. [다음 빌보드 질문](knowledge-2026-12-23/chart.png)은 답과 원문 행, 도메인, 조회 시각을 표시했다. [이어서 프랑스 수도](knowledge-2026-12-23/direct.png)는 웹 조회 없이 파리라고 답했다. 상세 기록을 펼쳐 대조 시도와 원문 주소 표시도 확인했다. 지식 질문에 실행 검사 누락 문구는 표시하지 않는다.


## 적용 범위와 회귀 시험

- P0-1·P0-3. 분류 요청에서 이전 실패·도구·파일 이력과 세션 캐시를 뺐다. 명시적 다음 주 질문은 앞선 사용자 질문에서 주제와 조건을 복원한다. 분류·재계획·대조 오류를 구분하고 한 턴에 교정 한 번만 허용한다. [조회 회귀 시험](../crates/runtime/src/web/transport/loop_tests.rs)에서 잘림, 잘못된 JSON, 빈 검색 결과, 시간 초과, 원문 실패, 승인 거부와 반복 검색을 시험했다.
- P0-2. 검색 후보마다 제목과 요약을 줄바꿈으로 이은 텍스트 하나로 순위를 매긴다. HTML은 텍스트로 펼치고 행 사이에 줄바꿈, 표와 구역 사이에 빈 줄을 둔다. 원문 인용의 위치·출처·해시는 별도로 검증한다. 제목만 있는 경우, 다른 표·주차·연도, 무관한 인물 소개, 검색 요약만 있는 경우를 거절한다. 주차는 1~7일, 8~14일 순이다. 일반 문서의 의미 대조에는 여전히 모델 판단이 들어간다.
- P0-4·P1-1. [러너 제약](../third_party/DumbRunner/src/service/decision.h)은 UTF-8 조각을 포함해 생성 중 허용된 JSON 접두사만 받는다. 러너가 지원을 알리면 `knowledge_v1`과 `replan_v1`을 쓰고, 구형은 `json_object`로 처리한다. 잘림·추가 키·빈 쿼리·중단과 검색의 동시 지시·민감 정보는 실행 전 다시 검사한다. CTest 16/16 통과.
- P1-2. 직접 답변은 조회 모드에서 모델의 안정성 판단과 보수적인 주제 조건을 모두 만족한 경우에 한한다. 수도, 대륙, 화학 기호, 행성 이름 등의 일부 표현을 지원한다. 날짜·순위·고위험 분야·명시적 출처 요청에는 이 경로를 사용하지 않는다. 번역, 계산, 전제 교정, 후속 질문과 편집 재개는 모의 모델 또는 단위 시험 범위다.
- P1-3. [실모델 고정 시험](../crates/runtime/src/web/transport/knowledge_tests.rs)과 [실시간 시험](../crates/runtime/tests/live_web_acceptance.rs)을 분리했다. 실제 웹 응답, 네트워크 상태, 모델 출력에 따른 변동이 있다. 한 번의 연속 세션 결과와 고정 시험 결과를 합산하지 않았다.
- P1-4. [장시간 평가](../scripts/evaluate/soak-web-24h.sh)는 문항과 실행 설정을 고정하고 채팅이 실패해도 고정 조회와 예정된 실시간 평가를 수행한다. 수정 도구 종료 코드, 재실행, 회귀 시험과 저장 응답 재채점을 별도로 기록한다. 외부 게시에는 명시적 `--publish-verified`가 필요하다. 격리된 대역 실행에서 수정 도구가 0을 반환해도 재실패하면 `unresolved`, 채점기가 바뀌면 `scoring_changed`와 전후 차이가 남았다. 실제 저장 응답 재채점 함수는 합성 응답 한 건으로 확인했다. 24시간 자동 수정과 커밋·푸시는 실행하지 않았다.

| 시험 범위 | 통과 | 실패 | 제외 |
|---|---:|---:|---:|
| 기준 커밋 웹 시험 | 74 | 12 | 8 |
| 수정 전 작업 트리 런타임 | 153 | 23 | 10 |
| 최종 런타임 | 176 | 6 | 13 |
| 최종 조회 루프만 | 23 | 0 | 0 |
| 최종 agent-core | 141 | 0 | 0 |
| 최종 Rust 워크스페이스 전체 | 454 | 6 | 27 |

**기존 정상 시험에서 새로 실패한 항목은 0건이다.** 남은 6건은 세 실행에서 모두 실패한 `web::transport::runner_tests`의 채점기 시험이다. 정답 키와 동의어 규칙은 변경하지 않았다. 전체 시험과 장시간 평가의 회귀 통과 조건은 아직 충족되지 않는다.

- `climate_trend_answer_matches_curated_key_alias`
- `gps_and_submarine_wrong_premise_keys_match_correct_answers`
- `japanese_president_wrong_premise_key_matches_a_concise_correction`
- `marine_current_and_tide_keys_match_the_terms_in_correct_answers`
- `parallel_processing_answer_matches_curated_answer_key`
- `virus_question_key_matches_a_correct_cell_structure_correction`

## 재현

DumbAgent `3c818ee`와 DumbRunner `8aad476` 위의 작업 트리가 대상이다. Rust와 서브모듈의 C++ 변경을 함께 빌드한다. Linux CUDA 빌드 환경과 로컬 GGUF, 가동 중인 SearXNG가 필요하다. 아래는 저장소 루트에서 실행한다. 실시간 시험은 공개 검색어를 실제로 전송한다.

```bash
bash scripts/build-ubuntu.sh --release --voice
export DUMBAGENT_WEB_TEST_RUNNER="$PWD/target/release/runner/DumbRunner"
export DUMBAGENT_WEB_TEST_CONFIG="$PWD/target/knowledge-eval/repro.json"
export DUMBAGENT_WEB_TEST_MODEL=q35
python3 - <<'PY'
import json, pathlib
src = pathlib.Path('docs/qwen35-9b-q5.json')
cfg = json.loads(src.read_text())
cfg['text'].update(path=str((src.parent / cfg['text']['path']).resolve()),
                   id='q35', backend='cuda', context=16384, thinking_tokens=256)
dst = pathlib.Path('target/knowledge-eval/repro.json')
dst.parent.mkdir(exist_ok=True, parents=True)
dst.write_text(json.dumps(cfg))
PY
cargo test --release --offline -p dumbagent-runtime --lib knowledge_decision_smoke -- --ignored --nocapture
cargo test --release --offline -p dumbagent-runtime --lib knowledge_readonly_fixed -- --ignored --nocapture
DUMBAGENT_WEB_TEST_BATCH=3 cargo test --release --offline -p dumbagent-runtime --test live_web_acceptance knowledge_readonly_live -- --ignored --nocapture
cargo test --release --offline --workspace --no-fail-fast -- --test-threads=1
```

로컬 실행 폴더는 `target/knowledge-eval/20261223-01/`이다. `initial.diff`, `head.log`, `host-current.log`, `base-fixed.log`, `final-fixed.log`, `control.log`, `compatibility.log`, `live6.log`, `gui6.log`, `workspace-all.log`, `soak-test.log`, `comparison.json`에 원자료를 남겼다. 공개 문서에는 사용자 DB나 비공개 추론 내용을 넣지 않았다. 개발 빌드만 갱신했고 시스템 설치본과 사용자 프로필은 변경하지 않았다.
