# M7 자율 코딩 실측

<a id="r41"></a>
## 2026-12-15 · R41 개발용 CLI와 열여섯 번째 신규 평가

로컬 CUDA에서 Qwen3.5 0.8B(`qwen35-small`)와 같은 CLI로 공개·심볼·신규 과제를 실행했다. [v0.2.0 자율 수정 수치 기준](dumbagent-follow-up-development-plan.md#모델-성능-측정과-출시-기준)을 충족했다. R39 ZIP의 최초 성적은 4/10으로 유지한다.

| 평가 | 결과 | 실행 기록 |
| --- | --- | --- |
| 공개 | 6/6. A05는 변경 2건과 승인 7건, 나머지 5건은 각각 변경 1건과 승인 4건을 확인했다. | `target/autonomous/run-wPzN60` |
| 심볼 | 조회 10/10, 편집 9/10. `retry_limit`은 두 번째 JSON 형식 오류로 승인 전에 종료됐다. | `target/evaluation/e8bbf035da7546d18ce02be5f6d5691c` |
| [신규 16](../tests/fixtures/autonomous/holdout16.mjs) | 첫 시도 **8/10**. 실행 시간 합계 273.525초, 시간 초과 0건. 모델 응답 43건, 사용량 18,285토큰, 사전 정의한 자동 승인 37건, 수동 승인과 개입 각 0건. | `target/autonomous/run-Ui3uNa` |
| [기존 15](../tests/fixtures/autonomous/holdout15.mjs) | R39 첫 시도 4/10, R40 회귀 5/10, R41 회귀 10/10. `releaseEligible=false`이며 신규 성적에서 제외했다. | `target/autonomous-regression/regression-fifteenth-RzlL0H` |

신규 U04는 공백을 제거한 문자열의 코드 포인트 수를 구할 때 기존 코드와 같은 제안을 반복했다. U06은 최대 절대 진폭을 구하는 식에서 문법 오류와 같은 코드 제안으로 수정 횟수를 소진했다. 두 과제 모두 재현 후 변경 0건이다. U05는 하한을 수정한 다음 회귀 검사에서 상한 문제를 발견해 두 번째 변경까지 마쳤다.

[수정 후보 검사](../crates/agent-core/src/repair/witness/operations/adjustments.rs)에 관찰한 입력과 실패 출력으로 확인할 수 있는 정수 연산, 인덱스 보정, 누락값 처리와 유니코드 경계를 추가했다. 평가기는 미리 정한 변경만 자동 승인하며 다른 해법은 거부할 수 있다. 구현 담당자가 CLI를 고정한 뒤 문항을 작성했다. 과거와 원본·정답이 같았던 U04 초안은 모델 실행 전에 교체했다. 이전 160개 기록과 최종 10건에서 경로·요청문·대표 검사·원본·정답의 정확한 중복은 0건이었다. 의미상 유사성과 독립 출제 여부까지 검증한 결과는 아니다.

CLI SHA-256은 `d40c5e19d2926178d0e1f0e5df6aa7f315940a5f2005655c6328f5a76a7a855f`, 신규 문항 SHA-256은 `c7fcb93ce78d3b4338b47b13853ad6ea10a2142db25187209654ab490dfe5ea2`다. 로컬 원본이 있는 환경에서 아래 명령으로 첫 시도와 회귀 기록을 대조한다. 요약은 `target/R41-sixteenth-audit.log`, `target/R41-sixteenth-metrics.json`, `target/R41-replay-audit.log`, `target/R41-16b-overlap.json`에 남겼다.

```powershell
$public = 'target/autonomous/run-wPzN60'
$symbols = 'target/evaluation/e8bbf035da7546d18ce02be5f6d5691c'
$held = 'target/autonomous/run-Ui3uNa'
node scripts/evaluate/audit-coding.mjs --sixteenth $public $symbols $held
if ($LASTEXITCODE) { throw 'R41 판정 확인 필요' }
./scripts/evaluate/Measure-AutonomousCoding.ps1 -Run $held -Json
node scripts/evaluate/test-replay-coding.mjs --archives
```

<a id="r40"></a>
## 2026-12-15 · R40 숫자 필드 비교와 열다섯 번째 묶음 회귀

개발용 CLI에서 [숫자 비교 분석](../crates/agent-core/src/repair/witness/numeric.rs)을 보강했다. 기존 분석은 숫자 인자와 상수 사이의 경계만 다뤘다. 이제 같은 객체의 두 필드 또는 필드와 숫자 상수를 비교할 때도 경계의 포함 여부를 검토한다. 모든 예시에서 직접 읽을 수 있는 숫자 필드만 인정한다. 독립 조건의 엄격한 동등 비교는 유지한다. 진단과 기존 동작이 일치하고 예시를 모두 만족하는 편집 위치가 한 곳일 때만 후보를 제안한다. 실제 변경은 기존 승인 절차를 거친다.

| 확인한 항목 | 결과 |
| --- | --- |
| 비교기 시험 | 수정 전 실패 1건. 변경 후 필드 간 비교, 역순 상수, 누락된 값, 중복 후보, 잘못된 타입 등 통과. `target/R40-numeric-red.log`, `target/R40-core.log` |
| [R39 첫 시도](#r39)와 동일한 문항의 CUDA 회귀 | 4/10에서 5/10으로 변경. U03이 추가로 통과했다. U04·U05·U06·U07·U09는 변경 0건이다. U06의 승인은 거부됐다. |
| U03의 변경 범위 | 대출 사용 횟수와 제한을 비교하는 연산자만 `<=`에서 `<`로 수정했다. 대기자 수가 0인지 확인하는 조건을 보존했다. 증상 재현, 승인된 변경, 같은 검사 재실행, 회귀와 별도 검사가 통과했다. |
| 코드 검증 | 포맷과 전체 대상 Clippy 통과. 워크스페이스 337건 통과, 0건 실패, 19건 기본 제외. `target/R40-clippy.log`, `target/R40-workspace.log` |

회귀 CLI SHA-256은 `2c250e03b88b41074fee8093d3021d0c7c3255c8065f6438045207be790cd8e0`이다. [기록 검사](../scripts/evaluate/replay-coding.mjs)로 첫 시도와 입력을 대조하고 `target/R40-replay-audit.log`에서 `releaseEligible=false`를 확인했다. 이 변경은 R39 ZIP에 포함되지 않는다. R39의 최초 성적 4/10은 유지한다.

```powershell
node scripts/evaluate/replay-coding.mjs fifteenth target/autonomous-regression/regression-fifteenth-Xd4vSD --audit
```

<a id="r39"></a>
## 2026-12-15 · R39 Windows ZIP의 첫 실측

[커밋 f8e9155의 실험판](follow-up-status.md#r39-배포-후보)에서 **신규 과제 4/10으로 자율 수정 기준 8/10에 미달했다.** R35와 R36의 CLI는 다른 해시다. 이전 묶음과 난이도가 같다고 볼 수 없으므로 빌드 변경으로 인한 성능 차이로 해석하지 않는다.

| 평가 | 결과 | 최초 기록 |
| --- | --- | --- |
| 공개 A01–A06 | 6/6. A05에서 같은 턴 안에 두 번 수정 | `target/autonomous/run-WVmBW2` |
| 심볼 | 조회 10/10, 편집 9/10. `retry_limit`은 JSON 형식 오류를 교정하지 못해 편집 전에 종료 | `target/evaluation/724e23d440844fc694196f19237fc0aa` |
| [신규 도서관 업무 10건](../tests/fixtures/autonomous/holdout15.mjs) | U01·U02·U08·U10 완주. 나머지 6건 모두 파일 변경 0건 | `target/autonomous/run-duN784` |

구현 담당자가 CLI 빌드 이후에 출제했다. 별도 출제자 검토는 없었다. 고정 평가기에서 모의 시험 10건을 먼저 확인했고, 실제 모델의 최초 시도는 한 번만 등록했다. 문제 해시는 `09319de626da203078272940848bcb7731dd0d962f9f10cfa5664ebf5da6064a`다. 새 과제의 모의 시험과 실측은 각각 `target/R39-fifteenth-mock.log`와 `target/R39-fifteenth-run.log`에 남겼다.

U03·U05는 같은 내용의 수정안을 반복했다. U04·U09는 찾을 문자열이 기존 표현식에 없었고 재검토한 제안도 바뀌지 않았다. U07은 JSON 오류 이후 동일한 코드를 제안했다. U06은 평가기의 자동 승인이 거부됐다. 승인 규칙은 그대로 유지했다. 신규 문항 시간 합계는 244.355초, 자동 승인 22건, 거부 1건, 수동 개입 0건이다. 모델 요청 38건 중 응답 37건에서 보고한 토큰 하한은 15,652개다. 근거는 `target/R39-fifteenth-metrics.json`과 개별 이벤트다.

로컬 CUDA DumbRunner와 Qwen3.5 0.8B를 사용했다. [패키지 대조](../scripts/evaluate/Confirm-PackageCoding.ps1)는 ZIP의 20개 파일과 CLI·러너·설정·모델·문항의 평가 기록을 확인했다. 아래 명령의 결과는 `target/R39-package-coding.json`의 `codingCriteriaMet=false`, `releaseAccepted=false`, 종료 코드 1이다. [최초 기록 검사](../scripts/evaluate/test-replay-coding.mjs)는 총 13개 묶음의 기록과 회귀 점수 제외를 확인했다. 근거는 `target/R39-archive-test.log`다.

```powershell
$check = @{
    Archive = 'target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261215-053308.zip'
    Sha256 = '364B548A0CA023F8BBBD579A34D6F091D2569EF600E290CBFC1089678E6CEE45'
    PublicRun = 'target/autonomous/run-WVmBW2'
    SymbolRun = 'target/evaluation/724e23d440844fc694196f19237fc0aa'
    UnseenRun = 'target/autonomous/run-duN784'
}
./scripts/evaluate/Confirm-PackageCoding.ps1 @check
```

<a id="r35"></a>
## 2026-12-14 · R35 Windows ZIP의 첫 실측

[R35 실험판](follow-up-status.md#r35-배포-후보)에 들어 있는 CLI와 Qwen3.5 0.8B가 [자율 수정 수치 기준](dumbagent-follow-up-development-plan.md)을 충족했다. [패키지 검사](../scripts/evaluate/Confirm-PackageCoding.ps1)에서 ZIP의 해시와 파일 20개, CLI와 평가 기록의 일치를 확인했다. `target/R35-package-coding.json`의 판정은 `codingCriteriaMet=true`, `releaseAccepted=false`다. 새 PC 시험은 보류 상태다.

| 평가 | 결과 | 로컬 기록 |
| --- | --- | --- |
| 공개 A01–A06 | 6/6 | `target/autonomous/run-aWTvh0` |
| 심볼 조회·편집 | 조회 10/10, 편집 9/10 | `target/evaluation/b8173cc525d8421497799dec245cb742` |
| [열네 번째 신규 문항](../tests/fixtures/autonomous/holdout14.mjs) 첫 시도 | 10/10, 시간 초과 0건 | `target/autonomous/run-OdbbXS` |
| 모의 평가 | 10/10, 실측에서 제외 | `target/autonomous/run-5gBMqs` |

심볼 편집에서 `retry_limit`은 재시도 후에도 JSON 형식 오류로 끝났다. 신규 문항 U05에서는 첫 수정 뒤 회귀 검사에서 야간 승차권 종료 시각의 경계 오류를 찾아 같은 실행 안에서 다시 수정했다. 신규 문항의 모델 요청과 응답은 각 43회, 보고된 토큰은 18,361개, 문항 시간 합계는 528.267초였다. [평가기](../tests/fixtures/autonomous/evaluate.mjs)가 허용한 변경과 명령의 자동 승인은 43건이었다. 수동 승인, 개입과 거부는 모두 0건이었다. 세부 근거는 `target/R35-fourteenth-metrics.json`에 있다.

**평가 범위**  구현 담당자가 ZIP을 고정한 뒤 대중교통 시간표와 정류장 안내 등을 다루는 합성 문항을 작성했다. 독립 출제 검토는 없었고 이전 문항과 결함 유형이 겹친다. 기준 구현으로 증상 10건을 재현하고 문항당 공개 2건과 별도 4건, 총 60건의 출력과 입력 보존을 검사했다. 모델은 공개 검사와 코어가 관측 예시를 바탕으로 제안하는 제한된 수정 후보를 이용할 수 있다. 임의의 저장소에 대한 성공률로 일반화할 수 없다. CUDA 빌드의 러너를 사용했고 GPU에 실제로 올라간 레이어 수는 확인하지 않았다.

| 대조 대상 | SHA-256 |
| --- | --- |
| ZIP | `BC282BC0B4859414F929FFA09C589F9C1AC4E45E0FCCDB4BC0E0666D71B2FAA8` |
| CLI | `4bfc37107eada03b15fa9f461cd70be153b3bffe9a93a2f9625dc8e5ad493d44` |
| DumbRunner | `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55` |
| qwen35-small | `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517` |
| 설정 | `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464` |
| 열네 번째 문항 파일 | `93e7e770611215c949c797e3c90eba0dcae125901f2875a5488f219f25d4d32a` |

최초 기록이 보존된 개발 PC에서 아래 명령으로 다시 판정한다. 모델을 호출하지 않는다. [기록 검사](../scripts/evaluate/test-replay-coding.mjs)에서 등록된 열두 묶음의 첫 시도 잠금과 회귀 결과의 출시 판정 제외를 확인했다. 근거는 `target/R35-archive-test.log`다.

```powershell
./scripts/evaluate/Confirm-PackageCoding.ps1 `
  -Archive 'target/package/release/DumbAgent-0.1.0-experimental-release-win-x64-20261213-235326.zip' `
  -Sha256 'BC282BC0B4859414F929FFA09C589F9C1AC4E45E0FCCDB4BC0E0666D71B2FAA8' `
  -PublicRun 'target/autonomous/run-aWTvh0' `
  -SymbolRun 'target/evaluation/b8173cc525d8421497799dec245cb742' `
  -UnseenRun 'target/autonomous/run-OdbbXS'
```

<a id="r34-first"></a>
## 2026-12-13 · R34 열세 번째 묶음의 첫 실측

**Qwen3.5 0.8B와 R34 개발용 CLI가 [자율 수정 수치 기준](dumbagent-follow-up-development-plan.md)을 충족했다.** 공개 과제와 심볼 평가, 신규 과제에 같은 실행 파일, 로컬 모델, CUDA 빌드의 DumbRunner와 설정을 썼다. [감사기](../scripts/evaluate/audit-coding.mjs)는 `codingCriteriaMet=true`를 반환했다. 기존 R33 실험판 ZIP의 실행 파일과 구분한다.

| 구분 | 결과 | 근거 |
| --- | --- | --- |
| 공개 A01–A06 | 6/6 | `target/autonomous/run-nEvku5` |
| 심볼 조회·편집 | 조회 10/10, 편집 9/10 | `target/evaluation/42bfba8354f648418f4ec7b9fcbefdff` |
| [새 문항](../tests/fixtures/autonomous/holdout13.mjs) 첫 시도 | 10/10, 시간 초과 0건, 수동 승인·개입·거부 각각 0건 | `target/autonomous/run-2wcoZ9` |
| 같은 열세 번째 묶음의 모의 시험 | 10/10, 실제 성적에서 제외 | `target/autonomous/run-3ypQy0` |
| [열두 번째 묶음 재실행](#r34) | 10/10, 실제 신규 성적에서 제외 | `target/R34-replay-audit.log` |

**관측 내용**  신규 문항에서 모델 요청·응답 각 43회, 보고 토큰 18,318개, 문항 시간 합계 345.075초였다. U05는 첫 수정 뒤 회귀 검사에서 두 번째 끝점의 결함을 발견해 다시 수정하고 두 검사를 통과했다. 심볼 편집 한 건은 `retry_limit`의 원문을 읽은 뒤 JSON 출력 형식 오류로 교정 기회를 모두 써 승인과 파일 변경 없이 종료됐다. 같은 실패가 R33에서도 확인됐다.

**측정 범위**  실행 파일을 먼저 고정하고 구현 담당자가 온실 계측·경보·보고서 처리 과제를 작성했다. 외부 출제자 검토는 없었으며 일부 결함 유형은 이전 묶음과 유사하다. 프로젝트 밖 기준 구현으로 증상 10건과 공개·별도 검사 60건을 대조했다. 프로젝트에는 증상 검사와 회귀 검사를 제공했다. 코어가 실패 출력과 관측 예시를 대조해 제한된 수정 후보를 제시할 수 있다. 모델은 도구와 수정안을 선택하고, [평가기](../tests/fixtures/autonomous/evaluate.mjs)는 사전에 검토한 변경과 검사 명령만 자동 승인했다. 신규 문항 자동 승인은 43건이다. 이 시험으로 임의의 저장소나 배포판의 품질을 보증하지 않는다.

| 고정한 대상 | SHA-256 |
| --- | --- |
| R34 CLI | `018dac4fe4217d4de35d1dc3f59ab242f3000d12dcdb1b3585ac35ddc84c333a` |
| DumbRunner | `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55` |
| qwen35-small | `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517` |
| 설정 | `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464` |
| 열세 번째 문항 파일 | `42b1cc2e26919f33487e85908ba96a3de78f90b949b855ae8b35194fed3f118d` |

**원본 대조**  이 PC에서 저장소 루트 기준으로 아래 명령을 사용한다. 모델을 재실행하지 않는다. 다른 빌드의 재실행은 [회귀 절차](../scripts/evaluate/README.md)에 따라 분리한다.

```powershell
$held = 'target/autonomous/run-2wcoZ9'
node scripts/evaluate/audit-coding.mjs --thirteenth target/autonomous/run-nEvku5 target/evaluation/42bfba8354f648418f4ec7b9fcbefdff $held
if ($LASTEXITCODE) { throw '첫 시도 기록이나 코딩 기준 확인 실패' }
.\scripts\evaluate\Measure-AutonomousCoding.ps1 -Run $held -Json
node scripts/evaluate/test-replay-coding.mjs --archives
if ($LASTEXITCODE) { throw '회귀 기록 검증 실패' }
```

검사 기록은 `target/R34-thirteenth-check.log`, `target/R34-thirteenth-audit.log`, `target/R34-thirteenth-metrics.json`에 있다. `target/R34-archive-test.log`에서 11개 묶음의 첫 시도 기록과 회귀 성적 제외를 확인했다.

**CLI와 데스크톱 대조**  [데스크톱 연동 시험](../apps/desktop/src/interop.rs)에서 공개 여섯 턴의 저장소 사본을 데스크톱 브리지로 다시 열었다. 이력 대조, 대기 승인 취소, 도구처럼 보이는 문자열 처리, 쓰기와 경로 제한, MCP 세션 재개, 모의 동시 접수의 로컬 시험 6건이 통과했다. 보이는 창에서의 조작은 포함하지 않는다.

처음에는 시험 이름에 `interop::`를 사용해 별도 서버용 시험 하나도 선택됐다. [서버 시험](../apps/desktop/src/interop/searxng.rs)은 주소 환경 변수를 읽는 첫 단계에서 중단되어 전송이 없었다. 이후 로컬 6건만 이름으로 지정했다. 최초 기록은 `target/R34-interop.log`, 로컬 재검증은 `target/R34-interop-local.log`다. 서버 인수는 계속 보류한다.

<a id="r34"></a>
## 2026-12-13 · R34 열두 번째 묶음의 수정과 회귀

[R33 첫 실측](#r33)에서 파일을 바꾸기 전에 멈춘 네 유형을 다뤘다. R34는 개발용 CLI `018DAC4FE4217D4DE35D1DC3F59AB242F3000D12DCDB1B3585AC35DDC84C333A`를 사용한다. R33 ZIP과 실행 파일이 다르다.

| 동작 | 수정한 범위와 검증 조건 |
| --- | --- |
| 단위 환산 | [숫자식 검사](../crates/agent-core/src/repair/witness/arithmetic.rs)에서 JSON의 숫자 필드와 두 필드의 합·차를 읽는다. 기존 식이 실제 실패 출력을 재현하고 수정 후보 하나만 모든 관측값과 일치할 때 제안한다. 동적 속성 조회나 사용자 함수를 실행하지 않는다. |
| 목록 판정 | [조건식 검사](../crates/agent-core/src/repair/witness/operations.rs)에서 비어 있지 않다는 조건을 보존한 채 단일 불리언 필드의 `some`과 `every`를 대조한다. |
| 객체 정렬 | [Node TAP 진단](../crates/agent-core/src/repair/witness/diagnostic.rs)의 연속된 순번 아래에 평면 레코드를 한 단계 허용한다. 두 매개변수에서 같은 정수 필드를 빼는 비교식만 뒤집는다. 원본 배열을 복제하는 식만 대상으로 하고 동점 순서를 보존한다. |
| 입력값 보존 | [사용자 지시 해석](../crates/agent-core/src/task.rs)에서 독립된 값 보존 지시와 명시적 코드 수정 요청을 함께 인식한다. 소스 패치와 파일을 지정한 검사에 기존 승인 절차를 적용한다. 읽기 전용·파일 변경 금지·실행 금지는 유지한다. 불리언 조건이 참인 예와 거짓인 예가 모두 있을 때 두 반환값의 교환을 검토한다. |

지시 해석은 입력값 보존을 코드 검토 조건으로 전달한다. 모든 프로그램의 실행 중 부작용을 정적으로 증명하지는 않는다. 패치와 명령은 각각 검토해야 한다.

**검증 기록**  추가한 다섯 가지 식·출력 시험은 기존 코드에서 모두 실패했다. 지시 범위 시험을 더한 뒤 코어 114건과 Clippy를 통과했다. [CLI 모의 검토](../scripts/evaluate/test-repair-review.mjs) 32건에서 다른 입력으로 네 유형을 재현하고, 각 변경에 대해 증상 검사·패치·재검사·회귀 명령을 따로 승인했다. 모의 결과는 모델 성적에 포함하지 않는다. 기록은 `target/R34-red.log`, `target/R34-core.log`, `target/R34-clippy.log`, `target/R34-review.log`다.

**실제 모델 회귀 10/10**  같은 Qwen3.5 0.8B CUDA로 U02·U03·U06·U08을 포함해 열 건을 모두 완료했다. U08의 작업 계약에 입력값·저장값 보존이 남았고, 변경 파일은 소스 한 개였다. 자동 승인 43회, 수동 승인·개입·거부는 각각 0회다. 모델 요청과 응답 각 43회, 보고 토큰 18,313개, 문항 시간 합계 778.195초였다. GPU 사용률이 높은 상태였으며 속도 차이를 성능 개선으로 해석하지 않는다.

검사 대상은 `target/autonomous-regression/regression-twelfth-aTZ9HT`다. `target/R34-replay-audit.log`에서 최초 회차와의 연결 및 `releaseEligible=false`를 확인했다. 집계는 `target/R34-replay-metrics.json`에 있다. 워크스페이스는 `cargo test --workspace --locked --offline -j 1`로 327건 통과, 실패 0건, 기본 제외 17건이다. 근거는 `target/R34-workspace.log`다.

<a id="r33"></a>
## 2026-12-13 · R33 열두 번째 묶음의 첫 실측

[Windows 패키지](follow-up-status.md#r33-배포-후보)에서 추출한 CLI와 Qwen3.5 0.8B CUDA로 공개 과제 **6/6**, 심볼 조회 **10/10**, 편집 **9/10**, 신규 과제 **6/10**을 기록했다. 심볼 편집에서 `retry_limit`이 실패했다. 신규 기준 8/10에 미달해 `codingCriteriaMet=false`다. R31과 같은 점수지만 실행 파일과 신규 문항이 다르다.

CLI를 고정한 후 구현 담당자가 [오디오 목록 관련 열 문항](../tests/fixtures/autonomous/holdout12.mjs)을 작성했다. 이전과 유사한 결함 유형이 있고 별도 출제자 검토는 없었다. 기준 수정 검사 60건은 통과했다. 모의 실행은 U08에서 중단돼 9/10이었다. 첫 실측 전후로 문항을 수정하거나 실패를 재채점하지 않았다.

| 미완료 문항 | 파일 변경 전 종료된 이유 |
| --- | --- |
| U02 재생 시간 | 기존 코드와 같은 제안으로 수정 재시도 한도를 소진했다. |
| U03 앨범 완료 판정 | 한 곡만 확인하는 조건에 같은 의미의 검사를 추가했다. 평가기가 허용한 수정과 달라 거부했다. |
| U06 최신순 정렬 | 기존 코드와 같은 수정안을 반복했다. |
| U08 음소거 | 저장값 보존을 전체 변경 금지로 해석했다. 모의 실행은 거부됐고 실제 모델은 요청을 되물었다. 평가기가 입력을 닫아 취소됐으며 개입 1건으로 집계됐다. |

신규 과제에서 모델 요청과 응답 각 37회, 보고 토큰 15,822개, 문항 시간 합계 895.700초였다. 자동 허용 30건, 거부 1건, 수동 승인 0건이다. 공개 `target/autonomous/run-9Stt62`, 심볼 `target/evaluation/bdc0653e83a64ad1aef2cade28905d1d`, 신규 `target/autonomous/run-YcJiDT`를 사용했다. [감사기](../scripts/evaluate/audit-coding.mjs) 결과는 `target/R33-twelfth-audit.log`, 집계는 `target/R33-twelfth-metrics.json`이다. 별도 공개 기록 검사에서 변조 사본 10개와 불일치한 CLI 기록 5개를 거부했다. 근거는 `target/R33-test-audit.log`다.

## 2026-12-13 · R32b 열한 번째 묶음의 회귀

R31 첫 실측에서 멈춘 네 건을 포함해 같은 문항 **10/10**을 완주했다. [첫 실측 6/10](#열한-번째-묶음의-첫-실측)을 그대로 보존하고 회귀 결과에는 `releaseEligible=false`를 적용했다. 미사용 문항 최소 8/10 충족 여부는 이 회귀로 판정할 수 없다.

| 첫 시도에서 멈춘 동작 | R32b 변경과 검증 |
| --- | --- |
| 구분자 이후 본문 | [문자열 검사](../crates/agent-core/src/repair/witness.rs)에 원래 자료형을 전달한다. 구분자 누락 시의 null과 빈 본문을 따로 검사하며, 문자열 위치는 UTF-16 단위로 계산한다. 자바스크립트의 공백 처리도 확인했다. |
| 설정 우선순위와 이력 순서 | [후보 설명](../crates/agent-core/src/repair/witness/operations.rs)에 값이 0일 때의 우선순위와 조건부로 자르는 목록의 앞뒤 방향을 표시한다. 두 수정 모두 모델이 선택해 회귀 검사까지 마쳤다. |
| 빈 이름의 기본값 | [설정 필드 검사](../crates/agent-core/src/repair/witness/selection.rs)는 확인한 실패와 누락 또는 null의 별도 예시를 대조한다. 빈 문자열만 기본값 조건에 추가하고 공백 문자열·0·false는 보존한다. |

[수정 제안](../crates/agent-core/src/repair.rs)이 거부된 뒤에는 기존 반환식 전체를 다시 제안하거나 보류하도록 요청한다. 원문에 없는 조각을 제안했다가 정상 식으로 교정하는 경로는 모의 모델로 따로 검증했다. 원본 파일과 승인 범위, 재시도 예산은 그대로다.

R32b 디버그 CLI의 SHA-256은 `B6330D493DD99E187DC0099A3E5799E9A378CACB865F62820FEFB9A77439D3CC`다. Qwen3.5 0.8B CUDA 회귀에서 모델 요청·응답은 각 43회, 보고 토큰은 18,087개, 문항 시간 합계는 360.770초였다. 시험 장치 승인 43회, 수동 승인·개입·거부 각 0회였다. 기존 배포 ZIP과 이후 초안 원장 변경은 이 실행 파일에 포함되지 않는다.

실측 자료는 `target/autonomous-regression/regression-eleventh-fn3CUm`, 감사와 사용량은 `target/R32b-replay11-audit.log`, `target/R32b-replay11-metrics.json`에 있다. 코어 108건, 코어 전체 대상 Clippy 및 [모의 수정 검토](../scripts/evaluate/test-repair-review.mjs) 28건이 통과했다. 개발 PC 로그는 `target/R32b-core.log`, `target/R32b-clippy.log`, `target/R32b-review.log`다.

## 2026-12-13 · R31 정렬과 기본값 검토

[수정 후보 검토](../crates/agent-core/src/repair/witness/operations.rs)는 두 인자를 뺀 순서로 숫자 정렬의 방향을 판별한다. `slice()`로 만든 사본의 정렬과 `toSorted`를 지원한다. 관측한 입력으로 기존 실패가 재현되고 다른 예시까지 모두 만족할 때만 피연산자를 바꾸는 후보를 제시한다. 원본 배열을 직접 정렬하거나 비교 함수에 외부 호출·다른 변수가 들어가면 이 방식으로 추론하지 않는다. 기본값 변경은 0·거짓·빈 문자열을 보존하는지, 개수 변경은 누락한 속성을 포함하는지 설명한다.

R31 디버그 CLI의 SHA-256은 `FC0B0397D97C8FF1904217C98C5148F7D26F0F27F98F2C90C2757F8157BB6065`다. 이 CLI의 시험과 R30의 첫 평가를 구분한다.

| 검사 | 결과 | 개발 PC 기록 |
| --- | --- | --- |
| 워크스페이스 | 코어 106건을 포함해 313건 통과, 실패 0건, 기본 제외 16건 | `target/R31-workspace-sequential.log` |
| 코어와 데스크톱 | 두 패키지의 모든 대상에 Clippy 경고를 오류로 적용해 통과 | `target/R31-lint.log` |
| 수정 제안 | 모의 모델 시험 23건 통과. 복사 후 숫자 정렬 방향 변경과 기본값 0 보존 포함 | `target/R31-review.log` |
| 앱 간 연동 | CLI·데스크톱의 경로 차단, 입력 변경에 따른 승인 취소, 도구 형태의 텍스트 처리, 로컬 MCP 세션 재개 4건 통과 | `target/R31-interactive-single-node.log` |
| 이전 CLI 이력 | R30 공개 과제 여섯 건의 이벤트 240건 대조 통과 | `target/R31-interop-sequential.log` |
| 한 턴 모의 모델 | 승인 3회, 실제 도구 4회, 수정 전 검사 실패와 수정 후 통과 | `target/R31-coding-turn.log` |

위 앱 간 연동 4건과 이력 대조 1건은 기본 제외 시험에서 따로 실행했다. R30에서 워크스페이스 실행과 별도 테스트 빌드가 겹쳤을 때 데스크톱 시험이 비정상 종료되고 같은 실행 파일에 링크 오류가 발생했다. 이후 두 작업을 순서대로 실행해 R30과 R31에서 통과했다. 실행 파일 경합이 비정상 종료의 원인이었는지는 확정하지 못했다.

### 열 번째 묶음의 R31 회귀

같은 0.8B CUDA 모델의 [열 번째 묶음](#열-번째-묶음의-첫-실측)을 R31에서 재실행해 **10/10**을 완주했다. 간격 0 유지, 화물 내림차순 정렬, 대여 가능 수량 세 건이 추가로 통과했다. 승인 장치의 허용 43건, 수동 승인·개입·거부 각각 0건이었다. 요청·응답은 각각 43회, 보고 토큰은 17,777개, 문항 시간 합계는 710.488초였다. U07과 U08은 각각 189.817초, 173.445초가 걸렸다. 속도 개선은 입증하지 않았다.

회귀 감사에서 `releaseEligible=false`를 확인했다. 최초 7/10에 따른 출시 보류를 유지한다. 원본은 `target/autonomous-regression/regression-tenth-qjEZtH`에 있으며 판정과 측정값은 `target/R31-replay10-audit.log`, `target/R31-replay10-metrics.json`에 있다.

### 열한 번째 묶음의 첫 실측

R31 디버그 CLI와 Qwen3.5 0.8B CUDA의 공개 6/6, 심볼 조회·편집 각각 10/10, **신규 6/10**을 확인했다. 신규 8/10에 미달해 `codingCriteriaMet=false`다. 구현 담당자가 실행 파일을 고정한 뒤 [열 문항](../tests/fixtures/autonomous/holdout11.mjs)을 작성했다. 기존 결함 유형과 유사한 문항이 있고 외부 출제자 검토는 없었다. 기준 수정안 검사 60건과 모의 실행 10건은 점수에서 제외했다.

| 문항 | 관찰 결과 |
| --- | --- |
| U03–U07, U10 | 숨김 파일, 속성 창 너비, 경로 구분자, 초 단위 환산, 원본을 유지한 숫자 정렬, 줄 끝 공백 처리까지 여섯 건을 완주했다. U04는 첫 변경 후 회귀 시험에서 다른 경계의 실패를 재현하고 두 번째 변경과 검사를 마쳤다. |
| U01 로그 구분자 | 제안한 검색 문자열이 반환식에 없었다. 재시도에서 JSON 응답 형식 오류로 종료됐다. |
| U02 폴더 설정, U08 최근 이력 | 모델이 기대 동작을 질문해 시험 장치가 두 턴을 중단했다. |
| U09 표시 이름 | 기존 반환식에 없는 검색 문자열을 다시 제시해 수정 승인 전에 중단됐다. |

미완료 네 건 모두 변경 0건이다. 시험 장치 자동 승인 31건, 수동 승인·거부 각 0건, 개입 2건이었다. 문항 합계 510.455초, 모델 요청 38회, 응답 36회로 보고된 토큰 15,018개는 하한이다. 다음 개선은 수정할 원문 범위가 실제 반환식에 존재하는지 확인하는 단계와 질문으로 전환한 두 사례의 증거 검토부터 시작한다.

공개 `target/autonomous/run-Fx5PYY`, 심볼 `target/evaluation/1337afc62cb544eb92bae49ee05c9d0e`, 신규 `target/autonomous/run-etnqBX`의 첫 기록을 보존했다. 감사와 사용량은 `target/R31-eleventh-audit.log`, `target/R31-eleventh-metrics.json`에 있다. [회귀 기록 검사](../scripts/evaluate/test-replay-coding.mjs)에서 아홉 묶음의 원본, 첫 시도 등록과 출시 점수 제외를 검증했다. 기록은 `target/R31-archive-test.log`에 있다.

## 2026-12-13 · R30 목록과 범위 검토

[연산 판정](../crates/agent-core/src/repair/witness/operations.rs)에 고정 길이로 앞부분을 잘라 내던 식에서 같은 길이의 끝부분을 선택하는 후보를 추가했다. 0, 변수, 별도 호출이나 주석이 든 인자는 변환하지 않는다. 입력 예시를 모두 만족하는 수정이 하나일 때만 제시한다. 목록 조건은 빈 목록일 때의 결과와 함께 설명한다.

R30 디버그 CLI의 SHA-256은 `B7CE35C19D384F98C6A86E7EFDEB8EE0AB982EEA4D478E169D6D3FD58CD4A1F6`이다. 코어 105건과 Clippy를 통과했다. 모의 시험에서는 배열의 내용 대신 참조를 비교하던 검사를 수정한 뒤 21건이 통과했다. [모의 검토](../scripts/evaluate/test-repair-review.mjs)는 모델에 전달한 후보, 각 승인 시점의 파일 내용, 수정 후 두 명령과 종료 상태를 검사한다.

### 아홉 번째 묶음의 R30 회귀

같은 0.8B CUDA 모델과 R30 CLI에서 9/10을 완주했다. U10은 최신 두 항목의 순서와 짧은 목록의 보존을 확인했다. U07에서 모델이 추가 설명을 요청해 시험 장치가 중단했고 변경은 없었다. 문항 시간 합계는 338.455초, 요청·응답 각 41회, 보고 토큰 16,980개였다. 회귀는 신규 점수에서 제외한다. 원본은 `target/autonomous-regression/regression-ninth-P58WNZ`이며 판정과 사용량은 `target/R30-replay9-audit.log`, `target/R30-replay9-metrics.json`에 있다.

### 열 번째 묶음의 첫 실측

같은 CLI와 Qwen3.5 0.8B CUDA에서 공개 6/6, 심볼 조회·편집 각각 10/10, **신규 7/10**을 확인했다. 신규 최소 기준은 8/10이다. [문항 10건](../tests/fixtures/autonomous/holdout10.mjs)은 CLI를 고정한 뒤 작성했고 독립 출제자 검토는 없었다. 모의 시험 10건과 기준 수정안에 대한 별도 검사 40건은 실제 모델 점수에서 제외했다.

| 결과 | 세부 내용 |
| --- | --- |
| 완주 7건 | 줄바꿈 표식, 첫 녹음 신호, 인쇄 장수, 들여쓴 주석, 전환 범위, 상대 수위, 지역 코드가 통과했다. U05는 상한을 고친 뒤 회귀 시험에서 하한 결함을 발견하고 두 번째 변경을 별도로 승인받았다. |
| U06 간격 설정, U10 대여 가능 수량 | 모델이 변경을 확정하지 못하고 질문했다. 시험 장치가 대화를 중단했으며 파일 변경은 없었다. |
| U07 화물 정렬 | 현재와 같은 코드를 반복해 변경 승인 전에 중단됐다. |
| 사용량 | 문항 합계 403.590초, 모델 요청·응답 각 38회, 보고 토큰 15,527개였다. 시험 장치 승인 34건, 수동 승인 0건, 거부 0건, 개입 2건, 시간 초과 0건이었다. |

개발 PC의 공개 결과는 `target/autonomous/run-y9R0kF`, 심볼은 `target/evaluation/64dcfb0fd2fa4c4f913e10dc83ffdc0f`, 신규는 `target/autonomous/run-33Ad1d`에 있다. `target/R30-tenth-audit.log`와 `target/R30-tenth-metrics.json`에 판정과 사용량을 보존했다. [회귀 기록 검사](../scripts/evaluate/test-replay-coding.mjs)에서 보존된 여덟 묶음의 원본, 첫 시도 등록과 변조 거부를 확인했다.

### CLI 작업을 데스크톱에서 다시 열기

[대조 시험](../apps/desktop/src/interop.rs)은 원래 평가 PC에서 종료된 각 공개 과제의 SQLite 파일만 임시 폴더에 복사한다. 데스크톱 브리지로 여섯 세션을 열어 순번, 소속 세션, 승인, 도구, 판정 등 총 240개 이벤트가 CLI 기록과 일치하는지 검사했다. 이력을 여는 동안 새 실행과 실시간 이벤트는 없었다. 실제 창의 표시는 [GPUI 시험](m9-results.md)에서 별도로 다룬다.

첫 비교에서는 모델 로드 시간이 DB에 `0.0`, Node 평가 파일에 `0`으로 기록돼 A01의 19번째 이벤트에서 중단됐다. 모델 통계 중 정수로 정확히 표현할 수 있는 값만 표기를 맞춘 뒤 통과했다. 기록은 `target/R30-interop-metrics.log`에 있다. 재현할 때는 원본 프로젝트와 DB가 함께 있는 완료된 공개 회차를 지정한다.

```powershell
$env:DUMBAGENT_TEST_PUBLIC_RUN = (Resolve-Path 'target/autonomous/run-y9R0kF').Path
cargo test --locked --offline -p dumbagent-desktop desktop_reopens_public_coding_turns -- --ignored --nocapture
```

## 2026-12-13 · R29 한글과 영문이 섞인 문자열

[문자열 연산 판정](../crates/agent-core/src/repair/witness/operations.rs)에서 한글·이모지처럼 대소문자 변환으로 바뀌지 않는 문자가 포함돼도 영문 대소문자를 바꾼 결과를 검토할 수 있다. 비ASCII 문자의 대소문자가 달라지는 경우에는 자동 판정을 보류한다. 자바스크립트의 공백 제거 연산은 BOM과 전각 공백을 제거하고 U+0085를 유지한다.

R29 디버그 CLI의 SHA-256은 `3B5771CF0E6E8B497173BF2CB2934A0C07B833D7902BA9B9F4D3B737721344C4`다. 코어 104건, 엄격한 코어 Clippy, [모의 수정 검토](../scripts/evaluate/test-repair-review.mjs) 18건이 통과했다. 추가한 두 모의 사례에서는 한글 로그의 영문 접두사와 유니코드 공백 처리를 각각 검증했다. 전체 워크스페이스 시험은 코어를 포함해 311건 통과, 실패 0건, 기본 실행 제외 15건이었다. 기록은 `target/R29-core.log`, `target/R29-clippy.log`, `target/R29-review.log`, `target/R29-workspace.log`에 있다.

### 아홉 번째 묶음의 회귀

R29와 0.8B CUDA로 같은 문항을 다시 실행해 **8/10**을 완주했다. 앞서 해결한 일곱 건을 유지하고 U02에서 한글 파일명의 대소문자가 섞인 확장자를 인식했다. U07은 질문 뒤 시험 장치가 중단했고 U10은 기대값에 어긋난 수정안을 반복했다. 두 경우 모두 파일 변경은 없었다. 회귀 결과는 `releaseEligible=false`이며 [첫 평가](#아홉-번째-묶음의-첫-실측)는 7/10으로 유지한다.

요청 40회에 응답 40회, 보고 토큰 16,623개, 문항 시간 합계 951.709초였다. U02에서 첫 모델 응답에 약 221초가 걸렸다. 이 회차로 성능 개선을 판정하지 않는다. 원본은 `target/autonomous-regression/regression-ninth-MMl2w5`이며 `target/R29-ninth-audit.log`와 `target/R29-ninth-metrics.json`에 판정과 측정값을 기록했다.

## 2026-12-13 · R28 수정 후보 선택과 재검증

여러 변경이 관측값을 만족하면 [수정 요청](../crates/agent-core/src/repair.rs)에 선택 가능한 번호와 보류 형식을 간결하게 제시한다. 모델이 번호와 별도 소스 코드를 섞어 보내면 적용하지 않는다. 아래 측정에는 Python 시험 판정 변경도 포함됐다. 디버그 CLI의 SHA-256은 `65A1B50D5F98BAB02C3C9042834047EC81EDD5CE1D62EBF7AEB4648C6BB6BA46`이다. 배포 ZIP의 실행 파일과 구분한다.

| 검사 | 관측 결과 | 개발 PC 기록 |
| --- | --- | --- |
| 코어와 수정 검토 | 코어 103건, 엄격한 Clippy, 모의 모델 16건 통과 | `target/R28-core.log`, `target/R28-clippy.log`, `target/R28-review.log` |
| 여덟 번째 묶음의 회귀 | 0.8B CUDA에서 U04 경계값과 U09 반올림 모두 통과했다. 각 1개 파일을 변경했고 실패 재현·같은 검사·회귀 검사의 종료 코드는 각각 1, 0, 0이었다. 별도 검사도 통과했다. | `target/R28-regression-summary.json` |
| 공개 과제 | 6/6 완주 | `target/autonomous/run-aVhPhM` |
| 심볼 | 조회 10/10, 편집 10/10 | `target/evaluation/f33136f11fb24e899727f771f8336f6f` |
| [아홉 번째 묶음](../tests/fixtures/autonomous/holdout9.mjs) 모의 시험 | 10/10 통과. CLI 고정 뒤 문항과 별도 검사 40개를 작성했다. 외부 출제자 검토는 없었다. | `target/autonomous/run-FhHk1R` |

회귀 두 건은 각 네 번의 시험 장치 승인을 거쳤고 사용자 개입과 거부는 없었다. 이전 첫 평가 성적은 그대로 유지한다. 회귀와 모의 시험은 신규 과제 점수에서 제외한다. 공개 자료를 변조한 사본 10개와 실행 파일 보존 기록이 일치하지 않는 사본 5개는 모두 감사에서 거부됐다.

### 아홉 번째 묶음의 첫 실측

같은 R28 CLI와 0.8B CUDA 모델이 **신규 과제 7/10**을 완주했다. 첫 구분자 뒤의 문자열, 음수 내림, 앞 공백, 양 끝 경계, 한국어 표시, 단위 환산, 첫 표식 제거가 통과했다. [감사기](../scripts/evaluate/audit-coding.mjs)의 `codingCriteriaMet`은 `false`였다. 신규 과제 기준 8/10에 한 건 부족하다.

| 미완료 | 최초로 멈춘 단계 | 파일 변경 |
| --- | --- | --- |
| U02 확장자 | 같은 내용을 다시 쓰는 수정안을 반복해 재시도 한도를 소진했다. | 0건 |
| U07 변경 표시 | 모델이 수정안을 확정하지 못해 추가 설명을 요청했다. 시험 장치가 대화를 중단했다. | 0건 |
| U10 최신 두 기록 | 관측한 기대값과 일치하지 않는 수정안을 반복해 승인 전에 중단했다. | 0건 |

문항 시간 합계는 338.699초다. 모델 요청 41회 중 응답 40회가 기록돼 보고 토큰 16,711개는 하한이다. 시험 장치 승인 34건, 수동 승인 0건, 거부 0건, 개입 1건이었고 시간 초과는 없었다. U07에서 질문 후 중단한 건을 개입에 포함했다.

원본은 `target/autonomous/run-bHJvyE`에 보존했다. `target/R28-ninth-check.log`, `target/R28-ninth-audit.log`, `target/R28-ninth-metrics.json`에서 사전 검사, 판정과 측정값을 확인할 수 있다. [보존 기록 검사](../scripts/evaluate/test-replay-coding.mjs)에서 일곱 회차의 첫 시도와 회귀 결과 제외 규칙을 확인했다.

## 2026-12-13 · Python 시험 판정과 수치 수정안 검토

[시험 판정](../crates/agent-core/src/verification.rs)은 실행한 명령에 맞춰 [pytest와 unittest 요약](../crates/agent-core/src/verification/python.rs)을 구분한다. pytest에서는 표준 출력의 마지막 요약을, `python -m unittest`에서는 표준 오류의 실행 건수와 최종 상태를 확인한다. 건너뛴 시험과 예상된 실패를 통과 수에서 제외한다. `--co` 목록 조회, 필터 결과 0건, 요약이 없는 일반 출력으로는 통과를 인정하지 않는다. 수집·초기화 오류가 있으면 실패 재현을 확정하지 않는다.

| 시험 | 결과 | 개발 PC 기록 |
| --- | --- | --- |
| 코어 단위 시험과 Clippy | 103건 통과, 실패 0건. 모든 코어 대상의 경고를 오류로 처리해 통과했다. | `target/R27-core-confirmed.log`, `target/R27-clippy.log` |
| 실제 Python 3.12 unittest 출력 | 단독 실행한 파서에 정상 통과, 건너뜀, 예상된 실패, 단언 실패, 예외의 5개 결과를 대조했다. | `target/R27-python-live.log` |
| 실제 pytest 8.4.2 출력 | 정상 통과, 건너뜀, 실패와 통과 혼합, 필터 결과 0건, 수집만 수행한 결과를 대조했다. | `target/R27-pytest-checked.log` |
| 워크스페이스 | Python 판정 변경을 포함해 310건이 통과했다. 실패 0건, 기본 실행 제외 15건이었다. | `target/R27-workspace.log` |

[수정 요청](../crates/agent-core/src/repair.rs)은 첫 제안부터 선택할 수 있는 JSON 번호와 보류 형식을 명시한다. 수치 비교의 경계가 같을 때 참·거짓이 어떻게 달라지는지 설명하고, 반올림 후보가 여러 개면 양수와 음수에서의 동작을 각각 보여 준다. 승인 후 실제 검사와 회귀 시험을 다시 실행한다.

이 변경을 담은 디버그 CLI `4120B50B62AEA916C43C0CC89E46B5861F90880C96433AD654FE7D108371DEA1`에서 [모의 모델 시험](../scripts/evaluate/test-repair-review.mjs) 16건이 통과했다. 새로 추가한 두 경우는 경계값 제외와 두 번째 후보 선택이다. 각각 변경 1건과 프로그램 실행 3건의 개별 승인을 대조했다. 이 CLI는 Python 결과 판정 변경 전 사본이다. 기록은 `target/R27-review.log`에 있다.

같은 사본으로 여덟 번째 묶음에서 미완료였던 두 문제를 따로 실행했다. 0.8B CUDA 모델이 U04에서 경계값을 제외하는 변경을 제안하고 실제 검사, 회귀, 별도 검사를 통과했다. U09는 수정 응답 형식 오류가 두 번 이어져 쓰기 전에 중단됐다. 기록은 `target/R27-regression-summary.json`에 있다. 두 문항은 개발용 재실행이다.

U09의 요청 본문을 합성 작업 폴더에서 다시 구성해 같은 모델의 직접 응답을 조사했다. 번호와 소스 코드를 섞은 JSON은 허용된 선택 형식에서 벗어났다. 여러 후보를 제시할 때 응답 형식을 번호 선택과 보류로 좁힌 짧은 문구를 시험했다. 후보를 정순으로 주면 2번, 역순으로 주면 1번을 골랐으며 두 번호 모두 0 쪽으로 소수부를 버리는 연산이었다. 이 비교에서는 파일을 변경하지 않았다. 기록은 `target/R27-choice-probe.log`에 있다.

## 2026-12-13 R14 · 함수 반환식과 예시 대조

[함수 선택](../crates/agent-core/src/repair/function.rs)에서 읽은 소스의 내보내기와 반환 위치가 하나로 정해지면 반환식만 바꾼다. [검토 단계](../crates/agent-core/src/repair.rs)에서 예상 파일을 메모리에 구성해 전체 구문을 다시 확인한다. 잘린 원문이나 모호한 대상을 근거로 쓰지 않는다. 적용 뒤 재시험이 실패하면 직전 변경이 반영된 원문에 다음 제안을 대조한다.

[연산 대조](../crates/agent-core/src/repair/witness/operations.rs)는 구문 트리에서 지원하는 연산을 직접 해석한다. 프로젝트의 JavaScript를 실행하지 않는다. 서로 다른 입력이 둘 이상이고 원래 식이 관측된 실패와 일치할 때, 최대 32개 변경 중 모든 예시를 만족하는 한 개를 찾는다. 모델이 이미 관측한 예시와 모순되는 식을 제안하면 승인 전에 교정을 요청한다. 해석할 수 없는 코드에는 이 판정이 적용되지 않는다. 실제 성공 판정에는 변경 승인과 적용, 재검사 및 회귀 시험이 필요하다.

### R14d 개발 빌드

CLI SHA-256 `062A423477DB40535CE66DAE87B6E67626E59AD344FAB65DBBBF11B08C379770`으로 검사했다.

| 시험 | 관측 | 기록 |
| --- | --- | --- |
| [함수 단위 수정](../scripts/evaluate/test-function-repair.mjs) | 실제 CLI와 모의 모델로 2건 통과. 각 회차에서 승인 4건, 명령 종료 코드 1 → 0 → 0. 두 번째는 예시에 어긋난 제안을 한 번 교정했다. | `target/R14d-function-repair.log` |
| [검토와 중단](../scripts/evaluate/test-repair-review.mjs) | 모의 모델 6건 통과. 세 번째 수정 후 검사 실패 때 새 수정을 제안하지 않았다. | `target/R14d-repair-review.log` |
| 실제 0.8B, CUDA, 공개 6건 | **5/6**. 모델 응답 25회, 보고 토큰 9,839개, 문항 소요 시간 합계 425.807초. 수동 개입 0회. 이 실모델 회차에는 별도 대조 3건이 없다. | `target/autonomous/run-anw8GI`, `target/R14d-public-metrics.json` |
| 평가 기록 검토 | 변조 사본 10건과 실행 파일 사본·기록 불일치 5건을 거부했다. | `target/R14d2-auditor.log` |

공개 A02에서 앞쪽 공백이 있는 문자열을 처리할 때 접두어 검사 대신 문자열 전체에서 기호를 찾는 수정안이 나왔다. 보이는 예시는 만족하지만 중간에 기호가 있는 입력까지 바뀌어 평가기가 승인을 거부했다. 258.587초가 걸렸고 파일은 수정하지 않았다. 이후 접두어·접미어 검사의 해당 방향 공백만 제거하는 후보도 대조하도록 변경했다. 두 방식이 모두 예시와 일치하면 한 가지 방법만 타당하다고 결론 내리지 않는다.

### R14e 공개 회귀

입력의 양쪽 경계를 구분하도록 변경한 뒤 실제 0.8B CUDA 모델과 고정 CLI 사본 `B710B23377CE5B4D9C2BC014A03FDD60DCB6C13511A0C02E90159745D83B02EB`으로 공개 6건을 모두 통과했다. A02는 207.095초, 여섯 문항은 합계 986.076초였다. 기록은 `target/autonomous/run-nZfQxm`과 `target/R14e-public-audit.log`에 있다. 문항 제한을 360초에서 600초로 바꿨으며 A01은 408.681초가 걸렸다. 측정 중 다른 작업도 진행되어 두 빌드의 처리 속도는 직접 비교하지 않는다. 공개 문항의 회귀 결과는 신규 평가에 합산하지 않는다.

같은 CLI 사본과 러너·설정으로 심볼 조회 10/10과 편집 9/10을 기록했다. `retry_limit` 편집은 실패했다. `target/evaluation/1f3a2c36272e4c7a96b74f72d8a4eb87`의 개별 이벤트·검사 결과를 `target/R14e-baseline.log`에서 대조했다. 네 번째 신규 평가의 사전 검사는 CLI·러너·모델 파일과 선행 회차의 일치를 확인했다. 이 사본 이후 웹 검색 코드가 바뀌었으므로 결과는 위 해시의 CLI에 해당한다.

### 신규 평가 사전 검사

공개 6건을 모두 통과하지 못해 R14d로 네 번째 묶음의 첫 실모델 회차를 시작하지 않았다. 이전 세 묶음의 최초 기록과 잠금도 유지했다.

독립 출제자의 원안은 모의 검사에서 9/10이었다. 폴더 하나가 제품의 보호 대상이어서 읽기와 편집이 차단됐다. 원안 해시 `334a91c6a301a3bca198cda8b9956f26daeb0021f1a9bc3468cdaa8cead731ac`와 모의 실패 기록 `run-GzDihd`를 보존했다. 제품의 보호 규칙과 평가기는 유지했다. 출제자가 같은 깊이에서 해당 폴더명만 고친 [네 번째 묶음](../scripts/evaluate/README.md#네-번째-묶음의-사전-검사)은 모의 검사 `run-DOkRhk`에서 10/10이었다. 두 기록은 모두 평가 장치 검사이며 실제 모델의 신규 과제 실적에서 제외한다.

### 네 번째 신규 평가의 첫 실측

Qwen3.5 0.8B Q4_K_M의 CUDA 구성은 **1/10**을 완주했다. 공개 6/6과 심볼 조회 10/10·편집 9/10을 받은 같은 실행 파일로 확인했다. 해당 실행 파일의 모의 사전 검사도 10/10이었다. 실측 10건은 기준 8건에 미달해 자율 편집을 실험 기능으로 유지한다.

아홉 건은 테스트 실패를 재현하고 구현을 읽은 뒤 수정 단계에서 종료했다. 수정 전 검토에서 기존과 같은 코드 제안을 8회 거부했고, 잘못된 JavaScript 구문과 치환 대상 오류도 거부했다. 완주한 한 건은 승인을 받은 변경 후 증상 검사와 회귀 검사를 모두 통과했다. 문항 소요 시간 합계는 413.404초다. 모델 요청 34회 중 응답 기록은 33회이며, 보고된 토큰 13,542개는 하한이다.

최초 회차 `target/autonomous/run-S6mlUU`와 첫 시도 등록을 보존했다. 결과 대조는 `target/R14e-fourth-audit.log`, 사용량은 `target/R14e-fourth-metrics.json`에 있다.

같은 CLI에서 Qwen3.5 9B Q4_K_M의 CPU 구성도 공개 A01 한 건으로 확인했다. 2스레드와 문맥 8,192를 사용했다. 첫 모델 요청에 대한 응답 기록이 나오기 전에 900초 제한을 넘어 중단됐다. 소요 시간은 902.141초였고 승인과 변경은 0건이었다. `target/autonomous/run-OL3ee4`의 이 결과로 다른 공개 문항이나 9B의 신규 문항 성적을 판단할 수 없다.

### 수정 요청의 후속 변경

첫 수정 요청에서 실제로 실패한 입력, 관측한 출력과 기대 출력을 구조화해 전달한다. 같은 모듈에서 읽은 추가 예시도 함께 전달하며, 구조화한 예시가 있으면 진단의 중복 목록을 줄인다. 모델은 반환식 전체나 유일한 구간의 치환을 제안할 수 있다. 승인 전 구문·변경 범위 대조를 유지한다.

[수정 요청과 응답 검사](../crates/agent-core/src/repair.rs)의 관련 단위 시험 41건을 포함해 에이전트 코어 81건이 모두 통과했다. 새 시험은 최초 요청에 기대값과 실제 관측값을 모두 싣는지 확인한다. 기록은 `target/R15-repair.log`와 `target/R15-core.log`에 있다. 개선 CLI 사본의 SHA-256은 `2D9444C9DCF6785B8FD38B0BB6175B4407017D6F535121B0196B783BA6F15EBB`다. 이 사본과 모의 모델로 수정안 검토 6건, 함수 반환식 수정 2건, 변경 범위 거부·허용 각 1건을 통과했다. 기록은 `target/R15-test-*.log`에 있다.

같은 사본과 0.8B CUDA 모델로 이미 평가한 세 번째 묶음을 다시 실행해 **8/10**을 완주했다. 두 실패 문항은 재현까지 마쳤으며 변경 0건이었다. 모델 요청·응답은 각각 38회, 보고 토큰은 14,939개, 문항 소요 시간 합계는 459.330초다. 같은 문항의 이전 CPU 회귀는 1/10이었으며 러너와 실행 파일이 달랐다. 새 요청 형식만의 효과를 비교하려면 실행 조건을 맞춘 별도 시험이 필요하다. 이 결과는 신규 문항 점수에서 제외한다. 기록은 `target/autonomous-regression/regression-third-rNbDs0`, `target/R15-replay-audit.log`, `target/R15-replay-metrics.json`에 있다.

개선 CLI로 공개 과제 **6/6**, 심볼 조회 **10/10**, 심볼 편집 **10/10**을 확인했다. `target/autonomous/run-kJAuVO`와 `target/evaluation/01d5b9725e614208816e31153d2b1dd9`의 기록을 `target/R15-baseline.log`에서 대조했다. 같은 사본에서 공개 모의 과제 6건과 거짓 성공을 점검하는 대조 시험 3건도 통과했다. 모의 기록은 `target/R15-public-mock-metrics.json`에 있다. 공개·심볼 기준을 충족한 이 사본으로 다섯 번째 묶음의 첫 실측을 진행했다.

### 다섯 번째 묶음의 첫 실측

개선 CLI와 같은 0.8B CUDA 구성으로 새 문항 **6/10**을 완주했다. 공개 6/6과 심볼 조회·편집 각 10/10을 받은 사본이다. 새 문항은 제품 개발과 같은 작업에서 작성했으며 외부 출제자 검토는 없었다. [평가 절차](../scripts/evaluate/README.md#다섯-번째-묶음)대로 최초 실행 전에 문항 바이트를 고정하고 모의 시험 10/10과 참조 코드의 별도 검사 41건을 확인했다.

| 결과 | 판정 |
| --- | --- |
| 완주 6건 | 변경 승인, 같은 검사, 회귀 검사, 별도 검사까지 통과했다. 한 문항은 첫 수정 후 남은 경계를 다시 수정했다. |
| 수정 전 종료 4건 | 한 건은 JSON 형식 교정 뒤에도 응답을 읽지 못했다. 두 건은 보이는 예시를 만족하지 못하는 제안을 반복해 거절했다. 한 건은 빈 묶음의 조건을 빠뜨린 수정안을 평가기가 거부했다. |
| 사용량 | 문항 소요 합계 425.346초. 요청 38회, 응답 기록 36회, 보고된 사용량은 14,643토큰으로 하한이다. 시간 초과와 수동 개입은 0건이었다. |

서버 통계가 남은 응답 36건에서 GPU 레이어는 24개였다. 러너의 최대 GPU 할당은 648,189,312바이트, 최대 프로세스 RAM은 675,504,128바이트였다. 모델 로드를 기록한 요청 10건의 로드 시간 중앙값은 5.522초, 첫 토큰 시간 중앙값은 7.511초였다. 로드가 0으로 기록된 요청 26건의 첫 토큰 시간 중앙값은 8.957초였다. 요청 내용과 장치 부하가 서로 달라 재사용에 따른 속도 변화로 해석하지 않는다.

최초 회차 `target/autonomous/run-yF0QFp`와 시도 등록을 보존했다. 판정은 `target/R16-holdout5-audit.log`, 사용량은 `target/R16-holdout5-metrics.json`에 있다. 기존 문항의 회귀 8/10은 이 성적에 합산하지 않는다. 신규 기준 8/10에 미달했으므로 자율 편집은 실험 기능으로 유지한다.

### 다섯 번째 실측 후 수정

문자열 위치 계산에 쓰이는 정수 인자의 `slice`를 해석 범위에 추가했다. 문자열의 길이와 위치는 UTF-16 코드 단위로 계산하며, 고립된 서로게이트가 생기는 범위는 판정하지 않는다. ASCII 접두·접미 비교에서 대소문자 정규화를 검토하고, 동일 객체의 두 필드를 `??`로 읽을 때 우선순위 교환과 단락 평가를 검증한다. 각 후보는 실패한 원래 식과 관측 예시를 대조한다.

수정안 선택 지시에도 제공된 예시에서 확인할 수 없는 사용자 조건을 대조하도록 명시했다. 관측 예시를 만족한 후보도 변경 승인과 재검사를 거친다. 별도 입력을 사용한 새 회귀 시험 3건을 포함해 에이전트 코어 84건이 통과했다. 전체 워크스페이스는 291건 통과, 실패 0건, 기본 실행 제외 14건이었고 전체 Clippy도 통과했다. 기록은 `target/R17-core.log`, `target/R17-workspace.log`, `target/R17-clippy.log`에 있다. 새 코어는 앞서 검증한 Windows ZIP의 빌드 이후에 변경됐다.

개선 CLI `CFB3900EA0243064A939740284F26C1B6B8D5FBC9FAB21A6EE478D42F8841F41`와 같은 0.8B CUDA 러너·설정으로 다섯 번째 묶음을 다시 실행해 **9/10**을 완주했다. 첫 회차의 실패 네 건 중 세 건을 수정하고 재검사했다. 빈 묶음 조건을 빠뜨린 제안 한 건은 승인되지 않았고 파일 변경은 없었다. 요청·응답 각 46회, 보고 토큰 19,067개, 문항 소요 합계 564.507초였다. 장치 부하와 제안 횟수가 달라 첫 회차와의 시간 차이를 성능 개선으로 해석하지 않는다.

회귀의 원본은 첫 회차 `run-yF0QFp`이며, 결과는 `target/autonomous-regression/regression-fifth-ZVZ3g3`, `target/R17-replay-fifth-audit.log`, `target/R17-replay-fifth-metrics.json`에 있다. 승인 이력 검사에서 과거 네 회차와 모의 기록 40건을 대조했고, 기존 첫 회차가 있는 묶음의 새 시도는 차단했다. 회귀 결과는 신규 성적에 합산하지 않는다.

같은 개선 CLI로 공개 **6/6**과 심볼 조회·편집 각각 **10/10**을 통과했다. `target/autonomous/run-t02RCH`와 `target/evaluation/8afd5c45d3054a32b907deb9adc4a6eb`를 입력으로 `target/R17-baseline.log`를 생성했다. 여섯 번째 묶음 사전 검사는 실행 파일·러너·설정·모델 가중치와 신규 문항 해시를 대조했다. 별도 검사 37건과 모의 시험 10건이 모두 통과했다. 사전 검사와 모의 결과는 각각 `target/R18-holdout6-check.log`와 `target/R18-holdout6-mock-metrics.json`에 있다.

### 여섯 번째 묶음의 첫 실측

개선 CLI와 0.8B CUDA 모델의 첫 신규 평가에서 **4/10**을 완주했다. 공개 6/6과 심볼 조회·편집 각 10/10을 통과한 실행 파일과 같은 러너·설정을 썼다. 네 문항에서 재현, 변경, 동일 검사, 회귀, 별도 검사를 모두 확인했다. 이 회차에 사용한 새 10문항은 제품 개발과 같은 작업에서 작성했으며 외부 출제자 검토는 없었다.

여섯 실패 문항은 모두 첫 파일 변경 전에 종료됐다. 제안 세 건은 후속 탭 보존, 단위 환산, 기존 색상 유지 조건과 각각 어긋나 승인되지 않았다. 다른 세 건은 같거나 빈 치환을 반복했거나 수정 응답을 JSON으로 읽지 못했다. 시간 초과와 수동 개입은 0건이었다. 요청 38회 중 응답 기록은 36회, 기록 토큰은 15,225개로 하한이며 문항 소요 합계는 379.325초였다.

첫 회차는 `target/autonomous/run-sXuvfj`에 보존했다. 판정과 사용량은 `target/R18-holdout6-audit.log`, `target/R18-holdout6-metrics.json`에 있다. 다섯 번째 묶음의 재실행 9/10은 추가 수정의 회귀 근거다. 최신 첫 평가 4/10은 공개·심볼 기준을 통과했더라도 신규 기준 8/10에 미달한다.

### 여섯 번째 실측 후 수정

빈 배열을 명시적인 경계 예시로 읽을 수 있게 했다. 관측된 실패가 빈 배열에 한정되고 원래의 `every` 조건이 다른 예시를 만족하면, 데이터가 비었는지를 먼저 검사하는 조건을 후보로 검토한다. 정수 배율이나 제수의 후보는 실패 입력과 기대값에서 도출한 뒤 관측한 모든 수치의 결과를 대조한다. 후보에는 기존 변경 승인과 재검사를 적용한다.

새 회귀 시험 3건을 포함해 에이전트 코어 87건과 코어 Clippy를 통과했다. 릴리스 CLI `66401F2DBE45B07D1F659DC7A9F7A7859B1E4A57DB2BD7702BCA54740A86D44F`와 같은 0.8B CUDA 모델로 여섯 번째 묶음을 다시 실행해 **6/10**을 완주했다. 음수 목록의 최댓값, 단위 환산, 빈 목록의 조건 세 건을 해결했다. 일반 `&&` 식에도 새 검사가 적용되면서 두 단계로 범위를 조정해야 하는 수치 문항의 첫 수정이 새로 차단됐다. 남은 실패 세 건은 후속 구분자 보존, 비어 있는 설정값과 기본값 선택, 반복 문장부호 축약이었다. 실패 네 건 모두 파일 변경이 없었다.

회귀는 `target/autonomous-regression/regression-sixth-99TJhh`에 있다. `target/R19-replay-sixth-audit.log`로 열 건을 대조했다. 요청·응답 각 39회, 보고 토큰 16,081개, 문항 소요 합계 455.391초였다. 시간 초과와 수동 개입은 0건이었다. 기존 문항 회귀이므로 신규 성적에 합산하지 않는다.

수치 범위 문항의 단계적 수정을 복구하기 위해 `&&` 검사를 배열 길이 조건에 한정했다. 한 번의 변경으로 첫 경계를 바로잡고 다음 변경으로 둘째 경계를 바로잡는 경우를 새 시험에 포함했다. 에이전트 코어 88건과 코어 Clippy를 통과했다. 릴리스 CLI `A6984AE7639107A3273AAF346EBF5E19462A1BF82461577C0B42F89FB58F7B9B`는 공개 A05에서 모의 모델과 0.8B CUDA 모델 모두 두 건의 변경을 차례로 적용하고 재검사를 통과했다. 실모델 회차는 `target/autonomous/run-uttCR4`이며 소요 시간은 111.005초였다. 여섯 번째 묶음의 점수는 별도로 확인한다.

이스케이프된 구분자 뒤의 원문을 보존하고, 구분자가 없을 때는 기존 기본값을 사용하도록 수정 후보를 추가했다. 두 개씩 바꾸던 문장부호는 같은 문자가 연속한 구간 전체를 하나로 줄이는 후보를 검토한다. 기존 빈 문자열 검사에는 관측된 `null` 값의 기본값 처리를 추가하고, 유지되는 값은 그대로 둔다. 세 후보 모두 원래 동작의 실패를 확인하고 읽어 온 예시와 대조한다. 추가 회귀 시험을 포함해 에이전트 코어 91건이 통과했다. 기록은 `target/R21-core-confirmed.log`에 있다.

디버그 CLI `33B6407128E893EB5F86F3315DCB56EB13CA0BCDECFBA9BC84EB80A98FD4B254`의 모의 모델 시험 10건도 통과했다. 세 후보의 사용자 승인, 동일 검사와 회귀 시험 성공을 대조했다. 기존 거부·재시도 한도와 변경 뒤 회귀 실패 처리도 확인했다. 기록은 `target/R21-debug-review-confirmed.log`에 있다.

같은 디버그 CLI와 0.8B CUDA 모델로 여섯 번째 묶음의 회귀 **9/10**을 확인했다. 후속 구분자 보존과 빈 설정값 처리가 통과했고, 수치 범위 문항의 두 단계 수정도 다시 완주했다. 마지막 문항은 참조 코드에 있는 하이픈 대신 같은 문자를 뜻하는 `\x2D`를 제안했다. 자동 검토가 코드 불일치로 거부해 파일 변경이 없었다. 제안과 같은 정규식은 별도의 입력·출력 검사 6건을 통과했다. 이 추가 검사로 회귀 점수를 변경하지 않았다.

회귀 기록은 `target/autonomous-regression/regression-sixth-47Du3u`, `target/R21-debug-replay-audit.log`, `target/R21-debug-replay-metrics.json`에 있다. 요청·응답 각 42회, 보고 토큰 17,728개, 문항 소요 합계 813.118초였다. 별도 문장부호 검사는 `target/R21-u10-equivalent.log`에 있다. 이 회귀의 `releaseEligible`은 `false`다.

### 일곱 번째 묶음 사전 검증

앞선 회귀에 쓴 디버그 CLI 사본을 고정한 뒤, 다른 파일 경로와 입력을 쓰는 새 유지보수 문항 10개를 작성했다. 외부 출제자 검토는 없었다. 참조 코드에서 재현·회귀 입력과 별도 검사 41건을 대조했고, 모의 모델로 새 문항 10건 모두 승인과 재검사 절차를 통과했다. 여섯 번째 묶음의 결과를 일곱 번째 묶음으로 제출하면 감사 단계에서 거부한다. 기록은 `target/R22-holdout7-reference.log`, `target/R22-holdout7-mock-metrics.json`, `target/R22-seventh-mismatch.log`에 있다. [일곱 번째 묶음 실행 절차](../scripts/evaluate/README.md#일곱-번째-묶음)

같은 디버그 CLI에서 공개 과제 6/6을 다시 완주했다. 0.8B CUDA 모델 요청·응답 각 28회, 보고 토큰 11,401개였다. 증거는 `target/autonomous/run-NBDlc8`, `target/R22-debug-public-audit.log`, `target/R22-debug-public-metrics.json`에 있다. 최신 코어의 경고를 오류로 처리한 Clippy 검사도 통과했다. 일곱 번째 묶음의 첫 실측 점수는 아직 없다.

같은 수정 사항을 포함한 별도 릴리스 프로필 CLI를 빌드하고 SHA-256 `7906B5A114BD459F6C7C6897816EB27A83A4BC6856D78475CE9F19C12BD5165F`로 고정했다. 릴리스 사본에서 CLI 모의 시험 10건, 0.8B CUDA 공개 과제 6/6, 심볼 조회와 편집 각각 10/10을 통과했다. 빌드는 `target/R21-release.log`, 공개·심볼 실측은 `target/autonomous/run-zE1BXW`와 `target/evaluation/62bd873ce3e34c43baab1d7c0ce71223`, 사본과 승인 이력 감사는 `target/R22-release-baseline.log`에 있다. 신규 과제도 이 릴리스 사본으로 판정한다.

### 일곱 번째 묶음의 첫 시도 중단

사전 검사를 통과한 릴리스 CLI와 0.8B CUDA 모델로 `target/autonomous/run-rEF6y7`을 시작했다. 첫 두 문항은 증상을 재현한 뒤 수정 제안의 JSON 형식 교정에 실패했으며 파일 변경은 0건이었다. 세 번째 문항이 시작된 뒤 도구 연결이 끊겼고 다시 확인했을 때 실행 핸들이 사라져 있었다. 세 번째 문항의 최종 기록과 나머지 일곱 문항의 실행 기록, 전체 판정에 필요한 CLI 사본과 선행 검사 확인서는 생성되지 않았다. 전체 점수는 미판정이다. 같은 문항과 모델의 새 최초 회차를 거부하고 등록 파일의 해시가 유지되는지 확인했다. 사전 검사, 실행과 재시도 차단은 `target/R22-release-seventh-check.log`, `target/R22-release-seventh-first.log`, `target/R23-holdout7-no-retry.log`에 있다.

후속 수정은 `slice(-n)`이 가져오는 끝부분과 `slice(0, n)`이 가져오는 시작 부분을 관측 예시로 대조한다. 폭과 기존 길이 조건은 유지한다. 수치 예시만으로 내림과 소수부 절삭을 가를 수 없으면 각 후보의 방향을 함께 표시해 사용자 조건에 맞게 검토할 수 있게 했다. 선택한 변경은 기존 파일 승인과 재검사를 거친다. 새 단위 시험을 포함한 에이전트 코어 93건과 Clippy가 통과했다. 기록은 `target/R23-core-confirmed.log`와 `target/R23-clippy.log`에 있다.

같은 작업 트리에 추가된 웹 조사 프롬프트에서 JSON 객체의 길이를 계산하는 직렬화 방식도 수정했다. 통합 소스에서 코어 94건과 Clippy를 다시 통과했다. 기록은 `target/R23-core-integration.log`와 `target/R23-clippy-integration.log`에 있다.

통합 릴리스 CLI `2484C8E93A4EE5FB9CF9588ECD7F84BBACF6A1CF5BE75DD808537AFE5271B22C`로 모의 모델 시험 12건을 완주했다. 별도 0.8B CUDA 개발 시험에서 제목의 시작 부분 보존과 정수 내림 방향 선택 모두 재현, 변경 승인, 동일 검사, 회귀 시험, 각 과제의 별도 검사 4건을 통과했다. 내림 과제에는 음수 입력도 별도로 검사했다. 두 과제 모두 승인 거부와 승인 외 실행은 0건이었다. 이 두 과제는 알려진 실패 유형을 검증했으며 신규 평가 점수와 별도로 기록한다. 기록은 `target/R23-review.log`, `target/R23-local-repair-IaWGou`, `target/R23-targeted-cuda.log`에 있다.

### 여덟 번째 묶음 사전 검증

통합 릴리스 CLI를 먼저 고정하고 새 문항 10개와 별도 검사 40개를 작성했다. 외부 출제자 검토는 없었다. 참조 코드로 첫 실패와 모든 기대 출력을 대조했고, 고정한 CLI에서 모의 시험 10/10을 통과했다. 기록은 `target/R24-holdout8-reference.log`, `target/autonomous/run-nHJ6NJ`, `target/R24-holdout8-mock-metrics.json`에 있다. [여덟 번째 묶음 실행 절차](../scripts/evaluate/README.md#여덟-번째-묶음)

같은 릴리스 사본과 0.8B CUDA 구성에서 공개 6/6, 심볼 조회·편집 각각 10/10을 확인했다. `target/autonomous/run-cSn8sl`과 `target/evaluation/70011d5a657f4249b32abb51f36db8fe`를 근거로 `target/R23-release-baseline.log`를 생성했다. CLI·모델·문항을 대조한 사전 검사는 `target/R24-holdout8-check.log`에 있다.

### 여덟 번째 묶음의 첫 실측

같은 릴리스 CLI와 0.8B CUDA 구성으로 신규 과제 **6/10**을 완주했다. 시간 정규화, 상자 번호 채우기, 마지막 구분자, 오른쪽 공백 제거, 목록 조건, 기본값 우선순위가 통과했다. 네 실패는 수치 경계 수정안의 확인 질문과 시험 장치의 취소, 목록 개수 수정안의 출력 잘림, 반올림 방향 오류에 따른 승인 거부, 줄바꿈 처리 수정안의 JSON 형식 오류였다. 네 문항의 파일 변경은 0건이었다.

첫 시도는 `target/autonomous/run-5oEPi0`에 보존했다. `target/R24-holdout8-audit.log`와 `target/R24-holdout8-metrics.json`에 판정과 사용량이 있다. 요청 38회 중 응답 36회였으며 보고 토큰 14,871개는 하한이다. 문항 시간 합계는 453.273초였다. 같은 실행 파일에서 공개·심볼 기준을 충족했고 신규 8/10에는 미달했다.

후속 수정은 레코드 목록의 단일 필드 조건을 반전한 뒤 항목 개수를 대조하고, 같은 문자열 패턴을 첫 한 번 또는 전부 치환하는 후보를 비교한다. 이 경로는 리터럴 문자열의 치환만 해석한다. 독립 빌드 폴더에서 코어 99건과 Clippy를 통과했다. 디버그 CLI `EE32928366467D11AAF51CB3092975C7955F38EB9B4D423983EBD18BED11D812`의 모의 모델 시험 14건도 모두 통과했다. 두 새 경우에서 승인, 파일 반영, 동일 검사와 회귀 시험을 대조했다. 기록은 `target/R25-core-isolated-confirmed.log`, `target/R25-clippy-isolated.log`, `target/R25-cli-review.log`에 있다.

같은 디버그 CLI와 0.8B CUDA 모델로 여덟 번째 묶음의 **회귀 8/10**을 확인했다. 조건에 맞는 목록 항목을 세는 U08과 줄바꿈 처리 U10을 추가로 완료했다. 남은 U04와 U09의 변경은 0건이었다. 요청·응답 각 42회, 보고 토큰 17,214개, 문항별 소요 시간 합계 1,232.029초를 기록했다. 회귀 결과에는 `releaseEligible=false`가 기록됐고 신규 기준에는 첫 평가 6/10을 적용한다. 회차는 `target/autonomous-regression/regression-eighth-nDmnPw`에 있고, 판정과 사용량은 `target/R25-replay-eighth-audit.log`, `target/R25-replay-eighth-metrics.json`에 있다.

## 2026-12-13 R13 · 승인 전 수정안 검토

### 형식 교정과 코드 수정

[검토 단계](../crates/agent-core/src/repair.rs)는 모델이 제시한 한 줄, 반환식, 일부 치환과 도구의 패치 제안에서 최종 코드를 만든 뒤 [JavaScript 구문](../crates/agent-core/src/repair/syntax.rs)을 대조한다. 이 경로에서 한 문장을 여러 문장으로 늘리는 변경, 구문 오류, 공백·불필요한 괄호·단순 따옴표만 바꾼 제안을 승인 전에 거른다. 기존 화살표 함수는 선언과 매개변수를 유지한다. 의미가 같은 모든 프로그램을 판별할 수는 없다. 일반 파일 편집 도구의 코드 실행 권한이나 격리 조건은 바뀌지 않는다.

[실행 엔진](../crates/agent-core/src/engine.rs)은 불완전한 JSON의 형식 교정 1회와 수정안 재시도 2회를 따로 센다. 유효한 형식으로 잘못된 반환식을 제시하면 수정 예산을 사용한다. 같은 수정안을 반복하면 중지한다. 모델의 명시적 기권 `{"skip":true}`은 질문이 되며 파일을 변경하지 않는다. 최초 제안을 포함한 수정 3회가 소진되면 후속 검증을 계속할 수 있지만 같은 실패에 새 수정안을 요청하지 않는다.

[숫자 예시 대조](../crates/agent-core/src/repair/witness/arithmetic.rs)는 단일 매개변수와 숫자 리터럴, 사칙연산·나머지 및 제한된 `Math` 연산에 적용한다. 실제로 읽은 동일 모듈의 서로 다른 숫자 입력 2개 이상이 필요하다. 원래 식의 결과가 관찰한 실패와 일치할 때 연산자 하나를 바꾼 후보를 최대 40개까지 다시 파싱한다. 모든 예시를 만족하는 후보가 한 개일 때만 모델 선택지에 추가한다. 모호한 경우, 0으로 나누기, 허용 범위를 벗어난 숫자나 지원하지 않는 호출은 추론 근거로 사용하지 않는다. 비교 중에 프로젝트의 JavaScript를 실행하지 않는다. 일치하는 예시만으로 작업 완료를 판정하지 않는다.

### 시험과 측정 방식

- 구문과 예시 대조 단위 시험 30건이 통과했다. 첫 회차에서 주석을 포함한 산술식을 받아들여, 주석이 있는 식을 후보 추론에서 제외하고 재시험했다. `target/R13b-repair.log`에 기록했다.
- [실제 CLI와 모의 모델 시험](../scripts/evaluate/test-repair-review.mjs)은 승인한 변경만 디스크에 반영한다. 릴리스 빌드의 6가지 시나리오 중 형식 오류와 코드 오류를 함께 복구한 경우 교정 1회, 수정 재시도 2회, 파일 변경 1회, 프로세스 실행 3회였다. 같은 안을 반복하거나 적용 전 예산이 소진된 세 경우는 변경과 쓰기 승인이 0건이었다. 세 번째 안을 실제 적용한 뒤 회귀 검사에 실패한 경우 실행 결과가 1→0→1이었고, 네 번째 수정안을 요청하지 않았다. `target/R13b-review.log`에서 확인할 수 있다.
- [측정기](../scripts/evaluate/Measure-AutonomousCoding.ps1)는 토큰을 완전한 합계, 하한, 미측정, 요청 없음으로 나눈다. 응답을 받지 못한 요청과 사용자 질문 대기를 구분한다. [측정기 검증](../scripts/evaluate/Test-AutonomousMeasurements.ps1)에서 합성 관측 7개와 잘못된 기록 거부 6개를 확인했다. 사본·증빙 변경과 무효 회차 5건도 거부했다. `target/R13b-metrics-self.log`에 결과를 남겼다.
- 세 번째 문항 묶음의 모의 실행은 `target/autonomous-regression/regression-third-Tf54Sl`에서 10/10이었다. [원본과 승인 기록 검사](../scripts/evaluate/test-replay-coding.mjs)에서 세 묶음의 잠금과 원본 해시, 모의 승인 순서 30건, 승인 거부 기록 위조 차단과 출시 점수 제외를 확인했다.

### 세 번째 문항의 실모델 회귀

**측정 무효와 재발 방지**  `regression-third-HhFQ3w`에서 첫 메타데이터에 기록한 CLI 해시와 실행 중에 관측한 해시가 달랐다. 같은 경로의 실행 파일을 다른 Cargo 빌드가 교체했다. 문항별로 사용한 실행 파일을 증명할 수 없어 전체 회차를 집계에서 제외했다. 원래 기록은 유지하고 `invalidated.json`에 사유와 두 해시를 남겼다. 감사기와 집계기는 이 회차를 거부한다.

이후 [회귀 평가기](../scripts/evaluate/replay-coding.mjs)는 회차별 `verified-cli.exe` 사본을 만든 뒤 문항별 시작과 실행 종료 시에 해시를 확인한다. [공개·신규 평가용 실행기](../scripts/evaluate/run-holdout2.mjs)에서도 작업별 사본을 사용한다. [실행 안내](../scripts/evaluate/README.md)에 보관 형식과 강제 종료 시 확인할 사항을 정리했다. 회귀 기록은 첫 평가에 합산할 수 없다.

**재측정**  `target/autonomous-regression/regression-third-whzxX6`의 릴리스 CLI 해시는 `8de69a546e20a5bb311979533f010a9c063b9395e62660f58830cc066edd0a5b`이다. R11의 CPU 러너, 0.8B 모델과 입력 설정, 문항당 제한 360초를 사용했다. 빌드와 동시 실행한 구간이 있어 속도 비교에 사용하지 않는다.

[검증한 기록](../scripts/evaluate/replay-coding.mjs)은 `target/R13b-real-audit.log`와 `target/R13b-real-metrics.json`에 있다. **기존에 평가한 세 번째 묶음에서 1/10을 완료했다.** 모의 모델과 같은 빌드를 썼다. 이후 Windows 명령 취소 처리를 추가로 수정했으므로 아래 점수는 위 해시의 실행 파일에만 적용한다. 거부 4건은 평가기의 승인 정책에 따른 결과다.

| 문항 | 결과 또는 마지막 중단 사유 | 모델 요청 / 응답 기록 | 형식 교정 | 수정 재시도 | 경과 시간(ms) |
| --- | --- | --- | --- | --- | --- |
| U01 | 승인 거부 | 3 / 3 | 0 | 1 | 110,006 |
| U02 | 완료 | 4 / 4 | 0 | 0 | 122,357 |
| U03 | 승인 거부 | 4 / 4 | 0 | 2 | 100,886 |
| U04 | 반환식 교체 구간 미확정 | 4 / 4 | 0 | 2 | 124,374 |
| U05 | JSON 해석 실패 | 4 / 2 | 1 | 0 | 138,813 |
| U06 | 승인 거부 | 2 / 2 | 0 | 0 | 49,425 |
| U07 | 수정안 형식 불일치 | 4 / 4 | 1 | 0 | 93,260 |
| U08 | JSON 해석 실패 | 4 / 3 | 1 | 0 | 154,001 |
| U09 | 승인 거부 | 4 / 4 | 0 | 2 | 122,254 |
| U10 | 유효한 단일 문장 생성 실패 | 4 / 4 | 0 | 2 | 125,896 |

37회 요청 중 응답 기록이 34회여서 기록된 13,220토큰은 하한이다. U05와 U08의 누락분을 0으로 처리하지 않았다. 공개 모의 시험은 6건을 완료했고 실패해야 하는 대조 3건도 예상대로 판정했다. 실제 판정에 쓰는 첫 평가 세 묶음은 여전히 3/10, 2/10, 0/10이다. 이번 재측정은 `releaseEligible=false`이며 새 문항 8/10 기준의 근거가 될 수 없다.

## 2026-12-13 R11 · CPU 검증

### 변경 범위

[실패 근거 수집](../crates/agent-core/src/repair.rs)은 실제로 읽은 검사 파일과 검사 출력의 경로·행, 대상 모듈을 대조한다. [진단 해석](../crates/agent-core/src/repair/witness/diagnostic.rs)은 여러 줄의 배열 차이도 제한된 형식 안에서 다룬다. 모호한 자료와 중복 키는 제외한다. 변경안이 원문과 같으면 기존 교정 횟수 안에서 한 번만, 고유하게 일치하는 구간의 교체를 요청한다.

[문자열 처리](../crates/agent-core/src/repair/witness/segments.rs), [숫자와 조건식](../crates/agent-core/src/repair/witness/numeric.rs), [목록과 객체 필드](../crates/agent-core/src/repair/witness/selection.rs)에 대한 제한된 수정 후보를 시험 예시로 거른다. 임의의 JavaScript 식을 실행해 후보를 찾지 않는다. 모델이 수정에 참여하고, 적용은 원본 대조·승인과 재검사를 거친다. 이 측정은 해당 보조 로직을 포함한 에이전트 전체의 성적이다.

### 실측에 사용한 파일

| 항목 | SHA-256 |
| --- | --- |
| 개발 CLI | `19dd11fb2c34e9419bb2dd40c8f3015236488c69912efc44de05730446abe963` |
| DumbRunner media-cpu | `796d4d7da9922b9f007fb215bc28ed1e16cdf7afc81b23e05745fa98d78ba7c4` |
| multimodal.json | `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464` |
| Qwen3.5 0.8B Q4_K_M | `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517` |
| 세 번째 신규 문항 | `56afe1d4b627c73948a6dc68cba3339eb042998288ecaf9ddc10b98feea9db4d` |

공개 문항과 신규 문항의 제한 시간은 문항당 360초다. 다른 작업이 GPU를 사용 중이어서 이번에는 CPU 러너로 실행했다. 빌드와 동시 실행한 구간이 있어 이전 CUDA 회차와 속도를 직접 비교하지 않는다. 배포용 CLI는 릴리스 프로필로 따로 빌드한다.

### 공개 과제

`target/autonomous/run-mjhxqm`에서 **6/6 완주**했다. 자동 승인 27건 중 실행 20건, 변경 7건이었다. 수동 승인과 정답 개입, 거부는 각 0건이다. 도구 실행 전 승인과 변경 후 검사 순서를 [감사기](../scripts/evaluate/audit-coding.mjs)로 대조했다. 사본의 이벤트와 메타데이터를 바꾼 시험 10건은 모두 거부했다.

| 문항 | 경과 초 | 승인 대기 제외 초 | 보고 토큰 | 모델 요청 수 |
| --- | ---: | ---: | ---: | ---: |
| A01 | 98.665 | 98.628 | 1,539 | 4 |
| A02 | 103.353 | 103.318 | 1,507 | 4 |
| A03 | 156.449 | 156.417 | 1,555 | 4 |
| A04 | 131.622 | 131.585 | 1,511 | 4 |
| A05 | 254.856 | 254.798 | 2,991 | 7 |
| A06 | 95.054 | 95.019 | 1,521 | 4 |

[집계 결과](../scripts/evaluate/Measure-AutonomousCoding.ps1)는 `target/R11-public-metrics.json`에 남겼다. 모델 요청 27건, GPU 레이어 0개, 보고된 러너 프로세스 최대 RAM 707,301,376바이트다.

### 심볼 조회와 편집

`target/evaluation/347370f35047467ca8c0265d02188118`에서 **조회 10/10, 편집 10/10**을 확인했다. 편집 10건은 승인된 변경과 외부 Rust 검사까지 통과했다. `parse_config`, `is_comment`, `split_tags` 편집에는 모델 요청이 두 번씩 필요했다. 평가 스크립트 전체 시간은 365.235초다. 문항별 측정 합계 363.647초에는 모델 응답 시간 304.175초가 포함된다.

### 세 번째 신규 평가

독립 출제한 새 문항 10건의 파일 해시를 개발 CLI 실측 전에 고정했다. [실행 스크립트](../scripts/evaluate/run-holdout2.mjs)의 `--third --check` 단계에서 공개 6건과 심볼 20건의 기록, CLI·러너·설정·Node·실제 GGUF 파일의 해시를 확인했다. `--third`와 `--run`으로 같은 검증을 반복한 뒤 첫 회차를 등록했다. [명령 예시](../scripts/evaluate/README.md)는 소스 트리 기준이다.

**0/10 완주**로 v0.2.0의 최소 8건에 미달했다. 10건 모두 증상 재현 검사를 실행했으나 수정안 적용 전 단계에서 멈췄다. 자동 검토에서 허용하지 않은 제안 4건, 승인 요청까지 도달하지 못한 편집 6건이었다. 승인된 변경, 독립 검사까지 도달한 문항, 수동 개입과 시간 초과는 모두 0건이다.

| 문항 | 경과 초 | 승인 대기 제외 초 | 보고 토큰 | 중단 지점 |
| --- | ---: | ---: | ---: | --- |
| U01 | 70.891 | 70.869 | 1,095 | 숫자 정렬 순서를 고치지 못한 제안 거부 |
| U02 | 69.873 | 69.861 | ≥697 | 상자 수 계산 수정에서 잘못된 JSON으로 종료 |
| U03 | 64.739 | 64.726 | ≥692 | 코드 포인트 수 계산 수정에서 잘못된 JSON으로 종료 |
| U04 | 64.510 | 64.498 | 1,112 | 저장 지점 검색의 교체 구간 선택 실패 |
| U05 | 69.556 | 69.544 | 1,170 | 대기 번호 표시의 교체 구간 선택 실패 |
| U06 | 95.747 | 95.728 | 1,095 | 누락된 설정의 기본값을 잃는 제안 거부 |
| U07 | 85.171 | 85.148 | 1,169 | 동작을 그대로 둔 구두점 변경 거부 |
| U08 | 86.164 | 86.151 | 1,350 | 탭과 줄바꿈 처리 제안이 길이 제한으로 잘림 |
| U09 | 63.665 | 63.653 | 1,107 | 요일 계산의 교체 구간 선택 실패 |
| U10 | 68.275 | 68.257 | 1,135 | 최고 기온을 구하는 잘못된 조건식 거부 |

평가기의 사전 검토는 허용한 파일과 변경 내용을 정확히 대조한다. 거부는 평가 규칙에 따른 결과다. 허용 목록에 없는 동치 구현을 임의로 성공 처리하지 않았다. 앞선 3/10, 2/10, 이번 0/10은 문항과 빌드가 달라 하나의 개선율로 비교하지 않는다.

총 경과 738.591초, 요청 30건 중 사용량을 보고한 응답 28건, 토큰 하한 10,622개, 보고된 최대 RAM 707,227,648바이트다. 첫 회차 자료는 `target/autonomous/run-xidlKi`, 집계는 `target/R11-third-metrics.json`에 있다. `target/R11-final-audit.json`의 `codingCriteriaMet`은 `false`다. 기존 평가 자료가 있는 개발 PC에서 아래와 같이 확인한다. 실패한 기준에 따라 종료 코드는 1이다.

```powershell
node scripts/evaluate/audit-coding.mjs --third target/autonomous/run-mjhxqm target/evaluation/347370f35047467ca8c0265d02188118 target/autonomous/run-xidlKi
```

각 교정 요청에 대한 구조 검증, 부분 변경과 원래 동작의 대조, 모델의 명시적 기권 처리가 다음 개선 대상이다. 이 문항은 이미 측정됐으므로 제품을 고친 후에 신규 성적으로 다시 사용하지 않는다.

### 이전 문항 20건의 회귀 시험

이번 개발 CLI가 이전에 검토한 문항을 모두 통과했다. **회귀 20/20과 신규 첫 회차 0/10의 차이가 크다.** 수정 후보를 고르는 규칙은 이미 본 결함 유형에서 효과가 있었지만, 다른 연산과 자료형으로 바꾼 문항에 일반화되지 않았다. 자율 편집은 실험 기능으로 유지한다.

| 회귀 묶음 | 과거 최초 실측 | R11 회귀 | 경과 초 | 승인 대기 제외 초 | 보고 토큰 | 승인된 도구 실행 / 변경 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 첫 번째 | 3/10 | 10/10 | 1,100.910 | 1,100.274 | 17,411 | 43 / 11 |
| 두 번째 | 2/10 | 10/10 | 985.364 | 984.778 | 16,148 | 40 / 10 |

두 회차 모두 CPU로 실행했고 수동 승인·정답 개입·거부·시간 초과는 각각 0건이었다. 첫 번째 묶음의 U07은 두 번 수정했다. [회귀 실행기](../scripts/evaluate/replay-coding.mjs)는 원본 회차의 잠금과 기록 해시를 확인하고 별도 폴더에 `releaseEligible=false`를 기록한다. 승인된 실행 83건의 인자·순서, 변경 후 재검사, 최종 파일 해시를 대조했다. 모의 기록을 실모델 회귀로 제출한 시험도 거부했다.

```powershell
node scripts/evaluate/replay-coding.mjs first target/autonomous-regression/regression-first-PZO4gX --audit
node scripts/evaluate/replay-coding.mjs second target/autonomous-regression/regression-second-pNMi9Y --audit
```

## 2026-12-13 R9 통합 빌드

Windows x64에서 같은 Qwen3.5 0.8B 모델, CUDA 러너와 설정으로 측정했다. 이전에 실측한 신규 문항 10건과 이번에 사용한 문항 10건은 서로 다른 묶음이다. 각 첫 회차를 보존하고 두 묶음의 성적은 따로 보고한다.

### 평가 조건과 공개 과제

- 개발 CLI SHA-256은 `582bc01f013f7652ce1f9500dfbb7eb46b4e3077ec934fe96996d9a6b79ec3d3`이다. C++ 러너와 설정, 모델 파일, 원본 평가기의 해시는 12월 12일 표와 같다. 최적화한 배포 CLI는 별도 빌드다.
- 중간 빌드에서 공개 과제 `run-2qiOuL` 6/6, 심볼 조회 10/10과 편집 8/10을 확인했다. 구분자 편집 두 건의 첫 응답이 번호를 문자열로 반환했다. 다음 빌드에서 교정 프롬프트에 거부 선택지를 포함한 허용 JSON 목록을 명시했다. 문자열이나 추가 인자가 있는 응답은 계속 거부한다.
- 통합 빌드의 심볼 실측은 `target/evaluation/08946cb661bc4bd3b240aede7f15d616`에서 조회 **10/10**, 편집 **10/10**이다. `parse_config`, `is_comment`, `split_tags` 세 건은 첫 형식 오류 뒤 한 번 교정했다. 편집마다 승인된 변경과 별도 Rust 회귀 검사 결과를 대조했다.
- 공개 과제 `target/autonomous/run-QLiKe7`은 **6/6** 완주했다. 프로그램 실행 20회, 변경 7회, 승인 거부와 수동 정답 개입은 각각 0회였다. 승인 규칙과 무단 실행 차단은 유지했다.
- 신규 문항은 제품 소스를 참고하지 않는 별도 출제 작업에서 만들었다. 최초 측정 전 `10a1e16c3106b4223a08dc2d5d2136b8eccd49545ad67acfeee21c2606e19895`로 문항 파일의 SHA-256을 고정했다. [진입점](../scripts/evaluate/run-holdout2.mjs)은 앞선 공개 및 심볼 회차의 실제 CLI·러너·설정·모델과 판정을 대조한 뒤 원본 평가기 사본으로 1회 실행한다. 정답과 별도 검사는 모델의 작업 폴더 밖에 둔다.

| 공개 문항 | 경과 초 | 승인 대기 제외 초 | 보고된 토큰 | 결과 |
| --- | ---: | ---: | ---: | --- |
| A01 | 39.909 | 39.837 | 1,538 | 완주 |
| A02 | 52.225 | 52.195 | 1,510 | 완주 |
| A03 | 46.319 | 46.283 | 1,554 | 완주 |
| A04 | 358.946 | 358.904 | 1,509 | 완주 |
| A05 | 53.109 | 53.055 | 3,004 | 두 번 수정 후 완주 |
| A06 | 37.901 | 37.865 | 1,530 | 완주 |

공개 27회 요청에 응답 27건을 기록했다. GPU 레이어는 24개, 러너가 보고한 GPU 최고 할당량은 648,189,312바이트, 최고 프로세스 RAM은 677,072,896바이트였다. A04에서 첫 요청 모델 로드에 332.734초가 걸렸다. 각 문항 제한은 360초였다. 병행 빌드와 다른 프로세스가 있는 환경에서 측정해 병목 원인을 특정하지 않는다. 원자료 `target/R9-public-metrics.json`은 [집계 스크립트](../scripts/evaluate/Measure-AutonomousCoding.ps1)의 `-Json`으로 다시 생성할 수 있다.

### 두 번째 신규 평가

**10건 중 2건 완주, 8건 미완주**로 8건 이상이라는 출시 기준을 충족하지 못했다. 공개 과제와 심볼 시험을 통과한 R9 개발 CLI로 새 문항 10건을 한 번씩 실행했다. 12월 12일의 3/10은 다른 문항과 다른 빌드에서 얻은 값이다. 두 점수로 같은 조건의 개선이나 하락을 판단하지 않는다.

| 신규 문항 | 경과 초 | 승인 대기 제외 초 | 보고된 토큰 | 첫 실패 단계 또는 결과 |
| --- | ---: | ---: | ---: | --- |
| U01 | 24.992 | 24.978 | 1,203 | 편집, 형식 교정 후 원문 반복 |
| U02 | 24.009 | 23.996 | 1,201 | 편집, 형식 교정 후 원문 반복 |
| U03 | 22.574 | 22.561 | 1,131 | 편집, 교정 전후 원문 반복 |
| U04 | 25.448 | 25.397 | 1,301 | 편집, 형식 교정 후 원문 반복 |
| U05 | 38.901 | 38.867 | 1,552 | 완주 |
| U06 | 43.549 | 43.515 | 1,573 | 완주 |
| U07 | 190.495 | 190.491 | 1,247 | 편집, 교정 전후 원문 반복 |
| U08 | 155.958 | 155.948 | 1,118 | 편집, 교정 전후 원문 반복 |
| U09 | 176.727 | 176.715 | 1,078 | 편집, 교정 전후 원문 반복 |
| U10 | 183.218 | 183.195 | 726 | 사전 허용 범위 밖의 변경 제안을 거부, 미적용 |

총 모델 요청 31회와 응답 31건, 도구 승인 16건 중 파일 변경 2건, 거부 1건, 수동 개입 0건, 시간 초과 0건을 기록했다. 적용한 두 건은 동일 검사와 독립 검사를 통과했다. GPU 레이어 24개, 최고 할당량 648,189,312바이트, 최고 프로세스 RAM 677,167,104바이트였다. 서버가 보고한 첫 토큰 시간은 2.562~3.584초, 모델 로드는 최대 167.769초였다. 서버 첫 토큰 시간과 사용자가 기다린 전체 시간의 범위가 다르다.

개발 PC에서 결과는 `target/autonomous/run-PYFcxr`, 요청별 계측은 `target/R9-holdout2-metrics.json`, 판정은 `target/R9-final-audit.json`에 있다. `codingCriteriaMet=false`로 평가와 감사 명령이 모두 코드 1로 끝났다. 문항·빌드 정보, 승인 기록, 검사 순서 등을 변조한 사본 10건은 모두 거부했다. 고정 응답을 사용하는 모의 29건은 평가기의 동작만 확인한다.

다음 개발에서는 잘못된 형식과 변경 없는 제안을 분리해 수정한다. 실패한 단언문과 기존 표현식의 차이를 모델이 활용하는지 먼저 확인한다. 두 신규 묶음은 이후 회귀 전용이며, 다음 출시 평가는 별도로 봉인한 새 문항으로 진행한다. 이 회차의 결과를 이후 소스나 최적화한 실행 파일의 실측값으로 사용하지 않는다.

### 편집 동작과 한계

실패 로그와 같은 모듈의 관찰된 단언문을 대조한다. 입력값 경계, 문자열의 보존 범위, 분기별 반환 리터럴, 누락된 값과 0의 구분처럼 근거가 있는 단일 표현식에 수정 후보를 제시한다. 모델이 후보를 고르거나 직접 한 줄 수정을 제안한다. 후보가 없는 단일 인자 화살표 함수는 우변만 제안할 수 있다. 파일 경로, 승인, 동일 검사와 독립 회귀 검증은 앱이 담당한다. 이 방식은 임의의 자바스크립트 프로그램을 해석하지 않는다.

## 2026-12-12 첫 번째 신규 평가

2026-12-12 KST · Windows x64 · Qwen3.5 0.8B Q4_K_M · **신규 과제 3/10으로 v0.2.0 자율 수정 기준 미달**

공개 과제는 모두 수정했지만 처음 받은 문제에서는 10건 중 7건이 편집을 마치지 못했다. 모델이 스스로 비슷한 결함을 안정적으로 고친다고 일반화할 수 없다. [후속 계획의 판정 기준](dumbagent-follow-up-development-plan.md#모델-성능-측정과-출시-기준)에 따라 실험 기능으로 유지한다.

| 시험 | 기준 | 실측 | 개발 PC의 기록 |
| --- | ---: | ---: | --- |
| 공개 증상 기반 수정 | 6/6 | 6/6 | `target/autonomous/run-FH0sow` |
| 신규 증상 기반 수정, 첫 회차 | ≥ 8/10 | 3/10 | `target/autonomous/run-o9pDgE` |
| 명시한 Rust 심볼 조회 | ≥ 9/10 | 10/10 | `target/evaluation/bf6cdb00823b43fdaee5df03175e3b9b` |
| 명시한 Rust 심볼 편집 | ≥ 8/10 | 9/10 | 같은 회차의 `results.jsonl` |

### 무엇을 측정했나

증상 기반 과제는 별도 Node 프로젝트에서 실행했다. 앱이 안내와 관련 파일을 읽고 실패한 검사와 실제 구현을 연결한다. 모델은 검사 명령을 선택하고, 소스와 실패 증거에서 만든 제한된 수정 후보를 선택하거나 관찰된 줄의 대체 내용을 제시한다. 후보 생성, 권한 검사, 재검사 순서 확인과 결과 보고에는 앱 로직이 참여한다. 이번 점수는 이 조합의 성적이다. 자유 형식 코드 생성 능력이나 임의 저장소의 성공률은 측정하지 않았다.

공개·신규 과제의 파일 변경과 명령은 평가기가 사전 검토한 범위에서만 자동 승인했다. 평가기 자체의 사전 검사와 비공개 검사는 모델이 고른 명령 수에 포함하지 않았다. 양쪽 모두 수동 정답 개입과 시간 초과가 없었다. 제한 시간은 문항당 360초였다. 일부 측정 중 다른 빌드와 시험이 병행되어 아래 시간은 성능 비교에 쓰지 않는다.

| 문항 | 결과 | 승인된 실행 및 편집 횟수 | 경과 초 | 승인 대기 제외 초 |
| --- | --- | ---: | ---: | ---: |
| A01 | 완주 | 4 | 33.598 | 33.560 |
| A02 | 완주 | 4 | 33.217 | 33.182 |
| A03 | 완주 | 4 | 36.625 | 36.590 |
| A04 | 완주 | 4 | 40.305 | 40.273 |
| A05 | 새 회귀 실패를 수정한 뒤 완주 | 7 | 44.033 | 43.972 |
| A06 | 완주 | 4 | 26.035 | 26.000 |
| U01 | 교정 후에도 원문과 같은 변경 | 1 | 23.625 | 23.467 |
| U02 | 교정 후에도 원문과 같은 변경 | 1 | 24.215 | 24.201 |
| U03 | 변경 승인 거부, 쓰기 미실행 | 1 | 26.171 | 26.149 |
| U04 | 출력 길이 초과 후 JSON 오류 | 1 | 52.001 | 51.993 |
| U05 | 완주 | 4 | 26.433 | 26.394 |
| U06 | 교정 후에도 원문과 같은 변경 | 1 | 18.240 | 18.224 |
| U07 | 두 번 수정 후 완주 | 7 | 41.729 | 41.654 |
| U08 | 교정 후에도 원문과 같은 변경 | 1 | 18.527 | 18.515 |
| U09 | 완주 | 4 | 25.043 | 25.001 |
| U10 | 변경 준비 단계에서 파일을 찾지 못함 | 1 | 50.919 | 50.907 |

공개 27회는 명령 20회와 편집 7회, 신규 22회는 명령 18회와 편집 4회다. 신규 과제의 U 표기는 평가기가 저장한 이름이며, 계획서에서 별도로 다루는 사용 환경 시험은 포함하지 않는다. 심볼 편집의 미달 한 건은 `parse_config`다. 두 차례 모델 호출과 한 차례 교정 후 승인과 파일 변경에 이르지 못했다.

### 재현 범위와 다음 시험

세 실측은 같은 개발 CLI와 CUDA 러너, 설정과 모델 ID를 사용했다. 심볼 평가에서 모델의 가중치 해시와 문맥 8,192를 확인했다. 증상 기반 평가에는 모델 ID와 실행 파일·설정 해시가 기록된다. 최적화한 배포 CLI는 별도 실행 파일이다. 이 문서의 성적을 배포 바이너리에서 재측정한 값으로 사용하지 않는다.

| 항목 | SHA-256 |
| --- | --- |
| 개발 CLI | `361b30170b312e64de4b59ac23917c553e778eca4a5614123c404d6766affa7e` |
| CUDA DumbRunner | `d8f57803833d9a22e9788c22e8ac0f74b70c7b2c18e3309dbc434bf87930da55` |
| 러너 설정 | `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464` |
| qwen35-small | `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517` |
| 평가기 | `54ae16506ac1f55a599b57a90bebeb351a3aecb3441a11614ebe58de2d2f931e` |
| 신규 문항 묶음 | `ea8e7cc5c69de3f359df8a903a5232d160cab01854995942ca38727b23dc4377` |

[검증 방법](../scripts/evaluate/README.md#기존-실행-기록의-교차-검증)에 따라 문항 수, 첫 실행 기록, 실행 전 승인과 인자, 변경 뒤 동일 검사·별도 회귀·보고와 파일 해시를 대조했다. 결과는 `target/Q7-final-audit.json`의 `codingCriteriaMet=false`다. 실패한 턴도 승인된 실행 횟수를 검증한다. 공개 회차 사본으로 검사한 변조 8종은 모두 적발했다. 이 검사는 로컬 기록 간의 일관성을 확인하며 원본의 전자서명을 제공하지 않는다.

이 회차에서 발견한 원문과 같은 변경, 출력 길이 초과와 잘못된 경로를 후속 개발의 출발점으로 삼았다. 이후에는 이 문항을 다시 신규로 세지 않는다.
