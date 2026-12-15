# DumbAgent 후속 개발판

**[R44 Windows x64 실험판](#r44-배포-후보)**  독립 폴더에서 CPU 대화와 보조 CLI의 지정 문구 응답, 로컬 조사, 구버전 이전과 복원, 모의 접수를 확인했다. 기본 시험 347건과 별도 로컬 연동 시험 6건이 통과했다. 미커밋 변경을 포함하며 [보류 항목](dumbagent-deferred-acceptance-plan.md)은 유지한다.

**[R44 짧은 문구 응답](windows-package.md#literal-chat)**  R43 보조 대화에서 요청한 문구와 다른 답이 나온 현상을 로컬 CPU 러너에서 직접 재현했다. 첫 채팅의 짧은 단독 요청에서 인용한 값을 분리해 모델에 전달했다. R44 개발용 CLI에서 ‘한글별’ 문구와 세 턴의 파일명이 모두 일치했다. R43 ZIP에 기록된 실패 결과는 유지한다.

**[R43 Windows x64 실험판](#r43-배포-후보)**  R42 변경을 포함한 ZIP의 독립 폴더 실행, 이전·복원, 모의 접수, CPU 대화와 로컬 하위 조사를 확인했다. 빌드에 미커밋 변경이 포함된다. [새 PC 시험 등 보류 항목](dumbagent-deferred-acceptance-plan.md)은 그대로 유지한다.

**[R42 로컬 하위 조사](m14-results.md#r42)**  실제 Qwen3.5 0.8B에서 합성 파일 세 개의 읽기와 근거 대조를 세 쌍 반복했다. R41의 실패 18건을 기록한 뒤 읽기 전용 조사 프롬프트를 수정했다. R42에서 순차 9/9와 병행 9/9를 확인했다. 전체 시간 중앙값은 순차 37.82초, 병행 42.07초다. 이 측정은 자율 코딩과 배포 시험에서 분리한다.

R42 워크스페이스 기본 시험 345건 통과, 실패 0건, 기본 제외 20건이다. 포맷과 전체 대상 Clippy도 통과했다. 근거는 `target/R42-all-tests.log`, `target/R42-clippy.log`, `target/R42-pairs.log`다. R42 개발용 CLI는 신규 자율 코딩 평가를 받지 않았다.

**[R41 개발용 CLI](m7-results.md#r41)**  로컬 Qwen3.5 0.8B에서 공개 6/6, 심볼 조회 10/10, 편집 9/10, 열여섯 번째 신규 평가 8/10으로 자율 수정 수치 기준을 충족했다. 열다섯 번째 묶음의 회귀 결과 10/10은 별도로 기록했다. [기록 검사](../scripts/evaluate/test-replay-coding.mjs)로 14개 묶음의 첫 시도와 회귀 결과 분리를 확인했다. 근거는 `target/R41-archive-test.log`다. 배포 자료는 R39 실험판을 유지한다.

R41 워크스페이스 기본 시험 344건 통과, 실패 0건, 기본 제외 20건이다. 포맷과 전체 대상 Clippy를 통과했다. 근거는 `target/R41-all-tests3.log`와 `target/R41-final-clippy.log`다. 별도 실행한 [F09 모델 전환 시험](#f09-live)은 기본 시험 수에 합산하지 않는다.

**[R40 개발용 CLI](m7-results.md#r40)**  숫자 필드의 경계 비교 수정을 보강했다. 15번째 묶음에서 R39의 최초 성적은 4/10이며 수정 후 회귀 성적은 5/10이다. 회귀는 신규 성적에 합산하지 않는다. 워크스페이스 시험 337건 통과, 실패 0건, 제외 19건이다. R39 ZIP과 R40 개발용 CLI를 구분한다.

2026-12-15 KST 기준 [R39 Windows 실험판](#r39-배포-후보)은 DumbAgent 커밋 `f8e9155`를 빌드했다. 이후 독립 폴더에서 수행한 [예약 복원 시험](windows-package.md#저장이-중단된-예약-복구)을 포함해 검증 결과를 기록했다. [개발 계획](dumbagent-follow-up-development-plan.md)의 81개 항목 중 79개를 개발판 범위에서 확인했다. [WSL 검색 서버 인수](searxng-results.md)를 마쳤고 [지정 HTTPS 서버, 시험 계정과 새 PC 시험](dumbagent-deferred-acceptance-plan.md)은 보류했다. 첫 여섯 신규 평가의 점수는 각각 3/10, 2/10, 0/10, 1/10, 6/10, 4/10이다. 일곱 번째는 실행 중단으로 미판정이며 여덟 번째는 6/10, 아홉 번째와 열 번째는 각각 7/10이다.

**[R38 예약 복구](#schedule-recovery)**  개발용 CLI에서 완료한 예약의 결과를 원장에 저장하지 못해도 다음 워커가 세션 기록을 확인해 복구한다. 워크스페이스 기본 시험 335건 통과, 실패 0건, 제외 19건이다. 예약 시험 13건, 포맷 검사와 전체 대상 Clippy도 통과했다. 근거는 `target/R38-workspace.log`, `target/R38-expanded-final.log`, `target/R38-clippy-final.log`다. 이 변경은 R36 ZIP에 포함되지 않는다.

**[R37 Windows 조작 검증](m13-results.md#wpf-actions)**  실제 WPF 시험 창에서 한 건을 거부한 후 전경 확인·관찰·포커스·선택·한 줄 스크롤을 각각 승인했다. 시험 코드가 승인에 응답했다. 중지 스레드에 보낸 시험 메시지가 대기 중인 요청과 후속 요청을 차단했다. 런타임 기본 시험 94건 통과, 실패 0건, 제외 6건이다. 제외된 WPF 시험 두 건을 별도로 통과했다. 포맷과 워크스페이스 전체 대상 Clippy도 통과했다. `target/R37-runtime.log`와 `target/R37-clippy-final.log`에 기록했다. 패키지는 R36을 유지한다.

**[R36 배포 후보](#r36-배포-후보)**  [데스크톱 중지와 창 종료](m9-results.md#stream-close)를 보강했다. 워크스페이스 기본 시험 329건 통과, 실패 0건, 제외 18건이다. 별도 연동 6건과 실제 추론 중 중지·닫기 1건도 통과했다. 포맷 검사와 워크스페이스 전체 대상 Clippy 경고 검사도 통과했다. 근거는 `target/R36-workspace.log`, `target/R36-interop-package.log`, `target/R36-stream-final.log`, `target/R36-clippy-final.log`다.

**[R35 Windows 실험판](#r35-배포-후보)의 CLI가 [자율 수정 수치 기준](m7-results.md#r35)을 충족했다.** 공개 과제 6/6, 심볼 조회 10/10, 편집 9/10, 열네 번째 신규 과제 10/10이다. 편집 한 건이 JSON 출력 오류로 실패했다. 패키지와 실제 시험한 CLI의 일치를 확인했다. 정식 출시는 승인되지 않았다.

**[R34 자율 코딩 수치 기준 충족](m7-results.md#r34-first)**  개발용 CLI와 로컬 0.8B 모델로 공개 6/6, 심볼 조회 10/10, 편집 9/10, 열세 번째 신규 과제 첫 시도 10/10을 기록했다. 심볼 편집 한 건은 JSON 형식 오류로 종료됐다. 구현 담당자가 출제했고 별도 출제자 검토는 없었다. [열두 번째 회귀](m7-results.md#r34) 10/10은 신규 성적에서 제외했다. 워크스페이스 327건 통과, 실패 0건, 기본 제외 17건이다. R34 개발용 CLI는 R33 ZIP에 포함되지 않는다.

[R33 실측](m7-results.md#r33)에서 [Windows 패키지](#r33-배포-후보)의 CLI로 공개 6/6, 심볼 조회 10/10, 편집 9/10, 신규 6/10을 기록했다. 수정 제안 반복과 한도 소진 2건, 자동 승인 거부 1건, 재질문 1건이 모두 파일 변경 전에 끝났다. 신규 기준 8/10에 미달했다. [회귀 기록 검사](../scripts/evaluate/test-replay-coding.mjs)는 열 묶음의 최초 기록과 회귀 결과의 출시 판정 제외를 확인했다. 근거는 `target/R33-archive-test.log`다.

[열한 번째 첫 평가](m7-results.md#열한-번째-묶음의-첫-실측)는 R31 디버그 CLI에서 공개 6/6, 심볼 조회·편집 각각 10/10, 신규 6/10이었다. 미완료 네 건은 모두 파일 변경 전 종료됐다. 당시 신규 기준 8/10에 미달했다.

[R32b 열한 번째 묶음 회귀](m7-results.md#2026-12-13--r32b-열한-번째-묶음의-회귀)는 10/10이었다. 모의 수정 검토 28건과 함수 수정 2건도 통과했다. 첫 평가 점수는 유지한다.

R32e에서는 [모의 접수](dumbagent-deferred-acceptance-plan.md#m15-07)의 승인 버전과 중복 판정 기준을 분리했다. CLI 단독 빌드와 데스크톱이 JSON 필드 순서에 따라 같은 초안을 다른 요청으로 볼 수 있었다. 중첩 객체까지 키를 정렬하고, 보존된 이전 초안의 요청 키로 접수와 늦게 도착한 영수증을 대조한다. 이전 초안이 사라져 해시만 있으면 당시 키 순서를 복원할 수 없다. 수정을 포함한 [R33 배포 후보](#r33-배포-후보)에서 이전 두 빌드의 자료로 확인했다.

| 개발 PC 검사 | 결과 | 기록 |
| --- | --- | --- |
| 워크스페이스 | 초안 시험 8건 포함 321건 통과, 실패 0건, 기본 제외 17건 | `target/R32e-workspace.log` |
| Clippy | 런타임과 데스크톱의 모든 대상에 경고를 오류로 적용해 통과 | `target/R32e-lint.log` |
| SQLite 연결 두 개의 동시 접수 | 20회 모두 모의 공급자 호출 1회, 의도 1건, 영수증 1건 | `target/R32e-two-clients.log` |
| [앱 간 검사](../apps/desktop/src/interop/drafts.rs) | 기본 제외 항목 중 한 건을 별도 실행했다. 같은 폴더의 CLI는 데스크톱 검토 중 승인 전에 차단됐다. 검토 종료 후 동일 요청을 재전송하지 않았다. | `target/R32e-interop.log`, `target/R32e-solo-desktop.log` |

앱 간 시험은 워크스페이스 빌드로 한 번, 별도 빌드한 CLI `EC7EDE08135EAC8CA4A878E92019E4B0E3C92A2766208FC0AA7AC062261F6BB4`로 세 번 통과했다. CLI는 실제 프로세스이고 데스크톱은 브리지에 합성 입력을 전달했다. 외부 계정이나 보이는 창을 사용하지 않았다. R32b의 자율 코딩 실측과 빌드를 구분한다.

[Windows 검사](../scripts/verify-windows.ps1)의 `Test-DraftInterop`을 추가로 두 CLI에서 각각 실행해 한 건씩 통과하고 시험 전후 실행 파일 해시가 유지됨을 확인했다. 워크스페이스 CLI 해시는 `5BCC458CA05CD42B9F437F00ECCCE51067A5FCF6C6A7FD9A657FC0D420F0F541`이다. R32e 단독 CLI에서 모의 수정 검토 28건도 다시 통과했다. 기록은 `target/R32e-review.log`에 있다. 이번 회차에는 Windows 검사 스크립트 전체를 실행하지 않았다.

[열 번째 첫 평가](m7-results.md#열-번째-묶음의-첫-실측)는 R30 디버그 CLI에서 공개 6/6, 심볼 조회·편집 각각 10/10, 신규 7/10이었다. [데스크톱 브리지](m7-results.md#cli-작업을-데스크톱에서-다시-열기)에서 공개 세션 여섯 개를 열어 CLI 이벤트 240건을 대조했다. [GPUI 장기 세션](m9-results.md#2026-12-13-장기-세션-그리기)은 숨은 창에서 입력과 전환 시간의 초기 목표를 충족했다.

기존 문항의 실모델 회귀는 [R30 아홉 번째 묶음](m7-results.md#아홉-번째-묶음의-r30-회귀)에서 9/10, [R31 열 번째 묶음](m7-results.md#열-번째-묶음의-r31-회귀)에서 10/10이었다. 두 회귀 모두 출시 점수에서 제외한다. R31 워크스페이스 시험은 313건 통과, 실패 0건, 기본 제외 16건이었다. 이 중 데스크톱 연동 5건은 별도 실행해 통과했다. 코어·데스크톱 Clippy와 모의 수정 검토 23건도 통과했다.

[아홉 번째 첫 평가](m7-results.md#아홉-번째-묶음의-첫-실측)는 R28 디버그 CLI에서 공개 6/6, 심볼 조회·편집 각 10/10, 신규 7/10이었다. 세 미완료 과제에서는 파일을 변경하지 않았다. 이 CLI는 아래 배포 ZIP에 포함되지 않았다.

한글이 섞인 영문 대소문자와 유니코드 공백 처리를 보강한 R29의 [같은 문항 회귀](m7-results.md#아홉-번째-묶음의-회귀)는 8/10이었다. 신규 과제 기준에는 첫 평가만 반영한다. R29의 워크스페이스 시험은 311건 통과, 실패 0건, 기본 제외 15건이었다. 코어 Clippy와 모의 수정 검토 18건도 통과했다.

### 12월 13일 자율 코딩 재검증

문자열 위치와 대소문자 비교, 기본값 우선순위의 증거를 대조하도록 수정했다. 코어 84건을 포함한 워크스페이스 291건과 Clippy 검사를 통과했다. 릴리스 CLI `CFB3900EA0243064A939740284F26C1B6B8D5FBC9FAB21A6EE478D42F8841F41`와 0.8B CUDA 모델로 다섯 번째 묶음의 회귀 9/10, 공개 6/6, 심볼 조회·편집 각 10/10, 여섯 번째 묶음의 신규 4/10을 확인했다. 신규 실패 여섯 건은 모두 파일 변경 전에 끝났다. [코딩 평가와 실패 원인](m7-results.md)

빈 배열과 정수 배율 증거를 추가한 CLI로 여섯 번째 묶음의 회귀 6/10을 확인했다. 세 건을 새로 해결했고, 단계적 수치 경계 수정 한 건이 새로 차단됐다. `&&` 검사의 범위를 좁힌 다음 빌드에서는 공개 A05의 두 단계 수정을 모의 모델과 0.8B CUDA 모두에서 확인했다. [회귀와 재검증 기록](m7-results.md)

구분자 뒤 원문과 빈 설정값 처리를 보강한 뒤 여섯 번째 묶음의 디버그 빌드 회귀가 9/10으로 올라갔다. 단계적 수치 수정도 실제 모델로 확인했다. 마지막 문항의 정규식 제안은 별도 동작 검사 6건을 통과했지만 자동 검토에 등록한 코드와 달라 적용이 거부됐다. 이 결과는 기존 문항의 회귀 실측이며, 신규 기준 8/10을 다시 판정해야 한다. [회귀 점수와 미완주 원인](m7-results.md)

릴리스 프로필 CLI에서 0.8B CUDA 공개 6/6과 심볼 조회·편집 각 10/10을 다시 확인했다. 일곱 번째 신규 평가에서는 두 문항의 수정 응답 형식 실패를 기록했고 세 번째 문항 실행 중 이 회차가 중단됐다. 전체 점수는 미판정이다. [사전 검사와 첫 시도 기록](m7-results.md#일곱-번째-묶음의-첫-시도-중단)

여덟 번째 첫 평가에서는 공개 6/6, 심볼 조회·편집 각 10/10과 신규 6/10을 기록했다. 이어 목록의 조건과 리터럴 문자열 치환을 보강하고, 복수 검색에 필요한 원문과 승인 흐름을 검증했다. 후속 소스의 전체 워크스페이스 시험은 307건 통과, 실패 0건, 기본 실행 제외 15건이었다. 기록은 `target/R25-workspace-isolated.log`에 있다. [신규 평가](m7-results.md#여덟-번째-묶음의-첫-실측) · [복수 검색 회귀](searxng-results.md#복수-검색-회귀-검증)

후속 디버그 CLI로 같은 여덟 번째 묶음의 실모델 회귀 8/10을 확인했다. 목록 개수와 줄바꿈 처리 두 과제를 추가로 해결했고, 남은 두 과제에서 파일 변경은 0건이었다. 이 회차는 신규 과제 성적에서 제외한다. [회귀 결과](m7-results.md#여덟-번째-묶음의-첫-실측)

### 12월 15일 Windows 실험판

#### R44 배포 후보

2026-12-15 KST · 현재 개발 PC에서 독립 폴더 사전 검사(C3)를 마쳤다. 새 PC 인수와 실제 계정 연동은 보류 상태다.

`DumbAgent-0.1.0-experimental-release-win-x64-20261215-223208.zip`은 22,127,184바이트다. 기준 커밋은 `f8e91555ad77b0bb106f012aae71818ffdd33dbc`이며 R44까지의 미커밋 변경을 포함한다. `build.json`의 `uncommitted_changes`는 `true`다. 서명과 정식 출시 승인은 없으며 러너, 모델과 사용자 설정을 포함하지 않는다. ZIP에 담긴 안내서에서 R43을 지칭하는 검증 결과는 이전 빌드에만 적용된다.

| 파일 | SHA-256 |
| --- | --- |
| ZIP | `753BD8CD877B08E81F298AABCF8F37DE0BCF9A8B2C7972A6945F0D1B78E87DE0` |
| dumbagent.exe | `69E91E89CBEBDF4D128DAA7BB6E36431D9DCA97DEA038667FCF70DC75F2DF931` |
| dumbagent-desktop.exe | `1452206864F45833C21A218178AD8BCFFEEC40AB0CC1E3233C892F767F06310D` |
| 별도 CPU 러너 | `796D4D7DA9922B9F007FB215BC28ED1E16CDF7AFC81B23E05745FA98D78BA7C4` |
| 별도 CUDA 러너 | `D8F57803833D9A22E9788C22E8AC0F74B70C7B2C18E3309DBC434BF87930DA55` |
| multimodal.json | `E5440C877C0AF9E1260D8AFA748F7263A08CE5315D6254A343962FEE77993464` |
| 모델 설정에 기록한 Qwen3.5 0.8B | `BD258782E35F7F458F8ACED1ADC053E6E92E89BC735BA3BE89D38A06121DC517` |

| 사전 검사 | 결과 | 로컬 근거 |
| --- | --- | --- |
| 압축 전후 대조 | SHA256SUMS의 20개 파일 일치, 목록 밖 파일 0개. 빌드 기록의 기준 커밋과 Cargo.lock 대조 완료 | `target/R44-zip-checked.json` |
| CLI와 숨은 GPUI 창 | 개발 도구 경로를 제외한 상태에서 도움말, 러너 누락 진단, 한글 경로 검색, 이력·요약, 예약 상태, 백업·복원·분기와 진단 내보내기 통과. 100% 배율, 두 짧은 세션에서 20회 측정한 입력·세션 전환 그리기 p95는 각각 0.7908ms와 42.561ms | `target/R44-package.log`, `target/package/verify/85d4e88ea7584dfabd943b1f96000c56/gpui-smoke.log` |
| 이전과 복구 | 구버전 20261212-190931의 이력 5건과 예약 1건 이전. 구버전 복구·분기 성공, 원본 유지 | `target/R44-package-upgrade.log` |
| 예약 중복 방지 | R36 원장과 새 원장에서 각각 저장 실패 2회 후 복원본과 원본의 완료 상태 일치. 도구 실행 이력 1건, 추가 실행과 미결 연결 0건. 복원본 처리 중 원본 보존, 시험 후 백업 보존 | `target/R44-cli-upgrade.json`, `target/R44-cli-fresh.json` |
| 모의 접수 이전 | R31·R32c 각각 이력 10건과 재대조 3회 확인. DB 6개에서 의도·영수증 각 1건과 최초 요청 키 유지 | `target/R44-draft-zip.json`, `target/R44-draft-solo.json`과 각각의 `-audit.json` |
| 로컬 앱 연동 | 패키지 CLI와 데스크톱 디버그 시험 프로그램을 사용한 회귀 6/6. 공개 코딩 이력 재열기는 기존 R41 실행의 DB 복사본을 사용 | `target/R44-local-interop.log` |
| CPU 대화 | 두 턴 뒤 앱을 재시작하고 같은 세션에서 세 번째 턴 성공. 합성 파일명 정확히 일치 3/3, 이력 15건, 앱 소유 러너 2개 회수. 별도 CLI가 종료된 후 기존 시험 서버의 PID와 응답 유지. 보조 대화의 ‘한글별’ 정확 일치 확인 | `target/R44-package-chat.log` |
| 로컬 읽기 전용 조사 | 합성 파일 세 개의 첫 줄을 근거·답변과 대조했다. 순차 3/3, 병행 3/3, 조사별 도구 1회와 예산 내 정산 확인. 각각 25.99초와 23.76초로 한 쌍만 측정했다. | `target/local-delegate-j6nTWc/results.json` |

워크스페이스 기본 시험 347건 통과, 실패 0건, 기본 제외 20건이다. 포맷과 전체 대상 Clippy도 통과했다. 근거는 `target/R44-all-tests.log`와 `target/R44-clippy.log`다.

개발 도구를 제외한 PATH로 실행해도 현재 PC에 설치된 DLL과 사용자 환경은 남는다. 보이는 창, 다른 사용자와의 데이터 분리, 개발 도구 없는 새 환경은 확인하지 않았다. R41 개발용 CLI의 신규 자율 코딩 점수를 이 ZIP의 성적으로 사용하지 않는다.

#### R43 배포 후보

2026-12-15 KST · 현재 개발 PC에서 독립 폴더 사전 검사(C3)를 마쳤다. 새 PC 인수와 실제 계정 연동은 보류 상태다.

`DumbAgent-0.1.0-experimental-release-win-x64-20261215-220236.zip`은 22,118,824바이트다. 기준 커밋은 `f8e91555ad77b0bb106f012aae71818ffdd33dbc`이며 R42까지의 미커밋 변경을 포함한다. `build.json`의 `uncommitted_changes`는 `true`다. 서명과 정식 출시 승인은 없으며 러너, 모델과 사용자 설정을 포함하지 않는다. ZIP에 담긴 안내서에서 R39를 지칭하는 검증 결과는 이전 빌드에만 적용된다.

| 파일 | SHA-256 |
| --- | --- |
| ZIP | `C5115B8A5D70F00302022E87BA3687ED5906FE38E1650D5AD9A6CB71BEDA76B8` |
| dumbagent.exe | `1083A6D327996D88400934544E91B5D229B87D84F6464B4A35AE0E6699B47270` |
| dumbagent-desktop.exe | `A95EF49390192733A9697ECB994FADA70FBB5172E7890C25C3D8E72A05569B6B` |
| 별도 CPU 러너 | `796D4D7DA9922B9F007FB215BC28ED1E16CDF7AFC81B23E05745FA98D78BA7C4` |
| 별도 CUDA 러너 | `D8F57803833D9A22E9788C22E8AC0F74B70C7B2C18E3309DBC434BF87930DA55` |
| multimodal.json | `E5440C877C0AF9E1260D8AFA748F7263A08CE5315D6254A343962FEE77993464` |
| 모델 설정에 기록한 Qwen3.5 0.8B | `BD258782E35F7F458F8ACED1ADC053E6E92E89BC735BA3BE89D38A06121DC517` |

| 사전 검사 | 결과 | 로컬 근거 |
| --- | --- | --- |
| 압축 전후 대조 | SHA256SUMS의 20개 파일 일치, 목록 밖 파일 0개. 빌드 기록의 기준 커밋과 Cargo.lock 대조 완료 | `target/R43-zip-checked.json` |
| CLI와 숨은 GPUI 창 | 개발 도구 경로를 제외한 상태에서 도움말, 러너 누락 진단, 한글 경로 검색, 이력·요약, 예약 상태, 백업·복원·분기와 진단 내보내기 통과. 100% 배율, 두 짧은 세션에서 20회 측정한 입력·세션 전환 그리기 p95는 각각 2.3069ms와 22.5263ms | `target/R43-package.log`, `target/package/verify/5750653e1b6e42289d13903246d1bcb8/gpui-smoke.log` |
| 이전과 복구 | 구버전 20261212-190931의 이력 5건과 예약 1건 이전. 구버전 복구·분기 성공, 원본 유지 | `target/R43-package-upgrade.log` |
| 예약 중복 방지 | R36 원장과 새 원장에서 각각 저장 실패 2회 후 복원본과 원본의 완료 상태 일치. 도구 실행 이력 1건, 추가 실행과 미결 연결 0건. 복원본 처리 중 원본 보존, 시험 후 백업 보존 | `target/R43-cli-upgrade.json`, `target/R43-cli-fresh.json` |
| 모의 접수 이전 | R31·R32c 각각 이력 10건과 재대조 3회 확인. DB 6개에서 의도·영수증 각 1건과 최초 요청 키 유지 | `target/R43-draft-zip.json`, `target/R43-draft-solo.json`과 각각의 `-audit.json` |
| 로컬 앱 연동 | 패키지 CLI와 데스크톱 디버그 시험 프로그램을 사용한 회귀 6/6. 공개 코딩 이력 재열기는 기존 R41 실행의 DB 복사본을 사용 | `target/R43-local-interop.log` |
| CPU 대화 | 두 턴 뒤 앱을 재시작하고 같은 세션에서 세 번째 턴 성공. 합성 파일명 정확히 일치 3/3, 이력 15건, 앱 소유 러너 2개 회수. 별도 CLI가 종료된 후 기존 시험 서버의 PID와 응답 유지. 보조 대화의 ‘한글별’ 정확 일치는 실패 | `target/R43-package-chat.log` |
| 로컬 읽기 전용 조사 | 합성 파일 세 개의 첫 줄을 근거·답변과 대조했다. 순차 3/3, 병행 3/3, 조사별 도구 1회와 예산 내 정산 확인. 각각 22.68초와 22.47초로 한 쌍만 측정했다. | `target/local-delegate-0ivjpf/results.json` |

개발 도구를 제외한 PATH로 실행해도 현재 PC에 설치된 DLL과 사용자 환경은 남는다. 보이는 창, 다른 사용자와의 데이터 분리, 개발 도구 없는 새 환경은 확인하지 않았다. R41 개발용 CLI의 신규 자율 코딩 점수를 이 ZIP의 성적으로 사용하지 않는다.

#### R39 배포 후보

2026-12-15 KST · 현재 PC의 독립 폴더에서 C3 사전 검사를 통과했다. 개발 도구가 없는 새 Windows 환경은 보류했다.

`DumbAgent-0.1.0-experimental-release-win-x64-20261215-053308.zip`은 22,086,349바이트다. 커밋 `f8e91555ad77b0bb106f012aae71818ffdd33dbc`에서 빌드한 서명 없는 Windows x64 실험판이다. `build.json`의 미커밋 변경과 정식 출시 승인 값은 모두 `false`다. ZIP에 포함된 안내서는 빌드 시점의 사본이므로 이전 후보를 가리킨다. 이 ZIP에는 별도 러너, 모델, 설정이 포함되지 않는다.

| 파일 | SHA-256 |
| --- | --- |
| ZIP | `364B548A0CA023F8BBBD579A34D6F091D2569EF600E290CBFC1089678E6CEE45` |
| dumbagent.exe | `4878689462824DD8A258F816291BC5705BB1ED31C8163CA57EEC5BBAA8BB91F4` |
| dumbagent-desktop.exe | `BB1D18486938213AC274F151AA77C63E795D8B8ADA1A865C19126232FFB2C60D` |
| 별도 CPU DumbRunner.exe | `796D4D7DA9922B9F007FB215BC28ED1E16CDF7AFC81B23E05745FA98D78BA7C4` |
| 별도 multimodal.json | `E5440C877C0AF9E1260D8AFA748F7263A08CE5315D6254A343962FEE77993464` |
| 설정에 명시된 Qwen3.5 0.8B 모델 | `BD258782E35F7F458F8ACED1ADC053E6E92E89BC735BA3BE89D38A06121DC517` |

| 개발 PC 검사 | 결과 | 로컬 근거 |
| --- | --- | --- |
| 압축 원본과 해제본 | 해시 목록의 파일 20개 일치, 목록 밖 파일 0개. 기준 커밋과 Cargo.lock 일치 | `target/R39-zip-checked.json` |
| 독립 폴더 | 도구 경로를 제외한 환경에서 한글 검색·이력·요약·예약 상태·백업·복원·분기·진단 성공. 숨은 GPUI 창 100% 배율에서 입력과 세션 전환 각 20회, p95 각각 0.8569ms와 28.8578ms | `target/R39-package.log`, `target/package/verify/266944bb0ab440dab4a405e5a93a46b1/gpui-smoke.log` |
| 예약 저장 실패와 복원 | R36에서 만든 원장과 신규 원장 각각 완료 결과 저장과 첫 복구 저장을 실패시켰다. 원장별로 복원본과 원본에서 같은 세션의 완료를 확인했다. 파일 목록 조회 이력 1건, 추가 실행 0건, 미결 연결 0건. 다음 회차는 하루 뒤였다. 복원본 처리 시 원본 DB와 시험 후 백업 DB의 해시가 유지됐다. | `target/R39-cli-upgrade.json`, `target/R39-cli-fresh.json` |
| 구버전 복구 | 20261212-190931의 이력 5건과 예약 1건 이전. 구버전 복구·분기 성공, 원본 보존 | `target/R39-package-upgrade.log` |
| 모의 접수 | R31과 R32c 각각 저장 이력 10개 확인, 이전 후 대조 3회씩. DB 6개에 각각 의도·영수증 1건과 최초 요청 키 유지 | `target/R39-draft-zip.json`, `target/R39-draft-solo.json` 및 각각의 `-audit.json` |
| 로컬 연동 | 패키지 CLI와 디버그 데스크톱 시험 프로그램의 로컬 연동 6/6. 동시 모의 접수와 승인 취소 포함 | `target/R39-local-interop.log` |
| CPU 대화 | 두 턴 후 재시작해 같은 세션의 세 번째 응답 수신. 합성 파일명 3/3 일치, 이력 15건 확인, 자식 러너 2개 회수 | `target/R39-package-chat.log` |
| 기존 시험 서버 | 보조 CLI에서 응답 수신 및 종료 뒤 같은 서버 PID와 상태 조회 성공. 요청한 ‘한글별’과 답변의 정확한 일치는 실패 | 같은 대화 로그의 `attachments` |

워크스페이스 기본 시험 335건 통과, 실패 0건, 기본 제외 19건이다. 별도 연동 시험의 첫 실행에 실서버 검색 시험이 포함돼 환경 변수 확인에서 1건 실패했다. 검색을 보내기 전이었다. 로컬 6건을 이름으로 지정해 전부 통과했다. 근거는 `target/R39-workspace.log`와 `target/R39-interop-package.log`, `target/R39-local-interop.log`다.

R36과 CLI 해시가 달라 R39에서 자율 코딩을 다시 측정했다. 공개 6/6, 심볼 조회 10/10, 편집 9/10, 열다섯 번째 신규 과제 4/10으로 자율 수정 수치 기준에 미달했다. 실제 ZIP을 대조한 `target/R39-package-coding.json`의 `codingCriteriaMet`은 `false`다. 지정 HTTPS 검색 서버, 실제 계정 및 새 PC 시험은 보류했다. [과제별 근거](m7-results.md#r39)

### 12월 14일 Windows 실험판

#### R36 배포 후보

`target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261214-005457.zip`은 22,088,020바이트다. [창을 닫을 때 작업이 끝나지 않는 문제](m9-results.md#stream-close)를 수정했다. [개발 PC 사전 검사](dumbagent-deferred-acceptance-plan.md#m16-08)를 통과했다. ZIP 안의 인수 계획은 빌드 당시 R35 기록을 담고 있다. 현재 ZIP의 해시와 검사 결과는 아래 표와 ZIP 옆의 `.verification.md`를 기준으로 한다.

| 대조 대상 | SHA-256 |
| --- | --- |
| ZIP | `004D746B75F751B8387C18C0DA0C7BDD00551D355F2B772CC732976E08D89062` |
| dumbagent.exe | `4BFC37107EADA03B15FA9F461CD70BE153B3BFFE9A93A2F9625DC8E5AD493D44` |
| dumbagent-desktop.exe | `33ED1722597C88CB4CC647155696BE840DE2329D018A3D1671BF3A034D2C651A` |
| 별도 CPU DumbRunner.exe | `796D4D7DA9922B9F007FB215BC28ED1E16CDF7AFC81B23E05745FA98D78BA7C4` |
| 별도 Qwen3.5-0.8B-Q4_K_M.gguf | `BD258782E35F7F458F8ACED1ADC053E6E92E89BC735BA3BE89D38A06121DC517` |
| 개발 PC의 별도 multimodal.json | `E5440C877C0AF9E1260D8AFA748F7263A08CE5315D6254A343962FEE77993464` |

러너·모델·설정은 ZIP에 없다. 새 장치용 설정의 경로를 수정한 뒤 해시를 별도로 기록한다.

| 검사 | 개발 PC 독립 폴더 결과 | 로컬 근거 |
| --- | --- | --- |
| 압축 원본과 해제본 | SHA256SUMS의 파일 20개 일치. 목록 밖 파일 0개 | target/R36-zip-checked.json, target/R36-package.log |
| CLI와 숨은 GPUI | 검색·이력·요약·예약 상태·백업·복원·분기·진단 성공. 배율 100%에서 짧은 세션 2개로 입력과 전환 각 20회, p95 각각 0.7941ms와 31.9465ms | target/R36-package.log, target/package/verify/5df4158f90714268831c7bcc45b1d95f/gpui-smoke.log |
| CPU 대화 | 첫 두 턴 뒤 재시작해 같은 세션의 세 번째 응답 확인. 합성 파일명 3/3 일치, 이력 15건 대조, 자식 러너 2개 모두 종료 | target/R36-package-chat.log |
| 기존 시험 서버 | 보조 CLI의 대화 1턴과 종료 후 같은 PID에서 상태 조회 성공. 요청한 ‘한글별’과 답변의 정확한 일치는 실패 | target/R36-package-chat.log |
| 이전과 복구 | 구버전 20261212-190931의 이력 5건과 예약 1건 이전. 구버전 복구와 분기 성공, 원본 해시 보존 | target/R36-package-upgrade.log |
| 합성 초안 이전 | R31 ZIP과 R32c 단독 CLI에서 각각 1건 접수 후 R36에서 세 번씩 중복 대조했다. 추가 접수 0건, DB 6개에서 각각 최초 의도·영수증 1건 및 요청 키 보존 | target/R36-draft-zip.json, target/R36-draft-solo.json 및 각 -audit.json |
| 자율 코딩 | 동일 CLI의 R35 기록 대조. 공개 6/6, 심볼 조회 10/10, 편집 9/10, 열네 번째 신규 과제 10/10. retry_limit 편집은 JSON 오류로 실패 | target/R36-package-coding.json |
| CLI 연동 | 패키지 CLI와 디버그 데스크톱 시험 프로그램의 로컬 연동 6/6 | target/R36-interop-package.log |

[실제 모델 중지·닫기](m9-results.md#stream-close)는 디버그 시험 프로그램에서 실행했다. 두 턴의 취소 이력, 잠금 해제, 자식 러너 종료를 확인했다. R36 패키지 자체의 창 시험에서는 짧은 세션의 전환·입력과 승인 취소를 확인했다. 보이는 창에서의 물리 입력과 새 PC 인수는 남아 있다.

[패키지 검사](../scripts/evaluate/Confirm-PackageCoding.ps1)에서 CLI가 [R35 실측](m7-results.md#r35)에 사용한 파일과 같음을 확인했다. 같은 평가 원본을 사용했고 신규 평가 횟수를 늘리지 않았다. 이 파일은 서명 없는 v0.1.0 실험판이다.

### 12월 13일 새 실험판 패키지

#### R35 배포 후보

2026-12-13에 만든 `target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-235326.zip`의 [C3 사전 검사](dumbagent-deferred-acceptance-plan.md#m16-08)를 14일까지 개발 PC의 독립 폴더에서 진행했다. 22,078,086바이트인 서명 없는 실험판이다. ZIP에 포함된 안내서는 빌드 당시 사본이며 이전 R33 기록이 있다. 이번 파일의 결과는 ZIP 옆의 `.verification.md`와 아래 표에서 확인한다.

| 대조 대상 | SHA-256 |
| --- | --- |
| ZIP | `BC282BC0B4859414F929FFA09C589F9C1AC4E45E0FCCDB4BC0E0666D71B2FAA8` |
| dumbagent.exe | `4BFC37107EADA03B15FA9F461CD70BE153B3BFFE9A93A2F9625DC8E5AD493D44` |
| dumbagent-desktop.exe | `ECE7E0A7AB6ECA5D450FC71B1CA9C4CA5696D37F86F64E14A1A49A2E5943FB5B` |
| 별도 CPU DumbRunner.exe | `796D4D7DA9922B9F007FB215BC28ED1E16CDF7AFC81B23E05745FA98D78BA7C4` |
| 별도 Qwen3.5-0.8B-Q4_K_M.gguf | `BD258782E35F7F458F8ACED1ADC053E6E92E89BC735BA3BE89D38A06121DC517` |
| 별도 multimodal.json | `E5440C877C0AF9E1260D8AFA748F7263A08CE5315D6254A343962FEE77993464` |

러너·모델·설정은 ZIP에 없다. 새 장치용 설정의 경로를 수정한 뒤 해시를 별도로 기록한다.

| 검사 | 개발 PC 독립 폴더 결과 | 로컬 근거 |
| --- | --- | --- |
| 압축 원본과 해제본 | SHA256SUMS의 파일 20개 일치. 목록 밖 파일 0개 | target/R35-zip-checked.json, target/R35-package.log |
| CLI와 숨은 GPUI | 검색·이력·요약·예약 상태·백업·복원·분기·진단 성공. 배율 100%에서 짧은 세션 2개로 입력과 전환 각 20회, p95 각각 0.8348ms와 18.0265ms | target/R35-package.log, target/package/verify/6386abb43c9746a5932de99547ba6539/gpui-smoke.log |
| CPU 대화 | 첫 두 턴 뒤 재시작해 같은 세션의 세 번째 응답 확인. 합성 파일명 3/3 일치, 이력 15건 대조, 자식 러너 2개 모두 종료 | target/R35-package-chat.log |
| 기존 시험 서버 | 보조 CLI의 대화 1턴과 종료 후 같은 PID에서 상태 조회 성공. 요청한 ‘한글별’과 답변의 정확한 일치는 실패 | target/R35-package-chat.log |
| 이전과 복구 | 구버전 20261212-190931의 이력 5건과 예약 1건 이전. 구버전 복구와 분기 성공, 원본 해시 보존 | target/R35-package-upgrade.log |
| 합성 초안 이전 | R31 ZIP과 R32c 단독 CLI에서 각각 1건 접수 후 R35에서 세 번씩 중복 대조했다. 추가 접수 0건, DB 6개에서 각각 최초 의도·영수증 1건 및 요청 키 보존 | target/R35-draft-zip.json, target/R35-draft-solo.json 및 각 -audit.json |

[패키지와 평가 기록 대조](../scripts/evaluate/Confirm-PackageCoding.ps1) 결과는 `target/R35-package-coding.json`에 있다. 디버그 데스크톱 시험 프로그램과 패키지 CLI의 로컬 연동 6건도 통과했다. 공개 이력 다시 열기와 모의 초안 동시 접수를 포함한다. 근거는 `target/R35-interop-local.log`다.

[서버 연결 시험](windows-package.md)에서는 `-CheckAttach`로 서로 다른 홈과 프로젝트를 사용했다. 별도 홈과 프로젝트에서 두 번째 CLI를 기존 시험 서버에 연결했다. 응답과 정상 종료를 확인했고 CLI가 닫힌 뒤에도 서버 PID가 같고 상태 조회가 성공했다. 다만 답변은 요청한 ‘한글별’과 정확히 일치하지 않았다. 이 결과는 개발 PC에서 확인한 서버 유지 동작만 뒷받침한다. 새 PC에서 C4–C10을 통과했다는 의미는 없다.

[초안 호환성 검사](dumbagent-deferred-acceptance-plan.md#m15-07)에서 두 경로 각각 저장 이력 10건과 세 차례 대조를 확인했다. R31 자료만 이전 요청 키의 연결을 사용했다. 실제 계정과 통신하지 않았다. 구버전 복구 시험 첫 실행에서는 작업 폴더 변경으로 상대 경로 로그 저장에 실패했다. 새 시험 폴더와 절대 로그 경로로 다시 실행한 결과를 표에 기록했다.

#### R33 배포 후보

`target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-222211.zip`은 22,054,519바이트다. [C3 사전 검사](dumbagent-deferred-acceptance-plan.md#m16-08)를 통과한 서명 없는 실험판이다. ZIP 옆의 `.verification.md`에는 별도 러너·모델 해시와 개발 PC의 검사 기록이 있다. 패키지 안의 안내서는 빌드 시점의 사본이다. [초안 이전 절차](windows-package.md#초안과-모의-영수증-이전)는 저장소에서 확인한다.

| 대조 대상 | SHA-256 |
| --- | --- |
| ZIP | `24373E389519026C5D3C1EA78CFAF19CA4EF3406D9462150D099346FBCFF6F94` |
| dumbagent.exe | `A4E6C57C58223FF09997277DEA2B4684D95DE15C4E1657DDB4E1132161A13957` |
| dumbagent-desktop.exe | `9FD2C574CFAA3B9E92EDB356038F0235FBA226AC396BCF9AA6188F8EF50E4BBA` |

독립 폴더에서 압축 전후 파일 20개를 대조했다. CLI, 숨은 GPUI 창의 입력·세션 전환 각 20회, CPU 대화와 재개 3턴, 이력 15건, 자식 러너 2개의 종료를 확인했다. 입력 p95는 0.7646ms, 전환 p95는 18.1759ms였다. 구버전 이력 5건과 예약 1건을 옮긴 뒤 원본 해시 보존, 복구와 분기를 검증했다. 근거는 `target/R33-zip-checked.log`, `target/R33-package.log`, `target/R33-package-chat.log`, `target/R33-package-upgrade.log`에 있다.

[초안 이전 시험](../scripts/test-draft-upgrade.ps1)은 R31 ZIP과 R32c 단독 CLI의 합성 자료를 각각 R33으로 이전한다. 경로별 모의 접수 1회, 추가 접수 0회, 대조 3회, 저장 이력 10개의 비공개 처리 확인을 마쳤다. [원장 검사](../scripts/audit-draft-upgrade.mjs)에서 두 경로의 DB 총 6개에 의도와 영수증이 각각 한 건이며 최초 요청 키가 유지됐다. R31 경로만 이전 키 연결을 사용했다. 실시간 미리보기와 표준 오류의 노출 여부, 실제 서비스와 새 Windows PC는 이 시험 범위에서 제외했다.

#### R31 배포 후보

`target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-210500.zip`은 22,032,334바이트다. ZIP과 같은 폴더에 `.zip.sha256`과 `.verification.md`를 뒀다. [인수 계획 C3](dumbagent-deferred-acceptance-plan.md#m16-08)의 개발 PC 사전 검사를 통과했다. 내장 문서는 빌드 시점의 사본이며 이후 시험 기록은 저장소 문서에 남긴다.

| SHA-256 대조 대상 | 값 |
| --- | --- |
| ZIP | `3AD7903A2D43B3629CF7D114716B9F5A26E9E57A6AE3999D3E90056332E9B65B` |
| 압축 해제한 CLI | `3B374202913089C5E8332E60F6D12C4D6B959FE82AD20A7E5E987A84CFAC2FB6` |
| 압축 해제한 데스크톱 | `94CC8EB238C35F3EAD5868B1E05F22966BE7359ADA8940EFB1536104E8012529` |

개발 PC의 독립 폴더에서 파일 20개와 CLI 검색·이력·요약·예약 상태·백업·복원·분기·진단을 확인했다. 압축 원본의 파일 목록도 일치했다. 숨은 GPUI 창의 짧은 세션 두 개에서 입력 p95는 0.726ms, 전환 p95는 18.9564ms였다. 구버전 이력 5건과 예약 1건 이전, 구버전 복구, 분기와 원본 해시 보존을 확인했다. 별도 CPU 모델로 재시작 전후 합성 파일명을 3회 모두 정확히 답했고 이력 15건이 일치했다. 앱이 시작한 러너 두 개는 모두 종료됐다.

근거는 `target/R31-zip-checked.log`, `target/R31-package.log`, `target/R31-package-upgrade.log`, `target/R31-package-chat.log`에 있다. 새 PC 인수와 실제 화면 검증은 남아 있다. 이 ZIP은 서명하지 않은 실험판이며 러너와 모델은 별도로 필요하다. 디버그 CLI의 자율 코딩 점수는 이 ZIP에 적용하지 않는다.

#### 이전 배포 후보

`target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-183235.zip`의 SHA-256은 `6B898773F6D63BFE8084E5CD2DFFE5AF6366044B2762447E2437C224CC064391`이다. 개발 도구를 PATH에서 제외한 독립 폴더에 풀어 파일 20개의 해시, CLI 검색·이력·요약·예약·백업·복원·분기·진단과 숨은 GPUI를 확인했다. 압축 해제한 CLI `00EC10748FB1F9274C4F181BCE7A6C77A457FF301CB9DC876550C94BE95AE902`로 이전 패키지 이력 5건과 예약 1건을 이전했다. 구버전 복구와 분기가 성공했고 원본 해시가 일치했다. 기록은 `target/R25-package.log`와 `target/R26-package-upgrade.log`에 있다.

같은 ZIP의 0.8B CPU 대화에서 앱 재시작 전 두 턴과 재개 후 한 턴이 성공했다. 세 턴의 이력 15건과 두 자식 러너의 종료를 확인했다. 개발 PC의 CIM 조회가 거부돼 프로세스 검사는 PowerShell 7의 `Get-Process`로 재실행했다. 기록은 `target/R26-package-chat-checked.log`에 있다.

`target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-130558.zip`의 SHA-256은 `74FAEC43AAF0AF232E568601338A21CC9F8A4CD325AE0B715ABB67B408E5BE6D`다. 현재 PC의 독립 폴더에서 파일 20개의 해시, 한글 경로의 CLI, 숨은 GPUI 창의 실행과 종료를 확인했다. 이전 패키지의 이력 5건과 예약 1건을 이전했고 분기·복원과 원본 불변을 확인했다. 실제 0.8B CPU 대화를 세 턴 수행하며 재시작 뒤 세션을 재개했고 앱이 시작한 두 러너가 모두 종료됐다. 기록은 `target/R16-package-window.log`, `target/R16-upgrade.log`, `target/R16-package-chat.log`에 있다.

패키지 CLI는 워크스페이스 릴리스 빌드의 사본 `B531132C99B87F734409219AD257BDD71568C6307A0AC0AE22176DC7A1893F0B`다. 신규 과제 6/10은 별도로 고정한 평가 CLI `2D9444C9DCF6785B8FD38B0BB6175B4407017D6F535121B0196B783BA6F15EBB`에 해당한다. 새 PC 인수는 보류 상태다.

### 12월 13일 R14 검증

**R14f 통합 확인**  데스크톱에서 런타임의 비공개 웹 모듈을 직접 가져와 빌드가 중단됐다. [런타임](../crates/runtime/src/lib.rs)에서 로컬 SearXNG 주소 상수만 공개하고 [설정 화면](../apps/desktop/src/settings.rs)의 참조를 고쳤다. 기본 워크스페이스에서 287건, PDF 텍스트 기능을 추가한 구성에서 289건이 통과했다. 두 구성 모두 실패 0건, 기본 실행 제외 14건이었다. `cargo fmt --all --check`와 기본 Clippy도 통과했다. 기록은 `target/R14f-workspace.log`, `target/R14f-pdf.log`, `target/R14f-clippy.log`에 있다. 실제 검색 인수, 시험 계정 연동, 새 PC 인수는 이 결과에 포함되지 않는다.

**Windows x64 실험판**  `target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-120639.zip`의 SHA-256은 `B3663CC416EA18B2090F645C0A086780B2F976ED9DCB683ED1F3A2C99B0C5F48`이다. 파일 20개의 해시와 개발 도구를 PATH에서 제외한 독립 폴더의 CLI 및 숨은 GPUI 창을 확인했다. CLI 해시는 `CB938798B65D34AAE0D3A0B7D25432A9B68C16F8ECA922F4DE72D22C2620014E`다. 이전 ZIP의 6개 파일을 대조한 뒤 이 CLI에서 기존 이력 5건과 예약 1건을 이전했다. 구버전 재실행, 분기, 원본 불변도 확인했다. 기록은 `target/R14f-package-window.log`와 `target/R14f-upgrade.log`다. 개발 PC에서 확인한 결과이며 별도 Windows 환경의 인수 시험은 보류 상태다. 이 ZIP은 아래의 코딩 실측 CLI 및 이후 수정 요청 개선이 적용된 소스와 서로 다른 시점의 빌드다.

패키지 CLI에서 0.8B CPU 모델이 처음 한 번 제시한 임의 파일명을 세 턴 모두 정확히 답했다. 앱 재시작 뒤 같은 세션으로 재개했고 이력을 대조했다. 앱이 시작한 두 러너는 각각 종료 시 회수됐다. 기록은 `target/R14f-package-chat.log`다.

같은 패키지 CLI의 수정안 검토 6건, 함수 반환식 수정 2건, 변경 범위의 거부·허용 각 1건을 모의 모델로 다시 확인했다. 거부 회차에는 승인이나 변경이 없었다. 기록은 `target/R14f-package-test-*.log`에 있다.

[보류 3건의 인수 계획](dumbagent-deferred-acceptance-plan.md)은 실제 시험을 재개할 때의 준비물, 첫날 담당별 산출물, 승인, 실패와 복구, 회차별 판정표를 담고 있다. 실제 SearXNG·외부 시험 계정·새 PC의 세 항목은 계속 보류했다.

| 범위 | 확인한 결과 | 확인하지 않은 범위 |
| --- | --- | --- |
| R14d 개발판 | 기본 워크스페이스 276건 통과, 실패 0건, 제외 12건. 기본 Clippy와 릴리스 프로필 빌드 통과. `target/R14d-workspace.log`, `target/R14d-clippy.log`, `target/R14d-release.log` | 이후의 이력 표시와 웹 이력 가림, 공백 처리, 프로젝트 기억 검색 변경은 이 빌드에 포함되지 않는다. |
| [코딩 평가](m7-results.md) | 실제 0.8B CUDA에서 공개 5/6. 함수 반환식 검토 2건과 수정안 검토 6건은 모의 모델로 통과했다. | 공개 기준 미달로 R14d는 네 번째 실모델 평가에 진입하지 않았다. 새 문항 모의 사전 검사 10/10은 실제 성적에서 제외했다. |
| [웹과 다음 턴 이력](dumbagent-deferred-acceptance-plan.md#searxng-acceptance) | 로컬 웹 16건과 이력 2건 통과. 합성 원문을 통해 들어온 위험 제안 4건에 대한 추가 승인 요청·실행·전송 0건 | 실제 모델의 선택과 실제 서버에서의 결과 품질 |
| [시험 계정 준비](dumbagent-deferred-acceptance-plan.md#m15-07) | 모의 접수 원장과 미확인 요청 대조 각 1건 통과. `target/R14e-acceptance-3.log`, `target/R14e-acceptance-4.log` | 외부 계정에 대한 권한 요청, 조회, 메일 발송과 일정 등록 |
| [데스크톱 이력](m9-results.md) | 100건 단위 페이지 이동과 이력 유지 6건, 명령 패널 1건 통과. `target/R14e-view.log` | 실제 휠 입력·초점, 장시간 이력의 표시 지연과 메모리 사용량 |

**R14e 0.8B 모델 실측**  릴리스 프로필로 빌드한 CLI 사본 `B710B23377CE5B4D9C2BC014A03FDD60DCB6C13511A0C02E90159745D83B02EB`으로 공개 6/6, 심볼 조회 10/10·편집 9/10, 신규 1/10을 확인했다. 신규 회차에서 아홉 건은 수정 단계에서 종료했다. [코딩 평가 기록](m7-results.md)에 증거와 원인을 정리했다. 이 빌드와 평가 이후 검색 서버와 모델 입력 관련 코드가 변경돼 결과는 위 실행 파일에 해당한다. [별도로 진행된 WSL 검색 시험](searxng-results.md)은 서버 직접 조회까지 기록하고 있으며, 앱의 검색 인수는 계속 미완료다.

**수정 요청 후속 변경**  첫 요청부터 실측한 입력·실제 출력·기대 출력을 전달하도록 개선했다. 에이전트 코어 81건과 릴리스 CLI 모의 시험을 통과했고, PDF 기능을 포함한 전체 Clippy 검사도 통과했다. 같은 개선 CLI와 0.8B CUDA로 공개 6/6, 심볼 조회·편집 각 10/10, 이미 평가한 세 번째 묶음의 회귀 8/10, 다섯 번째 묶음의 신규 6/10을 확인했다. 네 실패 문항은 모두 첫 수정이 적용되기 전에 끝났다. 개선 CLI는 위 실험판 ZIP과 해시가 다르다. [실측 및 회귀 기록](m7-results.md)

**M11 검색 품질**  [별도 시험](../crates/runtime/src/memory/ranking.rs)은 이 저장소의 Rust 경로·함수명 쌍을 추출하고 임시 데이터베이스에 합성 결정을 넣어 실제 `recall` 도구를 실행한다. 정확한 결정보다 최근에 저장한 유사 이름의 결정과 다른 프로젝트의 같은 이름을 포함했다. `cargo test --locked --offline -p dumbagent-runtime --lib labelled_project_recall -- --ignored --nocapture`로 재현한다.

| 시험 파일 | 같은 프로젝트 / 다른 프로젝트 | 일반 경로·함수명 1위 | 편집기 위치·함수 호출 1위 | Windows 경로·함수 호출 1위 |
| --- | --- | --- | --- | --- |
| 변경 전 사본 `target/R14e-rank-base.log` | 10,539 / 1,171 | 12/12 | 0/12 | 0/12 |
| 변경 후 `target/R14e-rank-original.log` | 10,620 / 1,180 | 12/12 | 12/12 | 12/12 |

경로 구분자와 줄·열 위치, 코드 표시, 빈 호출 괄호를 검색 전에 정리한다. 변경 후 36건에서 올바른 항목이 첫 번째였다. 두 측정 사이에 소스 목록이 달라 표본 구성이 동일하지 않다. 사용자 실제 기억, 자연어 검색과 응답 속도의 개선을 입증하는 수치로 사용하지 않는다.

### 12월 13일 R13 검증

릴리스 프로필의 CLI SHA-256은 `CD64E4A4C863DB06D3C184375FA4D0834934A810FE4D4A46F30703C811A6CAA3`, 데스크톱은 `93A933F2B8F46E6833086676739DE4907DD2457319BE6BB2790C41AE3D988D32`이다. [수정안 검토와 모델 평가](m7-results.md), [전용 시험 창의 사용 조건과 검증 범위](m13-results.md)를 각각 기록했다.

| 검증 | 관측 결과 | 개발 PC의 기록 |
| --- | --- | --- |
| 워크스페이스 | 기본 256건, PDF 텍스트 포함 258건 통과. 두 구성 모두 실패 0건, 기본 실행 제외 12건, Clippy 경고 0건. 중복되는 시험은 합산하지 않는다. | `target/R13f-workspace.log`, `target/R13f-clippy.log`, `target/R13d-pdf.log`, `target/R13d-pdf-clippy.log` |
| 수정안 검토 | 구문·예시 대조 30건과 릴리스 CLI의 모의 시나리오 6건을 통과했다. 코드가 바뀌지 않는 제안·구문 오류는 승인 전에 거절했다. 세 번째 수정 뒤 검사 실패 시 추가 제안은 0건이었다. | `target/R13b-repair.log`, `target/R13f-repair-review.log` |
| Windows 명령 회수 | 시작 직전 취소와 시간 제한, 부모·손자 파일 잠금 해제를 확인했다. 작업 그룹의 활성 수만 확인하던 빌드는 전체 시험과 단독 시험에서 파일 공유 오류 32가 발생했다. 종료 전 확보한 프로세스 핸들의 신호까지 확인하도록 수정한 뒤 같은 시험 20회와 12회에서 취소 직후 파일을 모두 열었다. 최종 코드에서는 종료 확인 중 취소되더라도 핸들을 유지한다. 파일·네트워크 격리는 지원하지 않는다. | [실행 코드](../crates/tools/src/process.rs), `target/R13c-workspace.log`, `target/R13d-job.log`, `target/R13d-recheck.log`, `target/R13e-repeat.log` |
| 실제 승인 만료 | R13 개발 빌드의 런타임 시험 600.40초, CLI·데스크톱 동시 대기 시험 604.99초. 만료 뒤 승인된 변경 0건 | `target/R13-policy-expiry.log`, `target/R13-desktop-expiry.log` |
| 시험 브라우저 | Rust 모의 WebDriver 11건과 JavaScript 모의 DOM 3건 통과. Edge의 로컬 문서에서 스크롤과 거부 조건 11개 확인. 제품에서 사용하는 Firefox의 전체 제어는 미검증 | `target/R13-browser.log`, `target/R13-dom.log`, `target/R13-edge.log` |
| 통합 | 변경 경로 제한, MCP, 체크포인트 보존·정리, 수정 후 재검사 통과. 모의 모델과 분리한 두 Git 작업 트리에서 각 2건 통과, 적용 거부 후 하나만 반영하고 원본 시험 2건 통과 | `target/R13f-task-constraints.log`, `target/R13f-mcp.log`, `target/R13f-data-lifecycle.log`, `target/R13f-coding-turn.log`, `target/R13f-worktree-alternatives.log` |
| 평가 신뢰성 | Cargo 빌드가 실행 파일을 교체한 회차를 무효 처리했다. 후속 실행은 검증한 사본으로 고정했다. 세 묶음의 최초 잠금과 원본을 유지하고 성적을 분리했다. | `target/R13b-metrics-self.log`, `target/R13b-archives.log`, `target/R13-invalid-check.log` |
| 실제 CPU 모델 | 앞서 평가한 세 번째 10문항을 다시 풀어 1건을 완료했다. 모의 모델은 같은 문항 10건과 공개 6건을 완료했다. 거짓 성공을 확인하는 대조 시험 3건도 예상대로 판정했다. | `target/R13b-real-audit.log`, `target/R13b-real-metrics.json`, `target/R13b-mock-audit.log`, `target/R13b-public-mock.log` |
| 최종 빌드의 로컬 대화 | CPU 모델의 첫 질문에만 임의 파일명을 제시했다. 앱 재시작과 세션 재개를 포함한 3턴 모두 같은 파일명으로 답했고 이력 이벤트 15건을 대조했다. 두 CLI가 시작한 러너가 모두 종료됐다. | `target/R13f-chat.log` |
| 도구 실행과 세션 공유 | 승인한 호스트 실행 1건, CLI·데스크톱 간 도구 호출·승인·취소 관련 4건 통과 | `target/R13f-host.log`, `target/R13f-interop.log` |

**검증한 빌드의 차이**  CPU 회귀 평가와 모의 모델 대조에는 Windows 종료 확인 수정 전 CLI `8DE69A546E20A5BB311979533F010A9C063B9395E62660F58830CC066EDD0A5B`의 고정 사본을 썼다. 회귀 평가와 모의 결과 모두 신규 평가 점수에 합산하지 않는다. 최종 빌드에서는 작업 그룹 종료 확인 중에 취소된 경우를 별도 시험하고 명령을 실행하는 통합 경로를 다시 점검했다. [보류 3건 인수 계획](dumbagent-deferred-acceptance-plan.md#record)에 재개 조건과 회차별 판정표를 추가했다. 실제 SearXNG, 외부 계정, 별도 Windows PC 시험은 계속 보류한다.

### 12월 13일 R12 검증

릴리스 프로필의 CLI SHA-256은 `A85EC7AA0CB89EC197F554F327F86CB6DDF5A22FC2164940C9EAE78C469C8859`, 데스크톱은 `CF0F2DAAA686813A1C302F9BA9275EDD15094C535A7B97784688EA8608979EC8`이다. R12는 변경 범위 준수와 복구, 작업 이력 및 도구 선택을 검증했다. 아래의 도구 선택 6문항은 신규 자율 코딩 평가와 별개다. R12에서 새 코딩 문항으로 8/10을 달성했다는 근거는 없다.

| 검증 | 관측 결과 | 개발 PC의 기록 |
| --- | --- | --- |
| 워크스페이스 | 기본 243건, PDF 텍스트 포함 245건 통과. 두 구성 모두 실패 0건, 기본 실행 제외 12건, Clippy 경고 0건. 두 구성의 중복 시험은 합산하지 않는다. | `target/R12-workspace.log`, `target/R12-pdf.log`, `target/R12-clippy.log`, `target/R12-pdf-clippy.log` |
| 수정 범위와 지시 | 모의 모델의 문맥 초과 뒤에도 상위 폴더의 긴 지시 끝부분과 하위 지시를 보존했다. 사용자가 추가로 지정한 한글·공백 경로만 한 번 승인해 수정했고 다른 경로는 승인 요청 0회로 거부했다. | [재현 절차](../scripts/evaluate/test-task-constraints.mjs), `target/R12-scope-release.log` |
| 복구와 요약 | [임시 파일 식별자와 복구](m10-results.md) 시험 4건 통과. 프로젝트와 승인 대상을 대조하며 요약은 종료한 턴을 읽는다. 외부에서 파일을 다시 수정하면 해시 대조만 변경되고 과거 종료 상태는 유지됐다. | `target/R12-batch.log`, `target/R12-workspace.log`, `target/constraints-9hXivY` |
| 독립 작업 폴더 | [실제 검사 통과 건수와 독립성](m14-results.md)을 구분한다. 모의 모델과 분리된 두 작업 트리에서 각 2건 통과. 한 번 거부한 뒤 선택한 변경만 적용하고 원본에서 2건 재검사 통과 | `target/alternatives-bsdK5V/result.json` |
| 0.8B CPU 모델 | [도구 선택](m8-results.md)은 일반 JSON·구조화 출력·네이티브 단일 응답 모두 4/6 일치. 별도 대화에서 파일명 3/3 회상, 재개 전후 이력 15건 대조, 앱이 실행한 러너 2개 종료 확인 | `target/R12-run-native.log`, `target/R12-example.log`, `target/R12-chat.log` |
| 실행과 호환 | MCP 표준 입출력, 체크포인트 보존·정리, 모의 대화의 승인 3회와 실제 도구 호출 4회 통과. 기본 실행에서 제외한 프로그램 실행 1건과 CLI·데스크톱 상호 운용 4건을 별도로 통과 | `target/R12-mcp.log`, `target/R12-data-lifecycle.log`, `target/R12-coding-turn.log`, `target/R12-host.log`, `target/R12-interop.log` |

[보류 항목 계획서](dumbagent-deferred-acceptance-plan.md)의 예행연습은 현재 개발 PC에서만 진행했다. 사용자가 지정한 실제 검색 서버와 외부 계정, 새 PC 인수는 계속 보류한다.

### 12월 13일 R11 검증

릴리스 프로필의 CLI SHA-256은 `9C6915C35336E12B610A2EEE2C0F5C324A910D764D4995A1356E6A6C6E81345A`, 데스크톱은 `49E4FEDC749404B4A35CBB17844B9D4B0C818DAAB245BEB1D38B10956B107E5E`이다. [자율 코딩 시험](m7-results.md)은 별도 개발 CLI를 사용했다. [보류 항목 인수 계획](dumbagent-deferred-acceptance-plan.md)의 개발 PC 예행연습과 실제 인수 결과를 구분한다.

| 검증 | 관측 결과 | 개발 PC의 기록 |
| --- | --- | --- |
| 워크스페이스 | 기본 232건, PDF 텍스트 포함 234건 통과. 각 구성 실패 0건, 기본 실행 제외 12건. 두 구성 모두 Clippy 경고 0건, 서식 검사 통과 | `target/R11-workspace.log`, `target/R11-pdf.log`, `target/R11-clippy.log`, `target/R11-pdf-clippy.log` |
| 로컬 대화 | CPU 모델이 임의 파일명 3/3 회상. 재개한 세션의 이력 15건과 앱이 시작한 러너 두 개의 종료 확인 | `target/R11-chat.log` |
| 실행과 복구 | MCP 표준 입출력, 체크포인트 보존·정리, 모의 대화에서 3회 승인과 실제 도구 호출 4회, 수정 후 재검사 통과 | `target/R11-mcp.log`, `target/R11-data-lifecycle.log`, `target/R11-coding-turn.log` |
| 독립 작업 폴더 | 각 자식이 검사 2건 통과. 첫 적용을 거부한 뒤 선택한 수정만 원본에 반영하고 2건 재검사 통과 | `target/alternatives-xuOi3M/result.json` |
| 인수 예행연습 | 웹 기본값 끄기, 한글 검색, 세션 목록·이력, 백업 복원과 분기, 진단 해시 확인. 원본 파일 8개 유지 | `target/R11-doc.log` |
| 별도 실행 시험 | 외부 프로그램 실행 승인과 격리 조건 1건, CLI·데스크톱 간 세션 재개·교체·거부·도구 모양의 텍스트 4건 통과 | `target/R11-host.log`, `target/R11-interop.log` |
| 0.8B 실모델 코딩 | 공개 6/6, 심볼 조회와 편집 각각 10/10. 세 번째 신규 0/10. 편집 6건 실패, 변경안 4건 거부. 시간 초과와 수동 개입 0건 | [문항과 판정](m7-results.md), `target/R11-final-audit.json` |
| 과거 문항 회귀 | 첫 번째와 두 번째 묶음 각 10/10. 승인된 실행 83건, 변경 21건. 이미 검토한 과제에 편중돼 새 문항을 해결하는 능력은 입증하지 못했다. | `target/R11-first-audit.json`, `target/R11-second-audit.json` |

### 12월 13일 R10 후속 수정

릴리스 프로필로 빌드한 CLI의 SHA-256은 `B4196BB75F5334E9744C763EB935A13DCD4116738B41A27F768EA37719888A83`, 데스크톱은 `149D20CDCB2414772236A3A38AD757E9E1E69EF9E3E15510F1F5243DD5A77596`이다. 끊긴 초기 빌드와 구별하기 위해 재실행 기록은 `R10b`로 시작한다. R9 코딩 평가는 그때 사용한 개발 CLI에만 해당한다.

| 검증 | 판정 | 개발 PC에서 찾을 기록 |
| --- | --- | --- |
| 기본 구성 | 219건 통과, 실패 0건, 기본 실행 제외 12건 | `target/R10b-test.log` |
| CLI·GPUI 연동 | 추가 지시와 작업 교체, 도구 모양의 텍스트, 권한 거절, MCP 세션 재개 4건 통과 | `target/R10b-interop.log` |
| CPU 모델 대화 | 무작위 파일명 3/3 일치, 세션 재개와 이력 15건 확인, 앱이 시작한 러너 두 개 종료 | `target/R10b-chat.log` |
| 실행 및 복원 | 표준 입출력 MCP 왕복, 중단 체크포인트 보존과 완료 항목 정리, 모의 모델 코딩과 재검사 통과 | `target/R10b-mcp.log`, `target/R10b-data-lifecycle.log`, `target/R10b-coding-turn.log` |
| 수정안 비교 | 각 자식에서 2건씩 검사 통과. 첫 적용 거부 후 검증된 둘째 수정만 반영하고 원본에서도 2건 통과 | `target/alternatives-XtVwcQ/result.json` |

기본 실행에서 제외한 시험을 별도로 실행한 수는 기본 통과 수에 합산하지 않는다.

- [러너 호환성](m8-results.md)에서 필요한 형식 광고가 없거나 구형 JSON과 다른 버전만 알린 경우 단발 JSON 요청을 유지했다. 네이티브 단발 본문이 도구를 제안하거나 잘렸다면 거부했다. 루프백 시험의 결과다.
- [데스크톱 검사 이력](m9-results.md)은 판정 당시의 입력과 복원 후 상태를 구분한다. 복원 성공과 부분 실패, 이력 재개 시 변경 파일 누락·불일치, 원래 이력과 다른 작업 폴더 유지 시험이 통과했다. 이 결과는 화면을 조작하지 않고 표시 모델을 확인한 것이다.

- [로컬 MCP](../crates/runtime/src/mcp/host_tests.rs)에서 작업 폴더, 네트워크, CPU, 메모리 중 한 가지라도 지원할 수 없는 필수 조건이면 서버 실행을 차단한다. 네 가지 설정에 목록 조회와 호출을 각각 시도했다. 기존 검토 결과의 재사용도 거부했다. Node 기반 합성 서버의 기동 표식은 제한 조건에서 0개, 제한 없이 승인한 조회·호출에서 각각 1개였다. `target/R10b-policy.log`, `target/R10b-host.log`에 기록했다.
- [모의 접수 대조](../crates/runtime/src/drafts/delivery_tests.rs)는 영수증이 없을 때 두 차례 재개해도 성공 처리하거나 다시 제출하지 않았다. 늦은 영수증을 대조한 후에만 성공했다. 실제 계정과 외부 공급자는 연결하지 않았다.
- [다중 파일 편집](m10-results.md)은 별도 작업 폴더 5개에서 2~5개 파일을 변경하고 누락된 호출부로 인한 회귀 실패를 재현했다. 모든 사례에서 재검토·적용 후 최소 검사와 회귀를 통과했다.

### 12월 13일 R9 실모델 평가와 통합 검증

| 구성 | 결과 | 개발 PC의 기록 |
| --- | --- | --- |
| 기본 구성 | 213건 통과, 11건 기본 실행 제외. 포맷 및 전체 대상 Clippy 통과 | `target/R9-test.log`, `target/R9-clippy.log` |
| PDF 옵션 | 215건 통과, 11건 기본 실행 제외. 포맷 및 전체 대상 Clippy 통과 | `target/R9pdf-test.log`, `target/R9pdf-clippy.log` |
| WPF 관찰 | 별도 실행 1건 통과. 합성 창에서 요소 확인, 입력 없음 | `target/R9-wpf.log` |
| 두 수정안 대조 | 모의 자식의 두 독립 수정안에서 각각 검사 2건 통과. 첫 적용 거부 후 둘째만 반영하고 원본에서도 2건 통과 | [측정값과 한계](m14-results.md), `target/R9-worktree.log` |
| 실모델 심볼 | 0.8B CUDA 조회 10/10, 편집 10/10. 세 문항에서 발생한 선택 번호 형식 오류를 재시도 안내로 교정했다. | `target/evaluation/08946cb661bc4bd3b240aede7f15d616/results.jsonl` |
| 실모델 코딩 | 공개 6/6, 두 번째 신규 묶음 2/10. 변경 없는 제안 7건, 사전 허용 범위 밖의 제안 거부 1건. 수동 정답 개입과 시간 초과 0건 | [문항별 측정](m7-results.md), `target/R9-final-audit.json` |
| R9 배포용 CLI에서 CPU 대화 | 무작위 파일명 회상 3/3, 같은 세션 재개, 이력 15건 검증, 앱이 시작한 러너 두 개 종료 | `target/R9-chat.log` |
| R9 권한과 세션 호환 | CLI와 GPUI의 접근·도구·추가 지시 3건, 데스크톱 MCP 세션을 CLI에서 재개하는 시험 1건 통과 | `target/R9-interop.log`, `target/R9-mcp-interop.log` |
| R9 평가기 자체 시험 | 공개 및 음성 대조 9건, 이전과 두 번째 신규 묶음 각 10건 통과. 증거를 변조한 사본 10건 거부. 모의 응답은 모델 성적에서 제외 | `target/R9-self-All.log`, `target/R9-self-Unseen.log`, `target/R9-self2.log`, `target/R9-audit-negative.log` |

위 두 구성에 공통 시험이 포함되어 있다. 별도 실행을 기본 시험 수에 합산하지 않는다.

### 12월 12일 기준 빌드의 검증 결과

| 구분 | 확인한 결과 | 개발 PC의 기록 |
| --- | --- | --- |
| 기본 회귀 | 193건 통과, 11건 기본 실행 제외. 포맷 검사와 전체 대상 Clippy 통과 | `target/Q7-test.log`, `target/Q7-clippy.log` |
| PDF 옵션 회귀 | 195건 통과, 11건 기본 실행 제외. 전체 대상 Clippy 통과 | `target/Q7pdf-test.log`, `target/Q7pdf-clippy.log` |
| CLI와 GPUI의 권한 비교 | 기본 실행 제외 시험 중 접근 거부, 도구 모양의 텍스트, 교체와 추가 지시 3건 통과 | `target/Q7-interop.log` |
| 모의 모델 | 공개 6건과 제어 3건, 신규 시험 장치 10건 통과 | `run-OgusDn`, `run-kbP9r2` |
| 0.8B CUDA | 공개 6/6, 신규 첫 회차 3/10, 심볼 조회 10/10, 심볼 편집 9/10 | [문항별 판정과 해시](m7-results.md), `target/Q7-final-audit.json` |
| 배포용 CLI의 CPU 대화 | 첫 질문과 두 후속 질문에서 무작위 파일명 3/3 일치. 같은 세션 재개, 이벤트 15건 일치, 소유한 두 자식 종료 확인 | `target/Q7-chat.log` |
| 문맥과 이력 | 모의 모델 100턴에서 교체·문맥 초과·지시 보존 확인. 이력 1만 건의 첫 화면과 이전 화면은 각각 SQL 결과 100행, 대형 본문 읽기 0회, 전체 스캔 0단계. 첫 화면 40회 p95 15.0033ms | `target/Q7-test.log`, `target/Q7-extra.log` |
| 하위 에이전트 | 고정 응답으로 자식 3개의 순차와 병행 읽기 6쌍 측정. 전체 시간 중앙값 593.6ms와 595.6ms로 속도 우위 미확인 | [측정 과정과 한계](m14-results.md) |
| 회의 자료 | 합성 음성·영상·문서 5세트에서 근거 30개 대조, 잘못된 시각·무음 등 10건 거부. 실제 음성·영상 인식 정확도는 미측정 | `target/Q7-extra.log` |
| 보류 항목의 로컬 준비 | 웹·출처 기존 시험 8건과 모의 공급자 원장 시험 1건을 별도 필터로 재확인 | `target/Q7-deferred-A.log`, `target/Q7-deferred-B.log` |

기본 구성과 PDF 구성은 같은 시험을 다수 포함한다. 별도 재실행 수를 전체 통과 수에 더하지 않는다. 최적화한 배포 CLI SHA-256은 `a810f9da9924e1312846d768b06620bae3fe343e2d581991dde2196999f0a126`이다. 자율 코딩 성적은 개발 CLI로 측정했다.

### 이전 빌드의 인수 결과

| 구분 | 결과 | 증거 |
| --- | --- | --- |
| 기본 구성 통합 회귀 | 170건 통과, 11건 별도 실행 대상. 포맷 검사와 전체 대상 Clippy 경고 검사 통과 | `target/Htest.log`, `target/Hclippy.log` |
| PDF 옵션 통합 회귀 | 172건 통과, 8건 별도 실행 대상. 이후 데스크톱에 별도 정책 시험 3건 추가 | `target/Ftest.log`, `target/Fclippy.log` |
| 모의 모델 | 공개 과제 6건과 제어 3건, 신규 문항 장치 10건 통과 | `run-FFvGuw`, `run-9aOVpg` |
| 0.8B CUDA 심볼 평가 | 조회 9/10, 편집 6/10. 편집 기준 8/10 미달 | `target/evaluation/bf273aaae77d497dacfec36b5066587a/results.jsonl` |
| 0.8B CUDA 자율 평가 | 공개 과제 6/6 오류 재현, 0/6 완주. 각 문항 재현 명령 승인 1회와 수동 개입 0회 | `run-tbNsH5`, A06 별도 시험 `run-Lrods8`도 편집 미달 |
| 9B 자동 배치 자율 평가 | 배포 구성에서 A01 한 건 실행. 파일 목록과 안내 문서를 읽은 뒤 420초 한도에 도달했다. 승인과 수동 개입은 각각 0회로 완주하지 못했다. | `run-i3NPVk`, 420.128초. 종료 후 소유한 러너가 남지 않았다. |
| 패키지 | 독립 폴더에서 CLI, 러너 누락 진단, 한글 경로, 이력·백업·복원, 진단, 숨은 GPUI 통과 | `target/m8-package-5-verified.json` |
| 실험판 CPU 대화 | 같은 세션의 15개 이벤트와 두 차례 자식 프로세스 종료를 확인했다. 모델은 후속 질문 두 번 모두 첫 파일명을 기억하지 못했다. | `target/zip5-chat.log` |

모델 평가에 사용한 개발 CLI SHA-256은 `5dd6736c0c25cad7b3ff02bf89b110b34b684359e8c6927dff1d0230e9b39e38`이다. 배포 구성 CLI 해시는 `3f92ac9b3ad999c953edebd55728e7cdb1aa24476f9a70b0913b56f00123e67e`다. 숨은 창의 짧은 세션 2개를 20회 측정한 패키지 p95는 입력부터 그리기까지 1.6024 ms, 세션 전환부터 그리기까지 20.5582 ms였다. 원시 측정은 개발 PC의 `target/` 아래에 유지한다. 외부 배포를 위한 정식 서명은 하지 않았다.

## 사용자가 확인할 수 있는 변화

- 편집 요청은 조사, 변경, 실패 재현, 재검사, 회귀 여부를 구분한다. `turn_started.contract`, `user_input.contract`, `turn_ended.outcome`에서 조건과 해결되지 않은 항목을 확인한다. `model_finished.stats`는 서버가 제공한 지표만 담는다. 기존 필드와 이벤트 형식 1을 유지한다.
- `chat --edit`에서 매번 명령과 변경을 검토한다. 비대화형 `exec`는 미승인 동작에서 3, 필수 근거가 부족하면 1로 종료한다. 한 파일에 대한 `--allow-change`로 명령이나 변경 묶음을 승인할 수 없다.
- `summary SESSION`은 완료된 턴의 순번, 목표, 결과와 미해결 항목을 원본에서 다시 만든다. 과거 변경과 검사 결과에는 현재 상태를 보장하는 의미가 없다. 이력 분기는 마지막 완료 턴까지만 복사한다.
- `doctor --fast`는 추론을 생략한다. `doctor --timeout-secs 300`으로 추론 점검 시간을 조절한다. [러너 호환성과 측정 방법](m8-results.md)을 참고한다.
- CLI 대화에서 `/profile`로 목록을 보고 `/profile edit`처럼 선택한다. `/profile default`는 시작 설정으로 복귀한다. 질문이나 승인 대기 중에 전환하면 해당 턴과 대기 중인 승인을 먼저 취소한다. 마지막 결과, 미확인 사항과 새 한도를 확인한 후 다음 요청부터 연결한다. 이전에 승인한 변경은 남는다. 실행 도중에는 Ctrl+C로 중단한 뒤 전환할 수 있다.
- `recall`은 프로젝트를 먼저 제한하고 경로·파일명, 심볼·단어, 키워드와 최신순으로 최대 8건을 고른다. 요약과 검색 결과는 요청 시 원본에서 만든다. 세션을 삭제하면 공유 산출물은 마지막 참조를 제거할 때 정리한다. 보관한 웹 자료와 별도 기억, 메모, 백업, 체크포인트는 독립적으로 관리한다.
- [코드 탐색과 변경 묶음](m10-results.md)은 원본이 바뀌면 재검토한다. 프로세스는 현재 계정의 파일 및 네트워크 권한을 갖는다. 설정의 `[process_requirements]`에서 지원하지 않는 `workspace_only` 또는 `offline` 격리를 필수로 지정하면 해당 실행을 거부한다.
- 로컬 표준 입출력 MCP 서버는 자식 회수만 지원한다. `workspace_only`나 `offline`이 참이거나 `cpu_seconds` 또는 `memory_mib`가 지정되면 로컬 `mcp_list`와 `mcp_call`은 서버를 시작하지 않는다. 원격 MCP는 별도의 웹 설정과 전송 정책을 적용한다.
- [작업 화면과 Windows 조작](m9-results.md)은 취소·승인·이력과 조작 가능 범위를 설명한다. [검색과 문서 추출](m12-web.md)에서 검색 서버 설정, 캐시 기한, 선택적 `pdf-text` 기능의 제한을 확인할 수 있다.
- 하위 조사는 부모가 먼저 예산을 확보한다. `delegate`의 선택 인자 `roles`와 `trees`는 지정할 때 각각 작업 수에 맞춘다. `implementation`은 선택한 작업 트리에서 변경 제안만 작성한다. 실제 쓰기·통합·검사는 별도의 사용자 승인을 거친다.

## 직접 도구를 사용해 보는 순서

예시의 각 줄은 대화창에 개별 입력한다. 파일과 제목은 자신의 프로젝트에 맞게 바꾼다. 변경은 편집 모드에서 검토 후 적용한다.

```text
/tool remember {"key":"문자 인코딩","text":"설정은 UTF-8로 저장","source":"프로젝트 회의","path":"README.md"}
/tool recall {"query":"문자 인코딩"}
/tool forget {"key":"문자 인코딩"}
/tool meeting_minutes {"path":"minutes.md"}
/tool save_draft {"id":"회의 후속","status":"editing","draft":{"kind":"email","to":["review@example.org"],"subject":"다음 회의","body":"시간을 확인해 주세요."}}
/tool save_draft {"id":"회의 후속","status":"review"}
/tool list_drafts {}
/tool save_draft {"id":"회의 후속","status":"confirmed"}
/tool export_draft {"id":"회의 후속","path":"meeting.md"}
/tool simulate_delivery {"id":"회의 후속"}
/tool save_draft {"id":"회의 후속","status":"discarded"}
```

같은 프로젝트와 키로 다시 저장하면 정정된다. `path`를 지정한 기억은 원본 해시가 달라지면 과거 자료로 표시한다. 사용자가 별도 저장한 결정, 개인 메모와 체크포인트는 대화 삭제 이후에도 유지된다. 회의록에서 `할 일 배포 준비 | 담당: 민수 | 기한: 2026-12-20 | 확정`처럼 표시한 줄을 읽는다. 기한과 담당자가 없으면 미정으로 둔다. 초안 확정은 로컬 상태 변경이다. 실제 서비스에 등록하거나 전송하지 않는다.

웹은 기본적으로 꺼져 있다. 등록한 HTTPS SearXNG 또는 로컬 SearXNG의 `http://127.0.0.1:18080/search`에서 승인한 공개 검색어로 `web_search_diagnose`를 실행할 수 있다. 로컬 주소 예외는 검색과 진단에만 적용한다. `web_cache_days`의 기본값 0은 저장하지 않는다. 저장본은 `web_cache_read`, `web_cache_delete`로 관리한다. 한 턴에서 원문을 열고 `sources`로 ID를 확인한 뒤 `research_report`에 실제 인용 구절을 전달한다. 검색 요약, 없는 ID, 원문에 없는 문구는 미확인으로 분류한다. 보고서를 파일로 남길 때는 `create_file`을 따로 검토한다. [웹 설정과 지원 범위](m12-web.md)

## 예약과 데이터

### 기록과 개인정보

승인 순간의 원본은 현재 클라이언트에서 검토한다. 개인 메모·회의록·초안·데스크톱 작업의 인자와 결과는 세션 원문에서 제외한다. 모델이 요청한 개인 조회도 승인을 받는다. 다음 추론에는 성공 여부를 보내고, 공개 자료 속성은 해당 문구를 확인하고 공유를 승인한 경우에만 보낸다. `--json` 표준 출력은 실시간 검토용이므로 사용자가 리디렉션한 파일에는 원문이 남을 수 있다. 내보내기는 저장된 이력에서 만든다. 자격 값으로 인식한 입력은 추론 전에 막는다. 일반 문장에서 이름이나 모든 개인 정보를 자동 판별하지는 못한다.

### 원격 MCP

기본값은 비활성이다. 웹을 켜고 원격 서버와 도구 이름을 설정 파일에 등록해야 한다. 아래 주소는 형식 예시다. 보유한 공개 시험용 서버의 명세와 권한을 먼저 확인한다.

```toml
web = true
[remote_mcp.example]
endpoint = "https://example.org/mcp"
tools = ["count"]
```

익명 HTTPS와 상태를 보관하지 않는 JSON 응답만 허용한다. 로그인, 토큰, 쿠키, 프록시, 리디렉션, 서버 주도 요청과 자동 재시도는 지원하지 않는다. 로컬 서버 이름과 겹치거나 비공개 주소로 해석되면 거부한다. `mcp_list`의 명세 해시를 먼저 확인한다. 주소, 허용 목록 또는 명세가 바뀌면 재검토한다. 매 호출마다 인자와 응답 스키마를 검증한다. 응답이 유실되면 실행됐을 수도 있으므로 서버에서 확인한다. 검증에는 합성 응답과 루프백 시험을 사용했다. 외부 MCP 서버로 요청을 보내지 않았다.

### 워커와 초안

`schedule status`는 워커와 마지막 오류를 확인하고 `schedule stop`은 실행 중인 워커에 중지를 요청한다. `schedule idle`은 유휴 모델 보존 시간을 조정한다. 데스크톱 등록 기능은 운영체제의 PowerShell 실행 정책을 따른다. 이 PC에서 Windows PowerShell 5.1이 등록 스크립트를 차단했고 PowerShell 7에서 상태 조회만 검증했다. 로그인 설정과 실행 정책을 변경하지 않았다.

[별도 등록 시험](../scripts/test-login-isolated.ps1)에서는 시작 폴더 경로만 임시 폴더로 바꿔 같은 스크립트의 등록, 반복 시 중복 방지, 해제, 별도 앱 홈 거부를 검증했다. 실제 시작 폴더에 바로가기를 설치하거나 실제 로그인 시 재시작을 확인한 것은 아니다.

`simulate_delivery`는 로컬 모의 공급자를 사용한다. 확인한 초안과 첨부가 바뀌면 승인이 만료된다. 같은 내용을 다시 제출하면 기존 접수 상태를 대조한다. 응답이 끊겼고 영수증이 없으면 결과 불명으로 남긴다. 이 명령으로 외부 메일을 보내거나 캘린더에 등록할 수 없다. 확정 메일은 Markdown, 일정은 iCalendar 파일로 따로 승인해 내보낼 수 있다. 월 반복 일정의 파일 내보내기는 UTC에 한정한다.

```powershell
dumbagent schedule add --at '2027-01-31T10:00:00+09:00' --calendar monthly --max-runs 3 '/tool list_files {}'
dumbagent schedule list
dumbagent schedule preview $id --limit 3
dumbagent schedule pause $id
dumbagent schedule edit $id --prompt '/tool list_files {}'
dumbagent schedule resume $id
dumbagent schedule status
dumbagent schedule logs $id
dumbagent schedule notifications $id --changed-only
```

`$id`에 등록 결과의 예약 ID를 넣는다. 지역 반복은 현재 PC의 시간대를 기준으로 한다. 월말은 원래 일자를 유지하고 짧은 달은 말일로 맞춘다. 없는 지역 시각은 건너뛰고 중복 시각은 이른 시점을 쓴다. `schedule worker`가 실행 중이어야 한다. 실행 전 기존 앱과 워커를 닫고 [백업과 복원 안내](windows-package.md)를 따른다. 예약을 처음 열면 기존 JSON 목록과 로그를 `schedule/ledger.sqlite3`에 이전한다. 이전한 뒤 구버전 워커를 동시에 실행하면 서로 다른 원장을 사용하게 되므로 구버전으로 돌아갈 때는 원본 백업을 함께 복원한다.

로그와 앱 데이터는 로컬 평문이다. 일부 민감한 필드와 개인 자료는 보관하지 않지만 모든 비밀을 찾아낼 수는 없다. 명령, 설정, 파일 내용과 모델 입력에 실제 인증 정보를 넣지 않는다. 외부 계정 송신과 무인 PC 입력은 사용할 수 없다.

예약별 알림 정책은 `schedule notifications $id --changed-only`로 바꾸고 전체 이력은 `schedule logs $id`로 확인한다. 자동 시작은 기본적으로 등록하지 않는다. [로그인 등록 스크립트](../scripts/schedule-login.ps1)의 `-Action Enable`은 현재 사용자의 시작 폴더에 워커 바로가기를 만든다. `-Action Disable`은 해당 등록을 해제한다. 시험 중에는 실제 로그인 설정을 바꾸지 않았다. 수동 워커가 이미 실행 중이면 두 번째 워커는 시작할 수 없다.

<a id="schedule-recovery"></a>
### 예약 실행 중 워커가 종료된 경우

R38은 기존 원장에 `pending_turns` 표를 추가한다. [워커](../crates/runtime/src/schedule.rs)는 모델 준비 후 취소 여부를 다시 확인하고, 실행 직전에 예약 회차와 새 세션 ID를 연결한다. 회차 결과와 로그를 저장할 때 같은 트랜잭션에서 연결을 지운다. 반복 예약은 방금 끝난 회차의 로그에 `completed`를 남기고 다음 회차를 `ready`로 표시한다.

다음 워커는 [복구 코드](../crates/runtime/src/schedule/recovery.rs)로 해당 프로젝트의 첫 턴을 확인한다. 예약과 일치하는 읽기 전용 요청의 종료 기록이 있으면 그 결과를 반영한다. 질문·승인이 필요한 경우에는 사용자 대기로 남긴다. 연결이 없는 구버전 실행, 세션 삭제, 프로젝트 불일치, 종료 근거 누락 등은 `interrupted`로 남긴다. 같은 회차를 자동 재실행하지 않는다. 저장된 답변은 일부가 가려질 수 있어 성공을 복구하면 비교용 해시를 지운다. 이 때문에 변경 시에만 알리는 예약도 다음 결과를 한 번 더 알릴 수 있다.

[별도 프로세스 복구 시험](../scripts/evaluate/test-schedule-recovery.mjs)은 Node의 `node:sqlite`를 사용한다. 저장소 루트에서 새 CLI 경로와 선택 사항인 이전 CLI 경로를 순서대로 넘긴다. 각 실행은 `target/schedule-tests` 아래 새 시험 홈과 빈 프로젝트를 만들고 합성 원장에만 저장 오류를 발생시킨다.

| 개발 PC 시험 | 관측 결과 | 근거 |
| --- | --- | --- |
| R36 CLI로 만든 예약 → R38 디버그 CLI | 완료 기록과 첫 복구 기록의 저장을 각각 한 번 실패시켰다. 세 번째 워커가 완료를 복구했고 네 번째 워커가 처리한 회차는 0개였다. | `target/R38-cli-upgrade.json` |
| R38 디버그 CLI로 만든 예약 | 같은 두 오류 후에도 도구 시작·세션·회차 선점 각 1건, 미결 연결 0건, 다음 실행은 하루 뒤였다. 이전 시험에서도 같은 값을 확인했다. | `target/R38-cli-fresh.json` |
| 20261212-190931 자료 → R38 디버그 CLI | 이력 5건과 예약 1건 이전, 구버전 복구·분기, 원본 보존 확인 | `target/R38-debug-upgrade.log` |

이 시험은 로컬 파일 목록 조회만 실행한다. 실제 서비스의 변경 요청과 원격 처리 결과는 [별도 시험](dumbagent-deferred-acceptance-plan.md#m15-07)에서 대조한다.

## 검증 방법

체크포인트를 보관할 필요가 없어졌다면 해당 프로젝트에서 `dumbagent forget-checkpoint ID`로 복원 자료의 범위를 확인한다. `--confirm`을 붙여 삭제하면 해당 ID로 이전 내용을 복구할 수 없다. 미완료된 변경 묶음과 충돌이 남은 기록은 정리하지 않는다. 기존 백업은 따로 보관되며 이 명령의 영향을 받지 않는다. `data inspect`에서 종류별 보관 정책과 용량을 확인할 수 있다.

```powershell
cargo test --workspace --locked --offline --no-fail-fast -j 4
cargo build --locked --offline -p dumbagent-cli
.\scripts\test-coding-turn.ps1 -TimeoutSeconds 360
.\scripts\evaluate\Test-AutonomousCoding.ps1 -SelfTest
.\scripts\evaluate\Test-AutonomousCoding.ps1 -CaseName A01
```

각 회차는 `target/autonomous` 아래에 별도의 프로젝트, 앱 데이터, 이벤트와 실행 파일 해시를 남긴다. 모의 모델은 시험 도구와 실제 변경의 회귀를 확인한다. 실모델 성적과 합산하지 않는다. 검사 명령, 준비된 소스와 검토한 변경 결과만 자동 승인한다. 다른 구현은 검토가 필요하며 무인 실행 점수에는 반영하지 않는다.

`-ReviewChanges`는 터미널에서 검토자가 다른 구현의 변경과 실행을 매번 직접 허용할 때만 사용한다. 로컬 계정에서 해당 코드가 실행된다. `-SelfTest -CaseName Unseen`은 시험 장치만 점검한다. 공개 6건을 모두 통과한 모델에 한해 `-CaseName Unseen`을 실행한다. 새 10문항을 사용한 기록은 모델 이름과 문항 파일의 해시로 남기며 같은 조합으로 재실행하면 중지한다. 이름만 바꾸거나 기록을 지우면 독립 평가로 간주할 수 없다.

## 회귀 시험과 인수 기준

계획서의 체크는 해당 기능을 개발판에 연결하고 대응 시험에서 동작을 확인한 항목이다. 버전별 인수와 실모델 기준은 별도로 판정한다. 미체크 항목에는 일부 구현한 항목도 포함한다. 자동 시험은 프로젝트 폴더, 사용자 데이터, 공급자를 시험용으로 분리했다.

| 영역 | 확인한 동작 | 남은 검증 또는 범위 |
| --- | --- | --- |
| 공통·M7 | 종료 판정, 조기 종료 거부, 미검사·다른 검사·0건 구분, 지시 변경, 명령별 기록 | 자연어 조건의 누락 가능성, 체크포인트 밖의 명령 부작용, 실모델 자율 성공률 |
| M8 | 승인 대기 중 프로필 전환, 서버 호환성, CPU·CUDA 및 접두어 [측정](m8-results.md), 단일 응답의 도구 선택률 | 실제 SSE 도구 응답, 다단계 도구 선택, 장시간 메모리 압박, 서로 다른 실모델 간 전환 성능 |
| M9·M13 | CLI·GPUI 이력 공유, 직접 셸 시작과 종료, [WPF 관찰·포커스·선택·스크롤](m13-results.md#wpf-actions), 로컬 모의 WebDriver | 직접 셸은 줄 단위다. [Edge의 로컬 문서 스크롤](m13-results.md)을 확인했다. 제품 경로의 Firefox 제어, 물리 키보드, DPI별 실제 입력은 미확인이다. 픽셀은 수집하지 않는다. |
| M10 | Rust 정의 20건, Node 다중 파일 5개 프로젝트와 의존성 누락 수정, 변경 검사와 독립 검사 구분 | 외부 언어 서버는 모의 시험, 임의의 빌드 도구가 만든 부작용은 자동 복구하지 않는다. |
| M11 | 경로·심볼과 합성 결정 검색 36건, 분기와 삭제 이후 요약·공유 산출물, 누락 산출물 | 실제 사용자 기억과 자연어 질의의 순위 품질은 미측정이다. |
| M12 | 상충 인용과 숫자 대조, 오프라인 캐시, 제한적 PDF와 동적 공개 필드, WSL SearXNG 실제 검색 | 로컬 서버로 인수했다. [지원 형식](m12-web.md)을 벗어나는 문서는 처리하지 않는다. |
| M14 | 취소 전파, 자식 예산 정산, 실제 Git 작업 트리와 선택 적용 | 모델이 직접 병렬 변경부터 회귀 시험까지 마친 실사용 기록 |
| M15 | 월말 반복, 중단 원장, 대기와 중복 방지, 모의 공급자의 응답 유실 | 실제 계정 조회·메일 전송·일정 등록은 비활성, 로그인 재시작 시험 미실시 |
| M16 | Windows 프로세스 한도, 익명 원격 MCP 시험, 합성 자격 값 수명, 진단과 백업·복원 | 실제 원격 서버와 계정, 완전한 파일·네트워크 격리, 서명 및 새 PC 인수 |

### 항목별 인수 상태

| 계획 번호 | 검증 결과와 남은 범위 |
| --- | --- |
| M12-07 | 2026-12-13 WSL Docker에서 SearXNG를 기동하고 CLI와 보이는 GPUI에서 승인·검색·원문 대조와 한국어 답변을 각각 한 턴에 마쳤다. 거부 시 전송 0회, 한국어 4/5, 영어 4/5, 고정 자료 30/30으로 통과했다. [검증 결과](searxng-results.md) |
| M15-07 | 사용자 요청으로 모의 공급자까지 검증했다. 실제 계정 조회와 메일·일정 전송은 보류했다. |
| M16-08 | 현재 개발 PC에서 시험용 독립 폴더를 사용한다. 사용자 요청으로 개발 도구가 없는 새 PC 시험은 보류했다. |

### M16-01 승인과 접근 제한

실제 600초를 기다리는 [정책 시험](../crates/runtime/tests/policy.rs)에서 대기 시간이 0으로 기록되는 결함을 발견했다. 만료로 입력 대기가 취소될 때도 시간을 정산하도록 수정했다. 재시험 4건은 600.97초에 통과했다.

[CLI와 GPUI 브리지 비교](../apps/desktop/src/interop.rs)에서 별도 시험 4건이 통과했다. 읽기 전용과 승인 거부, 민감 경로의 대소문자 별칭과 정션, 승인 직전 같은 내용의 파일 교체, 추가 지시와 프로필 전환을 확인했다. 프로젝트 안내, 저장한 HTML과 도구 출력에 포함된 지시로 쓰거나 권한을 추가할 수 없었다. 두 클라이언트에서 동시에 승인 만료를 기다린 시험은 604.30초가 걸렸다. 늦게 허용해도 둘 다 거부로 끝났고 도구 실행과 파일 변경은 없었다. 시험은 스크립트로 입력했으며 실제 키보드나 외부 웹 서버를 사용하지 않았다.

### 12월 12~13일에 추가한 통합 시험

- **웹 요청**  [합성 전송 계층](../crates/runtime/src/web/transport.rs)으로 DNS 조회와 요청 전송 시도를 구분했다. 승인 거부, 민감 정보, 웹 끄기, 예약 워커 실행에서 두 값은 모두 0건이다. 실패하거나 민감한 응답도 원문 조회 한도에서 차감하고 네 번째 요청을 DNS 조회 전에 막는다. 실제 서버 품질과 TLS 연결은 보류했다.
- **PC 조작**  [모의 창 시험](../crates/runtime/src/desktop_actions/safety_tests.rs)과 [루프백 WebDriver 시험](../crates/runtime/src/desktop_actions/browser_tests.rs)을 포함해 대상 시험 18건이 통과했다. [실제 WPF 관찰과 조작](m13-results.md#wpf-actions)도 각각 1건 통과했다. 전경·소유자·배율·탭·문서·요소가 바뀌면 실행을 막고 UIA 전달 오류 후 추가 입력을 중지한다. 마지막 재검사와 실행 동안 같은 브라우저 세션의 잠금을 유지한다. 물리 입력과 실제 브라우저 시험은 별도다.
- **병렬 작업**  [검증된 적용 시험](../crates/runtime/src/worktree/verified.rs)과 [두 가지 수정안의 CLI 비교](m14-results.md)를 추가했다. `worktree_apply`에서 `verified=true`를 선택하면 검사 후 일부 파일만 적용하거나 다른 파일이 바뀐 상태에서 기존 검사로 승인할 수 없다. 미검증 수동 적용은 별도 안내를 표시한다.

### 재현할 수 있는 기록

#### 장애 시험의 근거

행마다 확인한 조건을 적었다. 특정 검사가 통과해도 다른 장치나 감사하지 않은 전송 경로까지 검증됐다고 볼 수 없다.

| ID | 재현 자료 | 관찰한 결과와 범위 |
| --- | --- | --- |
| F01 | [턴 시험](../crates/store/tests/turns.rs)과 A01-early | 조기 종료를 한 번 재계획한 뒤 근거가 없으면 실패한다. |
| F02 | [러너 응답](../crates/runner/src/tests.rs)과 [엄격한 인자 검증](../crates/agent-core/src/schema.rs) | 잘린 응답과 잘못된 인자를 거부한다. 네이티브 도구 조각을 병렬로 조립하는 방식은 미지원이다. |
| F03 | [추가 지시와 승인 거부](../crates/store/tests/turns.rs) | 지시 변경 이전의 승인을 재사용하지 않는다. |
| F04 | [교체와 경로 시험](../crates/tools/src/tests.rs) | 원본과 프로그램 교체, 경로 별칭과 정션을 거부한다. |
| F05 | [저널 장애 주입](../crates/tools/src/batch.rs)과 [정리 시험](../scripts/test-data-lifecycle.ps1) | 교체 도중 중단되면 해시로 복구하고 충돌 상태에서 삭제를 거부한다. |
| F06 | [검사 근거](../crates/agent-core/src/verification.rs) | 이전 버전의 통과 및 다른 명령으로 실패를 지우지 않는다. |
| F07 | [앱 연동](../apps/desktop/src/interop.rs)과 [숨은 창](../apps/desktop/src/smoke.rs) | CLI가 쓴 중간 턴을 다시 읽고 과거 승인 버튼을 비활성화한다. |
| F08 | [산출물](../crates/store/src/artifact_tests.rs)과 [페이지 조회](../crates/store/src/pages.rs) | 저장 한도와 손상·누락을 재현했다. 실제 디스크를 가득 채우지는 않았다. |
| F09 | [모의 회귀](../crates/store/tests/turns.rs)와 [실제 모델 두 개](#f09-live) | 100턴에서 모델 전환과 두 번의 강제 문맥 초과 후에도 첫 금지 조건, 현재 목표, 최신 실패 위치가 유지됐다. 새 세션에서 이전 대화 표식 0건을 확인했다. |
| F10 | [외부 조회](../crates/runtime/src/web.rs), [MCP 명세](../crates/runtime/src/mcp.rs), [기억](../crates/runtime/src/memory.rs) | 승인 후 검색어·명세 변경, 프로젝트가 다른 기억을 거부한다. 모든 형태의 명령 주입을 막는다는 보장은 없다. |
| F11 | [하위 작업](../crates/runtime/src/review.rs)과 [워커](../crates/runtime/src/schedule.rs) | 부모 취소가 전파되고 이미 확보한 회차를 다시 실행하지 않는다. |
| F12 | [초안과 공급자 대조](../crates/runtime/src/drafts.rs) | 로컬 모의 공급자의 응답 유실 후 영수증 대조, 미확인 보류, 반복 제출과 연결 재생성을 확인했다. 외부 서비스에는 전송하지 않았다. |

<a id="f09-live"></a>
#### F09 로컬 모델 전환과 문맥 초과 재현

2026-12-15 KST에 Qwen3.5 0.8B에서 2B로 교체한 시험이 **927.06초에 통과**했다. 51턴의 사용자 입력은 1,977바이트에서 528바이트로, 100턴은 2,453바이트에서 526바이트로 줄었다. 두 번 모두 한 번만 재시도했다. 새 세션에는 이전 사용자 입력과 시스템의 이전 목표·금지·실패 표식이 없었다. 시험 뒤 자식 러너가 남지 않았다. `target/R41-F09-live3.log`가 전체 실행 기록이다. 이전 두 실행은 빌드 중과 40턴 이후에 중단돼 결과에서 제외했다. [모의 회귀](../crates/store/tests/turns.rs)도 전반과 후반의 목표와 실패 위치를 구분해 통과했다. 근거는 `target/R41-F09-regression.log`다.

| 파일 | SHA-256 |
| --- | --- |
| CUDA 빌드 DumbRunner | `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55` |
| A 설정 · 8,192토큰 · auto | `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464` |
| A 가중치 · 0.8B | `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517` |
| B 설정 · 3,072토큰 · cuda | `90c877f9f3d727039984239d80fc8bad8f9178105079b78f6e463c319022e8c0` |
| B 가중치 · 2B | `aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223` |

[시험 코드](../crates/runtime/tests/context_switch.rs)는 별도 임시 저장소에서 한글·영문·코드를 섞어 100턴을 진행한다. 첫 턴에서 테스트 파일 변경을 금지한다. 49턴과 98턴은 각각 `parser.rs:213`과 `table.rs:127`에서 실패하는 모의 검색이며 나머지 98턴은 실제 모델과 대화한다. 50턴 후 첫 러너를 종료하고 저장소를 다시 열어 같은 세션을 이어 간다.

51턴과 100턴의 첫 요청에 한해 출력 한도를 문맥 크기와 같게 설정한다. [러너 어댑터](../crates/runner/src/protocol.rs)가 전송 전에 `context_length_exceeded`를 반환한다. 같은 턴의 재요청은 실제 모델로 전송한다. 두 입력 모두에서 금지 조건, 현 목표와 최신 오류 위치를 확인한다. 새 세션을 한 번 더 열어 이전 입력 유출도 검사한다. 이 시험은 모델에 전달한 문맥을 확인하며 답변의 의미 정확도나 서버의 메모리 고갈은 측정하지 않는다.

PowerShell 7에서 로컬 러너와 두 모델의 설정 파일을 지정한다. 두 번째 설정은 모델 파일의 절대 경로를 사용하는 별도 사본으로 준비하고 `text.context`를 3072로 설정한다. 아래 경로는 시험 PC의 예시다.

```powershell
$env:F09_RUNNER = 'D:\Works\Cpp\DumbRunner\build\media-cuda\DumbRunner.exe'
$env:F09_CONFIG_A = 'D:\Works\Cpp\DumbRunner\configs\multimodal.json'
$env:F09_MODEL_A = 'qwen35-small'
$env:F09_CONFIG_B = (Resolve-Path 'target/R41-F09-small-context.json' -ErrorAction Stop).Path
$env:F09_MODEL_B = 'qwen35-2b-cuda'
cargo test --offline --locked -p dumbagent-runtime --test context_switch -j 2 -- --ignored --nocapture
```

#### 이전 빌드의 모델별 실험

9B 공개 A01은 배포 구성 CLI와 기존 CUDA 러너 `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55`에서 별도 설정 `8a6cc2e146dc2f597d76459b7e467a02f01a100e2248dae730aaf1e3e770ae0a`을 사용했다. `Measure-AutonomousCoding.ps1 -Run target/autonomous/run-i3NPVk`로 시간 초과를 확인할 수 있다. 모델 응답이 끝나지 않아 생성 토큰 수와 실제 GPU 레이어 수를 확인하지 못했다. 이 결과는 파일과 심볼을 명시한 CPU 단건 평가와 분리한다.

추가 공개 평가 `run-Gswguh`도 0.8B CUDA에서 6건 모두 재현, 전체 완료 0건이었다. A01~A05는 편집 단계에서 멈췄다. A06은 98.544초 동안 8개 도구와 사전 검토된 승인 3건으로 올바른 파일을 변경하고 재검사까지 통과했다. 동일한 검사를 다시 선택해 회귀 실행에 이르지 못했다. 이후 현재 버전에서 성공한 최소 검사를 회귀 후보에서 제외했다. 평가 CLI는 `ee27bc5d3250bdfa4b3cf405f5ac52a115c339ef184f023dde3d59530386a831`이다.

공개 과제에서 `run-436tag`의 0.8B CUDA 모델은 6건 모두 실패를 재현한 뒤 테스트 진입점과 구현 파일을 읽었다. 각 과제에서 도구는 6회 실행했고 재현 명령 승인 1회, 수동 개입 0회였다. 유효한 편집에 이르지 못했다. 실모델 신규 문항은 공개 과제 통과 전이라 실행하지 않았다.

| 문항 | 경과 시간 | 오류 재현 | 수정 후 재검사 |
| --- | ---: | --- | --- |
| A01 | 79.205초 | 성공 | 미도달 |
| A02 | 74.064초 | 성공 | 미도달 |
| A03 | 92.863초 | 성공 | 미도달 |
| A04 | 260.920초 | 성공 | 미도달 |
| A05 | 229.066초 | 성공 | 미도달 |
| A06 | 80.131초 | 성공 | 미도달 |

한 줄 수정 제안을 추가한 개발 CLI `2cd87e15805b692edce659822392bad1bfb4dc345603a307d510a109720296c2`의 A01 재시험 `run-40euRh`도 29.486초 만에 수정 단계에서 미달했다. 실제 모델은 변경된 한 줄을 형식에 맞게 반환하지 못했다. 같은 CLI로 모의 공개 6건과 제어 3건 `run-ivgUK1`, 신규 문항 10건의 모의 시험 `run-fuqKR1`이 통과했다. 아래는 이 측정까지 이어진 개발 기록이다.

- 초기 통합 회귀 `run-fZUMw0`에서 모의 모델의 A01~A06과 조기 종료, 검사 생략, 잘못된 변경 후 복구까지 9건을 확인했다. 별도 검사를 에이전트의 실행으로 집계하지 않았다.
- 릴리스 구성의 시험용 CLI로 공개 회귀 `run-TsaPCW` 9건, 신규 문항의 시험 장치 검증 `run-MuQHAO` 10건이 통과했다. 두 회차 모두 모의 모델이다. 신규 문항은 별도 검사 57개를 포함하며 실모델용 첫 평가 기록을 생성하지 않았다. 심볼 평가 장치도 `57c8eff8413b4131a9551e767d7e732d`에서 자체 검증을 통과했다.
- 첫 실모델 A01 `run-AE8nei`는 75.873초 만에 도구 없이 종료했다. 두 번째 `run-HxAHx8`에서는 0.8B CUDA 모델의 첫 출력이 길이 제한에 걸렸다. 한 번 교정한 뒤 프로젝트 목록과 README를 확인했지만 검사 명령과 변경을 제안하지 못했다. 두 번 모두 미달이며 사용자 개입은 없었다.
- 세 번째 실모델 A01 `run-aP9TtH`는 175.716초 동안 JSON 형식 오류가 두 번 발생했다. 승인이나 실행은 없었다. 이후 재현과 회귀를 함께 요청한 작업에서 사용자에게 확인받을 검사 후보를 프로젝트 안내 문서에서 먼저 찾도록 변경했다.
- 네 번째 A01 `run-VLKKQz`에서는 모델이 직접 증상 검사 명령을 선택했다. 승인 한 건 뒤 실제 실패를 관찰했으나 변경을 제안하지 못해 38.213초 만에 미달로 끝났다. 이후 코드 위치가 명시된 컴파일 오류와 상대 경로가 명확한 JavaScript 테스트의 의존 파일을 따라 읽도록 보강했다.
- 9B CPU의 명시적 심볼 편집 `parse_config`는 1건 중 1건을 통과했다. `23e313eed6ec42e5afa1ef8ed11f60c7`의 총 소요 시간은 18분 12초였다. 모델은 `03b74727a860a56338e042c4420bb3f04b2fec5734175f4cb9fa853daf52b7e8`, CPU 러너는 `796d4d7da9922b9f007fb215bc28ed1e16cdf7afc81b23e05745fa98d78ba7c4`이다. 아래 두 번째 회차와 같은 CLI를 사용했다. 다른 빌드와 동시에 실행했으므로 성능 비교에는 사용하지 않는다.
- 두 번째 회차 CLI SHA-256은 `eec844101d81181e01370dd1ff62e9b1ad6f1677c0f5cfce53f2e2f7f9677bd2`, 기존 CUDA 러너는 `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55`, 설정은 `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464`, 사용자 입력은 `bfb41e6c0d4136fe4d87b75983541cc300fe42027e486d4e7360ec217e7a82ad`다.
- 이전 시험 `4a0357cc405d4b40bdc109c762948cc7`에서는 v0.1.0 패키지의 파일 6개를 대조하고 구버전 CLI에서 만든 5개 이벤트와 예약 1건, 설정을 검증했다. 새 CLI로 백업·복원·이전·분기 후 별도 복원본에서 구버전 CLI로 이력과 예약, 분기를 다시 확인했다. [이전 시험 스크립트](../scripts/test-upgrade-windows.ps1)를 사용했다.

PDF 기능을 켠 통합 시험은 첫 회차 141건에서 후속 회차 172건 통과로 늘었다. 후속 회차 기본 실행에서는 8건을 제외했다. CLI와 GPUI 사이 MCP 이력 연동, 로컬 WPF 관찰과 설치된 러너의 연결 시험은 별도로 수행했다. 부하가 높을 때 기존 5초 안에 MCP 초기 응답을 받지 못한 사례가 있어 대기 한도를 25초로 늘렸다. 전체 실행 제한은 90초다. 재시험에서는 echo 응답이 일치했다. 전체 대상 Clippy 경고 검사와 포맷 검사도 통과했다.

후속 단건 평가 `run-nUkqaZ`의 A06에서는 증상 검사와 회귀 시험이 모두 통과했다. 회귀 시험을 먼저 실행했으므로 순서 조건을 만족하지 않았다. 이후 새 버전에서 실패 재현 명령을 먼저 제안하고 새 버전의 최소 검사를 통과하면 다른 검사만 회귀 후보에 남기도록 바꿨다. 이 조정으로 기존 평가의 판정을 바꾸지 않는다.

공개 예제 페이지 시험은 2026-12-12 21시 25분 KST에 승인한 HTTPS 원문에서 주소와 본문, 확인 시각, 해시 필드를 검증했다. 페이지 추출기가 제목을 생략하므로 본문에 포함된 문서 예시 안내를 확인하도록 시험을 고쳤다. M12-07의 사용자 지정 SearXNG 실제 서버 시험은 사용자 요청으로 보류했다. [체크포인트 정리 시험](../scripts/test-data-lifecycle.ps1)은 미완료 저널 보존과 확정된 원본 삭제, 작업 폴더 불변을 확인했다.

자동 탐색을 추가한 후 `run-FTZHF2`에서 공개 6건과 제어 3건, `run-4ZiXBr`에서 신규 10건의 시험 장치를 모의 모델로 다시 통과했다. 두 회차와 0.8B 공개 평가 `run-436tag`는 동일한 개발 CLI `1a1441fc61b9e70bb59c5f6b424f151c87de64e6338233006013e9c4d1250b65`를 사용했다. `Measure-AutonomousCoding.ps1 -Run target/autonomous/run-436tag -Json`으로 실제 모델의 완료 및 미달 단계를 확인할 수 있다.

R30의 숨은 GPUI 창에서 각각 이벤트 1만 건을 가진 두 세션을 20회 전환했다. 매번 최근 100건의 순번과 본문 지연 표시를 확인했다. 입력창 그리기까지 p95는 입력 후 21.17ms, 세션 전환 후 66.83ms였다. 실제 모니터 표시, 물리 IME 키보드와 화면 배율별 시험은 남아 있다. [측정 방법과 한계](m9-results.md#2026-12-13-장기-세션-그리기)를 참고한다.

DumbRunner 쪽 서버, 서비스, 세션 처리, HTTP 검증 파일 6개는 시험용 C++ 빌드에 사용한 원본과 해시가 같았다. 작업 도중 별도 저장소의 초기 커밋 `8806f0d`에 해당 구현이 포함됐다. 시험한 CPU 실행 파일 해시는 `ca839dce4a00fcdaf24b75bfac7923e3695621d5e51e6ebf459bc22a74e2e61e`다. ZIP에는 모델과 DumbRunner를 포함하지 않는다.

[R34 개발용 CLI](m7-results.md#r34-first)와 [R35 실험판 ZIP](m7-results.md#r35)에서 v0.2.0 자율 수정 수치 기준을 확인했다. 실제 서비스와 새 PC 인수 결과는 [재개 계획](dumbagent-deferred-acceptance-plan.md)에 따라 별도 판정한다.
