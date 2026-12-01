# 측정

Eve(크롬 엔진, CEF)와 크롬 158(Chrome for Testing)을 같은 조건으로 잰다. 계획: `docs/superpowers/plans/2026-12-01-cef-engine-foundation.md` Task 8.

- 실행: GitHub Actions의 **Bench** 워크플로(수동·매주 월요일). 결과 표는 실행 요약과 아티팩트 `bench-<os>`에 남는다
- 직접: `python3 tools/bench/compare.py --probe target/release/examples/probe --chrome <크롬> [--quick]`
- 메모리: 탭 1개·10개를 열고 마지막 탭만 보이게 둔 뒤, 프로세스 트리의 비공유(private) 메모리 합 (`eve-engine/src/procs.rs`)
- 영상: ffmpeg로 만든 H.264 1080p60, VP9 2160p60 시험 영상을 `tests/pages/video.html`로 재생 → 끊긴 프레임·첫 프레임 시간
- 판정(설계 9): Eve 탭 10개 메모리 ≤ 크롬, 영상 끊긴 프레임 비율 ≤ 크롬 + 1%p, 크롬이 재생하는 영상은 Eve도 재생. 하나라도 어기면 실패

## 알아 둘 것
- 화면 없는 크롬은 명령줄에 주소를 여럿 주면 끝난다(종료 코드 13). 첫 주소만 주고 나머지는 DevTools(`/json/new`)로 연다
- 크롬은 하위 프로세스 명령줄을 공백으로 이은 문자열 하나로 바꿔 쓴다 → 종류 판별 때 나눈다
- 리눅스에서 렌더러는 zygote가 복제해 명령줄이 `--type=zygote`로 남는다 → 샌드박스 zygote의 자식은 렌더러로 센다
- 공식 CEF(코덱 없음)로는 H.264가 재생되지 않는다. 코덱 빌드(`cef-158.0.6-codecs` 릴리스)가 생기면 자동으로 그것을 쓴다
- 프록시가 TLS를 가로채는 환경(일부 개발 컨테이너)에서는 사이트가 엔진마다 다르게 열려 실제 사이트 비교가 공정하지 않다. 숫자는 CI 것을 본다

## 개발 컨테이너에서 처음 잰 값 (참고용, 2026-12-01, 4코어·GPU 없음, 공식 CEF)
로컬 시험 페이지 3개: Eve 161 MB, 크롬 약 206 MB (크롬은 렌더러를 10개 띄움). 탭 1개(hello.html): Eve 143 MB, 크롬 174 MB.
