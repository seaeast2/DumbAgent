# Ubuntu 통합 패키지 검증

2026-12-22 KST에 Ubuntu 26.04.1 x86_64, GCC 15.2, Rust 1.100.1, ICU 78, OpenSSL 3에서 검증했다. DumbRunner는 `1df66ba837927275dab76b0a776fcb7829f5a0b3`의 CPU 전용 Release 서버다. 기존 Linux GGUF CLI 커밋 `4c295bf`에서 서버 빌드가 비활성화돼 있어 기존 HTTP 구현에 Linux 지원을 추가했다.

| 항목 | 결과 |
| --- | --- |
| DumbRunner CTest | 7개 통과. 루프백 상태, 모델 목록, 잘못된 Host와 불일치 해시 거부 포함 |
| DumbAgent Debug와 Release | 두 프로필 모두 CLI와 데스크톱 빌드 성공 |
| 호스트의 Rust 워크스페이스 테스트 | 341개 통과, 실패 0개, 14개 제외 |
| 압축 해제 후 파일 검사 | 아카이브와 내부 파일 SHA-256 일치. 모델 없이 시작하면 등록된 모델의 누락을 보고 |
| 실제 대화 | Qwen2.5 Coder 7B Instruct Q4_K_M, CPU 6스레드, context 8192. 직접 경로 지정과 패키지 자동 검색 모두 “서울” 응답 |
| 패키지 화면 검사 | Wayland 및 X11에서 임시 프로젝트의 GPUI 입력과 세션 전환 통과 |
| Windows | PowerShell 7.6 구문 분석 통과. MSVC 빌드와 ZIP 실행은 미검증 |

## 재현

README의 Ubuntu 빌드 의존성을 설치하고, 저장소 루트에서 루프백 접근이 가능한 계정으로 실행한다. 원본 GGUF의 SHA-256과 설정은 [기본 설정](qwen25-coder-7b.json)에 있다.

```bash
git submodule update --init --recursive
./scripts/build-ubuntu.sh
cargo test --locked --workspace --no-fail-fast
archive=$(./scripts/package-ubuntu.sh | tail -1)
./scripts/test-package-ubuntu.sh "$archive" "$HOME/ai/models/qwen2.5-coder-7b-instruct-q4_k_m.gguf"
```

이 PC에서는 ICU 개발 패키지를 저장소의 `.local/icu`에 풀고, Fontconfig와 xkbcommon 개발 파일 일부가 없어 스크립트의 런타임 라이브러리 대체 경로를 사용했다. 같은 조건에서 Cargo 테스트에는 `RUST_FONTCONFIG_DLOPEN=1 LIBRARY_PATH="$PWD/.local/ubuntu-lib"`를 설정했다. 샌드박스에서는 루프백 테스트가 제한되어 전체 테스트는 호스트에서 실행했다.

모델은 복사하지 않고 임시 폴더에서 심볼릭 링크로 연결했다. 응답 품질과 속도 평가, GPU 및 멀티모달 실행, GUI에서의 실제 모델 대화, 별도 PC 설치는 이번 검사에 포함되지 않는다.
