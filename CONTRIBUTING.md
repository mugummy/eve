# 기여하기

Eve에 관심을 가져 주셔서 고맙습니다. 이슈·제안·코드 모두 환영합니다.

## 시작
1. [README](README.md)의 "소스에서 빌드"대로 빌드합니다 (처음엔 20~40분)
2. 엔진 없는 빠른 시험으로 자주 확인합니다
   ```sh
   cargo test -p eve-theme -p eve-memory -p eve-lifecycle -p eve-ui -p eve-shield -p eve-vault -p eve-net -p eve-ai -p eve-update
   ```

## 지켜 주세요
- **Rust만** 씁니다. 페이지에 넣는 스크립트(`*.js`)와 빌드 도구 스크립트(`tools/`)만 예외입니다
- 올리기 전에: `cargo fmt --all`, `cargo clippy --workspace --all-targets -- -D warnings`, 시험 통과
- 화면을 바꾸면 스크린샷을 함께 올려 주세요. 마우스와 키보드 모두로 쓸 수 있어야 합니다
- 메모리를 늘리는 변경이면 `eve --measure <주소>` 전후 값을 적어 주세요
- 주석·문서·화면 글은 한국어로 씁니다 (영어 이슈도 괜찮습니다)
- 새 의존성은 라이선스를 확인하고 `python3 tools/third_party.py`로 목록을 다시 만듭니다 (GPL 계열 단독 라이선스는 받지 않습니다)

## 구조 한눈에
- `eve-ui`는 엔진을 모르고, 화면에 그릴 정보(`Frame`)를 받아 사용자가 한 일(`Action`)을 돌려줍니다
- `eve-app`이 크롬 엔진(`eve-engine`)·설정·탭을 쥐고 그 둘을 잇습니다
- 자세한 설계: [docs/architecture.md](docs/architecture.md), [docs/design.md](docs/design.md)

## 라이선스
보내 주신 기여는 [MPL-2.0](LICENSE)으로 배포됩니다.

## 브랜치와 공개 안전 검사
- `main`: 공개 버전. `dev`: 작업 브랜치 (둘 다 공개되어 있다). 기능은 `dev`에서 만들고 검증되면 `main`에 합친다
- 올리는 모든 것은 **공개 안전 검사**(`bash tools/check-public.sh`)를 통과해야 한다. CI가 매번 돌리고, 로컬에서는 훅으로 올리기 전에 돌릴 수 있다:
  `ln -sf ../../tools/pre-push .git/hooks/pre-push`
  - 비밀값(API 키·토큰·개인 키), 실제 메일 주소, 내 컴퓨터 경로, `.env`·키 파일·`.claude/`, 5MB 넘는 파일을 막는다
  - 커밋 작성자 메일은 GitHub의 noreply 주소를 쓴다 (Settings → Emails → Keep my email addresses private)
  - 의존성 라이선스는 허용형만 (`deny.toml`, `cargo deny check licenses`)
  - 시험 데이터에는 `example.com` 같은 예시 주소만. 다른 사람이 만든 글·그림·글꼴은 라이선스를 확인하고 출처를 남긴다
