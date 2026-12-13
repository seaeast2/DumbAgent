# 로컬 추론 호환성과 측정 기록

2026년 12월 12~13일 Windows x64에서 검증했다. DumbAgent의 기준 커밋은 `47c4272`이며, DumbRunner는 첫 측정 당시 Git 커밋이 없어 실행 파일의 SHA-256으로 구분했다. 이후 DumbRunner의 `8806f0d`에 포함된 서버·서비스·세션 코드와 HTTP 시험 파일 6개가 아래 세 번째 빌드에 사용한 사본과 바이트 단위로 일치함을 확인했다. 기존 러너와 설정은 유지했다. CPU 서버 확장 빌드는 DumbAgent의 `target/m8-runner`에 분리했다. 어느 러너도 앱 ZIP에 들어 있지 않다.

## 호환 조합

기존 CUDA 러너와 GTX 1070 8 GiB에서 0.8B 자동 배치도 시험했다. 2스레드, 문맥 8,192, 입력 17토큰, 출력 3토큰, 시드 42로 동일한 결과를 8번 얻었다. 첫 요청 3회의 중앙값은 8,844 ms였고 재요청 5회는 188 ms였다. 재요청 생성 속도 중앙값은 75.94토큰/초다. GPU에 24개 레이어를 배치했고 러너가 보고한 최대 할당량은 648,189,312바이트였다. 장치 전체의 여유 메모리는 기동 직전 7,081 MiB, 첫 응답 직후 6,374 MiB였다. 다른 프로세스의 사용량을 포함하므로 전용 할당량과 구별한다. 같은 시각에 빌드가 진행됐으며 이 결과를 긴 코드 편집의 처리량으로 환산하지 않는다.

기록은 `target/m8-auto-f36d6966f973416f82b104a8ec78fdea.jsonl`이다. [측정 스크립트](../scripts/evaluate/measure-runner.py)의 실행 파일을 기존 CUDA 러너로 지정하고 `--backend auto --threads 2 --context 8192 --tokens 3 --cold 3 --warm 5`와 `--nvidia-smi` 뒤에 장치 유틸리티의 절대 경로를 붙이면 반복할 수 있다. 접두어 캐시는 끈다. 메모리 부족은 모의 HTTP 503으로 시험했다. 해당 큐는 정지하며 사용자가 설정을 바꾸거나 등록된 CPU 프로필을 선택한다. 기존 서버를 종료하거나 자동 재시도하지 않는다.

| 러너 | 실제로 확인한 범위 | SHA-256 |
| --- | --- | --- |
| 기존 `build/media-cpu/DumbRunner.exe` | 0.8B 기동, 두 번째 클라이언트 연결과 해제, JSON 2회, 무음 전사와 비동기 분석, 소유 서버 종료 | `796d4d7da9922b9f007fb215bc28ed1e16cdf7afc81b23e05745fa98d78ba7c4` |
| 새 CPU 전용 서버 초기 측정 빌드 | 동일한 짧은 요청을 접두어 캐시를 끄고 켜서 각각 8회 측정 | `dfb9bda20eec0092c6b6cb448a8417b41bf8922f4de63a57b6d96f44701699b8` |
| 새 CPU 전용 서버 인자 규격 추가 빌드 | CTest 6건, HTTP와 CLI 생성 토큰 비교, 스트림 본문과 사용량 비교, A/A/B/A 캐시 경계, 시드 고정 및 20회 재요청 | `ca839dce4a00fcdaf24b75bfac7923e3695621d5e51e6ebf459bc22a74e2e61e` |

첫 행의 `configs/multimodal.json`은 `e5440c877c0af9e1260d8afa748f7263a08ce5315d6254a343962fee77993464`다. 세 번째 행의 전용 설정은 `6629110ca4f4f5dbc3b352653479c743fc58e62f12d4df323e893d4c2b8dcb54`다. 모델은 세 조합 모두 `Qwen3.5-0.8B-Q4_K_M.gguf`이며 해시는 `bd258782e35f7f458f8aced1adc053e6e92e89bc735ba3be89d38a06121dc517`다.

기존 러너 진단은 첫 요청 18,910ms, 재요청 10,217ms였다. 첫 로드는 8,631ms, 이후 로드는 0ms, 서버 첫 토큰은 각각 8,835ms와 9,207ms였다. 두 요청에서 입력 51개와 출력 6개를 사용했고 GPU에 배치된 레이어는 0개였다. 서버 대기 시간은 각각 227ms와 0.013ms였다. 클라이언트 대기는 0ms였다. 첫 화면 표시 시간은 이 시험에서 측정하지 않았다.

## 앱에서 선택하기

`dumbagent exec --chat-only --stream "질문"`은 해당 실행에서 스트림을 요청한다. 지원되지 않는 러너에서는 완료된 본문만 보인다. `--stream`과 `--json`은 함께 쓸 수 없다. 프로세스의 실시간 출력은 표준 오류에 별도 표시한다.

`doctor --fast`는 연결과 등록만 확인한다. `doctor`는 첫 요청과 재요청에서 각각 180초를 기다린다. `doctor --timeout-secs 1800`으로 일반 턴 한도까지 늘릴 수 있다. 진단은 취소할 수 있다. 재요청의 로드 시간은 다른 클라이언트와 상주 모델 상태에 따라 달라진다. `model_finished.queue_ms`는 클라이언트 대기이고 `model_finished.stats.queue_ms`는 서버 대기다. `stats.ttft_ms`는 서버에서 첫 토큰을 만들기까지 걸린 시간이다. 통계가 없는 경우 미측정으로 해석한다.

기존 설정의 `[runner]`를 유지한 채 필요한 하위 표만 추가한다. 아래 예시는 사용자가 준비한 별도 9B 설정을 편집에 연결한다. 경로는 사용자 PC에 맞게 바꾼다.

```toml
[runner.profiles.edit]
model = "qwen35-9b-cpu"
exe = 'D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe'
config = 'D:\Works\Rust\DumbAgent\docs\qwen35-9b-cpu.example.json'

[runner.features]
stream_text = false
structured_output = false
native_tools = false
prefix_cache = false
```

- 프로필 키는 `chat`, `search`, `edit`, `media`다. 모델 또는 기존 서버 주소를 직접 지정하면 해당 선택을 우선한다. 다른 모델 로드에는 추가 시간이 필요하며 상주 가중치가 바뀔 수 있다. 외부 서버는 앱이 종료하지 않는다.
- 네 가지 확장은 기본 해제다. 필요한 기능만 `true`로 두면 연결 시 `GET /dr/v1/capabilities`에서 버전, 모델 ID, 문맥 크기와 전송 형식을 확인한다. 조회 경로가 없거나 버전을 모르면 기존 JSON 요청을 쓴다. 인증 오류는 보고한다.
- 일반 대화의 텍스트 스트림은 `POST /dr/v1/chat/stream`을 쓴다. ID와 순번, 완전한 UTF-8 JSON 행, 마지막 종료 사유와 사용량을 확인한다. 중단된 응답을 도구로 실행하거나 자동으로 다시 전송하지 않는다.
- 구조화 출력은 일반 텍스트 모델의 한 행동과 허용 도구 이름을 제한한다. 인자 규격과 실행 권한은 앱에서 재확인한다. 네이티브 전송은 완성된 함수 호출 한 개만 받는다. 도구 호출의 전송 방식과 시험 범위는 아래에 정리했다.
- 접두어 캐시는 직접 기동한 명시적 CPU 서버에서만 켠다. 같은 모델 인스턴스와 세션 안에서 토큰 접두어가 정확히 일치할 때만 KV와 순환 상태를 복원한다. 메모리 한도는 128MiB이며 항목 한 개를 보관한다. 새 세션과 다른 접두어가 들어오거나 모델을 교체하면 이전 항목이 폐기된다. 서버 종료 시 전체가 사라진다. CPU 외 장치와 외부 서버의 캐시는 활성화하지 않는다. 상대적으로 여유가 적은 장치에서는 메모리 부족으로 큐가 멈출 수 있다. 문맥 한도와 CPU 설정을 조정한 뒤 다시 연결한다.

## 네이티브 도구 호출

사용자가 `native_tools`를 켜고 선택한 모델이 `native_tools = true`, `multi_message = true`, `tool_format = "agent_tool_v1"`, `structured_output = "agent_action_v1"`을 함께 광고해야 한다. 하나라도 빠지거나 `json_object`만 지원하면 일반 단발 요청을 유지한다. 서버가 완성된 네이티브 호출만 지원하면 단일 JSON 응답을 사용한다. 표의 새 CPU 서버도 이 방식이다.

네이티브 호출을 협상했다면 단발과 스트리밍 모두 본문에서 `ask`와 `final`만 허용한다. 도구 요청은 별도 `tool_calls` 필드로 받아야 한다. 일반 JSON 방식에서는 기존의 본문 도구 제안과 승인 절차를 유지한다.

모델의 기능 목록에 `tool_stream_format = "openai_sse_v1"`이 추가된 경우 Rust 어댑터는 `POST /v1/chat/completions`에 `stream = true`, `stream_options.include_usage = true`, `parallel_tool_calls = false`를 보낸다. 이 기능은 일반 대화용 `stream_text`와 독립적이다. 연결 진단의 `도구 SSE`에서 협상 결과를 확인할 수 있다.

- 하나의 HTTP 응답에서 모델, 응답 ID와 인덱스 0의 선택지·호출을 고정한다. 첫 호출 조각은 호출 ID와 `function` 유형을 포함해야 한다. 후속 조각은 같은 인덱스에 이름과 인자를 이어 붙인다. 서버에서 받은 호출 ID를 사용자 승인에 재사용하지 않는다.
- 수신 중에는 인자나 부분 답변을 화면에 내보내지 않는다. UTF-8 행과 이벤트는 각각 최대 64 KiB, 응답 전체는 8 MiB로 제한한다. 도구 호출은 `tool_calls` 종료 사유, 사용량, `[DONE]`, 정상 응답 종료와 인자 규격을 모두 확인한 후에만 공통 승인·실행 경로로 전달한다. 도구를 쓰지 않는 응답은 `stop`과 함께 완성된 `ask` 또는 `final` 행동을 받아야 한다.
- 도구와 본문 혼합, 다중 호출, 잘린 인자, 응답 ID 변경, 종료 후 추가 이벤트, 중단, 규격 위반은 호출 전체를 버린다. 실패한 SSE를 단일 JSON으로 다시 요청하지 않는다. 메모리 부족은 추론 큐를 멈춘다.

루프백 서버에서 한글 바이트 경계와 여러 줄 이벤트, 이름·인자 조립, 잘못된 모델·ID·인덱스, 중복 종료, 용량 초과, 취소 후 다음 요청과 메모리 부족을 확인했다. 실제 서버에서 네이티브 SSE를 검증하는 작업은 남아 있다. 단일 응답 방식은 다음과 같이 실모델로 비교했다.

### 12월 13일 R12 · 단일 응답의 도구 선택

[측정 예제](../crates/runner/examples/measure_tool_selection.rs)에서 세 번째 CPU 서버, 같은 설정과 0.8B 모델을 사용했다. 문맥 8,192, 스레드 2개, 요청당 출력 최대 96토큰, 접두어 캐시 끄기 조건이었다. 동일한 시스템 지시 아래 목록 조회·파일 읽기·문자열 검색을 한글과 영어로 한 번씩 요청했다. 세 방식의 호출 순서를 문항마다 바꿨고 총 18회 중 재시도는 없었다. 각 방식에서 요청한 기능과 협상한 기능이 일치하는지 먼저 확인했다.

| 전송 방식 | 한국어 | 영어 | 도구명과 인자 모두 일치 | 불일치 2건의 관측 결과 | 전체 6건 경과 시간 중앙값 |
| --- | --- | --- | --- | --- | --- |
| 일반 JSON | 2/3 | 2/3 | 4/6 | 유효한 행동과 인자를 얻지 못함 | 14,895 ms |
| 구조화 출력 | 2/3 | 2/3 | 4/6 | 유효한 행동과 인자를 얻지 못함 | 15,301.5 ms |
| 네이티브 단일 응답 | 2/3 | 2/3 | 4/6 | 서버가 `invalid_json_output`으로 거부 | 14,436 ms |

세 방식 모두 한글 목록 조회와 영어 `RATE_LIMIT` 검색에 실패했다. 성공 조건은 정상 종료, 허용된 도구 이름, 인자 규격과 기대값의 정확한 일치다. 측정기는 제안만 평가하므로 파일 읽기, 도구 실행, 사용자 승인, 편집 성공은 이 점수에 포함되지 않는다. 요청 수가 적고 같은 PC에서 빌드를 진행해 방식별 속도 차이를 일반화할 수 없다.

개발 PC의 출력은 `target/R12-run-native.log`다. 예제 실행 파일의 SHA-256은 `e6f353b93b6f10f2d0dd14289c297610b80681b2188fb4641b50654e193ae19c`이다. CPU 서버와 설정, 모델을 별도로 준비한 저장소 루트에서 재현한다.

```powershell
cargo test --locked --offline -p dumbagent-runner --example measure_tool_selection
if ($LASTEXITCODE) { throw '도구 선택 채점기 시험 실패' }
cargo run --locked --offline -p dumbagent-runner --example measure_tool_selection -- .\target\m8-runner\DumbRunner.exe .\target\m8-http-config.json
if ($LASTEXITCODE) { throw '도구 선택 측정 중단' }
```

## 캐시 경계 시험

실제 CPU 서버에서 A/A/B/A 세션으로 같은 입력을 보내 세션을 바꿀 때 재사용하지 않음을 확인했다. Rust 계약 시험은 같은 연결에서 정상 완료한 요청의 캐시 범위를 유지하고, 취소·출력 잘림·JSON 오류·호출자 대기 중단·세션 삭제·재연결 후 이전 범위를 다시 쓰지 않는지 확인한다. 잘못된 세션 식별자에는 캐시를 쓰지 않는다. 범위를 무효화한 뒤 서버에 남은 상태는 다음 요청으로 교체되거나 서버 종료 시 해제된다.

세 번째 CPU 빌드의 0.8B 모델에서 2스레드, 문맥 8,192로 별도 시험했다. 캐시 자체의 동작을 보기 위해 Rust 어댑터를 거치지 않고 같은 접두어 식별자를 직접 사용했다. 일반 텍스트의 짧은 출력 한도에 도달한 서버는 입력 상태를 보관할 수 있다. Rust는 출력이 잘리면 다음 호출부터 다른 식별자를 쓴다.

| 직접 시험 | 관찰 |
| --- | --- |
| 같은 질문을 연속 전송 | 입력 17개 중 16개 재사용, 생성 토큰 ID 일치 |
| 질문 앞부분 변경, 캐시 해제 후 재활성화, 세션 이동 후 복귀 | 모두 재사용 0개, 질문을 바꿔도 캐시를 켜고 끈 생성 토큰 ID가 일치 |
| 입력 141개에서 같은 앞부분과 새 끝부분 전송 | 처음 128개만 재사용 |
| 출력 한도를 초과하도록 문맥 예약 | HTTP 400, `context_length_exceeded` |
| 한 토큰에서 잘린 구조화 행동 2회 | 저장 0바이트, 재사용 0개 |
| 첫 텍스트 조각 직후 클라이언트 연결 중단 | 297ms 후 비상주 확인, 같은 질문에서 가중치 재로드 5,910ms, 재사용 0개 |
| 다른 등록 역할로 전환 후 복귀, 프로세스 재시작 | 이전 상태 재사용 0개 |
| 임시 설정에서 두 번째 역할의 기대 해시 불일치 | HTTP 503, `hash_mismatch`, 기존 상주 상태 해제, 정상 모델 재로드 후 재사용 0개 |

상태 크기는 입력 접두어 16개에서 20,398,144바이트, 128개에서 21,774,848바이트였다. 두 점으로 추정한 식은 `20,201,472 + 12,292 × 접두어 토큰 수`다. 이 모델에서 128개씩 저장할 때 128 MiB 한도를 처음 넘는 지점은 9,344개로 추정된다. 시험 문맥에서 가장 큰 8,064개 블록의 추정치는 119,324,160바이트다. 시험 중 보고된 모든 상태 크기가 한도 안에 있음을 확인했다. 실제로 한도를 넘겨 저장을 거부하는 분기와 시스템 메모리 부족은 재현하지 않았다.

역할 전환 시험은 같은 0.8B 파일을 임시 설정의 `text`와 `radio`에 서로 다른 이름으로 등록했다. 다른 가중치 파일이나 토크나이저를 번갈아 쓰는 상황은 추가 시험이 필요하다. 연결 중단은 첫 조각 직후 한 번만 측정했다. 경계 시험의 원본 JSONL 해시는 `9f1d9fc07a1d1654681475370c33b4f6701e14d2dce5b7b69484ab05c860aed8`이다.

## 짧은 요청 측정

두 번째 행의 빌드에서 CPU 2스레드, 문맥 8,192, 출력 한도 3, 시드 42, 온도 0을 사용했다. 요청은 “한국의 수도는?”이다. 서버가 준비된 뒤 요청을 보내고 본문을 모두 받기까지의 시간이다. 새 프로세스 3개에서 처음 한 번씩 실행한 뒤 세 번째 프로세스에서 5회 재요청했다. 아래 수치의 단위는 ms다.

| 캐시 | 새 프로세스 3회 | 중앙값 | 같은 프로세스 5회 | 중앙값 | 최고 프로세스 RAM |
| --- | --- | ---: | --- | ---: | ---: |
| 끔 | 12,453 / 12,109 / 10,953 | 12,109 | 4,281 / 4,766 / 4,250 / 4,250 / 4,234 | 4,250 | 701,333,504 B |
| 켬 | 14,766 / 17,329 / 17,594 | 17,329 | 1,140 / 1,610 / 2,343 / 2,188 / 1,312 | 1,610 | 721,723,392 B |

16회의 출력과 종료 사유가 일치했다. 캐시를 켠 후 재요청에서 입력 17개 중 16개를 재사용했다. 상태 보관에 20,398,144바이트가 들었다. GPU 레이어와 할당량은 0이었다. 동시 빌드로 시스템 부하가 달랐고 첫 요청은 더 오래 걸렸다. 이 단일 문항만으로 일반적인 처리량이나 자율 편집 품질을 판단할 수 없다. GPU 레이어별 성능, 긴 9B 추론, 실제 다단계 작업의 도구 선택, 취소 시점별 교차 세션 재사용은 추가 검증 대상이다.

측정용 설정의 해시는 `5a87ef22baa4ebd61970975bad5b3f82e394a46cacf45d6bb1eabc51317ee0a0`, 프롬프트 해시는 `5607544db3124cfeb3621ec166ca6b6d76e1f8f4c461187cf4df8b28163a211b`다. 결과 파일의 해시는 캐시를 끈 경우 `c48f429a0b40c664718ddee3d309fbc9ec9fde9047f5eda1d1be798ca1eb9bde`, 켠 경우 `5c25c1f4b058b3850c71388d2f57bc1e7eea9509019721e6f8cc1142bd3f836d`다.

## CPU 스레드 수 비교

세 번째 CPU 빌드에서 접두어 캐시를 끄고 2스레드를 먼저 측정했다. 5초간 쉬고 1스레드로 반복했다. 두 실행은 같은 모델·문맥·질문·시드·출력 한도를 사용하고 스레드 수만 바꿨다. 매번 CPU 서버 한 개만 사용하고 설정은 임시 폴더에 만들었다. 아래 각 표의 시간 단위는 ms다.

| CPU 스레드 | 새 프로세스 3회 | 중앙값 | 같은 프로세스 5회 | 중앙값 |
| ---: | --- | ---: | --- | ---: |
| 2 | 8,625 / 18,359 / 8,203 | 8,625 | 2,938 / 3,093 / 3,579 / 3,281 / 3,812 | 3,281 |
| 1 | 12,079 / 11,078 / 11,625 | 11,625 | 5,641 / 10,359 / 7,625 / 9,828 / 8,813 | 8,813 |

| CPU 스레드 | 첫 로드 중앙값 | 재요청 첫 토큰 중앙값 | 재요청 생성 속도 중앙값 | 프로세스 RAM 최댓값 |
| ---: | ---: | ---: | ---: | ---: |
| 2 | 5,306 | 2,761 | 3.91 토큰/초 | 701,304,832 B |
| 1 | 5,469 | 6,509 | 1.52 토큰/초 | 701,308,928 B |

16회 모두 출력과 종료 사유가 같았고 재사용 토큰은 0개였다. GPU 레이어와 할당량, 로드 시점의 GPU 사용·여유 지표는 CPU 모드에서 모두 0으로 기록된다. 이 값으로 실제 GPU의 여유 메모리를 알 수 없다. 출력이 3토큰으로 짧고 동시에 다른 빌드가 진행돼 측정 편차가 컸다. 이 조건에서는 2스레드 재요청이 더 빨랐다. 장시간 처리량과 다른 장치의 기본 스레드 수를 정하는 근거로 사용하지 않는다.

| SHA-256 대상 | 값 |
| --- | --- |
| 공통 요청 본문 | `072513dc25106f3df3bf06b79fe36d55bd137ee518511158a5f327c6559ea20f` |
| 공통 응답 선택지 | `036d5b551b9fed41325869299cff8520fde2b340e6984a75c7d2aa00fa3a277a` |
| 2스레드 임시 설정 | `5a87ef22baa4ebd61970975bad5b3f82e394a46cacf45d6bb1eabc51317ee0a0` |
| 1스레드 임시 설정 | `98cf22adbf4ad1d8d533e5e717e1702a29b74409f2223acc143de5872e4401fd` |
| 2스레드 JSONL | `9930fc491b277132ae91a754bc20cb88839cc7fd239362f20a96a8c3973d6a3d` |
| 1스레드 JSONL | `bffd3e80b981af4e057237506615a6d9cd0d8a87206e2ee2c75bbf3ce2774746` |

## 재현 절차

DumbAgent 소스 루트에서 PowerShell 7, Python 3.12, Rust MSVC를 사용한다. 서버 재빌드에는 별도 DumbRunner 소스와 MSVC 환경이 필요하다. 측정 스크립트는 지정한 모델의 해시를 확인하고 임시 CPU 설정과 새 서버를 쓴다. 기존 결과 파일은 덮어쓰지 않는다.

```powershell
$dr = 'D:\Works\Cpp\DumbRunner'
$build = Join-Path $PWD 'target/m8-runner'
& "$dr\scripts\build.ps1" -Server -Jobs 2 -BuildDir $build
cargo test --locked --offline -p dumbagent-runner
cargo test --locked --offline -p dumbagent-runner real_runner_start_attach_diagnose_and_shutdown -- --ignored --nocapture
$run = [guid]::NewGuid().ToString('N')
python -B scripts/evaluate/check-runner-cache.py --exe "$build\DumbRunner.exe" --config "$dr\configs\multimodal.json" --threads 2 --out "target/m8-$run-probe.jsonl"
if ($LASTEXITCODE) { throw '캐시 시험 실패' }
foreach ($mode in 'base','cache') {
    $flags = @('--exe', "$build\DumbRunner.exe", '--config', "$dr\configs\multimodal.json", '--out', "target/m8-$run-$mode.jsonl")
    if ($mode -eq 'cache') { $flags += '--cache' }
    python -B scripts/evaluate/measure-runner.py @flags
    if ($LASTEXITCODE) { throw '측정 실패' }
}
foreach ($threads in 2,1) {
    $out = "target/m8-$run-threads-$threads.jsonl"
    python -B scripts/evaluate/measure-runner.py --exe "$build\DumbRunner.exe" --config "$dr\configs\multimodal.json" --threads $threads --context 8192 --tokens 3 --cold 3 --warm 5 --out $out
    if ($LASTEXITCODE) { throw 'CPU 측정 실패' }
    if ($threads -eq 2) { Start-Sleep -Seconds 5 }
}
$original = Get-Content "$dr\configs\multimodal.json" -Raw -Encoding utf8 | ConvertFrom-Json
$original.text.path = (Resolve-Path (Join-Path "$dr\configs" $original.text.path)).Path
$original.text.backend = 'cpu'
@{ text = $original.text; threads = 2; analysis_timeout_seconds = 1800 } | ConvertTo-Json -Depth 6 | Set-Content "target/m8-$run.json" -Encoding utf8
python -B "$dr\tests\verify_http.py" --exe "$build\DumbRunner.exe" --config "target/m8-$run.json"
```

