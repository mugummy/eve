"""tools/bench/compare.py 의 판정·표 만들기 시험: python3 -m unittest tools/bench/test_compare.py"""
import json
import os
import sys
import unittest
from unittest import mock

sys.path.insert(0, os.path.dirname(__file__))
import compare  # noqa: E402
import crash_report  # noqa: E402


class Verdict(unittest.TestCase):
    def test_more_memory_than_chrome_with_10_tabs_fails(self):
        eve = {"memory": {"10": {"total_private_mb": 900}}, "video": {}}
        chrome = {"memory": {"10": {"total_private_mb": 800}}, "video": {}}
        problems = compare.verdict(eve, chrome)
        self.assertEqual(len(problems), 1)
        self.assertIn("탭 10개", problems[0])

    def test_dropped_frames_allowed_up_to_one_percent_more(self):
        eve = {"memory": {}, "video": {"h264": {"dropped": 11, "total": 1000}}}
        chrome = {"memory": {}, "video": {"h264": {"dropped": 1, "total": 1000}}}
        self.assertEqual(compare.verdict(eve, chrome), [])  # 1.1% vs 0.1% → +1.0%p, 경계 허용
        eve["video"]["h264"]["dropped"] = 30
        self.assertEqual(len(compare.verdict(eve, chrome)), 1)

    def test_video_that_does_not_play_fails(self):
        eve = {"memory": {}, "video": {"h264": {"dropped": 0, "total": 0, "error": "4: "}}}
        chrome = {"memory": {}, "video": {"h264": {"dropped": 0, "total": 600}}}
        self.assertIn("재생되지 않음", compare.verdict(eve, chrome)[0])

    def test_24p_pacing_is_judged_against_chrome(self):
        eve = {"memory": {}, "video": {"h264_24p": {"dropped": 0, "total": 240, "frames": {"gap_ms_sd": 9.0}}}}
        chrome = {"memory": {}, "video": {"h264_24p": {"dropped": 0, "total": 240, "frames": {"gap_ms_sd": 2.0}}}}
        self.assertTrue(any("간격" in p for p in compare.verdict(eve, chrome)))
        eve["video"]["h264_24p"]["frames"]["gap_ms_sd"] = 3.9
        self.assertEqual(compare.verdict(eve, chrome), [], "2ms까지는 같은 것으로 본다")

    def test_video_page_reports_gap_spread(self):
        self.assertIn("gap_ms_sd", (compare.PAGES / "video.html").read_text(encoding="utf-8"))

    def test_24p_clip_is_made_at_24_frames_per_second(self):
        args, name, _ = compare.VIDEOS["h264_24p"]
        self.assertEqual(name, "t264_24.mp4")
        self.assertEqual(compare.input_rate(args), "24")
        self.assertEqual(compare.input_rate(compare.VIDEOS["h264"][0]), "60")

    def test_missing_chrome_numbers_are_not_failures(self):
        eve = {"memory": {"1": {"total_private_mb": 150}}, "video": {}}
        self.assertEqual(compare.verdict(eve, {"memory": {}, "video": {}}), [])


class ChromeTabs(unittest.TestCase):
    def test_new_tab_url_quotes_the_page(self):
        u = compare.new_tab_url(9222, "https://ko.wikipedia.org/wiki/Rust?a=1&b=2")
        self.assertEqual(u, "http://127.0.0.1:9222/json/new?https%3A//ko.wikipedia.org/wiki/Rust%3Fa%3D1%26b%3D2")

    def test_zero_memory_is_not_a_win(self):
        # 크롬 측정이 실패해 0이 나오면 판정에서 빼야 한다 (Eve가 '졌다'고 잘못 보지 않게)
        eve = {"memory": {"10": {"total_private_mb": 300}}, "video": {}}
        chrome = {"memory": {"10": {"total_private_mb": 0.0}}, "video": {}}
        self.assertEqual(compare.verdict(eve, chrome), [])


class ChromeArgs(unittest.TestCase):
    def test_chrome_uses_same_viewport_as_eve(self):
        args = compare.chrome_args("/c", "/p", 9000, sandbox=True)
        self.assertIn(f"--window-size={compare.VIEW[0]},{compare.VIEW[1]}", args)
        self.assertNotIn("--no-sandbox", args)
        self.assertIn("--no-sandbox", compare.chrome_args("/c", "/p", 9000, sandbox=False))

    def test_macos_chrome_does_not_wait_for_keychain(self):
        # macOS CI: 새 프로필의 크롬이 키체인 허락을 기다리느라 페이지를 아예 요청하지 않았다
        with mock.patch.object(compare.platform, "system", return_value="Darwin"):
            self.assertIn("--use-mock-keychain", compare.chrome_args("/c", "/p", 9000, sandbox=True))
        with mock.patch.object(compare.platform, "system", return_value="Linux"):
            self.assertNotIn("--use-mock-keychain", compare.chrome_args("/c", "/p", 9000, sandbox=True))


class RealChrome(unittest.TestCase):
    def test_chrome_runs_windowed_like_users(self):
        # 화면 없는 크롬은 창 있는 크롬보다 메모리를 덜 써(그리기를 덜 한다) 비교 기준이 될 수 없다
        args = compare.chrome_args("/c", "/p", 9000, sandbox=True)
        self.assertFalse(any(a.startswith("--headless") for a in args))


class AppVideo(unittest.TestCase):
    def test_app_plays_the_page_in_a_real_window(self):
        self.assertEqual(compare.app_video_args("eve", "/p", "http://x/v.html"),
                         ["eve", "--profile", "/p", "--video", "http://x/v.html"])

    def test_video_verdict_uses_the_real_app_when_measured(self):
        probe = {"memory": {}, "video": {"h264": {"dropped": 300, "total": 600}}}
        app = {"memory": {}, "video": {"h264": {"dropped": 1, "total": 600}}}
        chrome = {"memory": {}, "video": {"h264": {"dropped": 1, "total": 600}}}
        self.assertEqual(compare.verdict(compare.judged_eve(probe, app), chrome), [])
        self.assertTrue(compare.verdict(compare.judged_eve(probe, None), chrome))


class DiagVideo(unittest.TestCase):
    def test_diag_runs_eve_with_extra_switches(self):
        env = compare.diag_env("disable-accelerated-video-decode", {"PATH": "/bin", "EVE_EXTRA_SWITCHES": "old"})
        self.assertEqual(env["EVE_EXTRA_SWITCHES"], "disable-accelerated-video-decode")
        self.assertEqual(env["PATH"], "/bin")

    def test_diag_can_set_an_environment_variable(self):
        env = compare.diag_env("env:EVE_PROBE_CPU=1", {"PATH": "/bin"})
        self.assertEqual(env["EVE_PROBE_CPU"], "1")
        self.assertNotIn("EVE_EXTRA_SWITCHES", env)

    def test_empty_diag_switches_mean_defaults(self):
        self.assertNotIn("EVE_EXTRA_SWITCHES", compare.diag_env("", {"EVE_EXTRA_SWITCHES": "old"}))


class Viewport(unittest.TestCase):
    def test_eve_uses_chromes_real_viewport(self):
        # 창 있는 크롬은 탭·주소창을 빼고 페이지가 그려진다. Eve도 그 크기로 열어야 같은 양을 불러온다
        args = compare.eve_memory_args("probe", ["a", "b"], 15000, (1280, 600))
        self.assertEqual(args, ["probe", "memory", "a", "b", "--settle-ms", "15000", "--size", "1280x600"])

    def test_viewport_page_reports_inner_size(self):
        html = (compare.PAGES / "viewport.html").read_text(encoding="utf-8")
        self.assertIn("innerWidth", html)
        self.assertIn("report", html)


class MissingResults(unittest.TestCase):
    def test_missing_viewport_is_an_error_not_a_default(self):
        # 크롬이 결과를 못 보내면 기본값으로 조용히 넘어가지 말고 알린다 (Windows에서 그렇게 놓쳤다)
        with self.assertRaises(RuntimeError):
            compare.viewport_from(None)
        self.assertEqual(compare.viewport_from({"w": 1280, "h": 600}), (1280, 600))


class Fairness(unittest.TestCase):
    def test_chrome_does_not_announce_headless(self):
        args = compare.chrome_args("/c", "/p", 9000, sandbox=True)
        ua = [a for a in args if a.startswith("--user-agent=")]
        self.assertEqual(len(ua), 1)
        self.assertNotIn("Headless", ua[0])
        self.assertIn("Chrome/158", ua[0])

    def test_video_urls_have_no_raw_quotes_or_spaces(self):
        # Windows 명령줄에서 깨지지 않게
        for url in compare.video_urls("http://127.0.0.1:1", "k", 5).values():
            self.assertNotIn('"', url)
            self.assertNotIn(" ", url)
            self.assertIn("type=video%2F", url)


class Table(unittest.TestCase):
    def test_table_has_rows_for_each_target(self):
        res = {
            "Eve (CEF)": {"memory": {"1": {"total_private_mb": 150.0}}, "video": {"h264": {"dropped": 2, "total": 600, "first_frame_ms": 120}}},
            "Chrome": {"memory": {"1": {"total_private_mb": 210.5}}, "video": {}},
        }
        t = compare.table(res)
        self.assertIn("| Eve (CEF) | 150.0 |", t)
        self.assertIn("| Chrome | 210.5 |", t)
        self.assertIn("2/600 (0.3%)", t)


class Rounds(unittest.TestCase):
    def test_median_round_is_reported(self):
        runs = [{"total_private_mb": 1200.0, "n": "a"}, {"total_private_mb": 1000.0, "n": "b"}, {"total_private_mb": 1100.0, "n": "c"}]
        m = compare.median_run(runs)
        self.assertEqual(m["n"], "c")
        self.assertEqual(m["rounds"], [1200.0, 1000.0, 1100.0])

    def test_single_round_is_itself(self):
        m = compare.median_run([{"total_private_mb": 5.0}])
        self.assertEqual(m["total_private_mb"], 5.0)
        self.assertEqual(m["rounds"], [5.0])


class CrashReport(unittest.TestCase):
    def test_shows_reason_message_and_stack(self):
        body = {"procName": "probe Helper (GPU)", "termination": {"indicator": "Trace/BPT trap: 5"},
                "exception": {"type": "EXC_BREAKPOINT"}, "asi": {"Chromium Embedded Framework": ["Check failed: x"]},
                "usedImages": [{"name": "Chromium Embedded Framework"}], "faultingThread": 0,
                "threads": [{"frames": [{"imageIndex": 0, "imageOffset": 4096, "symbol": "f", "symbolLocation": 8}]}]}
        text = json.dumps({"app_name": "probe Helper (GPU)"}) + "\n" + json.dumps(body)
        out = crash_report.summary(text)
        self.assertIn("Check failed: x", out)
        self.assertIn("Chromium Embedded Framework", out)
        self.assertIn("+0x1000 f + 8", out)


class Waiting(unittest.TestCase):
    def test_eve_video_stops_when_page_reports(self):
        args = compare.eve_memory_args("probe", ["u"], 90000, (1280, 600), until_title=compare.DONE_TITLE)
        self.assertEqual(args[args.index("--until-title") + 1], "eve-bench:done")

    def test_video_page_reports_decode_time_per_frame(self):
        with open(os.path.join(os.path.dirname(__file__), "../../tests/pages/video.html"), encoding="utf-8") as f:
            html = f.read()
        self.assertIn("processingDuration", html)
        self.assertIn("decode_ms_avg", html)

    def test_video_page_sets_done_title(self):
        with open(os.path.join(os.path.dirname(__file__), "../../tests/pages/video.html"), encoding="utf-8") as f:
            self.assertIn(compare.DONE_TITLE, f.read())

    def test_decode_page_measures_software_decoding_speed(self):
        with open(os.path.join(os.path.dirname(__file__), "../../tests/pages/decode.html"), encoding="utf-8") as f:
            html = f.read()
        self.assertIn("VideoDecoder", html)
        self.assertIn("prefer-software", html)
        self.assertIn(compare.DONE_TITLE, html)

    def test_raw_h264_has_access_unit_delimiters(self):
        # decode.html은 접근 단위 구분자(AUD)로 프레임을 나눈다
        self.assertIn("aud=1", compare.RAW_H264[0])

    def test_memory_runs_do_not_stop_early(self):
        self.assertNotIn("--until-title", compare.eve_memory_args("probe", ["u"], 1000, (1, 1)))


if __name__ == "__main__":
    unittest.main()
