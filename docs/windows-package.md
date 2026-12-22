# Windows x64 시험용 ZIP 사용 안내

이 패키지는 서명하지 않은 개발 빌드다. 정식 출시 심사와 개발 도구가 없는 새 PC 검증이 남아 있다. 앱 두 개와 사용 안내, 빌드 기록, 의존성 고지, 파일별 해시를 담았다. 새 ZIP의 `build.json`에 `runner_bundled=true`가 있으면 CPU 텍스트 서버와 모델 설정이 포함된다. `models` 폴더를 만들고 [통합 패키지 안내](../README.md)에 따라 GGUF를 준비한다. 기존 ZIP에서는 DumbRunner를 별도로 설치한다. 미디어·CUDA DLL과 사용자 설정, 대화 데이터는 포함하지 않는다.

## 실행 전 확인

1. 신뢰할 수 있는 빌드 담당자에게 받은 ZIP 해시를 `Get-FileHash -Algorithm SHA256` 결과와 대조한다. 파일별 해시가 맞더라도 배포자의 신원이 확인되지는 않는다.
2. 새 폴더에 압축을 풀고 `build.json`에서 버전과 기준 커밋, 미커밋 변경 여부를 확인한다. `THIRD_PARTY_NOTICES.txt`에는 Windows용으로 확인한 Rust 의존성과 동봉된 라이선스 문구를 기록했다. 외부 재배포 전에는 의존성과 모델의 배포 조건을 검토한다.
3. CLI는 `dumbagent.exe`, 화면 앱은 `dumbagent-desktop.exe`다. 모델을 쓰려면 [러너 검증 기록](m8-results.md)과 [기본 설정 안내](../README.md)를 참고한다. `doctor --fast`는 추론을 실행하지 않는다. 직접 연결한 서버는 앱을 종료해도 유지된다.
4. [화면 사용법](m9-results.md), [여러 파일의 변경 검토와 복구](m10-results.md), [웹 사용과 저장본 관리](m12-web.md)에서 기능별 시험 범위를 확인한다. 현재 사용할 수 있는 기능과 남은 검증은 [후속 개발 현황](follow-up-status.md)에 정리했다.

## 기존 데이터를 건드리지 않고 시험하기

압축을 푼 위치에서 PowerShell을 열고 실행한다. 앱 데이터와 예제 프로젝트는 서로 다른 새 폴더에 저장된다.

```powershell
$agent = (Resolve-Path .\dumbagent.exe).Path
$test = Join-Path $env:TEMP ("DumbAgent-" + [guid]::NewGuid().ToString('N'))
$project = Join-Path $test '시험 프로젝트'
$env:DUMBAGENT_HOME = Join-Path $test '데이터'
[void][IO.Directory]::CreateDirectory($project)
'한글 검색 확인' | Set-Content -LiteralPath "$project\예시.txt" -Encoding utf8
$events = & $agent exec --read-only --workspace $project --json '/tool search_text {"query":"한글"}' | ConvertFrom-Json
if ($LASTEXITCODE) { throw '검색 실패' }
$session = $events[-1].session_id
& $agent history $session --workspace $project
& $agent summary $session --workspace $project
& $agent schedule status --workspace $project
& $agent schedule list --workspace $project
& $agent exec --read-only --workspace $project '/tool recall {"query":"테스트"}'
```

`summary`는 저장한 세션 이력을 읽어 요약한다. `recall`은 해당 프로젝트에서 승인한 기억을 찾는다. 새 프로젝트에서는 등록된 기억이 없을 수 있다. 예약 목록과 상태 조회로 워커가 시작되지는 않는다. 같은 PowerShell에서 `dumbagent-desktop.exe`를 열면 시험용 앱 데이터가 유지된다. 시험을 마친 뒤 창을 닫으면 현재 셸의 환경 변수 설정도 끝난다.

### 개발 PC에서 기존 러너 연결 확인

소스 저장소의 `scripts/test-local-chat.ps1`은 임시 홈에서 CPU 대화와 재개를 확인한다. 선택 사항인 `-CheckAttach`를 붙이면 첫 CLI가 시작한 자식의 루프백 포트를 찾아 다른 홈과 한글 경로에서 두 번째 CLI를 연결한다. 포트 소유자를 확인할 수 없다면 연결 시험을 중단한다. 개발 도구가 없는 새 PC에서는 [인수 계획](dumbagent-deferred-acceptance-plan.md#m16-08)의 C7–C8을 수행한다.

```powershell
$cli = Read-Host '검증된 ZIP에서 압축 해제한 dumbagent.exe 경로'
$runnerRoot = Read-Host 'CPU 빌드와 configs 폴더가 있는 DumbRunner 루트'
.\scripts\test-local-chat.ps1 -Cli $cli -RunnerRoot $runnerRoot -CheckAttach
```

개발 PC에서 PowerShell 7.2 이상으로 실행한다. 두 번째 CLI가 한 턴을 마치고 종료된 후에도 같은 러너의 포트와 준비 상태가 유지돼야 한다. 결과의 `attachments`에 이 관측값을 기록한다. 첫 CLI와 재개한 CLI는 자기 자식만 회수한다. 각 답변의 문구 일치는 별도 값인 `exactAnswer`에서 확인한다.

<a id="literal-chat"></a>
### R44 짧은 문구 응답

기존 CPU 러너의 Qwen3.5 0.8B에서 R43 보조 CLI에 ‘한글별이라고만 답하세요.’를 입력하면 ‘한국어’가 나왔다. 동일한 첫 채팅 시스템 지시와 입력을 같은 서버에 직접 전송해도 ‘한국어’가 나왔다. 두 경우 모두 입력 68토큰, 출력 3토큰이었다. 연결한 서버의 유지 여부와 문구 일치는 독립적으로 검사한다.

[대화 입력 구성](../crates/agent-core/src/prompt.rs)은 첫 채팅에서 한 표현만 답해 달라는 짧은 한국어 요청을 인식하면 인용된 문자열을 모델의 사용자 메시지로 전달하고, 시스템 메시지에 그대로 반복하라는 지시를 넣는다. 이전 대화·프로젝트 지침·추가 지시·도구 결과·교정 문맥이 있거나 도구 사용 모드이면 기존 방식을 유지한다. [이력 회귀 시험](../crates/store/tests/turns.rs)은 사용자의 원문과 실제 답변이 각각 보존되는지 확인한다. 모델이 다른 답을 하면 그 답을 그대로 표시한다.

인용한 말의 끝이 ‘이’이면 조사 ‘이라고’와 구별하기 어려울 수 있다. 예를 들어 종이를 뜻하면 `‘종이’라고만 답하세요.`처럼 따옴표로 범위를 표시한다.

R44 개발용 CLI에서 같은 보조 요청의 답은 ‘한글별’이었다. 입력 44토큰, 출력 4토큰이었다. 주 대화는 세 턴 모두 합성 파일명이 정확히 일치했고 재시작 후 이벤트 15개가 보존됐다. 보조 CLI 종료 직후 같은 서버의 응답과 주 CLI 종료 후 자식 러너 두 개의 회수를 확인했다. 개발 CLI SHA-256은 `c4892e62d11c3b9e6a98a65a04c7e81d8494822a060e2f100099b52f879a5b1b`다. 개발 PC 기록은 `target/R44-guest-diagnostic.json`, `target/R44-direct-comparison.jsonl`, `target/R44-local-chat.log`다. [시험 스크립트](../scripts/test-local-chat.ps1)의 `-CheckAttach`는 합성 입력·답변·토큰 수와 종료 후 서버 유지 여부를 기록한다.

## 이전 전에 백업하기

앱과 CLI, 예약 워커를 모두 종료한다. 복사본에는 세션, 메모, 개인 자료와 실행 설정이 평문으로 들어갈 수 있다. 사용자 본인만 접근할 수 있는 로컬 저장 위치를 지정한다. 백업은 외부로 공유하지 않는다. 프로젝트 파일, Git 작업 트리, 외부 연결 프로그램과 운영체제 자격 증명은 별도로 보관한다.

다음 명령은 위 시험 데이터를 대상으로 사용한다. 실제 이전 시에는 `$origin`을 백업하려는 절대 경로로 바꾼다. 기본 앱 홈은 `$env:LOCALAPPDATA\DumbAgent`다. `config.toml`에서 별도 `data_dir`을 지정했다면 두 폴더를 함께 확인한다.

```powershell
$origin = $env:DUMBAGENT_HOME
$snapshot = Join-Path $test '이전 전 백업'
$restored = Join-Path $test '복원한 사본'
& $agent data inspect --home $origin
& $agent data backup --home $origin --to $snapshot
if ($LASTEXITCODE) { throw '백업 실패' }
& $agent data restore --from $snapshot --to $restored
if ($LASTEXITCODE) { throw '복원 실패' }
$env:DUMBAGENT_HOME = $restored
& $agent history $session --workspace $project
& $agent fork $session --workspace $project
& $agent schedule list --workspace $project
```

- `inspect`의 `files`와 `bytes`는 백업할 파일 기준이다. `retention`은 세션·첨부·메모·기억·초안·체크포인트·예약·공유 산출물·웹 캐시 등의 파일 용량, 보존 방식과 백업 포함 여부를 보여 준다. DB 용량에는 재사용할 빈 공간과 저널도 포함되므로 기록 삭제가 곧 파일 축소로 이어지지는 않는다. 프로젝트의 외부 첨부 원본은 집계하지 않는다. 웹 캐시의 `configured_days`가 0이면 새 원문을 저장하지 않는다.
- `backup`과 `restore`는 기존 폴더를 덮어쓰지 않는다. 대상의 부모 폴더는 미리 준비한다. 원본이나 백업 내부를 대상 폴더로 지정할 수 없다.
- 백업은 앱과 워커의 사용 여부, 복사 전후 SHA-256, SQLite 무결성과 공유 산출물 참조를 검사한다. 기존 JSON 예약과 실행 기록, SQLite 예약 원장, 프로젝트 기억, 초안, 메모, MCP 등록 지문, 화면 이력, 첨부 폴더와 체크포인트를 함께 보관한다. 임시 웹 캐시는 제외한다. 작업 트리가 따로 있으면 `worktrees_excluded`로 알린다.
- 백업 스냅숏의 해시는 우발적인 손상을 검출한다. 공격자가 함께 바꾼 데이터와 해시를 구분할 수 없으므로 본인이 만든 신뢰할 수 있는 백업만 복원한다. 복원 시 `data_dir`은 새 폴더를 가리키도록 조정한다. 이때 TOML 주석과 서식이 바뀔 수 있다. 원래 프로젝트와 첨부파일의 경로는 자동 변경하지 않는다.
- 공간 부족이나 손상이 발생하면 원본을 유지하고 오류를 해소한 뒤 새 대상에 다시 시도한다. 중간 종료로 남은 `.partial-` 폴더는 사용하지 않는다. 이전 버전으로 돌아갈 때는 해당 버전의 실행 파일과 업그레이드 전에 만든 백업을 함께 사용한다. 이미 변경한 DB를 구버전 앱에서 열지 않는다.

### 이전과 복원 시험 기록

2026년 12월 12일에 v0.1.0의 로컬 배포본 6개 파일을 SHA-256 목록으로 검증했다. 구버전 CLI 해시는 `bdab28902f4ed39921869923e56571a2740fc6e28b146075db0c2774ead6d72c`, 이 시험에 사용한 개발 CLI 해시는 `eec844101d81181e01370dd1ff62e9b1ad6f1677c0f5cfce53f2e2f7f9677bd2`이다. 현재 패키지의 CLI 해시는 `SHA256SUMS`에서 따로 확인한다.

구버전 CLI로 한글 경로의 새 시험 폴더에 설정, 이벤트 5개와 예약 1건을 만들었다. 새 CLI로 백업을 생성하고 별도 폴더에 복원해 이력 조회, 세션 분기, 예약과 실행 로그 조회, 원장 이전 후 중복 방지를 확인했다. 같은 백업을 다른 폴더에 다시 복원한 뒤 구버전 CLI로 조회와 분기를 반복했다. 원본 설정·세션·예약 파일의 해시가 유지됐다.

소스 배포본의 `scripts/test-upgrade-windows.ps1`에서 `-LegacyDirectory`에 신뢰하는 구버전 폴더, `-ManifestSha256`에 그 버전의 검증된 SHA-256 목록 파일 해시, `-Cli`와 `-CliSha256`에 새 실행 파일과 해시를 지정하면 시험을 반복할 수 있다. 손상된 DB와 공유 산출물은 런타임 단위 시험에서 확인했다. 디스크 부족은 남은 공간보다 큰 요청으로, 이전 도중 중단은 끝까지 기록되지 않은 폴더로 재현했다. 전원 차단과 실제 디스크 포화는 시험하지 않았다.

### 저장이 중단된 예약 복구

개발 PC에서 R36과 새 ZIP을 서로 다른 폴더에 푼다. 소스 저장소 루트에서 PowerShell 7.2 이상과 `node:sqlite`를 지원하는 Node로 실행한다. 새 PC에 Node를 설치할 필요는 없다.

```powershell
$previous = Read-Host 'R36 dumbagent.exe 경로'
$current = Read-Host '새 ZIP의 dumbagent.exe 경로'
$expected = Read-Host '빌드 담당자가 확인한 새 CLI의 SHA-256'
if ((Get-FileHash -LiteralPath $previous).Hash -ne '4BFC37107EADA03B15FA9F461CD70BE153B3BFFE9A93A2F9625DC8E5AD493D44' -or
    (Get-FileHash -LiteralPath $current).Hash -ne $expected) { throw 'CLI 해시 불일치' }
$test = '.\scripts\evaluate\test-schedule-recovery.mjs'
$upgrade = node $test $current $previous
if ($LASTEXITCODE) { throw '이전 원장 복구 실패' }
$fresh = node $test $current
if ($LASTEXITCODE) { throw '신규 원장 복구 실패' }
if (($upgrade | ConvertFrom-Json).hadRecoveryTable -ne $false -or
    ($fresh | ConvertFrom-Json).hadRecoveryTable -ne $true) { throw '원장 버전 확인 필요' }
$upgrade
$fresh
```

시험은 매번 `target/schedule-tests`에 빈 프로젝트와 새 홈을 만든다. 파일 목록을 한 번 조회하고 완료 결과 저장과 첫 복구 저장을 차례로 실패시킨다. 워커 종료 후 오류 주입을 해제하고 미결 원장을 백업한다. 복원본부터 실행한 뒤 원본을 실행한다. 두 곳 모두 기존 세션의 이력이 그대로이고 완료 로그 1건, 다음 회차 대기, 미결 연결 0건이어야 한다. 복원본을 처리하는 동안 원본 데이터베이스 해시가 유지되고 모든 실행 후 백업 데이터베이스 해시가 유지돼야 한다. 이 시험의 예약에는 외부 요청이 없다.

## 초안과 모의 영수증 이전

이 버전의 `simulate_delivery`는 로컬 모의 공급자에만 기록한다. 같은 초안을 다시 저장하면 이전 승인은 만료된다. 내용과 첨부가 그대로라면 JSON 필드 순서가 바뀌어도 같은 접수로 대조한다. 구버전의 초안과 원장을 함께 보관해야 예전 키와 새 키를 연결할 수 있다. 원본을 먼저 백업하고 별도 폴더에 복원한 사본을 시험한다. 예전 초안이 이미 삭제돼 해시만 남아 있거나 대조 결과가 불명인 경우에는 중복 여부를 확정할 수 없다.

개발 PC에서 두 버전 모두 모의 접수와 백업을 지원한다면 소스 저장소 루트에서 아래 시험을 실행할 수 있다. PowerShell 7.2 이상과 `node:sqlite`를 지원하는 Node가 필요하다. 앱 ZIP에는 개발용 스크립트가 들어 있지 않다. 실행 파일의 해시는 각 빌드 기록에서 별도로 확인한다. 실제 계정, 개인 초안, 기존 데이터 폴더를 입력하지 않는다.

```powershell
$previous = Read-Host '이전 dumbagent.exe 절대 경로'
$previousHash = Read-Host '이전 CLI의 SHA-256'
$current = Read-Host '새 dumbagent.exe 절대 경로'
$currentHash = Read-Host '새 CLI의 SHA-256'
$report = Join-Path (Get-Location) ("target/draft-upgrade-" + [guid]::NewGuid().ToString('N') + '.json')
& .\scripts\test-draft-upgrade.ps1 -LegacyCli $previous -LegacySha256 $previousHash -Cli $current -CliSha256 $currentHash |
    Set-Content -LiteralPath $report -Encoding utf8
if (!$?) { throw '초안 이전 시험 실패' }
node .\scripts\audit-draft-upgrade.mjs $report
if ($LASTEXITCODE) { throw '이전 전후 원장 대조 실패' }
```

첫 시험은 합성 메일 한 건을 모의 접수하고 이력 10개를 확인한다. 저장된 본문과 수신 주소가 이력에 노출되면 실패한다. 이전 직후, 키 순서를 바꾼 재확정 직후, 두 번째 복원 직후에 각각 추가 접수가 없어야 한다. 두 번째 검사는 시험 ID에 해당하는 `target/package/draft-upgrade` 아래 데이터베이스 세 개를 읽기 전용으로 열어 무결성과 접수 의도·영수증 각 1건, 원래 요청 키 보존을 대조한다. `aliasRequired`는 이전 키를 새 키에 연결해야 했는지를 나타낸다.

## 진단 정보 미리보기

후속 ZIP 검사는 개발 PC의 별도 한글 작업 폴더에서 앱 데이터와 복원 폴더를 분리한다. 검사 프로세스의 PATH에는 Windows와 System32만 남기고 Rust, MSBuild, MSVC, Node 실행 파일이 검색되지 않는지 확인한다. 누락된 러너를 지정하면 실행 파일과 설정 경로, 기존 서버 연결 옵션을 안내해야 한다. 개발 PC에 설치된 시스템 DLL은 그대로이므로 이 시험은 새 PC 인수로 집계하지 않는다.

다음 명령으로 저장 전에 내보낼 항목을 확인한다. 보고서에는 실행 파일 버전과 SHA-256, 실행 환경, 사용자 설정의 기능 활성화 여부, 추론 시간 한도, 데이터 분류별 용량과 오류 코드만 담는다. 원문·개인 경로·서버 주소·계정 식별자·스크린샷은 제외한다.

```powershell
$preview = & $agent data diagnostics --home $env:DUMBAGENT_HOME | ConvertFrom-Json
$preview.report | ConvertTo-Json -Depth 10
```

내용을 검토한 뒤에만 아래 명령으로 새 파일을 만든다. 결과가 바뀌면 다시 미리 본다. 앱은 내보낸 파일을 전송하지 않는다. 설정에는 Windows 자격 증명 관리자용 UUID 참조 형식만 허용한다. 임시 UUID와 합성 값 하나를 사용해 저장, 설정 직렬화, 재조회, 삭제, 삭제 후 조회 거부와 반복 해제를 검증했다. 사용자 계정의 실제 인증값은 사용하지 않았다. 외부 계정 연동은 보류했다.

```powershell
& $agent data diagnostics --home $env:DUMBAGENT_HOME --export "$test\diagnostic.json" --confirm-sha256 $preview.sha256
```

