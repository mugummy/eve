"""사용한 크레이트와 라이선스 목록(docs/THIRD_PARTY.md)을 만든다. 실행: python3 tools/third_party.py"""
import collections, json, subprocess

meta = json.loads(subprocess.check_output(["cargo", "metadata", "--format-version", "1", "--locked"]))
ours = {p["id"] for p in meta["packages"] if p["source"] is None}
deps = sorted((p for p in meta["packages"] if p["id"] not in ours), key=lambda p: (p["name"], p["version"]))
by_license = collections.Counter(p.get("license") or "(파일 참고)" for p in deps)
lines = [
    "# 사용한 라이브러리와 라이선스",
    "",
    "Eve(MPL-2.0)가 쓰는 Rust 크레이트 목록입니다. `python3 tools/third_party.py`로 다시 만듭니다.",
    "각 크레이트의 라이선스 전문은 그 저장소(또는 crates.io의 소스)에 있습니다.",
    "",
    "## 크롬 엔진 (CEF·Chromium)",
    "",
    "Eve는 웹 엔진으로 Chromium Embedded Framework(CEF, BSD-3-Clause)와 그 안의 Chromium(BSD-3-Clause와 여러 오픈소스",
    "라이선스)을 함께 배포합니다. 설치 파일에 CEF의 `LICENSE.txt`와 Chromium의 라이선스 목록(`CREDITS.html`)을 넣습니다.",
    "H.264·AAC 코덱이 든 빌드는 코덱 특허 조건이 따로 있습니다 (`docs/superpowers/specs/2026-12-01-eve-next-design.md` 8).",
    "",
    "## OS 엔진 탭",
    "",
    "DRM 영상 사이트는 OS에 이미 깔린 엔진(Windows WebView2·macOS WKWebView)으로 엽니다. 엔진 자체는 OS의 것이라 배포하지 않습니다.",
    "Windows 빌드에는 `webview2-com-sys`에 든 마이크로소프트 WebView2 SDK의 로더(`WebView2LoaderStatic.lib`)가 들어갑니다.",
    "이 로더는 WebView2 SDK 라이선스(BSD 3-Clause 형식)로 재배포할 수 있습니다.",
    "",
    "## 위험한 사이트 목록",
    "",
    "위험한 사이트 경고는 [malware-filter](https://gitlab.com/malware-filter)의 공개 호스트 목록(악성 코드: urlhaus-filter,",
    "피싱: phishing-filter)을 실행 중에 받아 이 컴퓨터에서만 확인합니다. 목록은 저장소·설치 파일에 넣지 않으며,",
    "각 목록의 라이선스와 원본 출처(URLhaus·OpenPhish·PhishTank 등)는 그 저장소에 적혀 있습니다.",
    "",
    f"크레이트 {len(deps)}개",
    "",
    "## 라이선스별 개수",
    "",
    "| 라이선스 | 개수 |",
    "|---|---|",
]
lines += [f"| {lic} | {n} |" for lic, n in by_license.most_common()]
lines += ["", "## 목록", "", "| 크레이트 | 버전 | 라이선스 | 저장소 |", "|---|---|---|---|"]
for p in deps:
    repo = p.get("repository") or ""
    lines.append(f"| {p['name']} | {p['version']} | {p.get('license') or '(파일 참고)'} | {repo} |")
open("docs/THIRD_PARTY.md", "w").write("\n".join(lines) + "\n")
print(len(deps), "개")
for lic, n in by_license.most_common():
    print(n, lic)
