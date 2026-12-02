//! 측정 도구: 크롬 엔진(CEF)으로 화면 없이 페이지를 열고 스크린샷·메모리·영상 지표를 잰다 (CI 측정용).
//!
//! ```text
//! probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]
//! probe memory <url>... [--settle-ms N] [--size WxH] → JSON
//! probe memory-of <pid>                            → JSON (다른 브라우저의 프로세스 트리)
//! probe video <page-url> [--seconds N]             → JSON (tests/pages/video.html 이 채운 값)
//! probe eval <url> <js> [--seconds N]              → JSON (페이지를 열고 N초 뒤 스크립트 결과)
//! ```
//! CEF 파일은 `CEF_PATH` (없으면 실행 파일 옆).

use std::collections::BTreeMap;

use std::time::Duration;

use eve_engine::cef_backend::subprocess_dispatch;
use eve_engine::headless::{Headless, config};
use eve_engine::procs::{self, ProcKind};
use eve_engine::*;

fn start() -> Headless {
    Headless::start(config()).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    })
}

/// 열지 못하면 끝낸다
fn open(pr: &mut Headless, url: &str, size: (u32, u32)) -> PageId {
    pr.open(url, size).unwrap_or_else(|e| {
        eprintln!("{e}");
        std::process::exit(1)
    })
}

fn usage() -> ! {
    eprintln!("사용: probe screenshot <url> <out.png> [--size WxH] [--wait-ms N]");
    eprintln!("      probe memory <url>... [--settle-ms N] [--size WxH] [--until-title T]");
    eprintln!("      probe memory-of <pid>");
    eprintln!("      probe video <page-url> [--seconds N]");
    eprintln!("      probe eval <url> <js> [--seconds N]");
    std::process::exit(2);
}

/// `--이름 값` 옵션을 떼어 내고 나머지 인자를 돌려준다
fn split_opts(args: &[String]) -> (Vec<String>, BTreeMap<String, String>) {
    let mut rest = vec![];
    let mut opts = BTreeMap::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if let Some(k) = a.strip_prefix("--") {
            opts.insert(k.to_string(), it.next().cloned().unwrap_or_default());
        } else {
            rest.push(a.clone());
        }
    }
    (rest, opts)
}

fn num(opts: &BTreeMap<String, String>, k: &str, default: u64) -> u64 {
    opts.get(k).and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// 프로세스 트리의 비공유 메모리를 JSON으로
fn memory_json(root: u32, tabs: usize) -> serde_json::Value {
    let tree = procs::process_tree(root);
    let mut by_kind: BTreeMap<&str, f64> = BTreeMap::new();
    let mut counts: BTreeMap<&str, u32> = BTreeMap::new();
    for p in &tree {
        let k = match p.kind {
            ProcKind::Browser => "Browser",
            ProcKind::Renderer => "Renderer",
            ProcKind::Gpu => "Gpu",
            ProcKind::Utility => "Utility",
            ProcKind::Other => "Other",
        };
        *by_kind.entry(k).or_default() += p.private_bytes as f64 / 1048576.0;
        *counts.entry(k).or_default() += 1;
    }
    let round = |v: f64| (v * 10.0).round() / 10.0;
    let mut sorted: Vec<&procs::ProcInfo> = tree.iter().collect();
    sorted.sort_by_key(|p| std::cmp::Reverse(p.private_bytes));
    let list: Vec<serde_json::Value> = sorted
        .iter()
        .map(|p| serde_json::json!([format!("{:?}", p.kind), p.exe, round(p.private_bytes as f64 / 1048576.0)]))
        .collect();
    serde_json::json!({
        "tabs": tabs,
        "processes": tree.len(),
        "total_private_mb": round(procs::total_private(&tree) as f64 / 1048576.0),
        "by_kind": by_kind.into_iter().map(|(k, v)| (k, round(v))).collect::<BTreeMap<_, _>>(),
        "counts": counts,
        // 진단: 프로세스마다 종류·실행 파일·MB (큰 것부터)
        "list": list,
    })
}

fn screenshot(args: &[String]) {
    let (rest, opts) = split_opts(args);
    let [url, out] = rest.as_slice() else { usage() };
    let size = opts
        .get("size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((960, 540));
    let mut pr = start();
    let p = open(&mut pr, url, size);
    pr.pump_for(Duration::from_millis(num(&opts, "wait-ms", 1000)));
    match pr.screenshot(p, size) {
        Some((rgba, width, height)) => {
            image::save_buffer(out, &rgba, width, height, image::ColorType::Rgba8).unwrap_or_else(|e| {
                eprintln!("PNG 저장 실패: {e}");
                std::process::exit(1)
            });
            println!("{out} {width}x{height}");
        }
        _ => {
            eprintln!("화면을 받지 못했습니다");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn memory(args: &[String]) {
    let (urls, opts) = split_opts(args);
    if urls.is_empty() {
        usage();
    }
    let mut pr = start();
    let size = opts
        .get("size")
        .and_then(|s| s.split_once('x'))
        .and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?)))
        .unwrap_or((1280, 800));
    // 크롬과 같은 방법: 탭을 기다리지 않고 차례로 열고(새 탭이 앞, 이전 탭은 뒤로), 마지막 탭을 연 뒤 같은 시간만큼 둔다
    let mut pages: Vec<PageId> = vec![];
    for u in &urls {
        if let Some(prev) = pages.last() {
            pr.hide(*prev);
        }
        pages.push(pr.create(u, size));
        pr.pump_for(Duration::from_millis(200));
    }
    let settle = Duration::from_millis(num(&opts, "settle-ms", 3000));
    match opts.get("until-title") {
        // 페이지가 이 제목을 달면 (결과를 보냈다는 뜻) 기다림을 일찍 끝낸다. settle-ms는 최대 시간
        Some(t) => pr.pump_until_title(t, settle),
        None => pr.pump_for(settle),
    }
    let mut out = memory_json(std::process::id(), urls.len());
    // 화면이 어느 경로로 왔는지 (GPU 공유 텍스처 / CPU): 측정이 앱과 같은 경로인지 확인한다
    let mut frames = (0, 0, 0);
    for p in &pages {
        let st = pr.e.frame_stats(*p);
        frames = (frames.0 + st.gpu_frames, frames.1 + st.cpu_frames, frames.2 + st.import_failures);
    }
    let l = pr.loop_stats();
    out["frames"] = serde_json::json!({
        "gpu": frames.0, "cpu": frames.1, "import_failures": frames.2,
        "begin_frames": l.begin_frames, "pump_ms": l.pump_ms, "frame_ms": l.frame_ms,
        "wait_ms": l.wait_ms, "late_max_ms": l.late_max_ms, "elapsed_ms": l.elapsed_ms,
    });
    println!("{out}");
    pr.finish();
}

fn memory_of(args: &[String]) {
    let [pid] = args else { usage() };
    let pid: u32 = pid.parse().unwrap_or_else(|_| usage());
    println!("{}", memory_json(pid, 0));
}

fn video(args: &[String]) {
    // SAFETY: 엔진을 시작하기 전, 스레드가 하나뿐일 때 설정한다
    unsafe { std::env::set_var("EVE_AUTOPLAY", "1") };
    let (rest, opts) = split_opts(args);
    let [url] = rest.as_slice() else { usage() };
    let mut pr = start();
    let p = open(&mut pr, url, (1280, 720));
    pr.pump_for(Duration::from_secs(num(&opts, "seconds", 8)));
    match pr.eval(p, "window.__eveVideo") {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("측정값을 읽지 못했습니다: {e}");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn eval_cmd(args: &[String]) {
    let (rest, opts) = split_opts(args);
    let [url, js] = rest.as_slice() else { usage() };
    let mut pr = start();
    let p = open(&mut pr, url, (1280, 800));
    pr.pump_for(Duration::from_secs(num(&opts, "seconds", 0)));
    match pr.eval(p, js) {
        Ok(v) => println!("{v}"),
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(1);
        }
    }
    pr.finish();
}

fn main() {
    if let Some(code) = subprocess_dispatch() {
        std::process::exit(code);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((cmd, rest)) = args.split_first() else { usage() };
    match cmd.as_str() {
        "screenshot" => screenshot(rest),
        "memory" => memory(rest),
        "memory-of" => memory_of(rest),
        "video" => video(rest),
        "eval" => eval_cmd(rest),
        _ => usage(),
    }
}
