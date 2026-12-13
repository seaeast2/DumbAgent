# 로컬 검색과 편집 평가

## Windows ZIP에 해당하는 코딩 성적 확인

[패키지와 최초 평가 대조](Confirm-PackageCoding.ps1)는 개발 PC에서 이미 끝난 평가를 읽는다. 별도 경로로 확인한 ZIP 해시, 압축 파일의 원본 이름, 공개·심볼·신규 세 폴더가 필요하다. PowerShell 7.2 이상과 Node가 설치된 저장소 루트에서 실행한다. 새 PC 시험이나 모델 호출을 시작하지 않는다.

```powershell
$evidence = @{
    Archive = Read-Host '빌드한 ZIP 경로'
    Sha256 = Read-Host '빌드 담당자가 확인한 ZIP SHA-256'
    PublicRun = Read-Host '공개 6문항 폴더'
    SymbolRun = Read-Host '심볼 20문항 폴더'
    UnseenRun = Read-Host '신규 10문항 최초 실행 폴더'
}
$report = .\scripts\evaluate\Confirm-PackageCoding.ps1 @evidence
$code = $LASTEXITCODE
if (!$report) { throw '패키지와 평가 원본 확인 실패' }
$report | ConvertFrom-Json | Format-List
if ($code) { throw '자율 코딩 수치 기준 미달' }
```

ZIP 내부 파일을 추출하지 않고 `SHA256SUMS`와 전부 대조한다. 패키지 CLI와 신규 평가의 해시가 같아야 [기존 감사기](audit-coding.mjs)가 공개 과제의 실행 기록, 심볼 수정과 검사, 최초 시도 등록과 신규 과제 증거를 검증한다. 검증이 불가능하면 오류로 중단한다. 정상적으로 검증된 미달 회차에는 `codingCriteriaMet=false`가 들어 있는 JSON과 종료 코드 1을 반환한다. 통과 회차의 종료 코드는 0이다. `releaseAccepted`는 빌드 시점의 배포 승인 필드로 유지된다. 창 동작이나 설치·이전 시험은 별도로 판정한다.

## 추가 지시와 수정 범위 확인

저장소 루트에서 `node scripts/evaluate/test-task-constraints.mjs target/release/dumbagent.exe`를 실행한다. [검증 프로그램](test-task-constraints.mjs)이 임시 프로젝트 두 개와 루프백 모의 러너를 사용한다. CLI가 사용자에게 수정할 파일을 물으면 공백을 포함한 한글 경로로 답한다. 모델이 파일을 읽은 뒤 문맥 초과 응답을 한 번 주입한다. 재요청에서 작업 범위, 실행 금지와 루트·하위 폴더의 마지막 지침이 유지되고 본문은 줄어야 한다. 지정한 파일만 한 번 승인하고 다른 파일에 대한 요청은 승인 화면 전에 차단한다.

## 로컬 모델의 도구 선택 비교

[Rust 측정 예제](../../crates/runner/examples/measure_tool_selection.rs)는 사용자가 지정한 전용 DumbRunner를 루프백으로 시작한다. 한 서버에 기본 JSON, 구조화 출력, 네이티브 도구 전송을 각각 협상한 세 클라이언트를 연결한다. 필요한 기능이 빠지면 측정을 중단한다. 한국어와 영어 각 3건을 순서를 돌려 가며 보내고 도구와 인자가 모두 일치한 건수를 기록한다. 제안된 도구는 실행하지 않는다. 작업 폴더나 개인 자료를 읽는 요청을 보내지 않는다.

```powershell
cargo test --workspace --offline --locked --example measure_tool_selection
if ($LASTEXITCODE) { throw '채점기 시험 실패' }
cargo run -p dumbagent-runner --offline --locked --example measure_tool_selection -- $runner $config
```

마지막 명령의 실행 파일과 설정 경로는 시험 대상에 맞춰 지정한다. 명령 종료 0은 측정이 끝났다는 의미다. 마지막 행의 `modes` 순서로 `exact`와 `attempts_per_mode`를 대조한다. 전체 도구 목록, 사용자 승인과 실제 편집을 포함한 결과는 아래 자율 수정 평가로 구분한다.

## 증상부터 시작하는 자율 수정

공개 6문항은 [별도 평가기](Test-AutonomousCoding.ps1)로 실행한다. 아래 첫 두 줄은 실제 모델을 쓰지 않고 시험 장치와 권한 거부 경로를 확인한다. 마지막 줄은 실제 로컬 모델로 첫 공개 과제를 수행한다.

```powershell
.\scripts\evaluate\Test-AutonomousCoding.ps1 -SelfTest
.\scripts\evaluate\Test-AutonomousCoding.ps1 -SelfTest -CaseName Unseen
.\scripts\evaluate\Test-AutonomousCoding.ps1 -CaseName A01
.\scripts\evaluate\Measure-AutonomousCoding.ps1 -Run .\target\autonomous\run-실행ID
```

[결과 집계](Measure-AutonomousCoding.ps1)는 저장된 문항 파일과 이벤트만 읽는다. `-Json`을 붙이면 첫 미달 단계, 승인 대기 제외 시간, 보고된 토큰 수를 함께 반환한다. 전체 예정 문항과 시도한 문항 수를 따로 대조한다. `mainUsage`는 `-main` 문항의 합계다. 모의 대조군은 `rows`에만 포함된다. `tokenCoverage`는 **사용량 기록의 범위**를 나타낸다. 문항 완주 여부는 `result`로 확인한다.

| `tokenCoverage` | `reportedTokens` 해석 |
| --- | --- |
| `complete` | 모든 요청의 입력·출력 토큰 합계. 명시적으로 보고한 0도 유효하다. |
| `lower-bound` | 일부 사용량이 빠져 확인한 수치의 합계만 하한으로 기록했다. |
| `unreported` | 유효한 사용량이 없어 `null`이다. 시간 초과로 이벤트가 하나도 없으면 `missingTrace=true`다. |
| `no-requests` | 이력에서 요청을 시작한 기록이 없어 `null`이다. |

`rows[].requests`에서 요청 순서, 시작·완료 순번, 교정·문맥 재요청 사유, 클라이언트 대기와 서버 대기, 모델 로드, 서버 첫 토큰, 생성 시간·처리량, GPU 레이어, 러너의 최고 메모리를 확인한다. 응답이 없는 요청은 `observed=false`로 남기고 취소·시간 초과 등 확인된 종료 사유를 `status`에 기록한다. 러너가 제공하지 않은 수치는 `null`이다. 경과 시간에는 대기와 로드가 포함될 수 있으므로 이 값들을 더하지 않는다. 서버의 첫 토큰과 화면의 첫 글자도 구분한다.

`inputWaitMs`는 사용자 질문을 포함한 엔진의 대기 합계다. 질문이 있으면 승인 응답별 대기만 더해 `approvalWaitMs`를 계산한다. `excludingApprovalMs`는 승인 대기만 뺀 시간이다. 미결 승인으로 계산할 수 없으면 `null`로 둔다. 회차가 섞이거나 순번·문항 입력 해시·승인 ID가 어긋나면 집계를 중지한다. [합성 기록 시험](Test-AutonomousMeasurements.ps1)은 프로젝트나 모델을 실행하지 않는다.

```powershell
.\scripts\evaluate\Test-AutonomousMeasurements.ps1
$report = .\scripts\evaluate\Measure-AutonomousCoding.ps1 -Run .\target\autonomous\run-xidlKi -Json | ConvertFrom-Json
$report.mainUsage
$report.rows | Where-Object tokenCoverage -ne 'complete' | Select-Object name, result, reportedTokens, tokenCoverage
```

각 실행의 `target/autonomous/run-*`에 실행 파일·설정·평가 코드 해시, 문항별 JSON 및 이벤트가 남는다. `-CaseName All`은 공개 6건만 실행한다. 해결 방법을 바꿨다면 공개 결과부터 다시 측정한다. 신규 문항의 실모델 평가는 같은 모델과 문항 조합에서 한 번만 가능하다. 모의 검증에서는 공개·비공개 검사를 통과하는 사전 검토 코드만 실행한다.

### 한 회차에서 같은 CLI 사용하기

[공개·첫 묶음 실행기](Test-AutonomousCoding.ps1)와 [두 번째·세 번째 묶음 실행기](run-holdout2.mjs)는 작업마다 새 임시 폴더에 `verified-cli.exe`를 만들고 SHA-256을 대조한다. 이후 모든 문항은 이 사본으로 실행한다. 같은 시각에 Cargo가 빌드 경로의 파일을 바꿔도 실행 중인 회차의 CLI는 유지된다. 고정 평가기의 원본 코드와 첫 시도 등록 방식은 유지한다. 직접 `evaluate.mjs`를 호출하면 이 복사·검증 단계를 거치지 않는다.

PowerShell의 `-CliSha256`은 선택 인수다. 입력하면 검토한 64자리 해시와 사본이 일치해야 평가를 시작한다. 생략하면 실행 요청 시 원본 파일에서 계산한다. 아래 명령은 현재 빌드를 고정해 모의 공개 과제 한 건과 해당 대조군을 실행한다.

```powershell
$cli = '.\target\release\dumbagent.exe'
$expected = (Get-FileHash -LiteralPath $cli -Algorithm SHA256).Hash
.\scripts\evaluate\Test-AutonomousCoding.ps1 -Cli $cli -CliSha256 $expected -CaseName A01 -SelfTest
```

평가 종료 후 실행기의 사본과 평가기가 기록한 `metadata.json`의 `cli`를 대조한다. 결과 폴더에 동일한 실행 파일과 `cli-snapshot.json`을 보관한다. 이 증빙의 `cli`는 해당 해시이고 `cliSnapshot`은 `verified-cli.exe`다. 두 번째·세 번째 첫 실측은 선행 공개 평가의 CLI 해시까지 일치해야 한다. 첫 묶음을 포함해 이미 등록한 시도는 취소·실패 후에도 유지한다.

보관 중 검증에 실패하면 해당 회차에 `invalidated.json`을 남기고 중단한다. 새 회차는 실행기가 정상적으로 마무리되었는지와 두 증빙 파일이 모두 남았는지 확인한 뒤 집계한다. 강제 종료로 사본이 누락됐거나 무효 표시가 있으면 결과를 사용하지 않는다. 과거에 수집한 자료는 새 증빙을 소급해서 만들지 않는다. 이 절차는 CLI에만 적용하며 러너·설정·모델을 실행 중 변경하지 않는다.

무인 모드가 거부하는 대체 구현은 검토자가 `-ReviewChanges`로 직접 검토할 수 있다. 다른 프로그램, 승인된 경로 밖의 변경, 테스트 변조는 허용하지 않는다. 이 모드에서 모델 코드 실행은 현재 사용자 권한으로 이뤄지므로 검토하기 전에는 승인하지 않는다. 승인 횟수와 정답 개입 횟수는 별개로 기록한다. [인수 기준과 제한](../../docs/follow-up-status.md)도 확인한다.

### 기존 실행 기록의 교차 검증

[감사 스크립트](audit-coding.mjs)는 평가가 끝난 폴더를 읽는다. 모델과 프로젝트 코드를 실행하거나 신규 문항을 재시도하지 않는다. 첫 인수는 공개 6건, 두 번째는 같은 빌드의 심볼 20건, 세 번째는 같은 모델과 신규 문항 묶음의 첫 실측 10건이다. 다음은 [실험판 기록](../../docs/m7-results.md)의 예다.

```powershell
$publicRun = 'target/autonomous/run-FH0sow'
$symbolRun = 'target/evaluation/bf6cdb00823b43fdaee5df03175e3b9b'
$firstRun = 'target/autonomous/run-o9pDgE'
node scripts/evaluate/test-audit-coding.mjs $publicRun
node scripts/evaluate/audit-coding.mjs $publicRun $symbolRun $firstRun
```

공개 결과만 주면 공개 기준만 검사한다. 두 번째 인수까지 주면 심볼 기준도 검사한다. 세 묶음을 모두 대조해야 `codingCriteriaMet`이 참이 될 수 있다. 이 예시는 신규 과제 3/10으로 JSON 결과와 종료 코드 1이 정상이다. 파일 누락이나 기록 불일치로 감사 자체가 실패하면 오류를 먼저 확인한다. [변조 시험](test-audit-coding.mjs)은 공개 회차의 사본만 쓴다.

### 추가 미사용 문항의 첫 실측

[첫 실측 진입점](run-holdout2.mjs)은 기본으로 두 번째 묶음을 사용한다. 첫 인수에 `--third`를 주면 세 번째 묶음을 선택한다. `--check`는 선행 실측 기록, 실행 파일과 설정, 첫 시도 여부, 출제자가 고정한 문항 SHA-256을 확인한다. 설정의 `text.path`에서 실제 GGUF 파일을 읽어 SHA-256을 계산하고 선행 심볼 시험의 모델 해시와 대조한다. 문항 코드를 실행하거나 첫 회차를 등록하지 않는다. `--run`은 같은 검증을 다시 수행하고 기존 평가기와 공개·신규 문항을 임시 디렉터리에 복사해 해시를 대조한다. 새로 출제한 문항은 첫 실측 전까지 제품 개발에 사용하지 않는다. 이후 제품을 변경해도 같은 모델과 같은 묶음을 신규로 다시 실행하지 않는다.

아래에서 `$cli`는 평가할 실행 파일, `$publicRun`과 `$symbolRun`은 그 실행 파일의 공개·심볼 회차다. `$runner`, `$config`, `$model`은 두 회차에서 공통으로 쓴 러너·설정 경로와 모델 ID다. 첫 두 명령은 실모델 첫 시도를 소비하지 않는다.

```powershell
node scripts/evaluate/run-holdout2.mjs $cli --self-test
if ($LASTEXITCODE) { throw '모의 평가 실패' }
node scripts/evaluate/run-holdout2.mjs $publicRun $symbolRun $cli $runner $config $model --check
if ($LASTEXITCODE) { throw '공개 6건과 심볼 20건, 실행 파일과 설정을 확인하세요' }
```

공개 6/6, 심볼 조회 9/10 이상과 편집 8/10 이상을 확인한 경우에만 `--check`를 `--run`으로 바꿔 한 번 실행한다. 실패해도 회차 등록은 보존한다. 첫 줄에 출력한 회차의 `prerequisites.json`과 상위 디렉터리의 `attempt-*.json`을 유지한다. 위 교차 검증 명령의 세 번째 인수에 이 회차 폴더를 전달한다. 모의 결과, 이전 문항 회귀와 첫 실측은 따로 보고한다.

세 번째 묶음의 사전 확인과 실측 후 감사에는 다음 명령을 쓴다. `$thirdRun`은 `--third`와 `--run`을 함께 지정해 얻은 회차 경로다. 감사에 `--third`를 붙이면 앞선 두 묶음의 공식 회차도 거부한다. 옵션 없이 감사하면 기존과 같이 기록에서 묶음을 판별한다.

```powershell
node scripts/evaluate/run-holdout2.mjs --third $publicRun $symbolRun $cli $runner $config $model --check
node scripts/evaluate/audit-coding.mjs --third $publicRun $symbolRun $thirdRun
```

### 네 번째 묶음의 사전 검사

개발용 공개 회차부터 [고정 사본](replay-coding.mjs)을 쓴다. 네 번째 이후 묶음에서 [기록 검사](audit-coding.mjs)는 공개·신규 회차의 `cli-snapshot.json`과 `verified-cli.exe`를 함께 검증한다. 확인할 사본이나 실행 전후 기록이 없거나 실행 중 파일이 바뀐 회차는 인정하지 않는다. 예전 사본 없는 회차는 이전 세 묶음의 기록으로만 사용할 수 있다.

독립 출제자가 만든 원안은 모의 사전 검사 중 한 문항의 폴더가 제품의 경로 보호 규칙에 걸렸다. 원안과 실패 기록은 보존한다. 실모델 실행 전에 출제자가 잠긴 경로의 폴더명 한 곳만 같은 깊이에서 교체했다. 문항·정답·채점 기준은 그대로다. `--fourth`는 교체본 `holdout4b.mjs`의 LF 바이트 SHA-256 `018dcd15998c3ffb57d1f1df451746dfa5f766f4373ca1fb060ade0d7bf54fef`만 받는다.

```powershell
node scripts/evaluate/run-holdout2.mjs --fourth $cli --self-test
if ($LASTEXITCODE) { throw '네 번째 묶음 모의 사전 검사 실패' }
node scripts/evaluate/run-holdout2.mjs --fourth $publicRun $symbolRun $cli $runner $config $model --check
if ($LASTEXITCODE) { throw '선행 시험, 해시, 사본 또는 첫 시도 조건 미충족' }
```

두 검사와 위의 공개·심볼 기준을 만족할 때만 마지막 명령의 `--check`를 `--run`으로 바꿔 한 번 실행한다. 첫 줄의 폴더를 `$fourthRun`으로 두고 `node scripts/evaluate/audit-coding.mjs --fourth $publicRun $symbolRun $fourthRun`으로 성공·실패를 모두 대조한다. 모의 사전 검사는 실제 모델의 첫 회차나 성공 건수에 포함하지 않는다.

### 다섯 번째 묶음

제품 개발과 같은 작업에서 새 합성 문항 10개를 작성했다. 외부 출제자 검토는 없었다. CLI를 먼저 빌드하고 공개·심볼 회차를 마친 뒤 문항의 SHA-256 `701a06386506117b75a6f0a772c24f8baa85ab53e8bab46717c33c1351a7c31b`를 고정했다. 초기 구현에서 증상 시험의 실패를 확인했고, 참조 구현에서는 증상·회귀와 별도 검사 41개를 통과했다.

```powershell
node scripts/evaluate/run-holdout2.mjs --fifth $cli --self-test
if ($LASTEXITCODE) { throw '다섯 번째 묶음 모의 사전 검사 실패' }
node scripts/evaluate/run-holdout2.mjs --fifth $publicRun $symbolRun $cli $runner $config $model --check
if ($LASTEXITCODE) { throw '선행 평가 또는 해시 불일치' }
```

두 사전 검사를 통과한 사본으로 `--check`를 `--run`으로 바꾸어 한 번 실행한다. 첫 줄에 출력한 경로를 `$fifthRun`으로 두고 `node scripts/evaluate/audit-coding.mjs --fifth $publicRun $symbolRun $fifthRun`으로 판정한다. 자동 검토는 변경 전에 등록된 참조 코드만 허용한다. 참조와 다른 코드의 동작은 이 회차에서 별도로 판정하지 않는다.

여섯 번째 묶음은 새 텍스트·수치·목록·설정 문항 10개와 별도 검사 37개를 사용한다. 개선 CLI를 먼저 고정하고, 외부 출제자 검토 없이 제품 개발과 같은 작업에서 문항을 작성했다. 문항 SHA-256은 `b2ad2335a02db0f222083ac5e372faff0771a17c7dc2512ab0562dce9ba6382e`다. 같은 절차에서 `--fifth`를 `--sixth`로 바꾼다. 공개·심볼 기록에도 개선 CLI의 해시가 있어야 한다.

### 일곱 번째 묶음

일곱 번째 묶음은 제목·시간·설정·배열 등 새 유지보수 문항 10개와 별도 검사 41개를 사용한다. 디버그 CLI 사본을 고정한 뒤 문항을 작성했다. 외부 출제자 검토는 없었다. 문항 SHA-256은 `756a03327bb291e6679300f8900b43e88e3965747d07182594c864d9d470f56d`다. 공개·심볼 기록과 실제 실행 파일이 같은 조건에서 `--seventh`로 [사전 검사와 최초 실측 절차](#다섯-번째-묶음)를 진행한다. 모의 시험과 예전 문항의 회귀에는 신규 점수를 부여하지 않는다.

### 여덟 번째 묶음

일곱 번째 첫 시도가 중단된 뒤 후속 릴리스 CLI를 먼저 고정했다. 새 문항 10개는 시간 정규화, 표시 형식, 필드 우선순위, 문자열과 목록 처리를 다룬다. 별도 검사는 40개이며 외부 출제자 검토는 없었다. 문항 SHA-256은 `331ec665ab22929c3269f3e434769c372b88a1a5d3ec879b185676405d3ee5b9`다. 같은 공개·심볼·최초 실측 절차에서 `--eighth`를 사용한다. 중단된 이전 회차의 기록은 해당 묶음에 남긴다.

### 아홉 번째 묶음

[새 문항 10건](../../tests/fixtures/autonomous/holdout9.mjs)은 여러 글자 구분자, 대소문자, 음수 내림, 공백, 범위 양끝, 한글 문자열, 목록 판정, 단위 환산, 접두사, 순서 보존을 다룬다. CLI를 고정한 뒤 문항과 별도 검사 40개를 작성했다. 외부 출제자 검토는 없었다. 문항 SHA-256은 `47edd5200c14d98d17f50f6998b359321d2f24586c6c410f66a8b52771fc0cac`다.

실행기와 감사기에 모두 `--ninth`를 사용한다. [공통 목록](audit-coding.mjs)이 회차 번호와 파일 해시를 연결한다. 모의 실행 `--self-test`는 검사 절차를 확인하는 용도다. 동일한 CLI와 모델로 공개·심볼 기준을 넘고 `--check`를 통과한 경우에만 `--run`을 한 번 사용한다. 이후에는 보존된 세 결과 폴더를 감사한다.

### 열 번째 묶음

고정한 R30 CLI로 [새 과제 10건](../../tests/fixtures/autonomous/holdout10.mjs)을 평가한다. 줄바꿈 표식, 녹음 신호, 인쇄 장수, 들여쓴 주석, 전환 범위, 간격 설정, 화물 정렬, 상대 수위, 지역 코드, 공구 대여 수량을 다룬다. U05에서는 첫 결함을 고친 다음 기존 회귀 시험에서 나머지 끝점의 문제가 나타난다. 구현 담당자가 CLI 고정 후 출제했고 별도 출제자 검토는 없었다.

실행기와 감사기에 `--tenth`를 사용한다. 문항 SHA-256은 `4c450556d5d24ff1fe2810a1882cad91465f66c499de54899a1c0a301a48061a`다. 문항별 실패 재현, 중간안의 통과·실패 순서, 기준 수정의 공개 2건과 별도 4건을 대조했다. [줄바꿈 규칙](../../.gitattributes)은 Windows에서 아홉 번째 이후 묶음도 같은 바이트로 체크아웃하도록 지정한다.

### 열한 번째 묶음

R31 디버그 CLI의 해시를 고정한 뒤 구현 담당자가 [작업 폴더·설정·이력 관련 열 문항](../../tests/fixtures/autonomous/holdout11.mjs)을 작성했다. 기존 평가에서 다룬 결함 유형이 포함되며 외부 출제자 검토는 없었다. U04는 한쪽 경계를 고친 뒤 다른 경계의 실패를 확인한다. U07에서는 원본 배열 보존도 확인한다.

실행기와 감사기의 옵션은 `--eleventh`다. 문항 SHA-256은 `d4b9751faeed466a1d782b7efb058a349eddad7d8cd0077f4fd26486ab2664c9`다. 기준 수정 60건의 검사, 모의 실행과 첫 실측은 따로 기록한다. 같은 문항은 이후 회귀 시험에서만 사용한다.

### 열두 번째 묶음

R33 Windows 패키지를 고정한 뒤 구현 담당자가 [오디오 목록 관련 열 문항](../../tests/fixtures/autonomous/holdout12.mjs)을 작성했다. 재생 시간 환산, 태그 유무, 양쪽 경계, 등록 시각 정렬과 음소거 등을 다룬다. 이전과 유사한 결함 유형이 있고 별도 출제자 검토는 없었다. 실행기와 감사기 옵션은 `--twelfth`이며 SHA-256은 `8787bf66a77aa0060b34e5114cf30f252f9189e4d6f3344e146861260b505de6`이다.

열 건의 증상을 재현하고 U05 중간 수정의 통과·실패 순서와 기준 수정 60건을 대조했다. R33 CLI의 모의 시험은 **9/10**이었다. U08에서 저장값 변경 금지를 소스 수정 금지로 해석해 중단했다. 문항이나 점수 계산을 바꾸지 않고 같은 빌드의 첫 실측을 별도로 기록했다. 이후의 재실행은 회귀 시험으로만 사용한다.

### 열세 번째 묶음

R34 CLI를 고정한 뒤 구현 담당자가 [온실 센서와 보고서 처리 과제](../../tests/fixtures/autonomous/holdout13.mjs) 열 건을 작성했다. 구분자를 포함한 메시지, 보정치 적용, 경보 집계, 모종판 개수, 구역 양 끝점, CSV 따옴표, 거리순 정렬, 모드에 따른 표시 이름, 수위 제한, 유니코드 길이를 다룬다. 새 파일과 입력을 썼고 기존 묶음과 비슷한 결함 유형을 포함한다. 외부 출제자 검토는 없었다.

실행기·감사기 옵션은 `--thirteenth`, SHA-256은 `42b1cc2e26919f33487e85908ba96a3de78f90b949b855ae8b35194fed3f118d`다. 최초 증상 10건과 U05 중간 단계에서 증상 통과 후 회귀 실패를 확인했다. 기준 수정은 문항당 공개 2건과 별도 4건, 총 60건에서 입력 보존과 출력을 확인했다.

### 열네 번째 묶음

[R35 첫 평가](../../docs/m7-results.md#r35)의 [열 문항](../../tests/fixtures/autonomous/holdout14.mjs)은 교통 시간표와 정류장 표시를 다룬다. ZIP 고정 후 구현 담당자가 작성했다. 별도 출제자 검토는 없었다. 실행기·감사기 옵션은 `--fourteenth`, 파일 SHA-256은 `93e7e770611215c949c797e3c90eba0dcae125901f2875a5488f219f25d4d32a`다.

증상 10건을 재현하고 U05의 첫 경계만 고치면 회귀 검사가 실패함을 확인했다. 기준 수정은 공개·별도 검사 총 60건을 통과했다. 첫 실측 이후에는 `fourteenth`로 회귀만 수행한다.

## 독립 작업 트리 대안 비교

[모의 모델과 고정된 원본 및 두 가지 수정안](test-worktree-alternatives.mjs)을 이용해 자식별 변경 제안, 검사, 사용자가 선택한 대안만 반영하는 경로를 검증한다. Git과 Node가 필요하다. `node scripts/evaluate/test-worktree-alternatives.mjs .\target\debug\dumbagent.exe`로 실행한다. 테스트 전용 저장소, 체크아웃과 결과 기록은 `target/alternatives-*`에 보존한다. [판정과 측정 범위](../../docs/m14-results.md)를 함께 확인한다.

## 심볼을 지정하는 기존 평가

PowerShell 7.2 이상과 Rust를 사용한다. [시험 프로젝트](../../tests/fixtures/settings-demo/src/lib.rs)는 의도적으로 `key_value` 검사가 실패하는 별도 Cargo workspace다. 사용 중인 저장소의 파일과 세션은 평가에 쓰지 않는다. 평가 결과는 `target/evaluation/<실행 ID>/`에 남는다.

```powershell
# 평가 장치 자체 검증. 모델은 호출하지 않는다.
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -SelfTest

# CLI 빌드 후, 이미 실행 중인 루프백 DumbRunner에서 한 문제만 확인한다.
cargo build -p dumbagent-cli
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -Endpoint http://127.0.0.1:1234 -CaseName parse_config

# 설치한 CUDA 빌드를 임시 포트에서 구동하고 실행·모델·설정·시험 파일의 해시를 기록한다.
./scripts/evaluate/Test-LocalModel.ps1 -CaseName parse_config

# 전체 20건을 한 번에 한 턴씩 실행한다.
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -Endpoint http://127.0.0.1:1234 -Model qwen35-small
```

### 9B CPU 전체 평가 재현

DumbRunner의 CPU 빌드와 `Qwen3.5-9B-Q4_K_M.gguf`를 준비한다. [예제 설정](../../docs/qwen35-9b-cpu.example.json)의 경로와 가중치 해시가 설치한 파일과 일치해야 한다. 아래 명령은 임시 서버 하나를 띄워 20개 세션을 순차로 실행한다. 2026-12-12 측정에서 약 79분이 걸렸다.

```powershell
cargo build --release --locked -p dumbagent-cli
$params = @{
    Cli = '.\target\release\dumbagent.exe'
    Runner = 'D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe'
    RunnerConfig = '.\docs\qwen35-9b-cpu.example.json'
    Model = 'qwen35-9b-cpu'
    TimeoutSeconds = 1750
}
.\scripts\evaluate\Test-LocalModel.ps1 @params
```

### 채점과 로그

- `-Kind Read` 또는 `-Kind Edit`로 한 종류만 평가할 수 있다. `-Cli`는 실행 파일 경로를 지정한다. `-Runner`와 `-RunnerConfig`를 함께 주면 CLI가 각 문제에서 러너를 직접 시작한다. 기본 턴 제한은 300초이며 `-TimeoutSeconds`로 조정한다.
- [cases.json](cases.json)의 10개 함수마다 원본에서 한 부분만 잘못된 복사본을 만든다. 각 턴마다 새 작업 폴더와 별도의 `DUMBAGENT_HOME`을 사용한다.
- 조회는 실제 검색 또는 읽기 결과와 최종 답변에 같은 정의 위치가 있어야 한다. 편집은 `src/lib.rs` 한 파일의 승인 요청과 미리보기를 검사한다. 치환 결과가 고정된 정답과 정확히 같을 때 한 번만 허용한다. 다른 형태로 작성한 동등한 수정도 실패로 집계한다.
- 모델이 요청한 프로그램은 모두 거부한다. 평가 스크립트는 편집된 파일 전체와 다른 파일의 보존을 확인한 후 검증한 내용만 새 폴더에서 `cargo test --offline`으로 검사한다. 이 방식은 코드 편집을 평가하며 모델이 스스로 테스트 명령을 선택하는 능력은 별도로 검증해야 한다.
- `results.jsonl`에 문항별 프롬프트, 세션, 모델 ID, 상태, 근거 유무, 변경 여부, 테스트 종료 코드 및 합격 여부를 기록한다. 각 하위 폴더에는 이벤트와 오류 로그가 있다. 외부에서 띄운 러너의 실행 파일·모델 가중치 해시와 설정은 해당 서버에서 별도로 기록한다.

- `attempts`와 `corrections`는 모델 호출과 형식 교정 횟수다. `modelMs`, `promptTokens`, `completionTokens`는 응답을 받아 기록한 `model_finished` 이벤트만 합산한다. 서버에서 잘못된 JSON으로 거부한 호출의 비용은 여기에 포함되지 않을 수 있다.
- 응답 시간 초과 또는 세션 개설 실패 시 해당 건의 로그를 보존하고 후속 실행을 중단한다. 미완료 문항은 정답률로 해석하지 않는다. `agentHash`는 실제로 실행한 파일의 해시이고 `workingTreePromptHash`와 `workingTreeSourceHash`는 실행 시점 소스의 해시다. 소스를 변경했다면 먼저 다시 빌드한다.

조회 10건 중 9건, 편집 10건 중 8건 통과가 초기 목표다. 명령 자체가 끝나도 개별 평가가 실패할 수 있다.

```powershell
$report = Get-Content -LiteralPath '<실행 폴더>/results.jsonl' | ConvertFrom-Json
$report | Group-Object mode | ForEach-Object {
    [pscustomobject]@{ Mode = $_.Name; Passed = @($_.Group | Where-Object passed).Count; Total = $_.Count }
}
```

## 승인 전 수정안 검사와 중단 조건

원문에 없는 조각을 수정하려 한 경우 다음 요청에서 반환식 전체를 다시 제안하도록 안내한다. `missing-fragment` 시나리오는 이 요청 전환, 변경 전 원본 보존, 올바른 교정 한 번과 별도 승인을 확인한다. 구분자가 없는 경우의 null, 설정 우선순위, 빈 문자열과 기본값, 조건부 목록 자르기도 같은 CLI에서 검사한다.

[수정안 검사](test-repair-review.mjs)는 새 임시 프로젝트와 해시로 확인한 Node 실행 파일, 실제 CLI, 루프백 모의 모델을 쓴다. 입력과 출력 예시에서 단일 연산 변경을 제안하는 경우와 잘못된 JSON, 동작이 같은 식, 문법 오류 뒤에 올바른 수정으로 회복하는 경우를 구분한다. 같은 제안 반복, 수정 예산 소진, 형식 교정 예산 소진 때에는 최초 증상 재현만 허용한다. 세 번째 수정안이 실제 파일에 반영된 뒤 회귀 검사에서 실패하면 추가 제안 없이 실패로 종료해야 한다. 임시 자료 경로와 시나리오별 승인·교정 횟수가 출력된다.

```powershell
$cli = (Resolve-Path .\target\release\dumbagent.exe).Path
node scripts/evaluate/test-repair-review.mjs $cli
if ($LASTEXITCODE) { throw '수정안 검토와 중단 조건 확인 실패' }
node scripts/evaluate/test-function-repair.mjs $cli
if ($LASTEXITCODE) { throw '함수 반환식과 예시 대조 실패' }
```

[함수 반환식 시험](test-function-repair.mjs)은 평가용 문항과 독립적인 두 프로젝트에서 증상 재현, 반환식 검토, 동일 검사, 회귀 검사의 순서를 확인한다. 관측한 예시와 모순되는 제안에는 별도 승인이 요청되면 안 된다.

[브라우저 스크롤 시험](../../docs/m13-results.md)은 별도 루프백 모의 시험과 실제 브라우저가 로컬 문서에서 수행하는 검사로 구분한다. 이 과정에서는 실제 웹 검색과 로그인, 외부 계정 쓰기를 사용하지 않는다.

## 이미 검토한 M7 묶음의 회귀 시험

[회귀 실행기](replay-coding.mjs)는 `first`(run-o9pDgE), `second`(run-PYFcxr), `third`(run-xidlKi), `fifth`(run-yF0QFp), `sixth`(run-sXuvfj), `eighth`(run-5oEPi0), `ninth`(run-bHJvyE), `tenth`(run-33Ad1d), `eleventh`(run-etnqBX), `twelfth`(run-YcJiDT), `thirteenth`(run-2wcoZ9), `fourteenth`(run-OdbbXS)를 받는다. 첫 실측이 보존된 PC에서 각 첫 회차의 잠금, 메타데이터와 결과·이벤트 10쌍의 SHA-256을 대조한다. 두 번째 이후에 등록된 묶음은 선행 평가 증빙인 `prerequisites.json`도 검사한다. 다섯 번째 이후 등록된 묶음은 첫 실행의 CLI 사본과 사본 기록도 검사한다. 회귀 시험은 새 CLI 빌드로 실행할 수 있다. 문항별 시간 제한, 승인·검사·채점은 원래 회차와 같다.

```powershell
$cli = '.\target\release\dumbagent.exe'
$cuda = 'D:\Works\Cpp\DumbRunner\build\media-cuda\DumbRunner.exe'
$cpu = 'D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe'
$config = 'D:\Works\Cpp\DumbRunner\configs\multimodal.json'
node scripts/evaluate/test-replay-coding.mjs --archives
if ($LASTEXITCODE) { throw '첫 실행 원본 및 변조 거부 시험 실패' }
$first = node scripts/evaluate/replay-coding.mjs first $cli --self-test
if ($LASTEXITCODE) { throw '첫 묶음 모의 실행 실패' }
$second = node scripts/evaluate/replay-coding.mjs second $cli --self-test
if ($LASTEXITCODE) { throw '두 번째 묶음 모의 실행 실패' }
$third = node scripts/evaluate/replay-coding.mjs third $cli --self-test
if ($LASTEXITCODE) { throw '세 번째 묶음 모의 실행 실패' }
node scripts/evaluate/test-replay-coding.mjs $first[0] $second[0] $third[0]
if ($LASTEXITCODE) { throw '모의 승인 이력 검증 실패' }
node scripts/evaluate/replay-coding.mjs first $cli $cuda $config --check
if ($LASTEXITCODE) { throw '첫 묶음 CUDA 빌드 확인 실패' }
node scripts/evaluate/replay-coding.mjs second $cli $cpu $config --cpu-check
if ($LASTEXITCODE) { throw '두 번째 묶음 CPU 빌드 확인 실패' }
node scripts/evaluate/replay-coding.mjs third $cli $cpu $config --cpu-check
if ($LASTEXITCODE) { throw '세 번째 묶음 CPU 빌드 확인 실패' }
```

모의 실행의 첫 출력 줄이 각 결과 폴더다. [검증 스크립트](test-replay-coding.mjs)는 모의 승인 기록, 변조된 사본과 출시 감사의 회귀 기록 거부를 확인한다. 첫 두 폴더만 인수로 주면 해당 두 묶음을 검사한다. `fifth`, `sixth`, `eighth`, `ninth`, `tenth`, `eleventh`, `twelfth`, `thirteenth`, `fourteenth`의 모의 회차를 실행해 차례로 네 번째부터 열두 번째 인수에 추가할 수 있다. `--archives`로 원본과 변조한 사본을 검사할 때에는 CLI나 모델을 실행하지 않는다.

CUDA는 `--check`, CPU는 `--cpu-check`로 러너·설정·모델 가중치 등을 대조한다. 실제 측정은 각각 `--run`, `--cpu-run`을 지정한다. 세 번째 묶음의 첫 평가는 CPU에서 진행했고 문항당 360초를 부여했다. 다섯 번째와 여섯 번째 묶음의 첫 평가는 CUDA에서 문항당 600초를 부여했다. 원래 회차의 백엔드와 관계없이 각 실행 옵션에 맞는 러너의 해시를 확인한다. CPU 실행은 GPU 성능 비교에서 제외한다.

```powershell
$run = node scripts/evaluate/replay-coding.mjs third $cli $cpu $config --cpu-run
$exit = $LASTEXITCODE
if (!$run -or $exit -notin 0,1) { throw '세 번째 회귀 실행 중단' }
$resultDir = @($run)[0]
node scripts/evaluate/replay-coding.mjs third $resultDir --audit
if ($LASTEXITCODE) { throw '회귀 기록 대조 실패' }
if ($exit) { Write-Warning '미완주 문항이 있으므로 회귀 결과를 확인하세요.' }
```

회차마다 `target/autonomous-regression/regression-<묶음>-<ID>` 아래에 `group=regression`, `releaseEligible=false`를 기록한다. 새 회귀는 결과 폴더의 `verified-cli.exe`로 실행하며 사본 이름은 `metadata.json`의 `cliSnapshot`에 직접 기록한다. `regression.json`에 10건의 집계가 남고 미완주가 있으면 종료 코드가 1이다. 문항별 분석은 `Measure-AutonomousCoding.ps1 -Run <회귀_폴더> -Json`으로 확인한다. 모든 회귀 결과는 신규 문항 점수와 출시 판정에서 제외한다.

실모델 회귀를 마친 뒤 `--audit`로 해당 폴더를 재검증한다. 앞선 묶음은 위 예시의 `third` 대신 `first` 또는 `second`를 쓴다. 모델을 다시 호출하지 않고 원래 회차의 기록, 변경 승인을 받은 순서와 실제 인자, 재검사와 회귀 검사 결과, 완료한 문항의 적용 파일 해시를 확인한다. 감사 종료 코드 0은 기록 검증이 끝났다는 뜻이다. 완주 수는 `completed`에서 확인한다.
