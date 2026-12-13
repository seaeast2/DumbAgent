# M13 · Windows 시험 창과 전용 브라우저 조작

2026-12-14 KST · R37 Windows, R13 브라우저 · **시험 기능, 기본 꺼짐**

DumbAgent의 [Windows 창 조작](../crates/runtime/src/desktop_actions.rs)과 [전용 브라우저](../crates/runtime/src/desktop_actions/browser.rs)는 서로 다른 도구다. 기본 브라우저에 링크를 열어도 해당 창을 전용 세션으로 사용하지 않는다. 개인 프로필에서 작업하지 않으며 일반 웹사이트의 로그인·결제·전송, 임의의 스크립트와 키 입력은 지원하지 않는다.

<a id="wpf-actions"></a>
## 2026-12-14 · R37 실제 Windows 시험 창

**기본값은 관찰 전용이다.** [시험 스크립트](../scripts/test-desktop-observation.ps1)에 `-Actions`를 지정하면 현재 사용자의 데스크톱에 임시 WPF 창을 띄운다. 시험은 명시적으로 허용한 합성 목록 항목 두 개와 이 창의 세로 스크롤만 사용한다. 다른 앱과 단축키가 충돌하거나 시험 창이 전경에 없으면 진행하지 않는다. 실제 키나 마우스 입력을 보내지 않으며 화면을 캡처하지 않는다.

[시험 코드](../crates/runtime/src/desktop_actions/wpf_tests.rs)는 별도 프로세스와 임시 홈을 사용한다. 시험 창의 HWND, PID, 실행 파일, 매회 생성한 AutomationId를 확인한다. 비밀번호 항목은 거부한다. `Runtime::start`에서 편집 모드의 직접 도구 요청을 한 건씩 시작한다. 도구 이름과 인자, 창·요소, 외부 동작 권한이 일치하면 시험 코드가 해당 승인 ID에만 응답한다. 첫 선택 요청은 거부하고 실제 선택 상태가 그대로인지 확인한다. 이후 각 요청은 독립적으로 승인한다.

| 승인한 요청 | 확인한 결과 |
| --- | --- |
| `desktop_focus` | 이미 전경인 시험 창에서 활성 상태를 확인했다. 다른 앱의 포커스를 가져오는 경우는 미검증이다. |
| `desktop_element` / `observe` | 첫 번째 합성 항목의 상태를 확인했다. 표시 문자열과 암호의 시험 표식은 이벤트·내보내기에 없었다. |
| `desktop_element` / `focus` | 첫 번째 항목의 포커스 획득을 UIA로 확인했다. WPF에서 포커스 이벤트 1건을 받았다. |
| `desktop_element` / `select` | 두 번째 항목의 선택 이벤트 1건을 받았다. 선택 전 미리보기는 상태 변경 뒤 재검사에서 거부됐다. |
| `desktop_scroll` | 시험 창이 받은 세로 스크롤 요청은 1건이었다. 기본 세로 스크롤 위치가 4에서 5로 바뀌었다. |

**중지 확인**  Ctrl+Alt+F9 등록에 성공한 전용 [중지 스레드](../crates/runtime/src/desktop_actions/stop.rs)에 시험 코드가 `WM_HOTKEY` 메시지를 한 번 보냈다. 중지 신호를 받은 후 준비된 두 번째 스크롤 실행과 새 준비 요청이 모두 차단됐다. 같은 시험 프로세스 안에서 재등록도 거부됐다. 실제 키보드로 단축키를 누르는 과정은 시험하지 않았다.

처음에는 도구 시작 이벤트의 인자를 원래 승인 화면과 직접 비교해 실패했다. PC 조작 인자는 저장 전에 `{"private":true}`로 가려진다. 최종 시험에서는 실시간 승인 요청의 인자, 승인 ID, 호출 ID, 저장된 비공개 처리와 내보내기를 각각 확인한다. 첫 실패 후 남은 합성 DB는 확인 후 정리했다. 이제 비동기 작업이 끝난 다음 임시 디렉터리를 닫고 삭제 오류를 보고한다. 최종 회차 후 남은 해당 시험 폴더는 0개였다.

관리자 권한이 없는 Windows 데스크톱의 PowerShell 7.2 이상에서 실행한다. 두 번째 명령을 실행할 때 시험 창을 전경에 유지한다. 오프라인 빌드에 필요한 Rust 의존성이 있어야 한다. 이미 빌드한 런타임 시험 프로그램이 있으면 `-TestBinary`로 경로를 지정할 수 있다.

```powershell
pwsh -NoProfile -STA -File ./scripts/test-desktop-observation.ps1 -Offline
if ($LASTEXITCODE) { throw 'WPF 관찰 실패' }
pwsh -NoProfile -STA -File ./scripts/test-desktop-observation.ps1 -Offline -Actions
if ($LASTEXITCODE) { throw 'WPF 단일 동작 시험 실패' }
```

| 항목 | 개발 PC 근거 |
| --- | --- |
| Windows 런타임 시험 프로그램 SHA-256 | `7170E6DBAC990CBCB14D494ED76863A2F786EADCAB140DDA902AC409C6829D71` |
| 모의 창·WebDriver 및 설정 검증 18건 통과 | `target/R37-actions-c.log` |
| 별도로 실행한 관찰과 조작 각 1건 통과 | `target/R37-wpf-observe-c.log`, `target/R37-wpf-actions-c.log` |
| 첫 시험의 인자 비교 실패 | `target/R37-wpf-actions.log` |

이번 검증은 [창 조작 런타임](../crates/runtime/src/desktop_actions.rs)의 승인과 실행 경로를 다룬다. 화면 배율 변경, 같은 제목의 다른 창, 응답 유실과 탭 전환은 모의 시험 범위다. Firefox 전체 제어와 사용자 직접 승인 화면은 별도로 확인해야 한다. 시험 전용 코드만 추가했으며 R36 패키지 파일은 바꾸지 않았다.

## 사용 조건

본인이 관리하는 비공개 시험 환경의 **공개용 합성 데이터만** 사용한다. 허용한 페이지 자체의 동작이나 스크롤 이벤트는 네트워크 요청을 만들 수 있다. 실제 로그인이나 자동 전송이 없는 시험 페이지를 선택한다. WebDriver 서버는 본인이 준비한 전용 로컬 세션용으로만 사용한다. 연결 주소는 `127.0.0.1`에 설정한 포트로 고정된다. 드라이버 실행 파일과 Firefox는 앱 ZIP에 포함되지 않는다.

다음은 전용 시험 홈의 `config.toml` 예시다. `web`은 테이블 밖에 둔다. 기존 설정이 있으면 해당 값을 편집한다. 예시 호스트와 포트는 시험 환경에 맞춰 바꾼다. 공개 HTTPS 호스트를 등록하고 쿼리와 프래그먼트가 없는 주소를 쓴다. 이 설정은 SearXNG 검색 서버를 지정하지 않는다.

```toml
web = true

[desktop_actions]
allowed_hosts = ["demo.example.org"]
allowed_elements = ["demo_item"]
driver_port = 4444
browser_scroll = true
```

`browser_scroll`을 지정하지 않거나 `false`로 두면 관찰 권한만으로는 스크롤할 수 없다. `allowed_elements`에는 `demo_`로 시작하는 6~64자의 영문·숫자·밑줄 식별자를 쓴다. 민감한 작업을 뜻하는 이름은 등록해도 거절한다. 다음처럼 별도 표시한 일반 `div` 한 개를 시험한다.

```html
<div data-dumbagent="demo_item" data-dumbagent-scroll="true"
     style="width:180px;height:100px;overflow-y:auto">
  <div style="height:245px">합성 시험 문서</div>
</div>
```

## 시험 순서

1. 작업 폴더를 확인하고 대화형 CLI의 `chat --edit` 또는 데스크톱 편집 모드를 연다. 같은 전역 단축키를 등록하는 앱은 동시에 사용하지 않는다. 중지 단축키 등록에 실패하면 조작하지 않는다.
2. 아래 명령을 **한 번에 한 줄씩** 사용한다. 매번 대상과 승인 내용을 확인한다. 먼저 스크롤 승인을 거부해 위치가 유지되는지 확인한다.
3. 스크롤을 다시 요청해 승인한다. 4초 안에 직접 시험용 Firefox 창으로 돌아간다. 시점에 포커스가 없거나 대상이 달라졌으면 변경하지 않는다. 한 번에 영역 내부를 최대 40 CSS 픽셀 이동한다. 창 전체 스크롤이나 좌표 클릭은 하지 않는다.
4. 이동 전후 위치와 결과를 확인한다. 반대 방향은 별도 승인으로 `"direction":"up"`을 요청한다. 끝에 도달하면 더 진행하지 않는다.
5. 필요한 경우 **Ctrl + Alt + F9** 또는 GPUI의 **PC 조작 중지**를 사용한다. 이미 전송한 요청은 결과를 직접 확인한다. 중지 후에는 앱을 다시 열기 전까지 추가 조작을 막는다. 정상 종료 때에는 전용 브라우저 세션을 닫는다.

```text
/tool desktop_browser_open {"url":"https://demo.example.org/scroll"}
/tool desktop_browser_observe {"element":"demo_item"}
/tool desktop_browser_scroll {"element":"demo_item","direction":"down"}
/tool desktop_browser_close {}
```

[승인 재확인](../crates/runtime/src/desktop_actions/browser/scroll.rs)은 설정과 작업 폴더, WebDriver 세션과 탭, URL, 문서·요소 식별자, 표시 상태와 위치를 대조한다. [고정된 스크립트](../crates/runtime/src/desktop_actions/browser/scroll.js)는 포커스·시야·요소 위치·기존 스크롤 위치를 마지막에 확인하고 하나의 영역만 변경한다. 숨은 입력 필드나 링크가 포함된 영역, 중복 식별자, 표시 상태가 바뀐 요소는 거절한다. 전송 직후 응답이 유실되거나 결과가 일치하지 않으면 조작을 중지한다. 자동 재전송하지 않는다.

## R13 확인 범위

| 시험 단계 | 확인 내용 | 개발 PC 기록 |
| --- | --- | --- |
| Rust 모의 WebDriver | 11건 통과. 설정 변경·탭 교체·중복·거부·중지, 포커스 불일치와 응답 유실 포함 | `target/R13-browser.log` |
| JavaScript 모의 DOM | 3개 시험 통과. [스크립트](../crates/runtime/src/desktop_actions/browser/scroll.test.mjs)에서 전용 영역의 조건과 허용 범위를 검사 | Node 기본 시험 실행기 |
| Microsoft Edge 159.0.4402.55 | 새 임시 프로필, 화면을 표시하지 않는 로컬 HTML 시험. 실제 포커스와 레이아웃을 사용해 11개 확인 통과. 영역 내부만 0→40px 이동하고 재관찰했다. | `target/browser-scroll-x62SVo/result.json` |

Edge 시험은 [동일한 페이지 스크립트](../scripts/evaluate/test-browser-scroll.mjs)를 검사한다. 제품의 연결 대상은 전용 Firefox다. Firefox와 WebDriver를 통한 전체 동작, 물리 키 입력, 화면 배율별 조작과 보이는 화면에서의 사용성은 미검증이다. 원격 페이지에 접속하지 않았다. 임시 브라우저 프로필은 사용자의 프로필과 분리되지만 OS 수준 네트워크 격리는 제공하지 않는다.

개발 PC의 저장소 루트에서 실행한다. 마지막 줄은 별도 프로필을 생성하고 설치된 Edge를 직접 실행한다. 브라우저 포커스를 확보할 수 없는 환경이면 실패로 기록한다.

```powershell
cargo test --locked --offline -p dumbagent-runtime --lib desktop_actions::browser::tests
if ($LASTEXITCODE) { throw '브라우저 승인 회귀 실패' }
node --test crates/runtime/src/desktop_actions/browser/scroll.test.mjs
if ($LASTEXITCODE) { throw '스크롤 동작 회귀 실패' }
node scripts/evaluate/test-browser-scroll.mjs 'C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe'
if ($LASTEXITCODE) { throw '실제 DOM 확인 실패' }
```
