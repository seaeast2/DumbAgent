# DumbAgent Linux 이식 및 Windows 호환성 유지 계획

2026-12-16 KST · **개발 계획** · 7단계, 42개 작업 · 기준 커밋 `6f9e799` · Linux 빌드 및 인수 시험 전

[범위와 목표](#scope) · [현황](#audit) · [일정](#schedule) · [개발 체크리스트](#tasks) · [검증 명령](#commands) · [인수 시험](#acceptance) · [배포 판정](#release)

**이 계획의 수정·빌드·배포 대상은 DumbAgent 저장소 하나다.** Linux에서 일반 사용자가 CLI 또는 GPUI로 한국어 대화를 시작하고, 작업 폴더를 조사하고, 변경을 승인하고, 검사와 복구까지 마칠 수 있어야 한다. Windows 사용자는 기존 설정과 세션을 유지한 채 같은 버전으로 업데이트할 수 있어야 한다.

DumbRunner의 Linux 실행 지원은 별도 프로젝트에서 담당한다. 여기서는 제공받은 로컬 HTTP 주소 또는 실행 파일과 설정 경로를 입력으로 사용한다. `crates/runner`와 Cargo 패키지 `dumbagent-runner`는 **DumbAgent 내부 Rust 클라이언트**다. 아래의 연결·진단·프로세스 관리는 이 클라이언트의 작업만 뜻한다.

<a id="scope"></a>
## 1. 범위와 완료 조건

| 구분 | 첫 검증 환경 제안 | 확인할 결과 |
| --- | --- | --- |
| Windows 유지 | Windows x64, MSVC, 기존 PowerShell·ZIP | CLI·GPUI, 설정·백업, 직접 CMD, 로그인 등록, 창 조작 등 기존 기능 회귀 없음 |
| Linux CLI | Ubuntu 24.04 LTS x86_64, glibc, Rust GNU, 일반 계정 | 디스플레이·사용자 서비스 없이 모델 연결, 파일 조사, 승인 편집, 세션 복원 |
| Linux GUI | 같은 Ubuntu의 Wayland와 X11 세션 | 실제 창에서 한국어 조합 입력, 대화, 변경 검토, 취소, 재시작 |
| Linux 배포 | 개발 도구가 없는 별도 Linux VM | 사용자 폴더 압축 해제 후 CLI·GUI 실행, 기존 데이터 이전·복구 |
| 보조 환경 | WSL2, 컨테이너, 가상 디스플레이 | 빌드와 자동 시험을 조기에 반복한다. 실화면 인수는 네이티브 그래픽 세션에서 수행한다. |

첫 지원 대상은 x86_64다. ARM64, musl 및 배포판별 패키지는 기준 환경 통과 후 재검토한다. OS 고유 기능은 해당 세션에서 실제로 사용할 수 있는 범위만 표시한다. 예를 들어 GUI가 정상이어도 특정 창을 안전하게 식별할 수 없으면 창 조작은 비활성화한다.

### 인수 단계

| 판정 | 필요한 작업 | 의미 |
| --- | --- | --- |
| G0 기준선 | L0 | Windows 비교 결과와 Linux 최초 실패 목록 확보 |
| G1 독립 실행 | G0, L1, L2-01~05, L3-01~02 | 외부 모델 실행 파일 없이 Linux CLI, 파일 도구, 모의 대화·소유권 시험 통과 |
| G2 코딩 | G1, L2-06, L3 전체 | 제공된 실제 환경에서 기존 서버 연결과 직접 실행, 승인 편집·검사·복구 통과 |
| G3 데스크톱 | G2, L4, L5 | 두 그래픽 세션에서 공통 기능 통과, OS 연동별 지원·제한·미시험 표시 |
| G4 배포 | G3, L6 | Linux 독립 설치·업그레이드·복구와 Windows 회귀 통과 |

Windows 회귀는 각 단계의 필수 조건이다. 외부 실행 파일이 늦어지면 모의 서버로 L3~L6 개발과 패키지 예행연습을 계속한다. 기존 서버만 제공된 경우 연결 결과와 직접 실행 미시험을 따로 기록한다. 모의 성공만으로 G2 이상을 승인하지 않는다.

<a id="audit"></a>
## 2. DumbAgent 소스에서 확인한 출발점

모든 경로는 DumbAgent 저장소 루트 기준이다. 이후 `신규`로 표시한 파일은 구현할 때 추가한다.

| 코드 | 확인한 내용 |
| --- | --- |
| [Agent 빌드 설정](../Cargo.toml), [데스크톱 설정](../apps/desktop/Cargo.toml) | Rust 2024, 최소 버전 1.100, GPUI 계열 0.3.0 고정. 로컬 `gpui_platform` 0.3.0의 기본 기능은 `multithreaded`이며 Linux용 `wayland`·`x11`은 별도다. |
| [러너 설정](../crates/runner/src/lib.rs), [기동](../crates/runner/src/process.rs) | 기본 경로가 `D:\Works\Cpp\DumbRunner`와 `build/media-cpu/DumbRunner.exe`를 사용한다. 직접 실행 시 자식의 바인딩 확인을 기다린다. Windows에 Job Object 처리가 있다. |
| [홈 선택](../crates/runtime/src/lib.rs), [파일 검사](../crates/tools/src/workspace.rs), [명령 실행](../crates/tools/src/process.rs) | `HOME/.local/share` 대체 경로, Unix의 `O_NOFOLLOW`·장치/아이노드·링크 수 확인, 프로세스 그룹 정리가 이미 있다. 상위 폴더 교체와 그룹 이탈까지 방지하는지 별도 시험이 필요하다. |
| [직접 셸](../apps/desktop/src/manual.rs), [로그인 등록](../apps/desktop/src/worker.rs), [창 조작](../crates/runtime/src/desktop_actions.rs), [자격 증명](../crates/runtime/src/credentials.rs) | Windows CMD, 시작 프로그램, UI Automation, Windows 자격 증명 저장소가 각기 다른 경계다. 지원 여부를 기능별로 판정해야 한다. |

[기존 M7~M16 계획](dumbagent-follow-up-development-plan.md)과 [R44 검증 기록](follow-up-status.md#r44-배포-후보)은 보존한다. R44의 기본 시험 347건과 로컬 연동 6건은 과거 결과다. 미커밋 변경을 포함한 R44 ZIP과 현재 커밋의 재빌드 결과를 분리한다.

[기존 보류 항목](dumbagent-deferred-acceptance-plan.md)인 지정 HTTPS 검색 서버, 실제 시험 계정, 개발 도구 없는 새 Windows PC 시험은 이 계획의 인수 결과로 대체하지 않는다. 기존 WSL 검색 결과도 Linux용 Agent 실행 근거에서 제외한다.

<a id="schedule"></a>
## 3. 순서와 분담

| 단계 | 작업 수 | 담당 | 착수 조건 | 예상 인일 |
| --- | ---: | --- | --- | ---: |
| [L0 기준선과 시험 환경](#l0) | 5 | 공통·검증 | 즉시 | 1~2 |
| [L1 CLI·설정·데이터](#l1) | 6 | Rust 런타임 | L0-01~02 | 3~5 |
| [L2 로컬 모델 연결](#l2) | 6 | Rust 클라이언트 | L0-04, 경로 통합은 L1-02 | 2~4 |
| [L3 도구·자율 코딩](#l3) | 7 | 도구·런타임 | L0-03, 모의 연결과 병행 | 4~7 |
| [L4 GPUI·직접 셸](#l4) | 6 | 데스크톱 | L0-02, 실제 데이터 연결은 L1 | 4~7 |
| [L5 예약·OS 연동](#l5) | 6 | 런타임·데스크톱 | L1-02, L3-02, L4-02 | 4~8 |
| [L6 자동 검증·배포](#l6) | 6 | 검증·배포 | L0부터 작성, 최종 판정은 G3 이후 | 3~5 |
| **합계** | **42** | | | **21~38** |

인일은 합산 작업량 추정치다. 그래픽 세션 준비, 외부 실행 환경 제공, 실제 모델 추론 대기 시간은 별도다. L0에서 오류 목록을 확인하고 G1에서 견적을 갱신한다.

**첫날 병렬 진행안**

| 시간대 | CLI·저장소 | 연결·도구 | GPUI | 검증 |
| --- | --- | --- | --- | --- |
| 09~10시 | 기존 설정·홈 조사 | 모의 서버 시험 목록 | Linux 기능 트리 확인 | Windows 기준 커밋 빌드 |
| 10~12시 | CLI 단독 빌드 | 실제 서버 없이 요청 재생 | 두 백엔드 최소 창 | 공통·전용 시험 분류 |
| 13~16시 | 한글 경로·홈 이전 | 하위 프로세스, 링크 교체 시험 | 입력·폰트·창 재시작 | 합성 저장소와 임시 홈 준비 |
| 16~18시 | 합성 세션 재개 | 모의 대화와 취소 | 세션별 실패 목록 | Windows 재검사, 다음 날 차단 요인 선정 |

공통 설정·저장 형식은 한 담당자가 관리한다. UI와 CLI에는 같은 경로 해석기와 기능 판정 결과를 전달한다. 변경은 빌드, 데이터, 연결, 도구, GUI, 연동, 배포 순으로 검토 가능한 단위로 나누고 Windows 전용 동작의 삭제를 Linux 빌드 오류 해결책으로 사용하지 않는다.

<a id="tasks"></a>
## 4. 개발 체크리스트

구현 커밋과 검증 결과를 연결한 뒤에만 체크한다. 각 단계에서 지켜야 할 Windows 동작도 함께 기록한다.

<a id="l0"></a>
### L0. 기준선과 시험 환경

- [ ] **L0-01 Windows 기준선**  현재 커밋에서 [기존 검증 스크립트](../scripts/verify-windows.ps1)를 실행한다. 빌드 도구, 통과·실패·제외 목록, CLI 및 GPUI 실행 파일 해시를 보관한다. [R44 ZIP](windows-package.md)은 별도 비교 대상으로 둔다.
- [ ] **L0-02 Linux 환경**  네이티브 파일시스템에 일반 사용자로 체크아웃한다. Rust GNU와 rustfmt·Clippy, C 빌드 도구, pkg-config, Git, Node, 그래픽 라이브러리를 역할별로 나눈다. 커널·glibc·컴파일러·Rust 버전을 기록하고 headless CLI는 그래픽 패키지 없이 먼저 시험한다.
- [ ] **L0-03 이식 목록**  `cargo check`를 CLI, 데스크톱, 전체 테스트 타깃 순으로 실행한다. Windows 전용 import, `.exe`, 드라이브 경로, 셸 인자, 대소문자, 줄 끝, 실행 비트를 검색한다. 빌드 실패와 실행 중 오류, 테스트 전용 문제를 따로 등록한다.
- [ ] **L0-04 독립 시험 자료**  `crates/runner/src/tests/`의 기존 모의 응답을 재사용한다. 포트 바인딩·표준 출력·자식 종료를 흉내 내는 테스트 전용 보조 프로세스와 한글·공백 경로의 합성 Git 저장소를 만든다. 실제 모델이나 개인 데이터 없이 재현한다.
- [ ] **L0-05 공통 결과 규격**  필수·OS 한정·장비 필요·별도 승인 필요 시험을 이름별로 고정한다. 시험이 사라지거나 필수 항목이 제외로 바뀌면 실패한다. 명령, 종료 코드, 로그 경로와 환경 정보를 마지막 [결과표](#record)에 연결한다.

<a id="l1"></a>
### L1. CLI와 설정·데이터 호환성

- [ ] **L1-01 Cargo 경계**  `Cargo.toml`, `apps/cli/Cargo.toml`, 각 크레이트에서 Win32 바인딩과 Unix 전용 의존성을 대상별로 제한한다. Linux에서 잠금 파일 변화를 검토하고 양 OS가 같은 `Cargo.lock`으로 빌드되는지 검사한다. CLI 의존성 트리에 GPUI가 없어야 한다.
- [ ] **L1-02 경로 해석 통합**  `crates/runtime/src/lib.rs`에 있는 홈 결정 로직을 신규 `crates/runtime/src/paths.rs`로 분리한다. CLI, GUI, 예약 워커와 백업에서 아래 우선순위를 공통 적용한다. Linux는 Windows에서 전달된 `LOCALAPPDATA`를 기본 홈으로 선택하지 않는다.
- [ ] **L1-03 저장 권한과 동시성**  `crates/store/`에서 새 DB, WAL, 임시 파일, 로그, 첨부 파일의 권한을 검사한다. CLI와 GPUI가 같은 사용자 홈을 동시에 열 때 마이그레이션 중복·잠금 대기·강제 종료 뒤 재개를 시험한다.
- [ ] **L1-04 백업과 복구**  `crates/runtime/src/backup.rs`, `import.rs`와 `apps/cli/src/data.rs`의 경로·교체 동작을 확인한다. 합성 데이터로 내보내기→검증→별도 홈 복원→재개를 양 OS와 양방향으로 시험한다. 실패 시 원본 홈과 사본의 해시를 비교한다.
- [ ] **L1-05 CLI 출력**  `apps/cli/src/main.rs`에서 한글 인자와 공백 경로, 파이프, Ctrl+C, 표준 출력과 오류 분리를 시험한다. `--json` 출력은 줄 단위로 파싱하고 진행 메시지가 섞이지 않는지 확인한다.
- [ ] **L1-06 첫 실행과 이전 안내**  설정이 없는 Linux에서는 모델 연결 없이 도움말·설정·파일 도구를 쓸 수 있게 한다. Windows 전용 경로가 들어온 경우 해당 항목만 다시 선택하도록 안내한다. 자동 이전 전 백업 실패 시 기존 홈을 변경하지 않는다.

#### 홈·경로 결정표

| 상황 | 처리 방침 |
| --- | --- |
| 명시한 `DUMBAGENT_HOME` | 양 OS에서 절대 경로만 허용한다. 명시한 홈이 잘못된 경우 다른 홈에 쓰지 않는다. |
| Windows | 현재 `LOCALAPPDATA\DumbAgent`와 기존 대체 규칙을 유지한다. Linux 경로 규칙을 적용하지 않는다. |
| Linux 신규 사용자 | [XDG 경로 규격](https://specifications.freedesktop.org/basedir/latest/)을 참고해 절대 `XDG_DATA_HOME` 아래 `DumbAgent`를 사용한다. 미설정·상대값은 `$HOME/.local/share/DumbAgent`로 처리한다. 첫 단계에서는 백업 단위인 단일 홈을 유지한다. |
| 기존 Linux 데이터가 있음 | 기존 홈만 있으면 그대로 연다. 새 경로와 기존 경로 모두 데이터가 있으면 자동 병합하지 않고 선택한 경로를 기록한다. 홈을 확인할 수 없으면 임시 공용 폴더에 영구 상태를 쓰지 않는다. |
| Linux 권한 | 새 개인 디렉터리 0700, 개인 파일 0600을 기본으로 한다. DB 보조 파일·백업·로그도 검사한다. 사용자의 프로젝트 실행 비트와 기존 권한은 편집 과정에서 보존한다. |
| 다른 OS에서 가져온 백업 | 세션·문서의 UTF-8 내용은 유지한다. 드라이브 문자와 루트 경로를 일괄 치환하지 않는다. 작업 폴더·실행 파일·모델·계정은 다시 연결하고 과거 승인과 로그인 등록을 무효화한다. |
| Linux의 비 UTF-8 파일명 | 내부에서는 가능한 한 `OsStr`·`PathBuf`로 보존한다. JSON 도구 경계에서 손실 없는 표현이 불가능하면 변경을 거부하고 진단한다. 서로 다른 파일을 대체 문자로 합치지 않는다. |

<a id="l2"></a>
### L2. Agent의 로컬 모델 연결과 종료 처리

작업 경로는 `crates/runner/src/`, `apps/cli/src/`, `apps/desktop/src/settings.rs`다. 입력은 사용자가 지정한 기존 서버 주소 또는 외부에서 제공된 실행 파일·설정 파일이다. 패키지 설치 시 다른 제품의 바이너리나 모델을 자동으로 내려받지 않는다.

- [ ] **L2-01 설정과 우선순위**  `lib.rs`의 `RunnerConfig::default`와 CLI·GUI를 정리한다. Windows 기본값을 보존한다. Linux는 저장한 값이 없으면 미설정으로 표시하고 현재 폴더의 동명 프로그램을 자동 실행하지 않는다. 직접 실행과 서버 주소를 동시에 지정하면 기존 CLI처럼 충돌을 알린다.
- [ ] **L2-02 기존 서버 연결**  `protocol.rs`에서 `127.0.0.1`, `[::1]`과 루프백에 고정한 `localhost`를 시험한다. 프록시와 리다이렉트 금지, 인증 정보·임의 경로 거부를 유지한다. 외부 서버에 연결하면 prefix cache를 끄고 종료 시 클라이언트만 닫는다.
- [ ] **L2-03 직접 실행**  `process.rs`에서 Linux 실행 권한, 설정 파일 읽기, 절대 경로와 작업 폴더를 확인한다. 셸을 거치지 않고 인자를 전달한다. 테스트 자식의 준비 문구 확인 전에는 HTTP를 보내지 않는다. 현재의 20초 대기와 바인딩 충돌 시 최대 3회 시도를 회귀 시험으로 고정한다.
- [ ] **L2-04 종료와 장애 복구**  직접 시작한 자식과 연결만 한 서버의 소유권을 구분한다. 취소·초기화 실패·창 닫기·CLI 종료 시 소유 자식의 종료를 기다리고 표준 출력·오류 읽기를 정리한다. 부모 강제 종료 사례도 재현해 잔존 프로세스를 기록하고 포트 번호만으로 종료 대상을 선택하지 않는다.
- [ ] **L2-05 모델·기능 협상**  `extensions.rs`, `protocol.rs`, `media.rs`를 모의 응답으로 검사한다. 명시한 모델과 프로필, 스트리밍, 구조화 응답, 도구 호출, 미디어 첨부의 지원 여부를 CLI와 GUI에 동일하게 전달한다. 중간 실패를 자동 재전송해 같은 도구가 두 번 실행되지 않도록 한다.
- [ ] **L2-06 실제 연결 인수**  외부 제공 환경으로 `doctor`와 한글 한 턴, 요청 중단 후 재요청을 확인한다. 직접 실행은 `real_runner_start_attach_diagnose_and_shutdown`을 별도 실행한다. 기존 서버 연결 후 Agent를 닫고 다시 연결한다. 지원되는 미디어만 합성 표본으로 확인한다.

| Agent 시험 입력 | 기대 결과 |
| --- | --- |
| `--endpoint` 사용, 저장 설정에 Windows 실행 파일 경로 존재 | 실행 파일을 열지 않고 모델 목록과 상태를 조회한다. |
| `--runner`와 `--runner-config` 사용, 저장 설정에 endpoint와 목적별 프로필 존재 | 호출에서 지정한 실행 파일과 설정을 사용한다. 명시적으로 저장하기 전에는 기존 설정이 유지된다. |
| 테스트 자식의 배너 불일치, 포트 충돌, 준비 전 종료 | 엉뚱한 서버에 연결하지 않는다. 충돌만 제한적으로 재시도하고 원인을 구분한다. |
| `/dr/v1/capabilities`가 404·405·501 반환 | 기존 기본 대화로 연결한다. 임의의 네트워크 장애를 기능 미지원으로 처리하지 않는다. |
| 모델 중복, 문맥 길이 불일치, 잘린 스트림 | 확인할 수 없는 확장을 끄거나 오류를 표시한다. 불완전한 도구 호출은 실행하지 않는다. |
| HTTP 503 `out_of_memory` | Agent의 큐 중단, 원인과 재연결 안내, 기존 세션 유지 여부를 확인한다. |

<a id="l3"></a>
### L3. 파일 도구·명령 실행·자율 코딩

- [ ] **L3-01 파일 경계**  `crates/tools/src/workspace.rs`의 기존 Unix 검사를 유지한다. 상위 폴더 교체에는 디렉터리 핸들 기반 탐색과 [openat2 경로 제한](https://www.man7.org/linux/man-pages/man2/openat2.2.html)을 검토한다. 링크, 하드링크, FIFO, 장치, 워크스페이스 외부 대상을 거부한다. 안전하게 검증할 수 없으면 쓰기를 중단한다.
- [ ] **L3-02 명령 수명과 권한**  `crates/tools/src/process.rs`의 Unix 프로세스 그룹에 취소·시간 초과·출력 과다·자식 회수 시험을 추가한다. 승인 직전 실행 파일·인자·작업 폴더·해시를 재검사한다. 그룹 정리의 한계를 표시하고 CPU·메모리 필수 제한을 강제할 수 없을 때 기존 실행 거부를 유지한다.
- [ ] **L3-03 승인 편집과 복구**  `crates/tools/src/edit.rs`, `batch.rs`에서 파일·상위 폴더 식별자와 해시를 적용 직전에 확인한다. 다중 파일 중간 실패 시 원래 내용, 실행 비트, 줄 끝을 복원한다. 승인이 지난 뒤 바뀐 파일은 자동 복원으로 덮어쓰지 않는다.
- [ ] **L3-04 MCP·LSP**  `crates/runtime/src/mcp.rs`와 `crates/tools/src/lsp.rs`에서 실행 가능 파일과 인자 배열을 분리한다. 합성 Node 서버로 시작·도구 목록·호출·시간 초과·종료를 시험한다. URI의 공백·한글과 위치 변환, 서버 교체 후 이전 승인 취소를 확인한다.
- [ ] **L3-05 Git과 병렬 검토**  `crates/runtime/src/worktree.rs`와 `crates/tools/src/symbols.rs`에서 대소문자만 다른 이름, 한글 경로, 미커밋 파일, 실행 비트를 시험한다. [기존 병렬 검토 기준](m14-results.md)에 따라 검토 뒤 원본이 달라지면 적용을 중지한다.
- [ ] **L3-06 기억과 자료 조사**  `crates/runtime/src/memory/`, `research/`, `web.rs`에서 합성 자료를 사용한다. 세션 재개와 압축 뒤 필수 지시, 출처, 읽기 전용 하위 조사, 캐시 격리를 확인한다. 장기 실모델 시험은 `crates/runtime/tests/context_switch.rs`의 조건을 별도 기록한다.
- [ ] **L3-07 자율 코딩 비교**  `scripts/evaluate/`와 `tests/fixtures/autonomous/`의 같은 입력을 두 OS에서 재생한다. [기존 평가](m7-results.md)의 과제별 성공, 실패, 검사 명령, 승인 횟수, 소요 시간을 기록한다. 실제 모델 결과와 고정 응답 회귀를 분리하고 재사용 과제를 새 문제 점수로 집계하지 않는다.

**필수 재현 순서**  빈 합성 저장소에서 읽기 전용 조사 → 편집 미리보기 → 거절 후 무변경 확인 → 새 제안 승인 → 테스트 실패 → 수정·재검사 → 복구를 실행한다. 각 전환마다 파일 해시와 Git 상태를 남긴다. 동일 시나리오를 CLI에서 시작해 GUI에서 재개하는 시험도 수행한다.

<a id="l4"></a>
### L4. GPUI 데스크톱과 직접 셸

- [ ] **L4-01 Linux 백엔드 활성화**  `apps/desktop/Cargo.toml`에서 Linux 대상에 `gpui_platform`의 `wayland`와 `x11` 기능을 명시한다. 고정된 0.3.0을 먼저 유지하고 `cargo tree -e features`로 실제 활성화를 확인한다. 의존성 변경은 별도 검토하고 Windows 그래픽 초기화를 다시 시험한다.
- [ ] **L4-02 창 초기화와 진단**  `apps/desktop/src/main.rs`, `smoke.rs`에서 그래픽 세션 없음, 연결 실패, 렌더링 장치 없음에 대한 오류를 구분하고 CLI 실행 방법을 안내한다. 정상 세션에서는 실제 선택한 백엔드와 창 종료 코드를 기록한다.
- [ ] **L4-03 설정과 기능 표시**  `settings.rs`와 `view.rs`의 `DumbRunner.exe` 예시, `exe` 확장자 필터, Windows 전용 안내를 OS에 맞춘다. 기존 서버 연결 모드에서 필요한 입력만 요구한다. 비활성 기능에는 원인과 다시 확인하는 방법을 표시한다.
- [ ] **L4-04 한국어·화면 검증**  `input.rs`, `theme.rs`, `timeline.rs`에서 한글 조합 중 Enter와 확정 뒤 Enter, 붙여넣기, 이모지, 긴 경로와 코드 블록을 확인한다. 두 그래픽 세션에서 100%·150% 배율, 글꼴 대체와 작은 창을 시험한다.
- [ ] **L4-05 직접 셸**  `manual.rs`, `manual/console.rs`의 Windows CMD를 유지한다. 신규 `manual/unix.rs`에서 사용자가 연 터미널만 PTY로 실행한다. 셸 선택·크기 변경·Ctrl+C·종료·고아 프로세스를 시험한다. 입력을 모델 도구 승인으로 해석하거나 셸 출력을 자동으로 대화에 편입하지 않는다.
- [ ] **L4-06 세션 연속성**  `interop.rs`, `stream_window.rs`, `history/`를 활용해 CLI↔GUI 재개, 스트림 중 취소, 승인 대기 상태 재시작과 긴 이력 탐색을 확인한다. [기존 화면 시험](m9-results.md)과 동일 조건의 Windows 결과를 함께 보관한다.

[GPUI Linux 플랫폼 안내](https://gpui.rs/docs/platforms/linux/)에 따라 Ubuntu 빌드 후보로 `build-essential`, `pkg-config`, `libfontconfig-dev`, `libwayland-dev`, `libxkbcommon-dev`, `libxcb1-dev`, `libxkbcommon-x11-dev`, `libvulkan1`을 점검한다. GPU 드라이버와 한국어 폰트·입력기도 기록한다. 이 목록은 빌드 준비용이다. 최종 실행 의존성은 깨끗한 VM에서 따로 확정한다.

<a id="l5"></a>
### L5. 예약·계정·브라우저와 OS 연동

- [ ] **L5-01 기능 판정 공통화**  신규 `crates/runtime/src/platform.rs`에서 직접 셸, 로그인 등록, 자격 증명, 브라우저, 창 조작, 비상 중단의 지원 여부와 사유를 반환한다. 도구 목록·설정 화면·실행 직전 검사에 같은 판정을 사용하고 세션 변경 시 다시 확인한다.
- [ ] **L5-02 예약과 로그인**  `schedule.rs`, `apps/cli/src/schedule.rs`, `apps/desktop/src/worker.rs`에서 수동 전경 워커를 기본으로 유지한다. Linux는 명시적 등록 시에만 사용자 단위 systemd 서비스 사용을 제안한다. 미지원 세션에서는 수동 실행을 안내한다. 재로그인·절전 복귀·중복 기동·등록 해제 시 같은 작업이 한 번만 처리되는지 확인한다.
- [ ] **L5-03 비밀정보 저장**  `crates/runtime/src/{credentials,diagnostics}.rs`에서 기존 `WindowsCredentialManager` 참조를 계속 읽는다. Linux는 [Secret Service API](https://specifications.freedesktop.org/secret-service/latest/) 기반 저장소를 검토한다. 잠김·미설치 시 계정 기능만 중단한다. 평문 대체 저장을 금지하고 합성 키로 생성·조회·삭제와 백업 제외를 시험한다.
- [ ] **L5-04 모의 비서 연동**  `drafts/`와 `schedule/`에서 모의 공급자로 조회, 초안 검토, 승인 취소, 중복 요청과 중단 뒤 재개를 확인한다. Windows에서 만든 계정 별칭을 Linux에서 자동 신뢰하지 않는다. 실제 시험 계정은 사용하지 않는다.
- [ ] **L5-05 브라우저**  `desktop_actions/browser.rs`와 `stop.rs`에서 허용 호스트, 단건 승인, 격리된 새 WebDriver 세션, 중단 후 재실행 차단을 유지한다. 개인 프로필에 연결하지 않는다. 합성 페이지로 취소·세션 만료·브라우저 종료를 시험한다.
- [ ] **L5-06 창 조작**  `desktop_actions.rs`와 `desktop_actions/uia.rs`의 Windows 경로를 보존한다. Linux에서는 접근성 인터페이스로 대상 앱·창·요소 식별과 개별 동의·비상 중단 가능성을 시험한다. 어느 하나라도 보장할 수 없으면 해당 작업을 거부한다. 임의의 전역 입력이나 화면 캡처로 대체하지 않는다.

[기존 데스크톱 조작 시험](m13-results.md)을 회귀 기준으로 사용한다. 신규 Linux 서비스는 사용자 범위로 제한하며 로그인 등록을 설치 과정에 포함하지 않는다. Linux 계정 참조가 구버전 설정을 깨뜨리지 않도록 OS별 참조는 이전·복원 시 분리하고 되돌리기용 백업을 남긴다.

<a id="l6"></a>
### L6. 자동 검증과 독립 패키지

- [ ] **L6-01 공통 시험 실행기**  신규 `scripts/verify-linux.sh`에서 [Windows 검증 절차](../scripts/verify-windows.ps1)의 공통 시나리오를 재사용한다. `.gitattributes`로 셸 파일의 LF를 고정하고 실행 비트를 확인한다. 파일명·경로 구분자 변환은 시험 어댑터에서만 처리한다.
- [ ] **L6-02 CI 분리**  변경마다 Windows MSVC와 Linux GNU에서 포맷·Clippy·CLI 단독 빌드·전체 테스트·모의 연결을 실행한다. GUI 가상 세션과 실제 모델 시험은 별도 작업으로 구분한다. 공통 시험 누락, 빈 필터 결과, 필수 작업 미실행은 실패로 처리한다.
- [ ] **L6-03 Linux 패키지**  신규 `scripts/package-linux.sh`에서 `dumbagent`와 `dumbagent-desktop`의 릴리스 빌드, 라이선스, 버전·해시 목록, 실행 안내를 준비한다. CLI 전용과 데스크톱 포함 tar.gz를 구분한다. 다른 제품 실행 파일, 가중치, 사용자 홈, 개인 설정은 넣지 않는다.
- [ ] **L6-04 배포 의존성**  Linux 실행 파일의 동적 라이브러리, glibc 요구 버전, 빌드 경로 잔존, 런타임 검색 경로, 실행 비트를 검사한다. 최소 설치 VM에서 개발 패키지 없이 CLI를 실행하고 GUI용 런타임만 추가해 창을 연다.
- [ ] **L6-05 설치·업데이트·복구**  신규 `scripts/test-package-linux.sh`에서 한글·공백 경로와 읽기 전용 설치 폴더를 시험한다. 이전 버전의 합성 홈을 복제해 업데이트하고 중간 실패 뒤 이전 실행 파일과 사전 백업으로 복구한다. Windows의 `package-windows.ps1`, `test-package-windows.ps1`, `test-upgrade-windows.ps1`도 다시 실행한다.
- [ ] **L6-06 사용 설명과 판정**  `README.md`와 신규 `docs/linux-package.md`에 대상 환경, 실행 의존성, 로컬 연결, 데이터 경로, 셸·예약과 제한 사항, 제거·복구 순서를 적는다. 신규 `docs/linux-results.md`에 아래 시험표와 배포물별 SHA-256을 남긴다.

<a id="commands"></a>
## 5. 검증 명령 예시

모두 DumbAgent 루트에서 실행하는 **향후 검증용 명령**이다. Linux 예시는 Bash를 사용한다. 실행 전 독립 시험 계정과 합성 자료를 준비한다. 작업 중인 사용자 홈을 시험 경로로 지정하지 않는다. 결과와 종료 코드를 회차별로 보관하고 시험 홈은 검토 후 정리한다.

### Windows 기준선과 변경 후 비교

PowerShell 7.2 이상과 기존 개발 환경에서 실행한다. 창 시험은 그래픽 세션에서 수행한다. 외부 서비스 시험은 포함하지 않는다.

```powershell
$ErrorActionPreference = 'Stop'
$env:DUMBAGENT_HOME = Join-Path ([System.IO.Path]::GetTempPath()) ("agent-check-" + [guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Path $env:DUMBAGENT_HOME | Out-Null
git rev-parse HEAD
rustc -Vv
& ./scripts/verify-windows.ps1 -Jobs 2 -Window -LongHistory
```

### Linux CLI 독립 검증

별도 Bash 세션에서 실행한다. 전체 워크스페이스를 빌드하기 전에 CLI 단독 결과를 수집한다. 아래 예시는 기본 Cargo 출력 폴더와 저장소 루트를 기준으로 한다.

```bash
set -euo pipefail
DUMBAGENT_HOME="$(mktemp -d)"
export DUMBAGENT_HOME
git rev-parse HEAD
rustc -Vv
cargo tree --locked -p dumbagent-cli > "$DUMBAGENT_HOME/cli-tree.txt"
if grep -i gpui "$DUMBAGENT_HOME/cli-tree.txt"; then exit 1; fi
cargo check --locked -p dumbagent-cli --all-targets
cargo build --locked -p dumbagent-cli
cargo test --locked -p dumbagent-cli --no-fail-fast
agent="$(pwd)/target/debug/dumbagent"
"$agent" --help
"$agent" exec --workspace . --read-only --json '/tool read_file {"path":"Cargo.toml","start":1,"end":5}'
```

합격 시 디스플레이나 모델 없이 `Cargo.toml`의 첫 다섯 줄을 읽을 수 있다. 자동화에서는 `cargo metadata --locked --no-deps --format-version 1`의 `target_directory`를 사용한다.

### Linux 전체 빌드와 GPUI

그래픽 개발 의존성을 준비한 뒤 실행한다. X11과 Wayland에 각각 로그인해 마지막 두 창 시험을 반복한다. 환경 변수 이름만으로 백엔드 합격을 판정하지 않는다.

```bash
set -euo pipefail
DUMBAGENT_HOME="$(mktemp -d)"
export DUMBAGENT_HOME
cargo fmt --all --check
cargo tree --locked -p dumbagent-desktop -e features
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo build --workspace --locked
export DUMBAGENT_TEST_CLI="$(pwd)/target/debug/dumbagent"
export DUMBAGENT_TEST_NODE="$(command -v node)"
test -x "$DUMBAGENT_TEST_NODE"
cargo test --workspace --locked --no-fail-fast
cargo test --locked -p dumbagent-desktop desktop_mcp_cli_resume -- --ignored
./target/debug/dumbagent-desktop --smoke-test
./target/debug/dumbagent-desktop --smoke-test-long-history
```

### 외부에서 제공받은 로컬 연결 검증

두 방식은 독립적으로 실행한다. 아래 `AGENT_TEST_ENDPOINT`는 예시 셸에서 값을 전달하기 위한 변수다. 제품의 새 설정 키가 아니다. 로컬 주소를 확인한 뒤 별도 세션에서 지정한다.

```bash
set -euo pipefail
DUMBAGENT_HOME="$(mktemp -d)"
export DUMBAGENT_HOME
test -n "$AGENT_TEST_ENDPOINT"
agent=./target/debug/dumbagent
"$agent" doctor --endpoint "$AGENT_TEST_ENDPOINT"
"$agent" exec --endpoint "$AGENT_TEST_ENDPOINT" --chat-only '한글별이라고만 답해 줘.'
"$agent" doctor --endpoint "$AGENT_TEST_ENDPOINT"
```

직접 실행 시험은 제공받은 절대 경로를 `DUMBAGENT_TEST_RUNNER`와 `DUMBAGENT_TEST_CONFIG`에 지정한 뒤 실행한다. 두 변수는 기존 Rust 연동 시험이 읽는다. 실행 전 경로와 소유자를 확인한다.

```bash
set -euo pipefail
DUMBAGENT_HOME="$(mktemp -d)"
export DUMBAGENT_HOME
export DUMBAGENT_TEST_RUNNER DUMBAGENT_TEST_CONFIG
test -f "$DUMBAGENT_TEST_RUNNER" && test -x "$DUMBAGENT_TEST_RUNNER" || exit 1
test -f "$DUMBAGENT_TEST_CONFIG" && test -r "$DUMBAGENT_TEST_CONFIG" || exit 1
cargo test --locked -p dumbagent-runner real_runner_start_attach_diagnose_and_shutdown -- --ignored
./target/debug/dumbagent doctor --runner "$DUMBAGENT_TEST_RUNNER" --runner-config "$DUMBAGENT_TEST_CONFIG"
```

필터를 사용한 시험은 해당 이름의 실제 통과 건수를 확인한다. 연결 성공과 모델 답변 품질은 구분한다. 한글 문구 불일치는 따로 기록하고 네트워크·프로세스 오류가 있었는지 함께 확인한다.

<a id="acceptance"></a>
## 6. 통합 인수 시험표

**공통**은 Windows와 Linux 모두 실행한다. **실환경**은 제공된 로컬 모델 환경에서 실행한다. **세션별**은 각 지원 환경과 미지원 환경의 거부 경로를 따로 시험한다.

| ID | 범위 | 재현 조건 | 통과 기준 |
| --- | --- | --- | --- |
| T01 | 공통 | 신규 홈, 한글·공백 경로, 모델 미설정 | 도움말, 설정 열기, 파일 읽기 성공. 기존 사용자 홈 변경 0건 |
| T02 | 공통 | 설정 저장 후 CLI→GUI→CLI 재개 | 세션 ID·모델 설정·작업 폴더 일치, 중복 메시지 0건 |
| T03 | 공통 | 기존 서버 연결 후 Agent 종료 | 서버 그대로 사용 가능, 종료 신호 전송 0건 |
| T04 | 공통 | 모의 자식의 포트 충돌·준비 지연·조기 종료 | 오접속 0건, 제한 시간 안에 실패, 소유 자식 회수 |
| T05 | 공통 | 조각난 한글 스트림, 잘린 도구 인자, 메모리 부족 | 잘못된 도구 실행 0건, 오류와 재개 방법 표시 |
| T06 | 실환경 | 직접 기동과 기존 서버 각각 한국어 대화 3회 | 방식별 3회 응답, 정상 종료 후 잔존 소유 프로세스 0건 |
| T07 | 공통 | 승인 대기 중 파일·상위 폴더 교체 | 이전 승인 거부, 작업 폴더 밖 변경 0건 |
| T08 | Linux | 심볼릭 링크, 하드링크, FIFO, 대소문자 충돌, 비 UTF-8 이름 | 차단 대상에 쓰지 않고 무한 대기·잘못된 파일 선택 0건 |
| T09 | 공통 | 다중 편집 중 권한 오류·저장 공간 부족 | 원본 유지 또는 복구 가능한 상태를 명시, 무통보 손실 0건 |
| T10 | 공통 | 장시간 명령 취소·출력 폭주·필수 자원 제한 미지원 | UI 응답 유지, 지원 범위 내 자식 회수, 필수 제한 미충족 실행 0건 |
| T11 | 공통 | MCP·LSP 중단, Git 검토 후 파일 변경 | 이전 응답·승인을 재사용하지 않으며 변경 재검토 요구 |
| T12 | 공통 | 합성 코딩 과제, 장기 기억 압축, 읽기 전용 하위 조사 | 고정 입력의 필수 검사 통과, 필수 지시 누락·무승인 수정 0건 |
| T13 | 세션별 | X11·Wayland·Windows 실제 창, 한국어 조합, 긴 이력 | 조합 중 조기 전송·이중 입력 0건, 취소와 재시작 성공 |
| T14 | Linux | 디스플레이·사용자 서비스·키 저장소가 없는 환경 | CLI 정상, 불가능한 기능만 안내, 비밀정보 평문 저장 0건 |
| T15 | 세션별 | 직접 셸에서 Ctrl+C 후 창 닫기 | 도구 승인 상태 불변, 사용자가 연 시험 셸 종료 |
| T16 | 공통 | 예약 중복 기동, 모의 전달 직후 중단·재시작 | 같은 실행 ID로 중복 반영 0건, 등록 해제 후 자동 실행 0건 |
| T17 | 세션별 | 브라우저 중단, 대상 창 교체, 중단 기능 미지원 | 승인 범위 밖 동작 0건, 중단 후 임의 재개 0건 |
| T18 | 공통 | 백업 교차 복원과 손상된 사본 복원 시도 | 정상 사본의 세션·문서 보존, 계정·경로 재확인, 손상 사본은 원본 변경 없이 거부 |
| T19 | Linux | 새 VM의 읽기 전용 설치 폴더, 개발 도구 없음 | CLI·GUI 기동, 패키지 해시 일치, 설치 폴더에 사용자 데이터 0건 |
| T20 | Windows | 기준 빌드와 후보 ZIP으로 동일 합성 자료 재생 | 기존 설정·CMD·로그인·창 조작·업그레이드·복원 회귀 0건 |

### 성능 비교

같은 OS, 같은 장비, 같은 전원 설정에서 예열 1회 후 5회 측정한다. CLI 기동, 모의 첫 출력, 합성 작업 폴더 조사, 긴 이력 창 표시 시간과 최대 메모리의 중앙값·최댓값을 남긴다. Windows는 L0 수치, Linux는 처음 통과한 동일 프로필을 기준으로 고정한다. 중앙값 20% 이상 악화는 재측정과 원인 검토 기준으로 제안한다. 실제 추론 시간은 Agent 자체 지연과 분리한다.

<a id="release"></a>
## 7. 배포 판정과 복구

1. **후보 고정**  같은 깨끗한 커밋에서 Windows ZIP과 Linux tar.gz를 생성한다. 파일 목록, SHA-256, 실행 권한, 지원 기능표와 빌드 로그를 묶는다. Windows용 ZIP 이름과 설치 방식은 보존한다.
2. **통과 판정**  필수 시험 실패·누락, 무승인 실행, 데이터 손실, 잘못된 대상 접근, Windows 기능 퇴행이 하나라도 있으면 배포를 중단한다. 선택 기능의 미시험과 의도한 미지원은 각각 사유를 적고 지원 목록에서 제외한다.
3. **실패 시 복구**  시험 워커를 중지하고 실패한 홈을 보존한다. 이전 실행 파일과 이전 버전으로 만든 사전 백업을 별도 홈에 복원한다. 새 스키마를 구버전이 직접 열지 않게 한다. 첫 Linux 버전에 이전 바이너리가 없으면 신규 등록을 해제하고 설치 전 홈 상태를 복구한다.
4. **재검증**  복원한 세션 한 건, 첨부 해시, 예약 중복 여부, CLI와 GUI 재개를 확인한다. 결함을 수정한 새 후보에서는 영향을 받은 OS와 공통 필수 시험을 다시 실행한다.

<a id="record"></a>
### 회차별 결과표

| 기록 항목 | 작성할 값 |
| --- | --- |
| 회차와 빌드 | 날짜·커밋·작업 트리 상태·패키지 해시 |
| 환경 | OS·아키텍처·Rust·그래픽 세션·배율·설치 의존성 |
| 연결 | 모의 / 기존 서버 / 직접 실행, 제공 환경 식별자와 모델 별칭 |
| 시험 결과 | T01~T20별 통과 / 실패 / 미시험 / 해당 없음, 사유와 로그 위치 |
| Windows 비교 | 기준 대비 사라진 시험, 기능 차이, 성능 차이 |
| 데이터와 정리 | 임시 홈·사본 해시, 복구 결과, 남은 자식·워커·등록 항목 |
| 최종 판정 | G0~G4 도달 단계, 공개 가능 기능, 차단 사유와 다음 작업 ID |

공유 기록에서 사용자 이름, 절대 개인 경로, 비밀정보, 원문 대화와 개인 파일 내용을 제외한다.
