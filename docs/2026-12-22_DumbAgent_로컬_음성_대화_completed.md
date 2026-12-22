# Ubuntu 로컬 음성 대화

2026-12-22에 Ubuntu 26.04, RTX 5060 8GB에서 검증했다. 한 번에 한쪽만 말하는 방식이다. 발화 중에는 마이크만 열고 답변 생성과 재생 중에는 마이크를 닫는다. 외부 음성 API, API 키, 별도 음성 서버가 필요 없다.

## 사용법

이 PC에서는 저장소 루트에서 다음 명령을 실행한다.

```bash
./scripts/voice-ubuntu.sh
```

- **음성 → 받아쓰기**를 선택하고 **듣는 중**이 보이면 말한다. 기존 입력 뒤에 전사문이 붙는다. 수정한 뒤 직접 전송한다. 웹 검색이나 PC 제어 등은 이 경로에서 내용을 확인한 뒤 일반 대화와 같은 승인 절차로 사용한다.
- **음성 → 연속 대화 시작**은 입력창과 첨부를 비운 뒤 선택한다. 말이 끝나면 자동 전송한다. 대화 모드에서 답변을 읽은 뒤 다음 발화를 기다린다. 원래 선택한 조회·편집 모드는 바뀌지 않는다.
- **말하기 완료**는 무음을 기다리지 않고 인식을 시작한다. **끼어들기**는 생성 또는 낭독을 끊고 다시 듣는다. **중지**, Esc, 창 포커스 이탈로 음성 작업을 끝낸다. 말소리로 재생을 자동 중단하는 기능은 없다.
- 기존 답변은 답변 옆 **읽기**를 누른다. 마이크나 Whisper 모델 없이도 사용할 수 있다. 긴 답변의 낭독 대기열이 가득 차면 일부만 읽고 안내한다.

연속 대화는 인식 오류로 작업이 실행되는 것을 막기 위해 도구와 웹을 끈다. 슬래시 명령은 거부한다. 음성은 메모리에서 처리하며 앱이 원본 녹음을 파일로 남기지 않는다. 전송한 문장과 답변은 일반 대화 기록에 저장한다. 받아쓰기만 한 문장은 자동으로 전송하거나 대화 기록에 추가하지 않는다.

## 구성과 설치

| 단계 | 구성 |
| --- | --- |
| 입력 | 기본 PipeWire 마이크, 16kHz 단일 채널 PCM, 20ms 프레임 |
| 종료 감지 | 음량 기준, 약 0.8초 무음, 시작 대기 12초, 버퍼 30초 도달 시 전송 취소 |
| 전사 | 로컬 DumbRunner의 Whisper Tiny Q8_0, 한국어 고정, CPU |
| 대화 | Qwen3.5 9B Q5_K_M, 문맥 4096, CUDA 자동 배치 |
| 출력 | CPU에서 eSpeak NG 한국어 합성 후 기본 PipeWire 출력으로 22.05kHz PCM 재생 |

기본 설정은 완성된 답변을 문장별로 읽는다. 러너에서 텍스트 스트리밍을 명시적으로 활성화하고 지원하는 경우 생성 중 완성된 문장부터 재생한다. 음성 모델 설정은 기존에 사용자가 저장한 러너 경로가 우선한다. 다른 설정을 사용 중이면 설정 및 진단에서 음성 빌드의 실행 파일과 `runner/configs/text.json`을 지정한다.

새 PC에서는 README의 Ubuntu 빌드 환경에 다음 의존성을 추가한다. PipeWire 사용자 세션과 기본 입출력 장치가 필요하다.

```bash
sudo apt install pipewire-bin libespeak-ng1 espeak-ng-data python3 ffmpeg \
    libavformat-dev libavcodec-dev libavutil-dev libswscale-dev libswresample-dev
./scripts/build-ubuntu.sh --release --voice
```

CUDA 없이 빌드할 때는 `--cpu`를 추가한다. 실행 스크립트는 `~/ai/models`와 저장소의 `.local/weights`에서 아래 파일을 찾아 비어 있는 `target/release/models` 경로에 링크한다. 파일을 자동 다운로드하지 않는다.

- `Qwen3.5-9B-Q5_K_M.gguf`
- `whisper-tiny-Q8_0.gguf`

`./scripts/package-ubuntu.sh --voice`로 만든 배포본에는 모델이 없다. 두 파일을 압축 해제 폴더의 `models/`에 놓은 뒤 아래 명령을 실행한다. 온라인 준비가 가능한 경우에만 `--verify-only`를 생략하면 누락된 Whisper를 지정 리비전에서 내려받는다. Qwen은 직접 준비해야 한다.

```bash
python3 setup-media-models.py . --verify-only
./dumbagent-desktop
```

## 검증 결과

Xvfb와 별도의 PipeWire·WirePlumber 세션에서 하드웨어 장치 검색을 끄고 마이크와 스피커를 가상으로 연결했다. 실제 데스크톱 버튼을 눌러 진행했다. 재생 검증용으로 가상 스피커 출력을 따로 수집했다. 물리 마이크의 감도와 실제 방의 소음, 스피커 반향은 확인하지 않았다.

| 시험 | 관찰 |
| --- | --- |
| [메뉴](voice-2026-12-22/menu.png)와 [녹음](voice-2026-12-22/sample.png) | 직접 시작한 뒤 듣기와 녹음 상태가 바뀌었다. |
| [첫 답변](voice-2026-12-22/reply1.png) | 합성 발화 ‘감사합니다.’를 인식하고 ‘네, 언제든지 도와드리겠습니다.’라고 답했다. [실제 출력 WAV](voice-2026-12-22/answer.wav) |
| [두 번째 답변](voice-2026-12-22/before_interrupt.png) | 자동으로 다시 들었다. 합성 발화 ‘안녕하세요. 반갑습니다.’를 ‘한 영하세요. 한 박스.’로 오인식했다. 모델이 다시 말해 달라고 요청했다. |
| [끼어들기](voice-2026-12-22/after_interrupt.png)와 [Esc](voice-2026-12-22/after_escape.png) | 재생을 도중에 끊고 다시 듣다가 종료했다. 답변 수동 재생과 중지 버튼도 확인했다. |
| [받아쓰기](voice-2026-12-22/final_dictate.png) | 기존 한국어 FLEURS 녹음에서 ‘자그로스산맥’을 ‘자그로스 3맥’으로 잘못 들었다. 입력창에만 남고 세 번째 턴은 생성되지 않았다. |

[측정값과 대화 이벤트](voice-2026-12-22/results.json)에서 두 턴 모두 GPU 32개 레이어, CPU 0개 레이어로 처리했다. 모델 호출에 각각 4.644초, 3.107초가 걸렸다. 전사와 낭독 시간은 제외했다. 다른 추론 프로세스 없이 200ms 간격으로 측정한 GPU 전체 사용량은 최대 6,649MiB였다. 더 긴 문맥이나 동시에 실행 중인 다른 모델에 따라 달라질 수 있다.

Whisper Tiny의 인식 오류가 있고 eSpeak NG는 기계음에 가깝다. 이름이나 수치가 중요하면 받아쓰기를 먼저 확인한다. 이 구현 범위는 Ubuntu 데스크톱이다.

## 회귀 검증

- Rust 워크스페이스 테스트 369건 통과, 18건 제외. 별도로 오디오 테스트 6건 모두 통과했다. 이 중 1건은 시스템 eSpeak NG로 실제 PCM을 합성하는 선택 시험이다.
- DumbRunner 빌드 테스트 16건 통과. 추출한 CUDA 음성 패키지에서 두 모델의 해시, 한국어 합성·전사, 수도 질문에 대한 서울 응답과 GPU 배치, Wayland 및 X11 데스크톱 기본·리치 콘텐츠 시험을 확인했다.

```bash
cargo test --locked --workspace -- --test-threads=1
cargo test -p dumbagent-desktop voice:: -- --include-ignored
archive=$(./scripts/package-ubuntu.sh --voice | tail -n 1)
./scripts/test-package-ubuntu.sh "$archive" "$PWD/target/release/models"
```
