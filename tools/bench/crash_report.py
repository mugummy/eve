#!/usr/bin/env python3
"""macOS 충돌 보고서(.ips)에서 원인을 읽기 쉽게 뽑는다: 종료 이유, 앱이 남긴 메시지(asi), 죽은 스레드의 스택.
사용: python3 crash_report.py <파일.ips>"""
import json
import sys


def parse(text):
    """.ips는 첫 줄이 머리 JSON, 나머지가 본문 JSON"""
    head, _, body = text.partition("\n")
    return json.loads(head), json.loads(body)


def summary(text, frames=30):
    head, d = parse(text)
    out = [f"프로세스: {head.get('app_name') or d.get('procName')}",
           f"종료: {d.get('termination', {}).get('indicator')} · 예외 {d.get('exception', {}).get('type')}"]
    for name, msgs in (d.get("asi") or {}).items():
        out.append(f"메시지 ({name}): {' | '.join(msgs)}")
    images = d.get("usedImages", [])
    th = d.get("threads", [])[d.get("faultingThread", 0)] if d.get("threads") else {}
    for i, f in enumerate(th.get("frames", [])[:frames]):
        img = images[f["imageIndex"]] if 0 <= f.get("imageIndex", -1) < len(images) else {}
        sym = f.get("symbol", "")
        if sym and "symbolLocation" in f:
            sym += f" + {f['symbolLocation']}"
        out.append(f"  {i:2} {img.get('name', '?'):40} +{f.get('imageOffset', 0):#x} {sym}")
    return "\n".join(out)


if __name__ == "__main__":
    with open(sys.argv[1], encoding="utf-8", errors="replace") as fh:
        print(summary(fh.read()))
