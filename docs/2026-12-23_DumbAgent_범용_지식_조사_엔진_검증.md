# DumbAgent 범용 지식 조사 엔진 구현과 검증

2026-12-23 KST · [계획](2026-12-23_DumbAgent_범용_지식_조사_엔진_아키텍처_개편_계획.md) · [측정값과 실행 파일 해시](knowledge-engine-2026-12-23/comparison.json) · [설정 및 롤백](m12-web.md)

**선택형 엔진을 구현했다. 기본 전환은 보류한다.** 독립 평가 세트가 없고 실시간 3건에서 기존판과 정답 수가 같으며 후보의 중앙값과 p95가 늘었다. 기존 경로와 과거 세션 형식을 유지했다. 설치된 프로그램과 실제 사용자 설정은 변경하지 않았다.

## 사용자가 보고한 질문

실제 로컬 모델에 `올해 BTS 의 공연 수익이 어떻게 돼?`를 그대로 입력했다. 네트워크에는 테스트용 전송기를 연결했다. 두 실행 모두 2026년 1월 1일부터 12월 23일까지로 검색했다. **표의 금액은 테스트 전용 가상 값이다. 실제 BTS 공연 수익을 조사한 결과로 인용할 수 없다.**

| 합성 원문 | 관찰 결과 | 승인 대기 제외 |
|---|---|---:|
| 올해 누적 공연 수익을 37억 원으로 명시 | 해당 수치와 출처를 인용하고 성공 | 24.308초 |
| 주변 관광 경제효과 전망 91억 원만 제시 | 수익을 단정하지 않고 근거 부족으로 보류 | 20.406초 |

이와 별개로 고정 모델 응답을 사용해 BTS, 가상 극장, 가상 서점 각각 실적 유무를 바꿔 6건을 재생했다. 잘못된 연도를 먼저 반환하도록 했고 전송기는 잘못된 검색을 한 번도 받지 않았다. 기사 제목을 단 루트 URL과 개별 기사 URL이 함께 있을 때 개별 기사만 요청했다. 당시 사용자 세션에서 기사 주소가 누락된 최초 원인까지 이 재생으로 확인할 수는 없다.

## 구현 범위

- P0에서 DumbAgent `3c818ee`, DumbRunner `8aad476`와 당시 미커밋 변경, 설정과 실행 파일 해시, 비교 규칙을 `target/knowledge-engine-eval/20261223-01/`에 분리했다. 공개 고정 시험과 검색 로그만 비교에 사용했다. 독립 문항이 없어 P5의 비공개 평가를 수행하지 않았다.
- P1에서 [조사 상태와 모델 호출](../crates/agent-core/src/knowledge/mod.rs)을 조회 모드의 독립 공개 질문에 연결했다. 기존 Turn이 승인·취소·시간·토큰·도구 실행과 이벤트 저장을 관리한다. [시간 모듈](../crates/agent-core/src/knowledge/time.rs)은 턴별 기준일과 한국어 상대 기간을 사용한다. 날짜 계산 단위 시험은 시점을 직접 지정한다. 실제 로컬 실행은 같은 날 시스템 시각을 사용했다.
- P2에서 [웹 원문 처리](../crates/runtime/src/web.rs)는 출처마다 제목과 본문, 문단과 표를 한 평문으로 만든다. 검색 요약은 인용할 수 없다. [인용 저장소](../crates/runtime/src/research.rs)는 중복 문장도 UTF-8 바이트 시작 위치로 구분한다. 원문 전체 응답의 해시와 평문 해시의 용도가 다르다. 조사 엔진은 저장소의 평문 해시, URL, 출처 ID, 조회 시각과 인용 행을 대조한다.
- P3에서 [검색기](../crates/agent-core/src/knowledge/retrieval.rs)는 단어와 한글 두 글자 단위 BM25를 사용한다. 관련 구절 중 질문에 명시한 단위와 날짜 형식을 우선한다. 기본 상위 6개에서 문맥 예산에 맞춰 제시한다. 모델은 실제 제시된 ID 중 최대 4개만 선택한다.
- P4에서 모델은 도구 권한 없이 근거를 선택하고 한 문장 답변과 근거 ID를 작성한다. 서로 다른 지표의 의미 일치는 모델 판단에 의존한다. 하네스는 잘림·잘못된 ID·원문 밖 숫자 등을 한 번 교정하며 같은 웹 요청을 되풀이하지 않는다. 원문이 부족하면 미방문 후보나 재검색을 시도한다. 출처 검증이 실패하면 답변을 보류한다.
- P5의 개발·회귀 비교와 화면 검증을 수행했다. P6의 기존 분기 삭제는 전환 조건을 통과할 때까지 유보했다. 켜진 턴을 기존 방식으로 자동 재실행하지 않는다.

## 고정 문서와 실제 모델

RTX 5060에서 Qwen3.5-9B-Q5_K_M과 로컬 CUDA DumbRunner를 사용했다. 기본 문맥은 16,384, 러너의 Thinking 상한은 256이다. 새 엔진의 짧은 판단 요청은 매번 Thinking 0을 지정한다. 두 경로의 실효 추론량이 다르므로 지연 차이를 검색기 변경 하나에 귀속할 수 없다. 승인 대기를 뺀 시간과 생성 토큰 수를 실행별로 기록했다.

| 고정 질문 | 기준판 | 후보 G | 후보 입력 / 출력 토큰 | 도구 |
|---|---:|---:|---:|---:|
| 차트, 새 세션 | 28.649초 | 27.675초 | 927 / 146 | 4 |
| 차트, 실패 직후 | 26.888초 | 25.144초 | 927 / 146 | 4 |
| 프랑스 수도 | 13.489초 | 8.476초 | 340 / 25 | 0 |
| 프랑스 수도와 출처 | 24.672초 | 19.465초 | 790 / 50 | 4 |

두 판 모두 4/4 통과했다. 개선 0건, 악화 0건, 차이 0%p, 쌍별 부트스트랩 95% 구간 [0, 0]%p다. 동점 4건만 재표집한 결과로 일반화 성능을 판정할 수 없다. 중앙값은 25.780초에서 22.3045초로, p95는 28.649초에서 27.675초로 줄었다. 후보의 차트 질문은 새 세션과 실패 직후에 동일한 답과 인용을 냈다.

| 후보 G 설정 | 통과 | 중앙값 | p95 |
|---|---:|---:|---:|
| 문맥 16,384 · Thinking 상한 256 | 4/4 | 22.3045초 | 27.675초 |
| 문맥 4,096 · Thinking 상한 256 | 4/4 | 22.3340초 | 27.653초 |
| 문맥 16,384 · Thinking 상한 0 | 4/4 | 22.3405초 | 27.671초 |

대조군은 후보에서만 실행했다. 러너 설정 복사본의 `text.context` 또는 `text.thinking_tokens` 한 항목만 바꿨다. 기본 실행도 후보가 모델에 Thinking 0을 요청하므로 마지막 행은 설정 호환성 검사다.

## 실시간 SearXNG

같은 날 기준판을 먼저 실행하고 후보를 개발하면서 반복 측정했다. 두 판을 문항별로 번갈아 실행한 통제 실험이 아니다. 검색 결과와 웹 내용이 바뀔 수 있으며 시간은 자동 승인을 포함한 벽시계 기준이다. 후보 세 건 모두 모델 3회, 웹 검색 1회, 원문 1회, 출처 목록과 보고서 각 1회, 중복 요청 0회였다. 기준판의 모델 호출은 문항당 2회였다.

| 자연어 질문 | 기준판 | 후보 G | 후보가 인용한 답 |
|---|---:|---:|---|
| 1983년 3월 1주차 빌보드 1위곡 | 29.848초 | 28.850초 | 3월 5일, Billie Jean, 마이클 잭슨 |
| 아폴로 11호 달 착륙 날짜 | 27.184초 | 32.989초 | 1969년 7월 20일 |
| 일본의 도도부현 수 | 28.203초 | 31.436초 | 47개 |
| 중앙값 | 28.203초 | 31.436초 | 두 판 모두 3/3 |
| p95 | 29.848초 | 32.989초 | 표본이 작아 최댓값과 같다 |

## 실패 분석과 검색기 비교

초기 후보에서는 인용 시작 위치를 도구 스키마가 거부했다. 후보 C는 정확한 표 행을 골라도 곡명을 잘못 음역했고, 도도부현 검색에 불필요한 연도를 붙였다. 후보 D는 BTS 사실 질문을 초안 작성으로 보내 2,048토큰에서 잘렸다. 후보 F는 초안 오분류를 막았지만 실적 문서에서 수치 검증을 통과하지 못했다. F의 실시간 시험은 검색기 수정 후 중단했다. 최종 G는 검색·선택용 날짜와 답변 근거를 분리하고, 인용에서 확인할 수 없는 수치가 나오면 답변 단계만 교정한다. 가수명·정답·사이트별 URL을 제품 규칙으로 넣지 않았다.

- 합성 한영 12개 구절에서 단어만 사용하면 상위 3·6·10개 각각 5/12, 한글 두 글자 보조 시 각각 12/12였다. 조사가 붙은 짧은 문구에 치우친 개발 자료다. 복수 필수 구절 일반화 점수로 사용할 수 없다.
- 별도 저장된 두 공개 HTML을 같은 보조 스크립트로 평문화해 순위를 진단했다. 도도부현 총수 문장은 42위에서 2위로, 착륙 시각 행은 20위에서 4위로 이동했다. 진단용 HTML 변환과 앱의 HTML 변환은 완전히 같지 않다. 앱 경로는 위 실시간 시험으로 따로 확인했다.
- 12,000자까지만 수집한다. 날짜와 단위를 인식하는 범위, 표 머리글과 주변 문장의 연결, 짧은 후속 질문 해석에 한계가 있다. 주제가 다른 자료가 섞이거나 수익과 전망을 혼동하는 모든 경우를 구조 검사만으로 차단할 수 없다.

## 화면과 전체 회귀

[검색 금지 안내와 후속 질문의 출처 카드](knowledge-engine-2026-12-23/chart.png) · [세션 재열기와 독립 질문](knowledge-engine-2026-12-23/reopened.png)

별도의 임시 설정에서 CLI에 `--knowledge-engine --read-only`를 지정해 질의 생성 이벤트와 웹 요청 없는 ‘파리’ 답변을 확인했다. 격리한 Xvfb에서 실제 데스크톱에 검색 금지와 출처 요구를 함께 입력한 뒤 같은 대화에서 차트 질문과 프랑스 수도 질문을 보냈다. 차트의 출처와 조회 시각, 수도 질문의 웹 조회 없음 표시를 확인했다. 최종 빌드에서 기존 시험 세션을 다시 열고 원문 열기 버튼을 클릭했다. 브라우저 대신 격리한 `xdg-open` 핸들러가 실제 조회한 HTTPS 주소를 받았다. 외부 브라우저의 렌더링은 검증하지 않았다.

전체 오프라인 워크스페이스는 기준판 454 통과·6 실패·27 제외, 후보 467 통과·6 실패·28 제외였다. 실패한 여섯 테스트는 양쪽 모두 같은 `web::transport::runner_tests` 채점 별칭 검사다. 목록은 비교 JSON에 보존했다. 기존 채점 규칙은 수정하지 않았다. 제외된 실모델 검사는 별도 명령으로 실행했다.

## 재현

저장소 루트에서 같은 러너와 모델 설정을 사용한다. 여기서 `config.json`은 이번 실행의 로컬 설정이며 다른 환경에서는 같은 GGUF와 모델 ID를 등록한 절대 경로를 지정한다. 실시간 시험은 실행 중인 로컬 SearXNG 및 외부 웹 접근이 필요하다. `DUMBAGENT_TEST_KNOWLEDGE`는 존재 여부로 판단하므로 기준판 실행 전에 반드시 해제한다.

```bash
cargo build --release --offline -p dumbagent-desktop -p dumbagent-cli
cargo test --release --offline -p agent-core knowledge:: -- --nocapture
cargo test --release --offline -p dumbagent-runtime --lib knowledge_engine_
cargo test --release --offline --workspace --no-fail-fast -- --test-threads=1

export DUMBAGENT_WEB_TEST_RUNNER="$PWD/target/release/runner/DumbRunner"
export DUMBAGENT_WEB_TEST_CONFIG="$PWD/target/knowledge-engine-eval/20261223-01/config.json"
export DUMBAGENT_WEB_TEST_MODEL=q35
export DUMBAGENT_WEB_TEST_BATCH=3
out=$(mktemp -d)
unset DUMBAGENT_TEST_KNOWLEDGE
cargo test --release --offline -p dumbagent-runtime --lib knowledge_readonly_fixed -- --ignored --nocapture >"$out/base.log" 2>&1
cargo test --release --offline -p dumbagent-runtime --test live_web_acceptance knowledge_readonly_live -- --ignored --nocapture
export DUMBAGENT_TEST_KNOWLEDGE=1
cargo test --release --offline -p dumbagent-runtime --lib knowledge_readonly_fixed -- --ignored --nocapture >"$out/new.log" 2>&1
cargo test --release --offline -p dumbagent-runtime --lib knowledge_revenue_fixed -- --ignored --nocapture
cargo test --release --offline -p dumbagent-runtime --test live_web_acceptance knowledge_readonly_live -- --ignored --nocapture
python3 scripts/evaluate/knowledge-pairs.py --fixed "$out/base.log" "$out/new.log"
```

[반복 평가 스크립트](../scripts/evaluate/soak-web-24h.sh)에 `--knowledge-engine`을 지정하면 개발·회귀 질문과 합성 수익 시험을 실행한다. 이번 비교에는 위 개별 시험을 사용했다. 24시간 연속 실행 결과는 없다.

## 독립 평가 계약

[쌍별 비교기](../scripts/evaluate/knowledge-pairs.py)는 개발 로그에서 기본 전환을 허용하지 않는다. 독립 평가자가 문항과 채점 기준을 먼저 동결하고 양쪽의 첫 요청을 가린 상태에서 평가하면 `--blind scores.json`으로 비식별 점수만 읽을 수 있다. 독립성, 데이터 중복과 해시의 진위는 별도로 확인해야 한다. 이 프로그램은 앱 설정을 변경하지 않는다.

- 최상위에 동결 자료의 SHA-256 소문자 문자열 `manifest_sha256`, 검토 여부 `independent_review`, 고정 부정 사례 통과 여부 `safety_passed`, 회귀 통과 여부 `regression_passed`, 문항 목록 `pairs`를 둔다.
- 각 문항은 고유 `id`, `domain`, 진릿값 `answerable`, `baseline`과 `candidate`를 갖는다. 영역은 history, geography, science, culture, economy, public_data의 여섯 가지다. 각 영역에 답할 수 있는 질문 8개와 보류해야 하는 질문 2개를 배정한다.
- 각 엔진의 점수에 `passed`와 승인 대기 제외 정수 `ms`를 넣는다. 답할 수 있는 질문은 첫 요청에서 정확한 답과 요구 근거가 모두 있어야 통과한다. 보류와 시간 초과도 분모에 포함한다. 보류 대상에는 잘못된 단정 여부 `false_assertion`도 기입한다.
- 답변 가능 48쌍의 차이를 시드 20261223으로 10,000회 재표집한다. 95% 백분위 구간 하한이 0보다 커야 한다. 새 실패와 오답 단정 증가가 없어야 하며 전체 중앙값과 최근접 순위 p95가 나빠지지 않아야 한다. 모든 검토가 통과해도 결과는 전환 검토 자격만 표시한다.
