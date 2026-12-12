# DumbAgent

Windows에서 DumbRunner를 실행해 프로젝트와 개인 자료를 다루는 Rust 에이전트다. 데스크톱과 CLI가 같은 세션, 파일 도구, 실행 정책을 사용한다. 설계와 평가 기준은 [개발 계획](docs/dumbagent-development-plan.md), 실제 모델 성능과 확인한 범위는 [구현 및 검증 기록](docs/implementation-status.md)에 있다.

## Windows ZIP으로 시작

압축을 풀고 `dumbagent-desktop.exe`를 실행한다. 설정에서 작업할 폴더를 선택하고 DumbRunner 연결을 진단한다. 기본 실행 경로는 `D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe`다. 러너와 모델, 미디어 DLL은 별도로 준비한다. 다른 경로에 설치했다면 아래 연결 예시를 참고한다.

CLI를 사용하려면 압축을 푼 실행 파일 폴더에서 PowerShell을 열고 다음을 실행한다. 마지막 명령의 경로는 작업하려는 프로젝트로 바꾼다.

```powershell
$agent = (Resolve-Path .\dumbagent.exe).Path
& $agent doctor
& $agent chat --workspace 'D:\Works\Rust\DumbAgent' --read-only
```

기본 0.8B 모델은 작은 Rust 프로젝트에서 정의 조회 10건과 편집 5건을 통과했다. [9B CPU 설정](docs/qwen35-9b-cpu.example.json)으로는 조회와 편집이 각각 10건 모두 통과했지만 한 문항에 약 95~572초가 걸렸다. 처음에는 읽기 전용 모드로 근거를 확인하고 편집할 때에는 변경 미리보기를 검토한다.

## 소스에서 빌드

Rust 1.100.1 MSVC, Visual Studio C++ 빌드 도구와 Windows SDK를 기준으로 개발한다. [GPUI의 Windows 설정](https://gpui.rs/docs/platforms/windows/)에 따라 Direct3D 11 드라이버와 릴리스용 `fxc.exe`를 준비한다. CLI만 빌드하면 GPUI 의존성을 컴파일하지 않는다.

```powershell
cargo build --locked -p dumbagent-cli
cargo build --locked -p dumbagent-desktop
$agent = '.\target\debug\dumbagent.exe'
& $agent --help
& .\target\debug\dumbagent-desktop.exe
```

DumbRunner 설치와 모델 준비는 별도다. `-Server` 또는 `-Multimodal` 빌드를 사용한다. 앱은 모델을 다운로드하지 않는다. 처음에는 CPU 빌드를 사용하고, 동일한 설정으로 CUDA 빌드도 선택할 수 있다. 멀티모달 DLL은 실행 파일 옆에 둔다.

## 연결과 첫 대화

아래는 PowerShell 예시다. 직접 실행 모드에서는 앱이 빈 루프백 포트를 찾고 종료 시 자신이 시작한 프로세스만 정리한다.

```powershell
$dr = 'D:\Works\Cpp\DumbRunner'
& $agent config --save --runner "$dr\build\media-cpu\DumbRunner.exe" --runner-config "$dr\configs\multimodal.json" --model qwen35-small
& $agent doctor
& $agent chat --chat-only
```

현재 설치 경로에서 9B 모델을 직접 시험하려면 [별도 CPU 설정 예제](docs/qwen35-9b-cpu.example.json)를 사용할 수 있다. 모델을 `text` 역할로 열며 기본 멀티모달 설정은 유지된다. 이 예제는 별도 미디어 등록이 없으며 첫 응답이 매우 느릴 수 있다. 기본값은 0.8B다.

```powershell
& $agent chat --runner "$dr\build\media-cpu\DumbRunner.exe" --runner-config .\docs\qwen35-9b-cpu.example.json --model qwen35-9b-cpu --read-only
```

이미 실행 중인 HTTP 서버를 사용할 때는 `--endpoint http://127.0.0.1:1234`를 지정한다. 이 옵션은 저장된 직접 실행 설정에 우선한다. `doctor`는 실제 요청으로 모델 로드와 응답을 확인한다. 프로그램이 사용 중이던 서버를 종료하지 않는다.

GUI에서는 설정에서 작업 폴더와 러너 경로를 지정하고 진단한다. 대화 전용 모드에서는 모델 응답을 도구로 실행하지 않는다. 조회 모드에서는 파일 검색과 읽기에 필요한 도구를 사용할 수 있다. 편집 모드에서는 명령과 변경 내용을 확인한 뒤 이번 호출만 승인할 수 있다.

```powershell
& $agent exec --workspace . --read-only '설정 파일을 어디서 읽는지 찾아줘'
& $agent exec --workspace . --json '/tool search_text {"query":"RunnerConfig"}'
& $agent chat --workspace . --edit
& $agent sessions
& $agent resume '세션-ID'
& $agent history '세션-ID' --after 5
& $agent fork '세션-ID'
& $agent export '세션-ID'
```

`exec`의 표준 출력에는 최종 답변만 나온다. `--json`을 주면 이벤트를 한 줄씩 쓴다. 대화 중 `/help`, `/chat`, `/read`, `/edit`, `/tools`, `/new`, `/exit`로 제어할 수 있다. 중지는 Ctrl+C다. 종료 코드는 성공 0, 작업 오류 1, 인자·설정 오류 2, 승인 거부·입력 필요 3, 사용자 중지 130이다. 일회성 실행은 승인 요청을 기본 거부한다.

파일 변경 한 건을 미리 검토하고 실행하는 예시다. 첫 실행은 미리보기와 변경 ID를 남기고 종료 코드 3을 반환한다. 변경 내용 전부를 확인한 다음 같은 요청에 `--allow-change`를 사용한다. 프로젝트·파일 경로·도구 인자·원본이나 예상 결과가 달라지면 승인되지 않는다. 프로세스·네트워크·메모 변경에는 이 옵션을 사용할 수 없다.

```powershell
$request = '/tool create_file {"path":"review.md","content":"# 검토 기록\n"}'
& $agent exec --workspace . --edit --json $request
# approval_requested의 preview와 change_id를 확인한다.
& $agent exec --workspace . --edit --allow-change '검토한-변경-ID' $request
```

### 모델 없이 파일 도구 확인하기

`/tool 이름 JSON`을 사용하면 직접 호출할 수 있다. 모델이 제안한 요청과 동일한 작업 폴더·권한 검사를 받는다. 예를 들어 `chat --edit`에서 다음을 한 줄씩 입력한다.

```text
/tool list_files {}
/tool read_file {"path":"Cargo.toml","start":1,"end":10}
/tool create_file {"path":"demo.md","content":"# 메모\n"}
/tool apply_patch {"path":"demo.md","old":"메모","new":"작업 메모"}
/tool run_process {"program":"cargo","args":["test","-p","agent-core"]}
/tool save_note {"title":"회의","text":"다음 주 시연 준비"}
/tool draft_email {"recipient":"name@example.org","subject":"시연","body":"일정을 확인해 주세요."}
```

승인 화면에서 실제 명령과 변경 내용을 검토한다. 파일 쓰기가 끝나면 복원 ID를 확인한다. `dumbagent restore '복원-ID' --workspace . --confirm`은 편집 이후 파일이 그대로인 경우에만 복원한다. 대화 분기는 파일을 바꾸지 않는다. 셸 명령의 부작용은 복원할 수 없다.

## 데이터와 권한

- 기본 설정은 `%LOCALAPPDATA%\DumbAgent\config.toml`이다. `DUMBAGENT_HOME`을 절대 경로로 지정하면 테스트용 저장 위치를 분리할 수 있다. 앱 데이터는 작업 폴더와 분리한다.
- 세션 DB는 로컬 평문이다. 16 KiB를 넘는 이벤트 본문은 앱 데이터의 `artifacts`에 별도로 보관하고 SHA-256으로 검증한다. 이 폴더의 합계 한도는 256 MiB다. 대화, 도구 입력, 출력 및 승인 미리보기에 민감한 내용이 포함될 수 있다. API 키를 프롬프트, 명령행, 설정 인자로 넣지 않는다. `delete '세션-ID' --confirm`은 해당 세션 이력을 지운다. 별도 메모와 파일 체크포인트에는 영향을 주지 않는다.
- 하나의 작업 폴더에 동시에 여러 턴을 실행하지 않는다. 다른 프로그램은 이전 기록을 읽을 수 있다. 비정상 종료 후 확인되지 않은 명령을 자동으로 다시 실행하지 않는다.
- 외부 프로그램은 현재 Windows 계정 권한으로 실행될 수 있다. 자식 프로세스 회수에는 Job Object를 사용한다. 파일·네트워크 접근을 차단하는 OS 샌드박스는 제공하지 않는다. 신뢰할 수 없는 명령, 빌드 스크립트, MCP 서버는 승인하지 않는다.
- 모델 출력은 잘리거나 잘못될 수 있다. 작업 기록에서 원문·변경 파일·테스트 종료 코드를 확인한다. 기본 0.8B의 자동 편집은 초기 목표인 8건을 달성하지 못해 실험 기능으로 둔다.

## 선택 기능

설정 파일은 `dumbagent config --save`로 만든 뒤 편집한다. 다음은 설정 예시다. 경로와 검색 서버는 실제로 사용할 값으로 바꾼다. 일반 키는 `[runner]` 등 첫 번째 표 앞에 둔다.

```toml
web = false
search_endpoint = "https://search.example.org/search"
trusted_git = []
claude_md = false
max_tools = 12
max_tokens = 65536
timeout_secs = 1800

[skills]
review = 'D:\Skills\review.md'

[mcp.example]
executable = 'D:\Tools\example-mcp.exe'
args = ["--stdio"]

[after_tools]
apply_patch = "check"

[hooks.check]
executable = 'C:\Users\user\.cargo\bin\cargo.exe'
args = ["check"]
```

- 웹은 `web = true`로 켜고 [SearXNG JSON API](https://docs.searxng.org/dev/search_api.html)를 지원하는 HTTPS 서버를 지정한다. `web_search`는 검색 요약, `fetch_url`은 원문을 조회한다. 요청마다 전송 내용을 확인한다. 비공개 주소, 인증 정보가 포함된 URL과 자동 리다이렉트는 허용하지 않는다.
- `AGENTS.md`는 프로젝트 루트에서 읽기 대상 파일의 상위 디렉터리 순으로 가져온다. `claude_md = true`이면 해당 디렉터리의 `CLAUDE.md`도 참고한다. 프로젝트 지침에서 권한을 바꿀 수 없다.
- `load_skill`은 등록된 문서를 읽는다. `run_hook`은 지정한 프로그램과 인자만 실행한다. `after_tools`는 편집 모드에서 해당 도구가 성공할 때 후속 훅 실행 승인을 따로 요청한다. 직접 실행하는 `/tool`은 다른 도구를 자동으로 제안하지 않는다. `mcp_list`와 `mcp_call`은 등록된 표준 입출력 서버에 연결한다. 개인 메모는 프로젝트 단위로 분리한다. 메일과 일정 도구는 초안만 작성한다.
- `transcribe`와 `analyze`는 미디어 지원 서버가 필요하다. 작업 폴더 안의 상대 경로를 지정한다. `delegate`는 독립된 조회 작업을 최대 3개로 나누고 결과와 근거를 돌려준다.
- `schedule add --at '2027-01-05T09:00:00+09:00' --every-secs 86400 --max-runs 5 '프로젝트 변경 사항을 정리해 줘'`로 예약한다. 별도 터미널의 `schedule worker`가 실행 중일 때 동작한다. `schedule list`, `schedule logs`, `schedule cancel 'ID'`로 관리한다. 시각은 고정 오프셋 기준이며 서비스 자동 등록은 하지 않는다.

## 병렬 작업과 PC 연동

- `/tool delegate {"tasks":["설정 읽기 위치 조사","관련 테스트 조사"]}`는 독립적인 읽기 작업을 실행하고 근거를 합친다. 같은 로컬 서버의 추론 요청은 직렬로 처리한다.
- Git 저장소에서 `worktree_create`를 승인하면 현재 커밋으로 별도 작업 폴더를 만든다. 반환된 경로를 열어 편집한 뒤 원래 폴더에서 `worktree_review`에 작업 트리 ID를 전달한다. 검토가 끝난 파일은 `worktree_apply`에 ID와 상대 경로를 전달해 하나씩 반영한다. 한쪽이라도 검토 후 바뀌면 다시 검토한다. 원본의 커밋하지 않은 변경은 새 폴더에 복제되지 않는다.
- Windows 조작은 기본으로 꺼져 있다. 사용자 설정의 `[desktop_actions]`에서 `allowed_hosts`에 HTTPS 호스트를 등록하고 웹 사용을 켜면 `desktop_open_url`로 승인한 페이지를 기본 브라우저에서 열 수 있다. 이후 브라우저에서 사용하는 로그인 상태와 리다이렉트에 주의한다. `allowed_apps`에 실행 파일 절대 경로, `allowed_windows`에 허용할 창 핸들을 함께 등록하면 `desktop_focus`와 `desktop_scroll`을 사용할 수 있다. 승인 화면에는 대상 정보와 예정 동작이 표시된다. 창의 픽셀을 캡처하거나 키를 입력하는 기능은 없다.

## 소스 저장소에서 검증

PowerShell 7.2 이상에서 `./scripts/verify-windows.ps1`으로 포맷, Clippy, 빌드, 단위·통합 시험과 평가 장치 자체 검사를 순서대로 실행한다. Node.js, Git과 Rust 도구가 필요하다. `-Offline`은 Cargo 네트워크 사용을 끈다. `-Window`, `-LocalRunner`, `-PublicPage`는 각각 실제 창, 로컬 CPU 추론, 예제 사이트 조회 시험을 추가한다.

```powershell
cargo fmt --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo tree -p dumbagent-cli | Select-String 'gpui'
cargo build --release --workspace
& .\target\debug\dumbagent-desktop.exe --smoke-test
# 아래 스크립트는 PowerShell 7.2 이상을 사용한다. 앞의 두 시험은 Node.js가 필요하다.
.\scripts\test-mcp.ps1
.\scripts\test-coding-turn.ps1
.\scripts\test-local-chat.ps1
# 선택한 경우에만 https://example.org/에서 예제 문서 한 건을 가져온다.
.\scripts\test-web.ps1
```

의존성 검색 결과는 비어 있어야 한다. `scripts/package-windows.ps1`을 실행하면 CLI·데스크톱·안내서와 SHA-256 목록을 포함한 ZIP을 만든다. 모델과 사용자 정보는 포함하지 않는다. 모델 기반 평가는 `scripts/evaluate/Invoke-DumbAgentEvaluation.ps1`과 `tests/fixtures/settings-demo`를 사용한다. 스크립트와 시험 프로젝트는 소스 저장소에만 있다. 시험 프로젝트에는 의도적으로 실패하는 테스트가 있으며 일반 워크스페이스 빌드에 포함하지 않는다.
