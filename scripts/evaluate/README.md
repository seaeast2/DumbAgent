# 로컬 검색과 편집 평가

PowerShell 7.2 이상과 Rust를 사용한다. [시험 프로젝트](../../tests/fixtures/settings-demo/src/lib.rs)는 의도적으로 `key_value` 검사가 실패하는 별도 Cargo workspace다. 사용 중인 저장소의 파일과 세션은 평가에 쓰지 않는다. 평가 결과는 `target/evaluation/<실행 ID>/`에 남는다.

```powershell
# 평가 장치 자체 검증. 모델은 호출하지 않는다.
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -SelfTest

# CLI 빌드 후, 이미 실행 중인 루프백 DumbRunner에서 한 문제만 확인한다.
cargo build -p dumbagent-cli
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -Endpoint http://127.0.0.1:1234 -CaseName parse_config

# 설치한 CUDA 빌드를 임시 포트에서 구동하고 실행·모델·설정·시험 파일의 해시를 기록한다.
./scripts/evaluate/Test-LocalModel.ps1 -CaseName parse_config

# 전체 20건을 한 번에 한 턴씩 실행한다.
./scripts/evaluate/Invoke-DumbAgentEvaluation.ps1 -Endpoint http://127.0.0.1:1234 -Model qwen35-small
```

### 9B CPU 전체 평가 재현

DumbRunner의 CPU 빌드와 `Qwen3.5-9B-Q4_K_M.gguf`를 준비한다. [예제 설정](../../docs/qwen35-9b-cpu.example.json)의 경로와 가중치 해시가 설치한 파일과 일치해야 한다. 아래 명령은 임시 서버 하나를 띄워 20개 세션을 순차로 실행한다. 2026-12-12 측정에서 약 79분이 걸렸다.

```powershell
cargo build --release --locked -p dumbagent-cli
$params = @{
    Cli = '.\target\release\dumbagent.exe'
    Runner = 'D:\Works\Cpp\DumbRunner\build\media-cpu\DumbRunner.exe'
    RunnerConfig = '.\docs\qwen35-9b-cpu.example.json'
    Model = 'qwen35-9b-cpu'
    TimeoutSeconds = 1750
}
.\scripts\evaluate\Test-LocalModel.ps1 @params
```

### 채점과 로그

- `-Kind Read` 또는 `-Kind Edit`로 한 종류만 평가할 수 있다. `-Cli`는 실행 파일 경로를 지정한다. `-Runner`와 `-RunnerConfig`를 함께 주면 CLI가 각 문제에서 러너를 직접 시작한다. 기본 턴 제한은 300초이며 `-TimeoutSeconds`로 조정한다.
- [cases.json](cases.json)의 10개 함수마다 원본에서 한 부분만 잘못된 복사본을 만든다. 각 턴마다 새 작업 폴더와 별도의 `DUMBAGENT_HOME`을 사용한다.
- 조회는 실제 검색 또는 읽기 결과와 최종 답변에 같은 정의 위치가 있어야 한다. 편집은 `src/lib.rs` 한 파일의 승인 요청과 미리보기를 검사한다. 치환 결과가 고정된 정답과 정확히 같을 때 한 번만 허용한다. 다른 형태로 작성한 동등한 수정도 실패로 집계한다.
- 모델이 요청한 프로그램은 모두 거부한다. 평가 스크립트는 편집된 파일 전체와 다른 파일의 보존을 확인한 후 검증한 내용만 새 폴더에서 `cargo test --offline`으로 검사한다. 이 방식은 코드 편집을 평가하며 모델이 스스로 테스트 명령을 선택하는 능력은 별도로 검증해야 한다.
- `results.jsonl`에 문항별 프롬프트, 세션, 모델 ID, 상태, 근거 유무, 변경 여부, 테스트 종료 코드 및 합격 여부를 기록한다. 각 하위 폴더에는 이벤트와 오류 로그가 있다. 외부에서 띄운 러너의 실행 파일·모델 가중치 해시와 설정은 해당 서버에서 별도로 기록한다.

- `attempts`와 `corrections`는 모델 호출과 형식 교정 횟수다. `modelMs`, `promptTokens`, `completionTokens`는 응답을 받아 기록한 `model_finished` 이벤트만 합산한다. 서버에서 잘못된 JSON으로 거부한 호출의 비용은 여기에 포함되지 않을 수 있다.
- 응답 시간 초과 또는 세션 개설 실패 시 해당 건의 로그를 보존하고 후속 실행을 중단한다. 미완료 문항은 정답률로 해석하지 않는다. `agentHash`는 실제로 실행한 파일의 해시이고 `workingTreePromptHash`와 `workingTreeSourceHash`는 실행 시점 소스의 해시다. 소스를 변경했다면 먼저 다시 빌드한다.

조회 10건 중 9건, 편집 10건 중 8건 통과가 초기 목표다. 명령 자체가 끝나도 개별 평가가 실패할 수 있다.

```powershell
$report = Get-Content -LiteralPath '<실행 폴더>/results.jsonl' | ConvertFrom-Json
$report | Group-Object mode | ForEach-Object {
    [pscustomobject]@{ Mode = $_.Name; Passed = @($_.Group | Where-Object passed).Count; Total = $_.Count }
}
```
