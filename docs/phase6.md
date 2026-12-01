# 6단계 — 공개 준비

목표: 다른 사람이 받아서 설치하고, 새 버전이 나오면 안전하게 업데이트되고, 소스를 읽고 기여할 수 있게 한다.

## 할 일 (순서)
1. **버전과 기록**: 0.1.0으로 올리고 `CHANGELOG.md`
2. **앱 아이콘**: 직접 그린 아이콘(저작권 문제 없음) → PNG·Windows `.ico`·macOS `.icns`. 창 아이콘과 실행 파일 아이콘에 넣는다
3. **설치 파일** (CI가 만든다)
   - Windows: 설치 프로그램(Inno Setup) `Eve-<버전>-windows-x64-setup.exe` + 압축 파일(설치 없이 쓰기)
   - macOS: `Eve.app` → `.dmg` (Apple Silicon)
   - Linux: `.tar.gz`
   - 모든 파일의 SHA-256 목록 `SHA256SUMS`와, 업데이트용 서명 `SHA256SUMS.sig`(Ed25519, 비밀 키는 GitHub 비밀값)
   - 평소 CI에서는 설치 파일을 만들어 결과물로 올리기만 하고, `v*` 태그를 붙이면 GitHub 릴리스를 만든다
4. **자동 업데이트** (`eve-update`)
   - 하루 한 번 GitHub 릴리스에서 최신 버전을 확인 (끌 수 있음). 새 버전이면 작은 알림 카드: [설치] [나중에] [바뀐 점]
   - 설치: 받은 파일의 SHA-256을 `SHA256SUMS`와 맞춰 보고, 그 목록의 **서명**을 앱에 넣어 둔 공개 키로 확인한 뒤에만 실행한다.
     서명 키가 없는 빌드는 자동 설치 없이 다운로드 페이지만 연다
   - Windows는 설치 프로그램을 조용히 실행하고 Eve를 끈다(설치 후 다시 켜짐). macOS는 받은 `.dmg`를 열어 준다. Linux는 페이지를 연다
   - 저장소가 비공개인 동안에는 확인이 실패하므로 조용히 넘어간다
5. **문서**: 공개용 README(기능·스크린샷·설치·빌드·단축키·개인정보), `CONTRIBUTING.md`, `SECURITY.md`,
   쓰는 크레이트들의 라이선스 목록 `docs/THIRD_PARTY.md`(스크립트로 만든다), 팔레트 "Eve 정보"(버전·라이선스)
6. 확인(설치 파일은 CI에서, 업데이트는 흉내 서버로), 문서, 커밋

## 정해 둔 것
- 라이선스: MPL-2.0 (Servo와 같음). 배경 그림·아이콘은 직접 만든 것
- 원격 측정(telemetry) 없음. 밖으로 나가는 요청: 필터 목록 받기, 업데이트 확인, 사용자가 켠 AI
- 코드 서명: 인증서가 없어 Windows는 처음 실행 때 SmartScreen 경고가 뜨고, macOS는 공증(notarization)이 안 되어
  처음 열 때 "확인되지 않은 개발자" 경고가 뜬다 (README에 여는 방법을 적는다). 인증서가 생기면 CI에 넣는다

## 결과 (2026-11-29)

| 앱 아이콘 | 업데이트 알림 | Eve 정보 |
|---|---|---|
| ![](phase6/icon.png) | ![](phase6/update-card.png) | ![](phase6/about-card.png) |

- **버전 0.1.0**, `CHANGELOG.md`, `eve --version`
- **앱 아이콘**(`tools/make_icon.py`로 직접 그림): 남색 둥근 사각형 + 달 + 반짝임 + 산 능선.
  `assets/icon/`에 PNG·`.ico`·`.icns`. 창 아이콘(작업 표시줄·Alt+Tab), Windows 실행 파일 아이콘·버전 정보(`build.rs`)
- **설치 파일** (`packaging/`, CI가 매 커밋 만든다 → 결과물 `eve-package-<OS>`)
  - Windows: Inno Setup 설치 프로그램(사용자 폴더, 관리자 권한 없음, 한국어/영어, 조용히 설치하면 끝나고 다시 켬) + zip
  - macOS: `Eve.app`(Info.plist·아이콘, 임시 서명) → dmg (응용 프로그램 폴더 바로가기 포함)
  - Linux: tar.gz
- **릴리스**: `v*` 태그 → 세 OS 설치 파일 모으기 → 태그와 버전 확인 → `SHA256SUMS` + Ed25519 서명(`EVE_UPDATE_KEY` 비밀값) →
  CHANGELOG의 그 버전 부분을 설명으로 GitHub 릴리스
- **자동 업데이트** (`crates/eve-update`, `window/update.rs`)
  - 하루 한 번(끌 수 있음) GitHub 최신 릴리스 확인 → 새 버전이면 오른쪽 아래 카드 [설치]/[받으러 가기] [바뀐 점] [건너뛰기]
  - 설치: `SHA256SUMS`의 서명을 앱에 넣은 공개 키(`EVE_UPDATE_PUBKEY`, 빌드 때)로 확인 → 설치 파일 SHA-256 확인 → 어긋나면 쓰지 않음.
    Windows는 조용히 설치하고 Eve를 끔(설치 프로그램이 다시 켬), macOS는 dmg를 열어 줌
  - 서명 키가 없는 빌드·지원 안 하는 OS는 [받으러 가기]만
  - `eve-net`에 넘겨주기(redirect) 따라가기와 파일 받기 추가 (GitHub 릴리스 파일은 다른 서버로 넘겨준다)
  - `tools/make-update-key.sh`로 키를 만들고, `cargo run -p eve-update --example verify`로 서명을 확인할 수 있다
- **문서**: 공개용 README(기능·설치와 첫 실행 경고 넘기기·개인정보·단축키·빌드·릴리스 방법), `CONTRIBUTING.md`, `SECURITY.md`,
  `docs/THIRD_PARTY.md`(크레이트 858개 라이선스 목록, `tools/third_party.py`). 모두 허용형 라이선스이거나 허용형을 고를 수 있다
- **팔레트**: "업데이트 확인", "Eve 정보"(버전·라이선스·자동 확인 켬/끔)

### 확인한 것
- 단위 시험: `eve-update` 5개(버전 비교, 릴리스 해석, 서명·해시 — 목록을 한 글자만 바꿔도 거절, 흉내 GitHub 서버), `eve-net` 넘겨주기
- openssl로 만든 Ed25519 서명을 앱 코드가 맞다고 확인하고, 바꾼 목록은 거절하는 것 (CI 서명 단계와 같은 명령)
- 실제 앱: 흉내 GitHub 서버(v0.2.0) → 업데이트 카드, "Eve 정보" 카드
- 리눅스 tar.gz 만들기, 버전·CHANGELOG 꺼내기

### 아직
- 저장소가 비공개인 동안에는 업데이트 확인이 조용히 넘어간다 (공개하면 바로 동작)
- 코드 서명 인증서(Windows)·Apple 개발자 계정(공증)이 없어 첫 실행 경고가 뜬다 — README에 넘기는 방법을 적음
- 실제 설치·업데이트는 첫 태그 릴리스 때 Windows·macOS에서 확인해야 한다 (CI는 설치 파일을 만드는 데까지)
- macOS는 Apple Silicon용만 (Intel Mac은 필요하면 추가)
