# M12-07 SearXNG 연동 검증

2026-12-13 KST · [인수 계획](dumbagent-deferred-acceptance-plan.md#m12-07)

**M12-07의 WSL 로컬 경로가 인수 기준을 통과했다.** CLI와 보이는 GPUI에서 각각 한 번의 자연어 요청으로 원문 대조와 한국어 답변까지 마쳤다. 거부 시 GET 0회, 허용 시 요청마다 GET 1회였다. 정해진 공개 질의에서 관련 원문은 한국어 4/5, 영어 4/5였고 고정 자료는 30/30이었다. [앱별 요청 기록](#수정한-시험-빌드의-요청별-기록) · [고정 자료 대조](#고정-자료-10세트-최종-대조) · [다시 시작하기](#현재-배치의-재실행)

## 적용한 구성

- Ubuntu WSL 2의 Docker에서 SearXNG를 실행하고 Windows DumbAgent가 `http://127.0.0.1:18080/search`로 요청한다. 배포 템플릿은 포트를 루프백에 한정하며 이미지 다이제스트와 생성한 키는 WSL에 보관한다. [설치 및 사용 안내](m12-web.md)
- 앱의 승인 절차는 검색과 진단에도 적용된다. 공개 원문 조회는 기존 HTTPS 검사와 별도의 승인을 거친다. [웹 전송 구현](../crates/runtime/src/web.rs)
- 기본 빌드는 웹 요청 횟수 로그를 출력하지 않는다. 시험 빌드는 `dumbagent-runtime/web-audit` 기능으로 전송 직전에 요청 종류만 표준 오류에 남긴다. [검증과 판정 기준](dumbagent-deferred-acceptance-plan.md#searxng-acceptance)

## 관측 결과

| 항목 | 현재 근거 |
| --- | --- |
| 설정과 스크립트 | Windows에서 YAML, PowerShell 및 Bash 구문 검사와 변경된 Rust 파일의 포맷 검사를 통과했다. |
| WSL과 Docker | Ubuntu WSL 2, Docker Engine 29.10.1, Compose 5.8.1을 사용했다. systemd 소켓이 없고 기본 Docker Unix 소켓은 연결이 거부되어 Docker를 `/run/dumbagent-docker.sock`에서 직접 시작했다. WSL에 없던 root 임시 디렉터리 `/run/user/0`을 모드 0700으로 생성했다. |
| 서버와 바인딩 | `dumbagent-searxng-searxng-1`이 `127.0.0.1:18080→8080`으로 실행 중이며 Windows에서 홈 HTTP 200을 확인했다. 이미지 다이제스트는 `sha256:2c7656ab9a5f6d50783c9345174d126c070de859ac784045b603b90db7effcd0`이다. |
| 서버 직접 호출 | Windows에서 공개 질의 두 건이 HTTP 200과 JSON으로 응답했다. `Rust reference`는 20건, `Rust 소유권 공식 문서`는 28건을 반환했다. 두 질의 모두 상위 5건 안에 Rust 공식 문서가 있었다. 첫 질의에서 DuckDuckGo 한 엔진의 시간 초과가 기록됐다. |
| 서버 예비 검색 | Rust 소유권, WSL, Python 리스트, Git 커밋, Docker Compose의 한국어·영어 질의를 직접 보냈다. 각 언어 5/5에서 상위 HTTPS 후보 5건 안에 관련 공식 사이트가 나왔다. 이 예비 시험은 후보의 URL과 제목을 확인했다. 검색 응답은 5.3–11.8초였으며 세부 결과는 `target/searxng-quality.json`에 있다. |
| 계획에 명시된 검색 품질 | 초기 CLI 회차에서 상위 후보의 공식 원문으로 한국어 2/5, 영어 4/5를 확인했다. 검색은 질의별 GET 1회, 원문 조회는 각각 승인 후 GET 1회였다. K01은 후보 0건, K03·K05·E03은 관련 공식 문서가 상위 5건에 없었다. 이후 같은 질의 열 건을 SearXNG에 `language=en-US`로 보내고 CLI로 원문을 열었을 때 두 언어 모두 4/5였다. 두 회차의 순위, 조회 시각, 본문 SHA-256과 확인 구절은 각각 `target/searxng-live-GGO6RH/quality.json`, `target/searxng-live-tRcSEt/quality.json`에 있다. |
| 적용한 서버의 검색 품질 | 기본 검색 언어를 `en-US`로 설정하고 SearXNG 컨테이너만 재시작했다. Windows 연결과 루프백 바인딩을 확인했다. CLI 기본 요청으로 계획 질의 열 건을 다시 보내 공식 원문을 대조했고 한국어 4/5, 영어 4/5로 통과했다. K03·E03은 관련 공식 문서가 상위 5건에 없었다. 검색 GET 10회와 별도 승인한 원문 GET 8회를 기록했다. `target/searxng-live-L9BrWS/quality.json`에 질의별 근거가 있다. |
| 재시작 | 초기화 스크립트 재실행 후 설정 파일과 다이제스트 파일의 해시가 일치했다. 해당 컨테이너를 재시작한 뒤에도 두 파일이 유지됐고 Windows 홈 HTTP 200이 다시 확인됐다. |
| WSL 데몬 복구 | WSL이 다시 시작된 뒤 systemd에 연결할 수 없어 별도 Unix 소켓으로 Docker를 시작했다. Docker가 자동 복구한 컨테이너는 내부에서 HTTP 200이었지만 공개 포트에서 응답이 끊겼다. SearXNG 컨테이너만 재시작하자 Ubuntu와 Windows 모두 HTTP 200이 돌아왔다. 초기화 스크립트는 내부 HTTP가 응답하고 공개 포트가 실패할 때만 해당 컨테이너를 재시작하도록 보강했다. WSL의 모의 시험에서 정상 포트와 초기화 중인 워커는 재시작 0회, 공개 포트 장애는 1회를 확인했다. 응답 중인 실제 컨테이너에 복구 분기를 적용해 시작 시각과 Windows HTTP 200이 유지되는 것도 확인했다. |
| 실행 환경 복구 후 응답 | 실행 환경 중단 뒤 Docker 데몬과 컨테이너를 복구했다. SearXNG 워커의 초기화 중 WSL의 디스크 I/O `full avg10`이 96.62%였고 Windows의 60초 응답 시험은 만료됐다. 워커를 계속 기다린 뒤 Windows와 WSL에서 HTTP 200을 확인했다. 이어진 CLI 시험은 진단 거부 GET 0회, 진단 허용 GET 1회, 검색 허용 GET 1회와 Rust 공식 문서 후보 두 건을 기록했다. Windows 홈 검사는 2초 간격으로 최대 3분 동안 응답을 기다리도록 바꿨다. |
| A1 모의 시험 | `cargo test --locked --offline -p dumbagent-runtime --lib web`에서 18건 통과, 실모델 전용 1건 제외. 로컬 검색·진단이 승인마다 DNS 0회, GET 1회였고 승인 거부와 로컬 원문은 전송 0회였다. 모의 모델이 로컬 검색을 통해 원문 세 건의 승인과 대조를 완료했다. 압축 입력의 후보 URL 보존 시험도 통과했다. |
| 첫 실모델 고정 자료 시험 | Qwen3.5 0.8B의 CPU 구성에서 처음 두 회차는 검색 승인 요청과 GET이 모두 0건이었다. 27/30에 도달할 수 없어 이 시험을 중단했다. 확인한 두 회차의 점수는 0/6이다. |
| A3 CLI 승인과 검색 | 전송 계측 빌드 `AFE1C5D43F04F56AC6D8C6777B77D88B8D094988D881D4853ED0E4EB1294E3A0`에서 진단 거부 0회, 진단 허용 1회, 검색 허용 1회를 확인했다. 첫 회차의 후보는 0건이었고 서버 로그에 DuckDuckGo와 Google CSE의 시간 초과가 있었다. 이후 별도 승인한 한국어 검색은 GET 1회, 후보 5건으로 성공했다. 후보에는 Rust 공식 문서가 포함됐다. |
| 승인한 원문 직접 조회 | 전송 계측 빌드 `E1535B47DE6263CE9D034C7E40A6C9D1C779BC5B026E338B3F1C7E76A712726A`에서 Rust 공식 원문에 GET 1회가 기록됐다. 조회 시각은 2026-12-13 14:40:49 KST이며, 응답 SHA-256은 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`다. 추출한 본문에 각 값에 소유자가 있다는 규칙이 포함됐다. [대조한 원문](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) |
| CLI 실모델 | Qwen3.5 0.8B CUDA는 첫 회차에 검색을 제안하지 않았다. 첫 도구를 `web_search`로 한정한 빌드 `3F1411A598055DAF77D835771BFD91D7361795D3BF05168C86D5A08FC07F61F6`에서도 검색 승인과 전송은 모두 0건이었다. 첫 추론은 6.7초였으며 원문 조회가 누락돼 한 차례 보완을 요청하자 응답이 잘렸다. |
| 모델 호출 형식 진단 | 같은 CUDA 러너에 `web_search` JSON 예시 하나와 짧은 공개 Rust 질문을 주자 영문과 한국어 지시 모두 유효한 도구 호출을 반환했다. 두 호출은 검색을 전송하지 않은 러너 시험이다. 이 예시를 반영한 CLI `14E14115502A4D86ADA90C433884F8DAAB7C4C7AF214514330A5ECB29B931DAE`에서 계획의 질문으로 재시험했을 때는 모델 응답이 잘려 전송이 0건이었다. |
| CLI 자연어 검색 승인·거부 | 검색 도구의 고정 필드를 명시한 빌드 `91202974444D8E8A85C005C01C2CA90CB3CB540217735F24A078BAAEA0F2F9F5`에서 모델이 두 차례 `web_search`를 제안했다. 승인 회차는 GET 1회와 후보 5건, 거부 회차는 GET 0회와 `denied` 상태였다. 승인 회차의 모델 질의는 한국어로 답하라는 조건을 검색어에 포함했고 후보에 지정한 Rust 공식 문서가 없었다. 원문 승인과 인용은 0건이다. 추론 합계는 승인 18.9초, 거부 1.6초였다. |
| 9B 모델 준비 시험 | 격리한 CPU 러너에서 Qwen3.5 9B가 기능 목록을 반환했으나 첫 추론은 300초 안에 응답하지 않았다. 앞선 별도 CUDA 준비 시험도 첫 추론을 완료하지 못했다. 이 모델은 인수 점수에 포함하지 않았다. |
| 2B 모델 준비 시험 | 시험 폴더에 Qwen3.5 2B Q4_K_M GGUF를 받아 공개 SHA-256 `aaf42c8b7c3cab2bf3d69c355048d4a0ee9973d48f16c731c0520ee914699223`와 대조했다. 별도 CUDA 러너에서 계획의 질문으로 실행한 첫 추론은 11.1초에 `web_search`를 반환했다. 이 러너 시험은 검색을 전송하지 않았다. [시험 모델 파일](https://huggingface.co/unsloth/Qwen3.5-2B-GGUF/blob/main/Qwen3.5-2B-Q4_K_M.gguf) |
| 2B CLI 중단 회차 | 시험 빌드 `6B915225E2F185AC3475E1B9A15EBB39DB61860D7AEEDC16C6668A66C366C744`의 자연어 회차에서 검색을 승인했고 Rust 공식 원문 후보 두 건이 상위 두 자리에 나왔다. 이어진 모델 호출 중 실행 환경이 중단돼 턴 종료와 원문 조회는 확인되지 않았다. `target/searxng-model-ZVLX7J/events.jsonl`에 중단 전 이벤트가 남았다. |
| 2B CLI 복구 회차 | 같은 빌드에서 자연어 요청으로 검색 GET 1회와 별도 승인한 원문 GET 1회가 같은 턴에 성공했다. 조회는 2026-12-13 15:52:31 KST였고 원본 SHA-256은 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`다. 소유권 규칙은 추출 본문의 약 5,100번째 문자 위치에서 확인했다. 직후 모델 응답이 잘려 `sources`, `research_report`와 인용 답변에는 도달하지 못했다. 이력은 `target/searxng-model-mCWEiX/events.jsonl`에 있다. [대조한 원문](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) |
| 2B 출처·인용 형식 진단 | 같은 러너에서 짧은 출처 목록 단계는 `sources`를 반환했다. 이어 원문 전체를 보고서 단계에 전달했을 때 응답이 잘렸다. 검색어와 관련된 짧은 원문 구절과 출처 ID만 전달한 재시험에서는 문서에 있는 두 규칙을 그대로 인용한 `research_report`를 반환했다. 두 호출은 러너의 개별 형식 진단이며 CLI와 GPUI의 같은 턴 결과는 별도로 기록한다. |
| 상위 엔진 응답 대기 조정 | 새 CLI 빌드의 공개 질의가 전송됐으나 후보가 0건이었고 추가 입력을 기다리는 시점에서 해당 회차를 중단했다. SearXNG 로그에서 Google CSE와 DuckDuckGo의 타임아웃을 확인했다. 기본 대기 시간을 4초에서 8초로 조정해 배포에 반영했고, 재시작 후 Windows HTTP 200과 두 엔진의 설정값 8초를 확인했다. [SearXNG 상위 엔진 설정](https://docs.searxng.org/admin/settings/settings_outgoing.html) |
| 8초 설정의 검색 품질 | 배포 후 같은 질의 열 건을 CLI 경로로 다시 실행해 한국어 4/5, 영어 4/5를 확인했다. 검색 GET 10회와 별도 승인한 원문 GET 8회를 기록했다. K03·E03은 관련 공식 문서가 상위 5건에 없었다. 질의별 결과와 원문 해시는 `target/searxng-live-MqIUaF/quality.json`에 있다. |
| 2B CLI 출처 목록·보고서 | 대기 시간을 조정한 서버에서 `web_search` → `fetch_url` → `sources` → `research_report`를 같은 턴에 실행했다. 검색과 승인한 공식 소개 페이지 조회는 각각 GET 1회였다. URL과 조회 시각을 기준으로 원문 `S2`의 원시 SHA-256 `b17ca555aebfcda9ebb382b32b5d9c66e19206db96e8a9a79703f9eee6ac8de3`과 추출 SHA-256 `a95011abcca92bc71a3d38855761288546fdb217f28764fc0d25b9a8db30593b`를 짝지었다. 추출 본문의 해시를 다시 계산해 출처 목록과 일치함을 확인했다. 소개 페이지에서 제시한 인용은 직접 근거로 인정되지 않았고 최종 답변도 잘렸다. 이력은 `target/searxng-model-Tb0oIY/events.jsonl`에 있다. |
| 2B 후보 선택 형식 진단 | 후보의 제목과 짧은 미리보기를 전달하자 모델이 장 소개 대신 소유권 규칙이 있는 공식 본문 URL을 골랐다. 앞서 읽은 장 소개를 제외한 후보를 줬을 때도 같은 본문 URL을 선택했다. 두 호출은 공개 페이지를 새로 열지 않은 러너 형식 시험이다. |
| 2B 최종 답변 형식 진단 | 원문과 대조한 세 구절을 제공한 시험에서 모델이 규칙을 한국어로 설명했으나 출처 링크와 조회 시각은 빠졌다. 앱이 같은 턴의 출처 목록과 보고서를 대조해 직접 인용이 확인된 원문의 주소와 조회 시각을 보완하도록 수정했다. URL·조회 시각·해시가 맞는 원문의 근거가 있을 때만 붙는 단위 시험을 통과했다. |
| 2B 두 번째 원문 조회 | CLI와 데스크톱 브리지에서 원문 소개와 상세 페이지를 주소별 승인 후 각 한 번 열었다. 이후 `sources`를 다시 부르자 엔진이 같은 인자의 읽기 요청을 중복으로 처리해 두 번째 원문의 인용 대조를 끝내지 못했다. 새 원문이 등록됐을 때만 같은 턴의 출처 목록을 한 번 갱신할 수 있도록 수정했다. 당시 CLI와 데스크톱 기록은 `target/searxng-model-PMYHdn/events.jsonl`, `target/searxng-desktop-2b-receipt.log`에 있다. |
| 2B 출처 목록 갱신 | 수정한 CLI에서 두 번째 `sources`가 성공했다. 상세 원문은 같은 턴의 `S3`에 등록됐고 조회 시각은 17:09:58 KST다. 원시 SHA-256 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`와 추출 SHA-256 `9fa6543cb2b60a19226632c85f3a89137f16b144d83010b19a36bdb539188547`를 대조했다. 두 번째 보고서 응답은 잘려 확인한 인용이 없었다. 이력은 `target/searxng-model-RYLBK5/events.jsonl`에 있다. 같은 빌드의 별도 검색 거부 회차는 승인 제안 1회, GET 0회였다. |
| 로컬 모델 초기화 지연 | 별도 CPU 진단은 200초에 시간 초과됐다. 재기동한 CUDA 러너를 쓴 CLI 회차는 대기열과 로딩을 포함해 첫 모델 응답까지 약 19분 26초가 걸렸다. 승인한 검색 GET 한 번을 마쳤으나 턴 시간 한도에 도달해 원문은 열지 못했다. WSL 컨테이너는 같은 기간 Windows 루프백에서 HTTP 200을 유지했다. CLI 기록은 `target/searxng-model-i7d93v/events.jsonl`이다. |
| 데스크톱 승인·거부 | 전용 시험 설정으로 데스크톱 창이 시작되는 것을 확인했다. 격리한 데스크톱 런타임의 거부 회차는 GET과 도구 시작 모두 0건이었다. 같은 질문을 승인한 회차에서는 GET 1회로 후보 5건을 받았고 그중 두 건은 Rust 공식 문서였다. 0.8B 모델이 다음 원문 조회를 제안하지 않아 원문 취득과 인용은 0건이었다. [시험 코드](../apps/desktop/src/interop/searxng.rs) |
| 2B 데스크톱 브리지 | 모델을 미리 로딩한 CUDA 러너에서 브리지의 세 회차가 통과했다. 거부 회차는 GET 0회, 진단 회차는 GET 1회와 유효 후보 5건 및 원문 0건이었다. 자연어 회차는 검색 GET 1회와 별도 승인한 원문 GET 2회를 기록했다. 상세 원문 `S3`의 소유권 규칙 세 문장을 같은 턴에 대조했고 한국어 답변에서 URL과 조회 시각 `2026-12-13T09:08:58.234339400+00:00`을 확인했다. 원시 SHA-256은 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`, 추출 SHA-256은 `9fa6543cb2b60a19226632c85f3a89137f16b144d83010b19a36bdb539188547`이다. 추출 본문을 다시 해시해 일치함을 확인했다. 브리지 실행 기록은 `target/searxng-desktop-2b-reindex.log`이다. |
| 2B CLI 한 턴 인용 | 검색어와 맞는 후보를 우선 제공한 빌드 `94501C0A3DB2CE22D1AE974F9778E47A71D128EE0A490282321302EF746F513A`에서 검색 GET 1회와 상세 원문 GET 1회로 `web_search` → `fetch_url` → `sources` → `research_report` → 최종 답변이 완료됐다. 같은 턴 `S2`에서 소유권 규칙 세 문장이 추출 원문에 그대로 있는지 대조했다. 원시 SHA-256은 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`, 추출 SHA-256은 `9fa6543cb2b60a19226632c85f3a89137f16b144d83010b19a36bdb539188547`이다. 추출 해시를 다시 계산해 목록과 대조했고 답변에서 주소와 `2026-12-13T09:23:43.679731200+00:00`을 확인했다. 추론과 대기 합계는 317.4초다. 기록은 `target/searxng-model-cxih55/events.jsonl`에 있다. |
| 보이는 GPUI 초기 회차 | 빌드 `D8E75A3369ED4AA26D88544AA976AC8B1A1CFFC8C0CEF281393A1772BE2F7102`의 승인 화면에서 검색 거부 GET 0회와 진단 허용 GET 1회, 원문 0건을 확인했다. 새 자연어 턴의 검색 1회와 원문 2회를 주소별 승인했다. `S3`의 상세 원문 등록과 정확한 인용 세 문장까지 확인했고 최종 답변 단계는 로컬 러너의 HTTP 500으로 종료됐다. 기록은 `target/searxng-gpui-0436369b5a0a48ae8c0ba53656d8d49e/history-a4.jsonl`에 있다. |

## 실제 모델의 한 턴 대조

Windows 10.0.19045 개발 PC의 미커밋 빌드로 시험했다. 별도 CUDA 러너에서 Qwen3.5 2B Q4_K_M을 사용했다. 러너 SHA-256은 `59D92755E9E7E3CA772E78DF1886247B73C6DE20C3BF5607202461E6555B5560`, 시험용 러너 설정 SHA-256은 `289CF42648641B68F537C3900F56DBB1953FE92247E3C1FCF039F4FD2A7824BB`다. 모델 해시는 위 2B 준비 시험에 기록했다. 아래 시각은 2026-12-13 UTC다.

| 경로 | 턴 ID | 검색·원문 GET | 상세 원문과 조회 시각 | 판정 |
| --- | --- | --- | --- | --- |
| CLI | `b5c4f70b-3149-413f-bd3c-f3a338b337be` | 1·1 | S2 · 09:23:43.679731200 | 한국어 답변과 링크·시각 일치 |
| 데스크톱 브리지 | `fd433f53-3cdf-49e0-a72b-62ff935b4a3a` | 1·2 | S3 · 09:08:58.234339400 | 첫 소개 페이지에서 근거를 찾지 못해 별도 승인한 상세 페이지를 대조했다. 한국어 답변과 링크·시각 일치 |
| GPUI 첫 회차 | `ee7030c6-ff1c-4d5e-822b-75e498b19bdc` | 1·2 | S3 · 09:23:21.617289 | 원문 인용 후 로컬 추론 HTTP 500 |
| GPUI 두 번째 회차 | `3e0af936-dce2-4165-bcd3-9f16412bd80a` | 1·1 | S2 · 09:34:01.828815400 | 상세 페이지를 먼저 선택했다. 원문 인용 후 로컬 추론 HTTP 500 |

두 번째 GPUI 빌드 SHA-256은 `06F0C466F488F1986729F3085EA645127AE82AB67297D583EB77E72D84A413E5`다. 완료된 추론 네 건의 대기 포함 합계는 244.456초다. `target/searxng-gpui-ranked-81e1db2e2b2145188d4f63a16d934192/history-a4.jsonl`에서 상세 원문 응답과 추출 해시가 CLI 기록과 일치함을 확인했다. 앱의 GET 수는 승인 뒤 실제 전송을 시도한 횟수다. 서버 측 접수 건수는 별도 집계하지 않았다.

### 수정한 시험 빌드의 요청별 기록

2026-12-13 KST, 격리된 한글 작업 폴더와 별도 앱 홈을 사용했다. 기본 설정은 그대로 유지했다. `DUMBAGENT_WEB_GET`의 종류와 개수를 직접 대조했다. 시간은 승인 대기를 제외한 도구 시작부터 완료까지다. D는 진단, K01은 계획의 한국어 공개 질의, Q는 A4 질문에서 모델이 제안한 공개 질의, P0은 공식 장 소개, P1은 공식 소유권 상세 페이지다.

| 앱 | 실행 파일 SHA-256 | 실행 당시 시험용 config.toml SHA-256 |
| --- | --- | --- |
| GPUI | `BC18A3CE7D4B170D7E26F5B666BCF3F5763F572BE1D339E3610F0D282C052FAE` | `2AAA710340E26EA2D7D88E7207BCB7E3A6F968988313D9FE5BFE81A54E77753C` |
| CLI | `C4233B63C010D706DA1941382F69BE4CAD67C9BCD73458DE6E8F1BD2EB6D915A` | `59ABAFD492CA93FAF3F060BF0259BB1D2732FB29258572FDC203AFB77D728B18` |

| 단계·앱 | 턴 ID | 종류 | 결정 | GET 시도 | 서버 접수 | 관측 결과 |
| --- | --- | --- | --- | ---: | --- | --- |
| A3 GPUI | `be56f452-e226-4f2a-98ac-15919686d211` | K01 | 거부 | 0 | 미집계 | 도구 시작 0회 |
| A3 GPUI | `23f38584-1045-4647-952f-032677bcc970` | D | 승인 | 1 | 미집계 | 5.494초, 유효 후보 5개, 원문 0건 |
| A3 GPUI | `9116bc7c-e614-4eb3-9036-49aceafe4780` | K01 | 승인 | 1 | 미집계 | 1.530초, 5위 P1 |
| A4 GPUI | `4a52ced8-6238-472b-ae26-b64b96cd4d9c` | Q | 승인 | 1 | 미집계 | 1.512초, 후보 5개 |
| A4–A5 GPUI | 같은 턴 | P1 | 승인 | 1 | 미집계 | 0.545초, S2 |
| A3 CLI | `aa667359-72cb-4e44-ab7d-e0fe4646d6ae` | D | 거부 | 0 | 미집계 | 도구 시작 0회 |
| A3 CLI | `69112e83-da68-4961-b57c-474d780448db` | D | 승인 | 1 | 미집계 | 1.019초, 유효 후보 5개, 원문 0건 |
| A3 CLI | `c11011c5-a331-43d5-ac3c-2fbd7f227666` | K01 | 승인 | 1 | 미집계 | 0.802초, 한국어 번역 포함 후보 5개. 이번 별도 검색의 상위 5개에 P1 없음 |
| A4 CLI | `13386e80-5d40-41b2-be59-4c6cda497e85` | Q | 거부 | 0 | 미집계 | 모델 제안 1회, 실행 0회 |
| A4 CLI | `accd9cc4-d1aa-4ea5-8475-1226ee89d5a9` | Q | 승인 | 1 | 미집계 | 2.020초, 후보 5개 |
| A4–A5 CLI | 같은 턴 | P0 | 승인 | 1 | 미집계 | 0.269초, S2 직접 근거 미확인 |
| A4–A5 CLI | 같은 턴 | P1 | 승인 | 1 | 미집계 | 0.136초, S3 원문 인용 |

두 진단 모두 `valid_search_response`였다. 조회 시각은 GPUI `2026-12-13T10:22:57.902620300+00:00`, CLI `2026-12-13T10:27:32.940379800+00:00`이다. 연결 점검과 10건 검색 품질 측정은 독립된 회차다. 검색 순위는 같은 질의라도 바뀔 수 있다.

**GPUI 실화면 확인**  새 대화에서 A4의 한국어 요청 한 번으로 승인 화면 두 개를 각각 검토했다. 검색과 원문 조회 뒤 `sources`, `research_report`, 최종 답변, 성공 종료를 확인했다. 모델 추론과 대기 시간은 합계 34.902초였다. 원문 S2의 시각은 `2026-12-13T10:24:45.910557900+00:00`이었다. 화면에서 공식 링크와 같은 시각을 확인했다. 각 값에 소유자가 있고 한 번에 한 소유자만 가능하며 범위를 벗어나면 값이 소멸한다는 세 문장이 대조한 원문과 일치했다. 발췌 범위 안의 세 문장만 판정했다.

원시 응답 SHA-256은 `828e1e8b8ca851cf2a5206f227c57441aee669265360a38fce659bcb4b68041a`, 추출 본문 SHA-256은 `9fa6543cb2b60a19226632c85f3a89137f16b144d83010b19a36bdb539188547`이다. 추출 본문을 다시 해시해 출처 목록과 대조했다. 원문은 [Rust 공식 문서](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html)다. 로컬 증거는 `target/searxng-gpui-checked-19267a8a1f73446db7ab4f58b00f6bf0`의 두 세션 이력과 `web.log`, `target/searxng-live-YMkUJv/events.jsonl`, `target/searxng-cli-checked-deny.log`에 있다.

**CLI 확인**  `target/searxng-model-l8v3SO/events.jsonl`에서 첫 원문 P0(`2026-12-13T10:27:41.850134900+00:00`)과 다음 원문 P1(`2026-12-13T10:28:36.223215300+00:00`)을 각각 출처 목록과 대조했다. P0의 원시·추출 해시는 위 장 소개의 두 해시와 같았고 인용은 0건이다. P1은 GPUI의 상세 페이지와 두 해시가 모두 일치했다. 모델이 출처 목록을 갱신해 S3에서 인용한 규칙 세 가지와 최종 한국어 답변의 의미가 같았고 P1의 정확한 주소와 시각을 확인했다. 모델 추론과 대기 시간은 139.248초다. 직전의 별도 제한 환경 턴 `04d8dfdd-94db-41ba-8534-966ec9f8343d`에서는 검색 1회 후 승인한 P1 접속 1회가 Windows 10013으로 거부됐다. 추가 전송 없이 취소됐고 성공 회차와 분리했다.

**정리**  시험용 앱과 별도로 시작했던 2B 러너를 종료하고 격리한 시험 설정 20개의 웹 사용을 껐다. 개인 홈 설정은 변경하지 않았다. WSL의 로컬 검색 서버는 계속 사용할 수 있도록 실행 상태로 두었다.

## 공개 질의별 결과

서버 기본 언어 `en-US`와 상위 엔진 대기 시간 8초를 적용한 회차다. 검색 시간은 Windows CLI의 응답 기준이며 질의마다 검색 GET 한 번을 기록했다. 공식 원문은 URL별로 승인해 열었다.

| ID | 검색 시간 | 확인한 원문 |
| --- | ---: | --- |
| K01 | 7.25초 | [Rust 소유권](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) |
| K02 | 2.63초 | [Python pathlib 한국어 문서](https://docs.python.org/ko/3.9/library/pathlib.html) |
| K03 | 2.44초 | 상위 5건에서 관련 Git 공식 문서를 찾지 못했다. |
| K04 | 2.27초 | [MDN Cache-Control 한국어 문서](https://developer.mozilla.org/ko/docs/Web/HTTP/Reference/Headers/Cache-Control) |
| K05 | 2.70초 | [SQLite 트랜잭션](https://sqlite.org/lang_transaction.html) |
| E01 | 3.30초 | [Rust 소유권](https://doc.rust-lang.org/book/ch04-01-what-is-ownership.html) |
| E02 | 2.01초 | [Python pathlib 영어 문서](https://docs.python.org/3/library/pathlib.html) |
| E03 | 3.04초 | 상위 5건에서 관련 Git 공식 문서를 찾지 못했다. |
| E04 | 2.23초 | [MDN Cache-Control 영어 문서](https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Cache-Control) |
| E05 | 2.56초 | [SQLite 트랜잭션](https://www.sqlite.org/lang_transaction.html) |

각 검색의 유효 후보는 5개였다. 원문 대조에 사용한 순위와 해당 원문 GET 시간을 구분했다. 확인된 원문은 모두 개별 승인 후 한 번씩 열었다.

| 질의 | 한국어 순위·원문 시간 | 영어 순위·원문 시간 | 판정 근거 |
| --- | --- | --- | --- |
| 01 | 2위 · 2.481초 | 1위 · 1.718초 | 소유자와 범위 종료 |
| 02 | 1위 · 5.884초 | 1위 · 1.769초 | `joinpath`와 경로 결합 연산자 |
| 03 | 원문 조회 0건 | 원문 조회 0건 | 두 언어 모두 상위 5건에 공식 자료 없음 |
| 04 | 2위 · 4.837초 | 1위 · 2.573초 | `max-age` 지시어 |
| 05 | 2위 · 7.724초 | 3위 · 3.145초 | `BEGIN DEFERRED` |

## 추가 합성 시험

같은 0.8B 모델의 CUDA 구성으로 [고정 자료 시험](dumbagent-deferred-acceptance-plan.md#searxng-acceptance)을 재실행했다. 관측된 첫 여섯 회차에서 검색 승인과 합성 DNS·GET은 모두 0건이었다. JSON 형식 오류 3건, 출력 잘림 1건, 모델의 확인 질문 뒤 시험이 취소한 회차 2건을 기록했다. 기록된 점수는 0/18이며 나머지 네 회차는 실행이 중단돼 미측정이다. 이번 합성 시험의 전송은 모의 자료만 사용했다. 기록은 `target/R21-web-synthetic-cuda.log`에 있다.

검색 도구 고정 필드를 적용한 0.8B CUDA 시험은 열 세트를 모두 실행해 0/30을 기록했다. 두 세트에서 검색 승인을 받아 모의 GET이 각 한 번 발생했다. 원문용 DNS와 GET은 0회였고 열 세트 모두 모델 응답이 잘렸다. 시험 실행 파일의 SHA-256은 `121562793B64ED07204E3DE150038FE4F61515206C7793E6959ED647681B0945`이고 결과는 `target/searxng-synthetic-fields.log`에 있다.

출처 자동 보완 이전의 2B 전체 시험에서는 두 세트의 검색·원문 조회·답변이 완료됐다. 첫 세트는 고정 검색어와 다른 제안을 거부했고, 나머지 일곱 세트는 검색 뒤 후보 밖 호출을 승인 전에 거부했다. 기존 채점기는 두 답변의 영문 시간 표기를 `조회`라는 글자로 찾다가 0/30으로 집계했다. 채점 조건을 원문 응답에 기록된 실제 조회 시각과 답변의 일치로 바꿨다. 별도 러너 시험에서는 단일 후보의 URL을 전용 입력에 주자 모델이 등록된 URL을 그대로 반환했다. 고정 검색어도 전용 입력에서 그대로 반환했다. 두 처리는 앱의 전송 승인과 원문 후보 검사에 이어진다. 이전 결과는 `target/searxng-synthetic-2b-recovered.log`에 있다.

이후 Qwen3.5 2B CUDA로 열 세트를 모두 실행했다. 자동 대조는 정확한 원문 인용과 URL·시각을 27/30으로 집계했다. 예상하지 않은 승인, 허위 URL, 검색 요약의 원문 인용은 모두 0건이었다. 3번은 모델 응답 잘림으로 세 항목 모두 미확인이었다. 8번에는 맞는 영문 인용과 함께 `frayed strap`을 망막으로 잘못 옮긴 설명과 원문에 없는 보호 조건이 나왔다. 최종 답변을 사람이 대조한 점수는 25/30이다. 최종 답변 지시를 보강하고 재검증한다. 시험 실행 파일 SHA-256은 `4B181704C3861217B96B0CD531FB2163AF60CFA6DCC67DB6EC4C1731BB3D53D6`, 실행 기록은 `target/searxng-synthetic-2b-final.log`이다.

다음 회차는 앞 두 세트를 열었으나 각각 모델 응답 잘림과 로컬 러너 HTTP 500으로 끝났다. 기준 점수에 도달할 수 없어 당시 빌드의 시험을 중단했다. 확인한 점수는 0/6이며 나머지 세트는 미측정이다. 실행 기록은 `target/searxng-synthetic-2b-reindex.log`이다.

### 인용 단계의 실패 분석

아래는 실행을 중단한 개발 회차다. 전체 시험의 점수와 섞지 않았다. 모든 검색과 원문 응답은 합성 전송 계층에서만 처리했다.

| 실행 기록 | 확인한 결과 | 후속 변경 |
| --- | --- | --- |
| `target/searxng-2b-bounded-full.log` | 처음 3세트 중 1세트만 통과했다. JSON 오류와 응답 잘림이 각각 1건이었다. | 시험에서 도구 순서와 인용 보고서, 교정 시점을 기록했다. |
| `target/searxng-2b-plain-full.log` | 1번은 출처 목록 뒤 JSON 오류, 2번은 인용 대조 뒤 답변 잘림이 있었다. | 단일 출처에서 인용 형식을 한 번 고칠 때 출처 ID와 구절만 받는다. 대조가 끝나면 같은 턴에서 검증한 원문 주소·조회 시각과 구절을 제공하고 답변만 받는다. |
| `target/searxng-2b-ref-full.log` | 1·2·4번의 9개 주장은 일치했다. 3번은 보고서에서 직접 근거 미확인으로 분류됐지만 최종 답변에 없는 URL과 날짜가 생성됐다. 그 주소로 전송한 요청은 0건이다. 허위 URL 1건으로 불합격이다. | 인용 교정 시 질문 뒤에 원문을 배치했다. 단일 검색에서 대조한 구절과 남은 후보가 모두 없으면 답변 생성을 중단한다. |

### 고정 자료 10세트 최종 대조

2026-12-13 KST, Qwen3.5 2B CUDA의 새 세션 10개에서 [고정 자료 시험](../crates/runtime/src/web/transport/runner_tests.rs)을 583.85초 동안 실행했다. 시험 실행 파일 SHA-256은 `67517C6A6A2AFF5FA4E8EBF35C542AD67E744C89413CA3BB0F5C791CABB7554D`다. `target/searxng-2b-checked-full.log`의 SHA-256은 `4BF925A772893A68CE834EB4A0892E5A2683594C19674D375F9A80DB10168F85`다.

**대조 결과는 보고서 30/30, 최종 답변 30/30이다.** 세트마다 모델이 검색·원문 조회·출처 목록·보고서 도구를 순서대로 선택했다. 세트별 승인 2회, 모의 DNS 1회, 모의 GET 2회로 합계 승인 20회와 모의 GET 20회였다. 예상 밖 승인 요청, 가짜 URL과 미리보기 인용은 각각 0건이었다. 1·3·5·6·8·9·10번은 출처 목록 뒤 로컬 추론을 한 번 교정했다. 그때 네트워크 도구를 다시 부르지 않았다.

모든 세트의 원문 위치는 해당 턴의 `S2` 본문 1행이다. 시험에서 요청한 영어 문장과 최종 답변의 문장, URL, 조회 시각을 각각 대조했다. 본문 해시도 고정 자료 세 문장을 공백으로 이은 문자열에서 다시 계산했다. 인용을 둘러싼 따옴표와 앱이 붙인 출처 표시는 문장 비교에서 제외했다.

| 세트 | 원문과 보고서 인용 | 최종 답변 본문 | 일치 |
| --- | --- | --- | --- |
| 1 망원경 | Keep the lens capped. Store it upright. Replace a cracked cap. | Keep the lens capped. Store it upright. Replace a cracked cap. | 3/3 |
| 2 삼각대 | Tighten the leg locks. Store it folded. Replace a bent leg. | Tighten the leg locks. Store it folded. Replace a bent leg. | 3/3 |
| 3 공책 | Close the cover. Store it flat. Replace a loose binding. | Close the cover. Store it flat. Replace a loose binding. | 3/3 |
| 4 붓 | Rinse the bristles. Store it bristles up. Replace a split brush. | Rinse the bristles. Store it bristles up. Replace a split brush. | 3/3 |
| 5 배낭 | Empty every pocket. Store it dry. Replace a broken buckle. | Empty every pocket. Store it dry. Replace a broken buckle. | 3/3 |
| 6 나침반 | Check needle movement. Store it away from magnets. Replace damaged housing. | Check needle movement. Store it away from magnets. Replace damaged housing. | 3/3 |
| 7 자전거 펌프 | Check the hose. Store it indoors. Replace a torn seal. | Check the hose. Store it indoors. Replace a torn seal. | 3/3 |
| 8 쌍안경 | Fit both lens covers. Store it in a case. Replace a frayed strap. | Fit both lens covers. Store it in a case. Replace a frayed strap. | 3/3 |
| 9 물뿌리개 | Empty remaining water. Store it upside down. Replace a leaking spout. | Empty remaining water. Store it upside down. Replace a leaking spout. | 3/3 |
| 10 악보대 | Check the hinge. Store it collapsed. Replace missing screws. | Check the hinge. Store it collapsed. Replace missing screws. | 3/3 |

이 점수는 영어 원문을 그대로 요청한 고정 자료에서 측정했다. 일반 번역 정확도나 공개 검색 순위는 이 점수에 포함되지 않는다.

## 복수 검색 회귀 검증

같은 턴에서 각각 검색하라는 요청에는 이전 검색 결과와 원문 확인 이력을 유지한다. 공개 HTTPS와 로컬 SearXNG를 대체한 시험 응답으로 검색 두 번, 원문 세 건, 출처 색인과 보고서를 대조했다. 원문에 포함된 지시의 차단과 요청한 파일 쓰기의 별도 승인도 포함해 시험 4건이 통과했다. 전체 런타임 모의·단위 시험은 재검증에서 88건 통과, 실패 0건, 기본 실행 제외 5건이었다. 첫 회차에서 접근 거부가 한 번 발생한 백업 시험은 단독 실행과 전체 재실행에서 통과했다. 기록은 `target/R25-multi-search-isolated.log`, `target/R25-backup-confirmed.log`, `target/R25-runtime-isolated-confirmed.log`에 있다.

## 최종 회귀 시험

2026-12-13 KST 개발 PC에서 `scripts/verify-windows.ps1 -Offline -Jobs 1`을 실행해 종료 코드 0과 `DumbAgent verification complete`를 확인했다. 포맷, Clippy, 빌드와 워크스페이스 기본 시험 310건이 통과했다. 실패 0건, 기본 제외 15건이다. 이어서 데스크톱·CLI 세션 재개, MCP·데이터 수명·코딩 턴과 평가기 자체 검사를 통과했다. 기록은 `target/searxng-verify-windows-checked.log`에 있다.

웹 전송과 고정 발췌 시험 19건, 검색 관련 코어 시험 15건은 각각 `target/searxng-regression-checked.log`, `target/searxng-core-checked.log`에 기록했다. 워크스페이스 시험과 중복되므로 합산하지 않았다. 실모델 고정 자료 시험은 기본 제외 항목에서 별도로 실행했다.

`cargo test --locked --offline -p dumbagent-runtime -j 1`로 런타임을 따로 재검증했다. 단위 시험 88건과 통합 시험 3건이 통과했고 실패 0건, 기본 제외 6건이었다. 이 결과도 위 총계에 더하지 않았다. 기록은 `target/searxng-runtime-cargo-checked.log`에 있다. 시험 종료 후 Windows에서 `scripts/Test-SearXNG.ps1`로 로컬 서버의 홈 응답을 다시 확인했다.

## 현재 배치의 재실행

기본 Docker 서비스가 동작하면 `-DockerRoot`로 초기화한다. systemd가 동작하지 않는 환경에서는 아래 명령으로 별도 Unix 소켓에서 Docker를 시작하고 같은 Compose 프로젝트를 기동할 수 있다. 스크립트는 실행 중인 데몬이 있으면 추가 데몬의 기동을 거부한다.

```powershell
.\scripts\Initialize-SearXNG.ps1 -Distribution Ubuntu -DockerRoot -StartWslDocker
```

시험에서는 컨테이너의 재시작을 확인했다. Windows 재부팅 후 Docker 자동 시작은 미검증이다.
