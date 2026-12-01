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
