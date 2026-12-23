# DumbAgent

**설정 및 진단 → 로컬 추론 엔진**에서 DumbRunner와 llama.cpp를 선택할 수 있다. [llama.cpp 실행 및 기존 서버 연결 방법](docs/llama-cpp.md)

Ubuntu 소스 빌드에서 Qwen3.5 9B와 화면 읽기·승인 후 클릭을 사용하려면 [PC 제어 사용법과 모델 평가](docs/2026-12-22_Qwen35_9B_평가와_PC_제어_working.md)를 참고한다.

대화에서 사진과 웹 출처를 보려면 **설정 및 진단 → 사진과 웹 출처 카드 → 켜짐 → 표시 설정 저장**을 선택한다. 기본값은 꺼짐이다. 입력창의 **사진**에서 PNG·JPEG를 최대 8장 선택한 뒤 **사진 보기**를 누르면 모델 없이 확대하고 원본을 저장할 수 있다. **대화와 백업에 보관**을 선택한 사진만 재시작 후에도 남는다. 미디어 분석은 기존 클립 첨부와 분석 버튼을 사용한다. [사용법과 검증 결과](docs/2026-12-22_DumbAgent_Rich_Content_UI_1차_검증.md)

웹페이지의 앨범 커버 같은 대표 이미지를 보려면 **웹 검색과 원문 조회**와 **사진과 웹 출처 카드**를 켠 뒤 **웹 출처 대표 이미지**를 켜고 설정을 저장한다. 외부 이미지 서버로 추가 요청이 발생하므로 기본값은 꺼짐이다. 새 답변에서 실제로 조회한 HTML 원문이 지정한 대표 이미지가 있으면 출처 카드 옆에 표시한다. 이미지를 클릭하면 확대하거나 저장할 수 있다. 대표 이미지가 본문의 특정 대상을 나타내는지는 별도로 확인해야 한다. [표시 범위와 검증 방법](docs/2026-12-23_웹_출처_대표_이미지와_대화_스크롤.md)

조회·편집 모드에서 모델은 지원하는 작업의 도구를 우선 선택한다. `calculator`는 괄호와 소수, 사칙연산, 후위 백분율을 처리한다. `15%`는 0.15다. 수식은 256바이트, 괄호는 16단계까지 허용한다. 실수 반올림 없이 계산하며 32자리 안에 끝나지 않는 소수는 분수로 반환한다. 도구가 없어 직접 답하는 경우와 계산기 호출은 실행 기록에서 구별할 수 있다. [웹 검색 설정](docs/m12-web.md)을 마치면 조회 모드에서도 검색어와 원문 주소를 각각 승인해 최신 정보를 확인할 수 있다.

질문마다 모델 호출과 도구 실행 기록은 한 줄로 표시한다. **상세**를 누르면 해당 질문의 작업 내역이 펼쳐진다. 상단의 **기록 펼치기**는 대화 전체에 적용된다. 요청을 승인하거나 추가 질문에 답할 때는 기록을 펼칠 필요가 없다. Ubuntu Wayland에서 앱이 직접 제목 표시줄을 그리는 경우 가장자리와 모서리를 드래그해 창 크기를 바꿀 수 있다.

## 빌드와 설치 파일 만들기

제품 버전은 루트 `Cargo.toml`의 `[workspace.package]`에서 지정한다. 현재 버전은 `0.0.1`이다. 버전을 바꾼 뒤에는 `cargo metadata --format-version 1`로 `Cargo.lock`을 갱신한다.

빌드 스크립트는 `target/release/` 또는 `target/debug/`에 `dumbagent-0.0.1`과 `dumbagent-desktop-0.0.1`을 만든다. Windows 실행 파일에는 `.exe`가 붙는다. 기존 실행 명령과 설치 경로도 유지한다. 배포용 ZIP, Setup.exe, tar.gz, deb 파일명에는 같은 제품 버전이 들어간다.

저장소 루트에서 아래 명령을 실행한다. 설치 파일 생성 명령은 Release 빌드와 패키지 검증까지 수행한다. 빌드만 필요할 때는 빌드만 실행 열의 명령을 사용한다.

| 플랫폼 | 빌드만 실행 | 설치 파일 생성 |
| --- | --- | --- |
| Windows x64 | `scripts\build-windows.bat` | `scripts\installer-windows.bat` |
| Ubuntu amd64 | `./scripts/build-ubuntu.sh --release` | `./scripts/installer-ubuntu.sh` |
| Ubuntu 음성 대화 | `./scripts/build-ubuntu.sh --release --voice` | `./scripts/installer-ubuntu.sh --voice` |

설치 파일과 같은 이름의 `.sha256` 파일을 `target/package/release/`에 만든다. CLI, 데스크톱 앱, 고정된 DumbRunner와 설정을 묶는다. GGUF와 사용자 데이터는 포함하지 않는다. 기존에 저장한 사용자별 러너 설정이 있으면 설치 경로보다 우선한다.

### Windows에서 Setup.exe 만들기

아래 Windows 개발 환경과 Git, CMake, PowerShell 7.2 이상을 준비한다. 설치 파일 생성에는 Inno Setup 6.3 이상이 추가로 필요하다. 배치 파일이 기존 PowerShell 통합 빌드와 ZIP 검사를 실행하고, 검증한 파일 목록으로 `ISCC.exe`를 호출해 서명하지 않은 `*-Setup.exe`를 만든다. Inno Setup 7과 6은 PATH, Program Files, 사용자별 Programs 폴더에서 탐색한다. 사용자 지정 설치라면 명령 프롬프트에서 경로를 지정한다.

```bat
set "ISCC_EXE=D:\Tools\Inno Setup 6\ISCC.exe"
scripts\installer-windows.bat -Window
```

- `-Window`는 ZIP에 포함된 데스크톱 앱의 화면 검사도 실행한다. 두 배치 파일 모두 `-Jobs 4`, `-Offline`을 받을 수 있다. 빌드만 할 때 `-Profile debug`를 지정할 수 있다.
- Windows 설치본은 CPU 텍스트 구성이다. 사용자별 기본 설치 경로는 `%LOCALAPPDATA%\Programs\DumbAgent`다. 그 아래 `models`에 Qwen2.5 Coder 7B 파일을 놓고 시작 메뉴에서 실행한다. 기본 작업 폴더는 `%LOCALAPPDATA%\DumbAgentWorkspace`다.
- 같은 앱 ID를 사용해 재설치한다. Windows의 설치된 앱에서 제거해도 모델과 작업 폴더, 별도 앱 데이터는 보존한다. 사용자 PC에는 Inno Setup이 필요 없다.

### Ubuntu에서 .deb 만들기

이전 실험판 `0.1.0`에서 `0.0.1`로 업데이트할 수 있도록 Debian 패키지의 내부 버전에 epoch `1:`을 사용한다. 파일명에는 epoch를 생략하고 버전 뒤에 UTC 빌드 시각을 붙인다. 이후 배포에도 같은 epoch를 유지한다.

아래 Ubuntu 개발 환경에 `dpkg-dev`와 `desktop-file-utils`를 추가한다. 기본값은 CUDA 텍스트다. `--cpu`는 CUDA 없이 빌드한다. `--media` 또는 `--voice` 중 하나를 선택해 `--cpu`와 조합할 수 있다. 음성 예시의 두 모델이 `~/ai/models`에 있는 경우 다음과 같이 실행한다.

```bash
deb=$(./scripts/installer-ubuntu.sh --voice | tail -n 1)
./scripts/test-package-ubuntu.sh "$deb" "$HOME/ai/models"
sudo apt install "$deb"
sudo ln -s "$HOME/ai/models/Qwen3.5-9B-Q5_K_M.gguf" /opt/dumbagent/models/
sudo ln -s "$HOME/ai/models/whisper-tiny-Q8_0.gguf" /opt/dumbagent/models/
dumbagent-desktop
```

- 생성 자체에는 관리자 권한이 필요 없다. 빌드한 Ubuntu와 같은 릴리스에서 설치를 권장한다. `apt`가 설치 패키지의 공유 라이브러리 의존성을 처리한다.
- 설치 위치는 `/opt/dumbagent`이며 명령은 `dumbagent`, `dumbagent-desktop`이다. 앱 메뉴로 실행하면 초기 작업 폴더는 `~/DumbAgentWorkspace`다. 모델 폴더는 시스템 공용이므로 개인 모델은 별도 러너 설정으로 지정할 수 있다.
- 구성이 달라도 패키지 이름은 `dumbagent`로 동일하다. `sudo apt remove dumbagent`로 제거한다. 외부 모델 파일, 직접 넣은 모델과 링크, 개인 설정, 대화 기록은 자동으로 삭제하지 않는다.
- 별도 설치 없이 실행할 수 있는 `.tar.gz`도 함께 생성한다. 검증 스크립트는 `.deb`와 `.tar.gz`를 모두 지원한다. 텍스트 구성은 두 번째 인수로 GGUF 파일 경로를, 음성·미디어 구성은 모델 폴더 경로를 받는다.

## Ubuntu와 Windows 통합 패키지

이 브랜치는 [DumbRunner](https://github.com/seaeast2/DumbRunner)를 `third_party/DumbRunner` 서브모듈에 고정한다. Ubuntu 기본 패키지에는 CUDA 자동 배치 텍스트 서버와 `runner/configs/text.json`이 들어 있다. 모델은 동봉하거나 자동으로 다운로드하지 않는다. 아래 R44 등 기존 ZIP은 종전 구성을 유지한다.

1. 텍스트 패키지는 압축을 풀고 실행 파일 옆에 `models` 폴더를 만든다. Qwen2.5 Coder 7B Instruct Q4_K_M을 `models/qwen2.5-coder-7b-instruct-q4_k_m.gguf`로 놓는다. Linux에서는 기존 파일의 심볼릭 링크도 가능하다.
2. 기본 설정의 SHA-256은 `46caa6175bbef0b12ffe552f702fb3949cb72c11acc29fdc935e10640b57f5a9`다. 다른 GGUF는 아래 모델 관리 화면에서 등록한다. CLI에서는 별도 JSON을 `--runner-config`로 지정할 수 있다. 상대 모델 경로는 JSON 위치를 기준으로 해석한다.
3. Ubuntu에서는 아래 명령을 압축을 푼 폴더에서 실행한다. Windows에서는 `dumbagent-desktop.exe`를 실행한다. 기존 사용자 설정과 명시적인 CLI 경로는 보존된다. `--endpoint`로 연결하면 사용자가 관리하는 로컬 서버를 그대로 사용한다.

```bash
./dumbagent doctor --fast
./dumbagent exec --chat-only '대한민국의 수도는 어디인가요? 도시 이름만 답하세요.'
./dumbagent-desktop
```

`doctor --fast`는 등록과 파일 존재 여부를 확인한다. 실제 해시 검사와 추론은 첫 대화나 `doctor`에서 수행한다. Ubuntu 26.04 x86_64 빌드는 시스템 ICU 78, OpenSSL 3, xkbcommon, Fontconfig와 그래픽 드라이버에 의존한다. 다른 배포판에서는 소스 빌드를 권장한다.

### 데스크톱 모델 관리

1. **설정 및 진단 → 직접 실행**을 열면 현재 러너 설정에 등록된 모델이 표시된다. 기존 모델은 목록에서 선택해 수정한다.
2. **추가 → 찾기**로 모델 파일을 선택한다. 기본 종류는 텍스트이며 파일명으로 채워진 모델 이름을 수정할 수 있다. 음성, 비전, 라디오는 종류별로 한 개씩 등록한다.
3. 각 모델의 실행 방식과 문맥 길이 또는 비전 최대 픽셀 수를 지정한다. **고급 옵션**에서 리비전과 SHA-256을 설정한다. SHA-256을 비우면 저장할 때 계산한다. 비전 모델은 첫 번째 텍스트 모델과 같은 리비전을 지정한다. CPU 스레드, VRAM 여유분, 상주 모델 수와 메모리 한도는 모든 모델에 적용된다.
4. 대화에 사용할 모델을 클릭하고 **저장** 또는 **모델 시험 후 저장**을 누른다. 시험은 선택한 대화 모델로 추론하며 실패하면 이전 설정을 유지한다. **삭제**는 저장 시 목록에서만 제거한다. 실제 모델 파일은 유지된다.

**Qwen3.5 Thinking**은 이 버전에 포함된 DumbRunner에서 기본 ON이다. 텍스트 모델을 선택하면 ON/OFF와 호출당 추론 토큰 상한을 지정할 수 있다. 기본값은 256이고 1~4096 사이에서 조절한다. JSON 설정에서는 `thinking_tokens`에 0을 넣으면 꺼진다. 이전 모델 설정에 이 항목이 없어도 기본값이 적용된다.

도구 선택, 검색, 최종 답변을 포함한 모델 호출마다 남은 문맥과 작업 예산 안에서 추론한다. 상한에 도달하면 추론을 종료하고 답변을 생성한다. 첫 응답까지 시간이 더 걸릴 수 있다. 작업 기록에는 추론 토큰 수만 표시하며 추론 본문과 토큰 ID는 서버에서 앱으로 보내지 않는다. 다른 모델 계열과 해당 기능을 제공하지 않는 구버전 서버는 기존 방식으로 동작한다.

직접 실행에서 모델 목록을 저장하면 앱 설정 폴더의 `runner/models-*.json`에 개인 설정을 만들고 `config.toml`에서 참조한다. 설치 폴더에 있는 설정 파일은 그대로 유지된다. 패키지 기본 설정을 직접 변경한 사용자는 업데이트 전에 새 실행 파일에서 목록을 한 번 저장해 둔다. **JSON 직접 지정**으로 기존 설정 파일을 열 수 있다. **기존 서버 연결**에서는 서버에서 제공하는 모델 ID를 입력한다.

### Ubuntu 실행 옵션

기본 `cuda-text` 패키지는 GPU 여유 공간과 KV 캐시를 고려해 레이어를 자동 배치한다. 장치가 없거나 드라이버를 초기화하지 못하면 CPU를 사용한다. 실행 자체가 실패하면 `ldd runner/DumbRunner`로 누락된 라이브러리를 확인하고 CUDA 의존성이 없는 `cpu-text` 패키지를 사용한다. 설치된 GPU와 `build.json`의 CUDA 아키텍처를 대조한다. 기존 사용자 설정이 있으면 패키지 기본값보다 우선한다. `./dumbagent doctor`는 실제 추론 후 CPU·GPU 레이어 수를 표시한다.

`cuda-media`와 `cpu-media`는 별도의 멀티모달 패키지다. 실행에는 Ubuntu 26.04의 FFmpeg 8 공유 라이브러리가 필요하다. 압축을 푼 폴더에서 다음과 같이 모델을 준비한다. 스크립트는 Python 3.11 이상과 curl을 사용하고 파일을 덮어쓰지 않는다. 공개 모델 세 개의 이용 조건을 확인한 뒤 실행한다.

```bash
sudo apt install ffmpeg python3 curl
python3 setup-media-models.py .
./dumbagent-desktop
```

멀티모달 구성은 Qwen3.5 0.8B Q4_K_M, 같은 리비전의 비전 프로젝터 F16, Whisper Tiny Q8_0을 사용한다. 데스크톱에서 **조회 → 파일 → 프로젝트 파일 선택** 또는 클립 아이콘으로 첨부한다. WAV는 입력창을 비우고 **음성 전사**를 누른다. PNG·JPEG·H.264 MP4는 질문을 입력하고 **미디어 분석**을 누른다. 음성 인식 결과에 오자가 있을 수 있다. 아래 CLI 예시는 작업 폴더에 해당 파일이 있다고 가정한다.

```bash
./dumbagent exec --read-only '/tool transcribe {"path":"speech.wav"}'
./dumbagent exec --read-only '/tool analyze {"path":"change.mp4","prompt":"처음과 마지막 화면의 색깔은 각각 무엇인가요?"}'
```

### Ubuntu 로컬 음성 대화

이 PC에서 음성 빌드를 실행하려면 저장소 루트에서 `./scripts/voice-ubuntu.sh`를 실행한다. **음성 → 받아쓰기**는 인식한 문장을 입력창에 넣는다. **음성 → 연속 대화 시작**은 말이 끝나면 자동으로 보내고 답변을 읽은 뒤 다시 듣는다. 연속 대화는 웹과 도구를 끄고 전사한 문장과 답변을 대화에 저장한다. **끼어들기**로 답변을 끊고 다시 말할 수 있다. **중지** 또는 Esc로 종료한다. 기존 답변은 **읽기**로 재생한다.

`--voice` 구성은 Qwen3.5 9B Q5_K_M과 CPU용 Whisper Tiny Q8_0을 사용한다. 재생에는 Python 3과 eSpeak NG 한국어 데이터가 필요하다. 음성 인식과 합성에 외부 API를 사용하지 않는다. [모델 준비와 시험 결과](docs/2026-12-22_DumbAgent_로컬_음성_대화_completed.md)

## 기존 Windows 실험판 기록

[R44 Windows x64 실험판](docs/follow-up-status.md#r44-배포-후보)은 개발 PC의 독립 폴더에서 CLI와 숨은 GPUI 창, 데이터 이전·복구, CPU 대화와 읽기 전용 조사를 확인했습니다. 미커밋 변경을 포함한 서명 없는 빌드입니다. [새 PC 인수 절차](docs/dumbagent-deferred-acceptance-plan.md#m16-08)에서 해당 ZIP의 SHA-256을 확인할 수 있습니다.

후속 개발판의 [구현 및 검증 현황](docs/follow-up-status.md)과 [심볼 탐색·다중 파일 편집·복구 안내](docs/m10-results.md)를 참고하세요. 정식 출시 조건은 [단계별 계획](docs/dumbagent-follow-up-development-plan.md)에 있습니다.

기존 **v0.1.0 실험판** ZIP에는 모델과 DumbRunner가 들어 있지 않습니다. CLI 대화에서 `/profile`로 등록된 모델 구성을 확인하고 `/profile edit`처럼 선택합니다. 진행 중인 승인은 취소되며 이전 결과와 다음 턴의 예산을 확인한 후 전환합니다. 데스크톱의 직접 셸은 사용자가 별도로 열어 한 줄씩 입력합니다.

[R41 개발용 CLI](docs/m7-results.md#r41)는 로컬 Qwen3.5 0.8B로 공개 6/6, 심볼 조회 10/10, 편집 9/10, 신규 8/10을 기록했습니다. R39 ZIP에는 이 변경이 포함되지 않습니다.

[R39 Windows 실험판](docs/follow-up-status.md#r39-배포-후보)은 완료 결과 저장에 실패한 예약을 세션 이력으로 복구합니다. 개발 PC의 독립 폴더에서 [원본과 백업 복원본](docs/windows-package.md#저장이-중단된-예약-복구)의 중복 실행이 없음을 확인했습니다. [R39의 신규 자율 코딩 평가](docs/m7-results.md#r39)는 4/10으로 기준 8/10에 미달했습니다.

[R36 Windows 실험판](docs/follow-up-status.md#r36-배포-후보)에서 [중지와 창 종료 처리](docs/m9-results.md#stream-close)를 수정했습니다. CLI는 R35와 SHA-256이 같습니다. 해당 CLI와 로컬 Qwen3.5 0.8B로 공개 과제 6/6, 심볼 조회 10/10, 편집 9/10, 신규 과제 10/10을 기록했습니다. v0.2.0의 자율 수정 수치 기준을 충족했습니다. [평가 범위와 빌드별 결과](docs/m7-results.md#r35)

R12의 [도구 선택 비교](docs/m8-results.md)와 R13의 [승인 전 수정안 검사](docs/m7-results.md)는 [회귀 시험](docs/follow-up-status.md)에 포함합니다. 이전에 사용한 문제를 새 과제 성적에 합산하지 않습니다. 사용자 지정 검색 서버, 시험 계정 연동과 새 PC 시험은 [보류 항목 인수 계획](docs/dumbagent-deferred-acceptance-plan.md)에 정리했습니다.

Windows와 Ubuntu에서 DumbRunner를 실행해 프로젝트와 개인 자료를 다루는 Rust 에이전트다. 데스크톱과 CLI가 같은 세션, 파일 도구, 실행 정책을 사용한다. 설계와 평가 기준은 [개발 계획](docs/dumbagent-development-plan.md), 실제 모델 성능과 확인한 범위는 [구현 및 검증 기록](docs/implementation-status.md)에 있다.

## Windows ZIP으로 시작

압축을 풀고 `dumbagent-desktop.exe`를 실행한다. 설정에서 작업할 폴더를 선택하고 DumbRunner 연결을 진단한다. 기존 ZIP의 기본 실행 경로는 `D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe`다. 기존 ZIP에서는 러너와 모델, 미디어 DLL을 별도로 준비한다. 다른 경로에 설치했다면 아래 연결 예시를 참고한다.

CLI를 사용하려면 압축을 푼 실행 파일 폴더에서 PowerShell을 열고 다음을 실행한다. 마지막 명령의 경로는 작업하려는 프로젝트로 바꾼다.

```powershell
$agent = (Resolve-Path .\dumbagent.exe).Path
& $agent doctor
& $agent chat --workspace 'D:\Works\Rust\DumbAgent' --read-only
```

기존 0.8B 모델은 작은 Rust 프로젝트에서 정의 조회 10건과 편집 5건을 통과했다. [9B CPU 설정](docs/qwen35-9b-cpu.example.json)으로는 조회와 편집이 각각 10건 모두 통과했지만 한 문항에 약 95~572초가 걸렸다. 처음에는 읽기 전용 모드로 근거를 확인하고 편집할 때에는 변경 미리보기를 검토한다.

## 소스에서 빌드

[Ubuntu 통합 검증 기록](docs/ubuntu-runner-validation.md)

### Ubuntu

Ubuntu 26.04 x86_64에서 Rust 1.100.1로 CLI와 GPUI 데스크톱을 빌드했다. Rust 1.100 이상과 Cargo가 필요하다. 새 환경에서는 다음 패키지를 준비한다.

```bash
sudo apt install git curl cmake ninja-build libicu-dev libssl-dev python3 build-essential pkg-config libfontconfig-dev libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev libvulkan1
```

기본 빌드에는 NVIDIA 드라이버와 CUDA Toolkit이 필요하다. RTX 5060에서는 CUDA 13.5와 아키텍처 120을 검증했다. 기본값은 `nvidia-smi`에서 감지하며 `DUMBAGENT_CUDA_ARCH=120`으로 지정할 수 있다. CPU 전용은 `--cpu`를 사용한다. `--media`와 `--voice` 빌드에는 `ffmpeg libavformat-dev libavcodec-dev libavutil-dev libswscale-dev libswresample-dev`를 추가 설치한다.

저장소 루트에서 실행한다. 데스크톱은 Wayland 또는 X11 세션과 Vulkan 드라이버가 필요하다.

```bash
git submodule update --init --recursive
./scripts/build-ubuntu.sh
./target/debug/dumbagent --help
./target/debug/dumbagent-desktop --smoke-test
./target/debug/dumbagent-desktop
```

통합 빌드는 CMake 3.24 이상으로 서버를 만들고 루프백 테스트를 실행한다. 최초 실행 시 서버용 헤더를 내려받아 SHA-256을 확인한다. Debug와 Release의 모델 위치는 각각 `target/debug/models/`, `target/release/models/`다. 빌드 시 기본 러너 설정을 다시 복사하므로 변경한 설정은 별도 경로에 보관한다.

```bash
./scripts/build-ubuntu.sh --release
# 필요에 따라 패키지 종류를 선택한다.
./scripts/package-ubuntu.sh --cpu
./scripts/package-ubuntu.sh --media
./scripts/package-ubuntu.sh --voice
archive=$(./scripts/package-ubuntu.sh | tail -n 1)
# 출력된 tar.gz와 같은 폴더에 .sha256을 둔다. 직접 만든 신뢰할 수 있는 패키지에서 실행한다.
./scripts/test-package-ubuntu.sh "$archive" "$HOME/ai/models/qwen2.5-coder-7b-instruct-q4_k_m.gguf"
```

마지막 명령에서 `$archive`는 패키징 마지막 줄의 경로다. 모델 인수를 생략하면 가중치 없이 서버 기동과 누락 안내를 확인한다. 화면이 있으면 GPUI 검사도 진행한다. 배포본은 `target/package/release/`에 기록한다. `build.json`에서 두 저장소의 커밋을 확인할 수 있다.

Cargo만 사용하면 Rust 앱을 개별 빌드한다. 개발 패키지가 모두 있으면 `cargo build --locked --workspace`도 가능하다. 스크립트는 Fontconfig와 xkbcommon의 런타임 라이브러리만 있는 경우에도 동적 로딩과 `.local/ubuntu-lib/` 링크를 사용해 빌드한다. CLI만 필요하면 `cargo build --locked -p dumbagent-cli`를 사용한다.

`--smoke-test`는 임시 프로젝트에서 창과 입력, 세션 전환을 검사하고 종료한다. 검사에는 모델이 필요 없다. 아래 Windows 전용 콘솔과 데스크톱 조작 기능은 Ubuntu에서 지원하지 않는다.

### Windows

Rust 1.100.1 MSVC, Visual Studio C++ 빌드 도구와 Windows SDK를 기준으로 개발한다. [GPUI의 Windows 설정](https://gpui.rs/docs/platforms/windows/)에 따라 Direct3D 11 드라이버와 릴리스용 `fxc.exe`를 준비한다. CLI만 빌드하면 GPUI 의존성을 컴파일하지 않는다.

```powershell
cargo build --locked -p dumbagent-cli
cargo build --locked -p dumbagent-desktop
$agent = '.\target\debug\dumbagent.exe'
& $agent --help
& .\target\debug\dumbagent-desktop.exe
```

PowerShell 7.2 이상에서 `git submodule update --init --recursive` 후 `./scripts/package-windows.ps1 -Window`로 CMake와 Cargo 통합 빌드, ZIP 생성 및 검사를 실행한다. `-Offline`은 서브모듈과 Cargo 의존성 및 서버 헤더가 미리 준비된 경우에 사용한다.

Cargo만 사용하는 개발 빌드에서는 DumbRunner 설치와 모델 준비가 별도다. `-Server` 또는 `-Multimodal` 빌드를 사용한다. 앱은 모델을 다운로드하지 않는다. 처음에는 CPU 빌드를 사용하고, 동일한 설정으로 CUDA 빌드도 선택할 수 있다. 멀티모달 DLL은 실행 파일 옆에 둔다.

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

GUI에서는 설정에서 작업 폴더와 러너 경로를 지정하고 진단한다. 대화 전용 모드에서는 모델 응답을 도구로 실행하지 않는다. 조회 모드에서는 파일을 검색하고 읽을 수 있다. 웹 사용을 허용하면 검색과 원문 조회도 요청별로 승인할 수 있다. 편집 모드에서는 명령과 변경 내용을 확인한 뒤 이번 호출만 승인할 수 있다.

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

편집할 파일을 한 개로 제한할 때는 `“문서 폴더/교정 자료.txt”만 수정해. 실행하지 마.`처럼 작업 폴더 기준의 상대 경로를 지정한다. 대상이 모호해 파일을 묻는 경우에는 경로만 답해도 된다. 한글과 공백이 있는 경로를 지원한다. 해석한 조건은 턴 시작과 추가 입력의 `contract`에서 확인한다. 자연어 조건을 모두 판별할 수는 없으므로 승인 전에는 실제 변경 경로를 확인한다.

`dumbagent summary 세션ID --workspace .`는 종료된 턴을 순번 범위별로 요약한다. `decisions`에서 추가 지시와 승인 여부를, `failure_seqs`와 `next`에서 실패 지점과 남은 작업을 확인한다. `changes[].comparison`은 당시 기록한 해시와 현재 파일을 비교한 값이다. `matches`는 일치, `different`는 변경, `unavailable`은 접근 불가, `unrecorded`는 과거 해시 없음, `not_checked`는 조회 한도 초과를 뜻한다. 과거 시험은 최신 상태를 보장하지 않는다.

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
- 외부 프로그램은 현재 Windows 계정 권한으로 실행될 수 있다. 승인된 명령을 취소하거나 시간이 초과되면 해당 Job Object에 남은 프로세스와 직접 자식의 종료를 확인한다. 정리가 확인되지 않으면 오류가 남는다. 파일·네트워크 접근을 차단하는 OS 샌드박스는 제공하지 않는다. 신뢰할 수 없는 명령, 빌드 스크립트, MCP 서버는 승인하지 않는다.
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

- 웹은 `web = true`로 켠다. 검색은 [Ubuntu 로컬 서버](docs/m12-web.md)나 Windows WSL의 SearXNG 또는 사용자가 지정한 공개 HTTPS SearXNG를 사용한다. `web_search`는 검색 요약, `fetch_url`은 공개 HTTPS 원문을 조회한다. 요청마다 전송 내용을 확인한다. [WSL 설치 및 설정](docs/m12-web.md)
- `AGENTS.md`는 프로젝트 루트에서 읽기 대상 파일의 상위 디렉터리 순으로 가져온다. `claude_md = true`이면 해당 디렉터리의 `CLAUDE.md`도 참고한다. 파일당 64 KiB 이내의 읽을 수 있는 UTF-8 지침을 대상으로 하며 하위 경로 탐색 한도는 16단계다. 읽어 온 지침은 문맥 재시도에도 보존한다. 사용자 지시와 지침이 모델 한도에 맞지 않으면 범위를 좁히거나 더 큰 문맥의 모델을 선택한다. 프로젝트 지침에서 권한을 바꿀 수 없다.
- `load_skill`은 등록된 문서를 읽는다. `run_hook`은 지정한 프로그램과 인자만 실행한다. `after_tools`는 편집 모드에서 해당 도구가 성공할 때 후속 훅 실행 승인을 따로 요청한다. 직접 실행하는 `/tool`은 다른 도구를 자동으로 제안하지 않는다. `mcp_list`와 `mcp_call`은 등록된 표준 입출력 서버에 연결한다. 개인 메모는 프로젝트 단위로 분리한다. 메일과 일정 도구는 초안만 작성한다.
- `transcribe`와 `analyze`는 미디어 지원 서버가 필요하다. 작업 폴더 안의 상대 경로를 지정한다. `delegate`는 독립된 조회 작업을 최대 3개로 나누고 결과와 근거를 돌려준다.
- `schedule add --at '2027-01-05T09:00:00+09:00' --every-secs 86400 --max-runs 5 '프로젝트 변경 사항을 정리해 줘'`로 예약한다. 고정 간격 대신 지역 시간 기준 반복을 선택할 때는 `--every-secs` 자리에 `--calendar daily`, `weekly`, `monthly` 중 하나를 쓴다. `schedule worker`가 실행 중일 때만 동작한다. `schedule preview`, `pause`, `resume`, `edit`, `status`, `logs`와 `cancel`로 관리한다. [예약 이전과 선택적 로그인 실행](docs/follow-up-status.md)을 먼저 확인한다.

## 병렬 작업과 PC 연동

- `/tool delegate {"tasks":["설정 읽기 위치 조사","관련 테스트 조사"]}`는 독립적인 읽기 작업을 실행하고 근거를 합친다. 같은 로컬 서버의 추론 요청은 직렬로 처리한다.
- Git 저장소에서 `worktree_create`를 승인하면 현재 커밋으로 별도 작업 폴더를 만든다. 원본의 커밋하지 않은 변경은 사용자가 선택해 가져올 수 있다. 검토 후 `worktree_apply`에 ID와 상대 경로 하나 또는 선택한 경로 목록을 전달한다. 한쪽이라도 검토 뒤 바뀌면 다시 검토한다.
- [검사한 대안 전체를 적용](docs/m14-results.md)할 때는 `worktree_check`와 `worktree_review`를 차례로 실행한다. 검토 결과의 `verified`가 참이면 `verified_paths` 전체를 `paths`로 전달하고 `verified: true`를 지정한다. 생략하면 일반 수동 선택이므로 검사한 구성 전체와 일치한다는 보장은 없다.
- Windows 조작은 기본으로 꺼져 있다. 사용자 설정의 `[desktop_actions]`에서 `allowed_hosts`에 HTTPS 호스트를 등록하고 웹 사용을 켜면 `desktop_open_url`로 승인한 페이지를 기본 브라우저에서 열 수 있다. 이후 브라우저에서 사용하는 로그인 상태와 리다이렉트에 주의한다. `allowed_apps`에 실행 파일 절대 경로, `allowed_windows`에 허용할 창 핸들을 함께 등록하면 `desktop_focus`와 `desktop_scroll`을 사용할 수 있다. 승인 화면에는 대상 정보와 예정 동작이 표시된다. 창의 픽셀을 캡처하거나 키를 입력하는 기능은 없다.
- [전용 브라우저의 시험 영역](docs/m13-results.md)은 별도로 준비한 로컬 WebDriver와 Firefox, 등록한 공개 HTTPS 호스트·요소 ID를 사용한다. `browser_scroll = true`로 허용한 경우에만 표시된 시험 영역을 승인마다 최대 40 CSS 픽셀 이동할 수 있다. `Ctrl + Alt + F9`로 추가 조작을 중지한다. 실제 Firefox 전체 경로는 아직 검증하지 않았다.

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
