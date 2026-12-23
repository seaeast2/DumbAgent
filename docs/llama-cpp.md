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

## 동작 범위

- 단일 GGUF를 로드하고 인증 없이 루프백으로 접근 가능한 llama-server를 지원한다. `/health`, `/v1/models`, `/v1/chat/completions`를 사용한다. 모델 목록에 슬롯 크기가 없으면 `/props`를 조회한다.
- 대화, JSON 응답, 기존 에이전트의 JSON 도구 선택을 지원한다. llama.cpp 사용 중에는 DumbRunner 작업별 프로필을 자동 적용하지 않는다. 음성·영상, DumbRunner 전용 스트리밍, 네이티브 도구 호출, 세션 접두사 캐시는 사용하지 않는다.
- 짧은 JSON 응답의 출력 예산을 보호하기 위해 직접 실행 시 `--reasoning off`를 사용하고 채팅 템플릿에 `enable_thinking=false`를 보낸다. 외부 서버와 모델 템플릿에 따라 동작이 다를 수 있다. 기존 서버의 로그·캐시 정책은 해당 서버가 관리한다.
- 직접 실행 시 서버가 stderr에 출력하는 `listening on http://127.0.0.1:포트`를 확인한 뒤 연결한다. 다른 버전에서 시작 메시지나 옵션이 달라지면 기존 서버 연결을 사용할 수 있다.
