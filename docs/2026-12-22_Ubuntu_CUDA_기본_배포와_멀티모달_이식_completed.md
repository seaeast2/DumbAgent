# Ubuntu CUDA 기본 배포와 멀티모달 이식

2026-12-22 KST · **completed** · Ubuntu 구현 및 검증

Ubuntu 통합 패키지에서 사용 가능한 GPU에 맞춰 텍스트 모델을 자동 배치한다. 그다음 DumbRunner의 음성 인식과 이미지·영상 분석을 Linux로 이식하고 DumbAgent에서 실제 파일로 검증한다.

## Ubuntu 완료 결과

[DumbAgent 762ea0e](https://github.com/seaeast2/DumbAgent/commit/762ea0e82a62b02e081357c8e557b1d7575d113d)에 [DumbRunner ba92ca6](https://github.com/seaeast2/DumbRunner/commit/ba92ca62b2403690e02f2101152c4998c5915acd)을 고정했다. 기본 패키지는 CUDA 자동 배치 텍스트다. CPU 전용은 `--cpu`, 멀티모달 입력은 `--media`로 선택한다. [설치 방법](../README.md)과 [배포 파일별 SHA-256](ubuntu-validation-2026-12-22/SHA256SUMS)을 참고한다. 로컬 `target/package/release/`에서 세 파일의 해시를 확인했다.

- Ubuntu 26.04.1 x86_64, Rust 1.100.1, GCC 15.2, RTX 5060 8151 MiB, 드라이버 595.112.07, CUDA Toolkit 13.5.79, 아키텍처 120, FFmpeg 8.0.1에서 시험했다. ICU 개발 파일과 FFmpeg 의존성은 프로젝트 안에 풀어 사용했다.
- 새 재귀 복제본에서 Rust 342개 통과, 실패 0개, 무시 14개. CTest는 CPU 텍스트 7/7, CUDA 텍스트 8/8, CUDA 미디어 16/16 통과. 세 배포본 모두 압축 해제 후 CLI 추론과 Wayland·X11 창 표시 검사를 통과했다. 대화와 첨부 조작은 Xvfb의 X11 창에서 확인했다.

### 텍스트 배치와 응답

“대한민국의 수도는 어디인가요? 도시 이름만 답하세요.”에 모두 ‘서울’이라고 답했다. Qwen2.5 Coder 7B, 문맥 8192, 6스레드, 입력 92토큰, 출력 3토큰으로 한 번씩 측정했다. Q8에서는 설정의 모델 ID·경로·해시만 교체했다.

| 모델과 패키지 | GPU / CPU 레이어 | 로드 시 가용 VRAM (바이트) | nvidia-smi 최대 MiB | 서버 TTFT (초) | 로드 포함 요청 (초) |
|---|---:|---:|---:|---:|---:|
| Q4_K_M CPU | 0 / 28 | 미측정 | 0 | 16.269 | 18.273 |
| Q4_K_M CUDA | 28 / 0 | 7,943,290,880 | 5028 | 1.884 | 4.013 |
| Q8_0 CUDA | 25 / 3 | 7,943,290,880 | 6976 | 5.708 | 15.813 |

[모델 해시와 측정값](ubuntu-validation-2026-12-22/compare.jsonl)의 TTFT는 모델 로드를 별도로 계산하는 서버 지표다. Q8 파일은 8,098,525,184바이트로 약 7.54 GiB다. 캐시 등을 포함해 GPU 예산을 넘긴 사례이며 파일 자체가 8 GiB를 넘는 모델은 미검증이다. `dumbagent doctor`는 요청 auto, 첫 요청과 재요청 모두 GPU 28개를 표시했다.

[CPU 화면](ubuntu-validation-2026-12-22/desktop-cpu.png)에서는 24.973초, [CUDA 화면](ubuntu-validation-2026-12-22/desktop-cuda.png)에서는 4.548초가 걸렸다. 두 [세션 기록](ubuntu-validation-2026-12-22/desktop.json)에 ‘서울’과 성공 상태가 남았다. [장치 숨김](ubuntu-validation-2026-12-22/hidden.json)과 [드라이버 로드 실패](ubuntu-validation-2026-12-22/unavailable.json)를 환경 변수와 대체 라이브러리로 각각 모의했을 때 CPU 28개로 ‘서울’을 반환했다. 실제 GPU 미장착 PC는 시험하지 않았다.

### 음성·이미지·영상

[모델 설정](../third_party/DumbRunner/configs/multimodal.json)의 리비전과 SHA-256으로 Qwen3.5 0.8B Q4_K_M, F16 프로젝터, Whisper tiny Q8_0을 확인했다. 가중치는 동봉하지 않는다. 미디어 패키지를 풀고 `python3 setup-media-models.py .`로 준비한다.

| [시험 입력](ubuntu-validation-2026-12-22/inputs.sha256)과 기대값 | 서버 결과 | 데스크톱 |
|---|---|---|
| 한국어 WAV 7초, 16 kHz 모노 PCM 16비트 | [CPU 전사 완료, 일부 오인식](ubuntu-validation-2026-12-22/speech.json) | [음성 전사](ubuntu-validation-2026-12-22/desktop-audio.png) |
| [흰 배경의 빨간 정사각형](ubuntu-validation-2026-12-22/square.png) | [빨간색 정사각형입니다](ubuntu-validation-2026-12-22/square.json). 색상은 RGB 측정도 사용했다. | [이미지 분석](ubuntu-validation-2026-12-22/desktop-square.png) |
| [무음 H.264 영상](ubuntu-validation-2026-12-22/change.mp4), 0~2초 빨강, 2~4초 파랑 | [6개 프레임에서 처음 빨강, 마지막 파랑](ubuntu-validation-2026-12-22/change.json). 무음 경고가 표시됐다. | [영상 분석](ubuntu-validation-2026-12-22/desktop-video.png) |

[Google FLEURS 한국어 시험 음성](https://huggingface.co/datasets/google/fleurs/resolve/main/data/ko_kr/audio/test.tar.gz) 중 `10107571163062229727.wav`를 사용했다.

- [정답](https://huggingface.co/datasets/google/fleurs/resolve/main/data/ko_kr/test.tsv) “염소 사육은 대략 일만 년 전에 이란의 자그로스산맥에서 시작한 것으로 보입니다.”
- 실제 전사 “염소사유 군 대략 1만년 전에 이란의 자그로스 3맥에서 시작한 것으로 보입니다.”

음성은 `POST /v1/audio/transcriptions`, 이미지·영상은 `POST /dr/v1/analyses` 후 작업 ID로 완료까지 조회했다. 데스크톱에서 파일 첨부 후 음성 전사 또는 미디어 분석을 실행했다. 세 건 모두 화면에 결과가 보였고 저장된 답변은 비공개 표시로 대체됐다. 이 표본만으로 일반적인 인식 정확도를 판단할 수 없다.

### 실패와 검증 한계

- [손상 WAV](ubuntu-validation-2026-12-22/broken.json)는 unsupported_media, [영상 취소](ubuntu-validation-2026-12-22/cancel.json)는 cancelled를 반환했다. [후속 대화](ubuntu-validation-2026-12-22/recovery.json)는 성공했다. [모델 누락 및 VRAM 예산 1 MiB 제한](ubuntu-validation-2026-12-22/edge.txt)은 각각 HTTP 503으로 구분됐고 같은 서버의 CPU 모델은 HTTP 200으로 ‘서울’을 반환했다. 오류는 API에서 확인했다. 실제 메모리 고갈은 유발하지 않았다.
- 개발 중 영상 시험의 코덱 및 길이 불일치는 H.264 인코더와 B 프레임 비활성화로 해결했다. Q8 추론과 겹친 CUDA 미디어 검사에서 텐서 캐시 예산 오류가 한 번 발생했다. 추론 종료 후 같은 빌드에서 16개 모두 통과했다. 동시 실행과의 인과관계는 확정하지 않았다.
- GUI 자동화가 앱을 강제 종료한 뒤 남은 시험 서버가 VRAM을 점유했다. [당시 비교](ubuntu-validation-2026-12-22/busy.jsonl)에서는 CUDA 패키지도 CPU 28개였고 기존 프로세스가 GPU 관측값에 섞였다. 시험 서버를 종료한 뒤 위 표를 다시 측정했다.
- Windows 호스트가 없어 네이티브 빌드 및 ZIP 실행은 미검증이다. PowerShell 7.6으로 Windows 패키징·검사 스크립트와 러너 빌드 스크립트의 구문만 확인했다. CPU 미디어 조합도 이번 배포 시험에서 제외했다.

## 착수 시점

기준 커밋은 DumbAgent `fc8f14f`, DumbRunner `1df66ba`다. [기존 통합 패키지 검증 기록](ubuntu-runner-validation.md) 이후 별도 CUDA 빌드로 아래 결과를 확인했다. 당시 [Ubuntu 빌드 스크립트](../scripts/build-ubuntu.sh)는 `DR_CUDA=OFF`, [기본 모델 설정](qwen25-coder-7b.json)은 `backend=cpu`였다.

| 확인 항목 | 2026-12-22 결과 |
|---|---|
| CUDA 빌드 | RTX 5060 8GB, CUDA 13.5, CMake 아키텍처 120에서 CTest 8개 통과 |
| Qwen2.5 Coder 7B Q4_K_M | `auto`, 문맥 8192에서 GPU 28개, CPU 0개 레이어 |
| 같은 모델 Q8_0 | 같은 조건에서 GPU 25개, CPU 3개 레이어로 자동 분할 |
| 실제 데스크톱 대화 | 격리된 X11 가상 화면에서 Q4 모델로 CPU 21.840초, CUDA 4.099초. 두 세션 모두 ‘서울’ 표시 및 저장 |
| 멀티모달 | Linux에서 `DR_MEDIA=ON` 구성 실패. CPU 배포 서버에 WAV와 PNG를 전송했을 때 두 경로 모두 HTTP 404 |

응답 시간은 입력 92토큰, 출력 3토큰인 질문 한 건의 관측값이다. 레이어 수는 가용 VRAM과 문맥 길이에 따라 달라진다. Q8 파일은 약 8.10GB로, 가중치와 캐시 등을 합쳐 GPU 예산을 초과한 경우를 확인했다. 파일 자체가 8GiB를 넘는 모델은 별도 시험이 필요하다.

로컬 증거는 `target/verify-three/`의 `ctest.log`, `*.gguf.json`, `{cpu,gpu}/events.json`, `{cpu,gpu}/result.png`, `media.log`, `media-runtime.log`에 있다. 이 경로는 Git 추적 대상에서 제외된다.

## 1단계 · CUDA 자동 배치를 기본 배포에 적용

- [x] [빌드](../scripts/build-ubuntu.sh)와 [패키징](../scripts/package-ubuntu.sh)에서 CUDA 및 CPU 전용 빌드를 구분한다. 빌드 디렉터리를 분리하고 선택한 빌드 종류, CUDA 버전과 지원 GPU 아키텍처를 배포 기록에 남긴다.
- [x] CUDA 패키지의 기본 모델 설정을 `backend=auto`로 지정한다. 기존 사용자 설정, 명시적 CPU 선택, 외부 서버 연결을 보존한다. CPU 전용 패키지는 CUDA 도구 없이 빌드할 수 있게 유지한다.
- [x] 가용 VRAM, 예약 공간, 가중치, KV 캐시와 작업 메모리를 고려하는 기존 DumbRunner 배치 로직을 사용한다. 진단에서 요청한 백엔드와 실제 GPU·CPU 레이어 수를 구분한다.
- [x] GPU가 없는 환경과 드라이버를 사용할 수 없는 환경에서 자동 CPU 전환 여부를 각각 확인한다. 실행 파일 자체가 시작되지 않는 경우에는 CPU 패키지 사용 방법을 안내한다.
- [x] [배포본 검사](../scripts/test-package-ubuntu.sh)에 CUDA 검증을 추가한다. 압축을 푼 패키지에서 러너 경로를 별도로 지정하지 않고 CLI와 데스크톱 대화를 실행한다.

**완료 기준** — GPU 전체 배치, GPU·CPU 혼합 배치, CPU 실행에서 각각 실제 응답과 레이어 배치를 확인한다. 같은 질문과 문맥 길이로 모델 해시, 가용 VRAM, 레이어 수, 첫 토큰 시간과 전체 시간을 기록한다. GPU 실행은 서버 지표와 GPU 프로세스 사용량을 대조한다. 데스크톱에서는 답변 표시와 세션 저장까지 확인한다.

## 2단계 · Linux 멀티모달 입력 지원

- [x] [DumbRunner Linux 이식 계획](../third_party/DumbRunner/docs/linux-porting-plan.md)과 [CMake 설정](../third_party/DumbRunner/CMakeLists.txt)을 기준으로 FFmpeg, 파일 접근, 인코더의 Windows 의존성을 점검한다. 기존 텍스트 전용 빌드를 유지한다.
- [x] Ubuntu에서 FFmpeg 디코딩과 Whisper 음성 인식을 연결한다. 실제 한국어 WAV를 `POST /v1/audio/transcriptions`로 보내고 사전에 기록한 문장과 전사 결과를 대조한다.
- [x] 호환되는 비전 모델과 언어 모델의 리비전 및 해시를 확인한다. `POST /dr/v1/analyses`에 이미지와 영상을 각각 전송하고 작업 완료 후 결과를 조회한다. 이미지 속 사물과 영상의 장면 순서가 실제 입력과 일치하는지 확인한다.
- [x] DumbAgent의 파일 첨부부터 결과 표시까지 검증한다. 모델 누락, 손상된 입력, 작업 취소, 메모리 부족 시 오류 안내와 후속 텍스트 대화 복구를 점검한다.
- [x] 필요한 런타임 라이브러리와 모델 준비 방법을 문서화한다. GGUF 및 기타 가중치는 패키지에 포함하지 않는다.

**완료 기준** — 음성·이미지·영상 각각에서 실제 입력, 기대 결과, 서버 응답, 데스크톱 표시 결과를 남긴다. HTTP 경로 등록과 모델 목록 확인만으로는 완료 처리하지 않는다. 음성 합성 및 이미지·영상 생성은 이번 입력 분석 범위에서 제외한다.

## 통합 및 종료

- [x] DumbRunner 변경을 먼저 검증하고 커밋한 뒤 DumbAgent의 서브모듈 포인터를 갱신한다.
- [x] 새 재귀 복제본에서 CTest, Rust 워크스페이스 테스트, Ubuntu 배포본 검사와 Wayland·X11 화면 검사를 실행한다. Windows 빌드 및 ZIP 회귀 검사 결과도 별도로 기록한다.
- [x] 두 저장소 커밋, 패키지 SHA-256, 시험 환경, 실패 및 미검증 항목을 기록한다. 두 단계의 완료 기준을 충족하면 파일명 끝을 `_completed.md`로 변경한다.
