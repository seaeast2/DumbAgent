# DumbAgent에서 llama.cpp 사용하기

DumbAgent는 텍스트 추론을 로컬 `llama-server`에 요청할 수 있다. 기본 엔진은 DumbRunner다. llama.cpp 소스나 라이브러리는 DumbAgent 빌드에 필요하지 않다. 서버 실행 파일과 필요한 공유 라이브러리, 채팅 템플릿이 있는 GGUF 모델은 별도로 준비한다.

## 데스크톱

1. **설정 및 진단 → 로컬 추론 엔진 → llama.cpp**를 선택한다.
2. **직접 실행**에서는 **찾기**로 `llama-server` 또는 `llama-server.exe`와 GGUF 파일을 지정한다. 앱이 루프백 임시 포트에서 서버를 시작하고 종료한다.
3. 이미 모델을 로드했다면 **기존 서버 연결**에서 `http://127.0.0.1:8080`처럼 주소를 입력한다. 주소 뒤에 `/v1`을 붙이지 않는다. 앱은 이 서버를 종료하지 않는다.
4. **모델 시험 후 저장**을 누른다. 두 번의 JSON 생성이 성공하면 설정이 저장된다. 다시 **DumbRunner**를 선택하면 기존 실행 파일 및 JSON 모델 목록을 사용할 수 있다.

직접 실행은 문맥 16,384토큰과 슬롯 1개를 요청한다. 모델 목록에 보고된 실제 슬롯 크기를 사용한다. 별도의 GPU 배치나 문맥 크기가 필요하면 직접 서버를 시작해 기존 서버 연결을 쓴다. 서버가 로컬에만 바인딩되도록 설정한다.

## CLI

Ubuntu에서 로컬 소스로 CUDA 서버를 빌드하는 예시다. 저장소 루트에서 실행한다. CPU 빌드는 `-DGGML_CUDA=OFF`를 쓴다.

```bash
cmake -S "$HOME/ai/llama.cpp" -B target/llama-local -G Ninja \
  -DCMAKE_BUILD_TYPE=Release -DGGML_CUDA=ON -DLLAMA_BUILD_SERVER=ON -DLLAMA_BUILD_UI=OFF
cmake --build target/llama-local --target llama-server -j 4
```

직접 실행은 기존 `--runner`와 `--runner-config`를 사용한다. `--llama-cpp`를 함께 주면 두 경로는 각각 서버 실행 파일과 GGUF를 가리킨다.

```bash
server="$PWD/target/llama-local/bin/llama-server"
model="$HOME/ai/models/Qwen3.5-9B-Q5_K_M.gguf"
agent=./target/release/dumbagent
"$agent" --llama-cpp --runner "$server" --runner-config "$model" doctor
"$agent" --llama-cpp --runner "$server" --runner-config "$model" --chat-only exec "프랑스의 수도는?"
```

기존 서버에 연결할 때는 다음과 같이 실행한다.

```bash
"$agent" --llama-cpp --endpoint http://127.0.0.1:8080 doctor
```

연결 옵션은 해당 실행에만 적용된다. 동일한 옵션 뒤에 `config --save`를 붙이면 사용자 설정에 저장한다. 연결 옵션을 생략하면 저장한 엔진을 쓴다. CLI에서 `--llama-cpp` 없이 `--runner` 또는 `--endpoint`를 지정하면 DumbRunner를 사용한다.

## 대화에서 도구 선택

데스크톱과 CLI의 조회·편집 모드는 첫 호출에 현재 요청과 사용 가능한 명령, 필수 인자, 선택 인자, 최근 대화 기록을 전달한다. 모델이 직접 답변할지, 추가 질문을 할지, 개별 도구를 호출할지 결정한다. 목표를 달성할 수 없으면 `unmet`으로 부분 결과와 사유를 보고할 수 있다. 대화 전용 모드는 도구를 제공하지 않는다. 명시적인 `/tool` 명령과 사진 표시 전용 요청은 직접 실행한다.

조회 모드에서 검색과 원문 검증 도구를 모두 사용할 수 있으면 `research(query)`를 함께 제공한다. 모델이 이를 선택하면 하네스가 공개 검색어로 검색하고 원문과 인용을 검증한다. Agent Loop와 지식 조사 엔진 설정은 이 과정의 재시도와 근거 선택 방식을 제어한다. 모델이 먼저 직접 검색한 뒤에는 `verify_sources()`로 같은 후보의 원문 검증을 맡길 수 있다. 개별 웹 도구를 선택해도 원문 인용 없이 확인된 답변으로 처리하지 않는다. 기존 권한과 승인, 네트워크 전송 제한은 유지된다.

## 웹 사진 검색

조회 모드에서 웹 검색과 ‘사진과 웹 출처 카드’를 켜고 “서울의 겨울 사진을 보여줘”라고 요청하면 모델이 `image_search`를 선택할 수 있다. SearXNG 서버에 이미지 검색 엔진이 필요하다. ‘웹 출처 대표 이미지’는 일반 웹페이지의 대표 사진을 자동으로 가져오는 별도 설정이다.

사진 검색은 검색어와 외부 이미지 요청 범위를 확인한 뒤 별도로 승인한다. 앱은 최대 6회 다운로드를 시도하고 실제로 열 수 있는 JPEG·PNG 사진을 최대 3장까지 출처와 함께 표시한다. 사진은 대화 기록에 보관하지 않는다. 사진의 장소와 촬영 시점은 검증하지 않으므로 출처 카드를 통해 원문을 확인한다.

## 동작 범위

- 단일 GGUF를 로드하고 인증 없이 루프백으로 접근 가능한 llama-server를 지원한다. `/health`, `/v1/models`, `/v1/chat/completions`를 사용한다. 모델 목록에 슬롯 크기가 없으면 `/props`를 조회한다.
- 대화, JSON 응답, 기존 에이전트의 JSON 도구 선택을 지원한다. llama.cpp 사용 중에는 DumbRunner 작업별 프로필을 자동 적용하지 않는다. 음성·영상, DumbRunner 전용 스트리밍, 네이티브 도구 호출, 세션 접두사 캐시는 사용하지 않는다.
- 직접 실행 시 `--reasoning auto`를 사용한다. 대화 응답에 최대 8,192토큰을 배정하고 남은 문맥과 누적 예산 안에서 Thinking에 최대 1,024토큰을 추가한다. 짧은 내부 제어 요청에는 별도 한도를 쓴다. llama.cpp의 생성 토큰 수에는 추론이 포함된다. 앱은 별도 추론 본문을 저장하지 않으며 `thinking_used`에는 서버가 추론 본문을 분리해 반환했는지만 기록한다. 외부 서버와 모델 템플릿에 따라 동작이 다를 수 있다. 기존 서버의 로그·캐시 정책은 해당 서버가 관리한다.
- 직접 실행 시 서버가 stderr에 출력하는 `listening on http://127.0.0.1:포트`를 확인한 뒤 연결한다. 다른 버전에서 시작 메시지나 옵션이 달라지면 기존 서버 연결을 사용할 수 있다.
