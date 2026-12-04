//! Eve 실행 파일.
//!
//! ```text
//! eve [주소]                                  창을 열고 페이지를 보여준다
//! eve --screenshot out.png [옵션] 주소         창 없이 페이지를 그려 PNG로 저장한다
//! eve --measure [옵션] 주소                    창 없이 페이지를 열고 프로세스별 메모리를 잰다
//! eve --smoke 주소                             창을 열어 페이지가 그려지는지 확인하고 끝낸다 (시험용)
//!
//! 옵션: --size 1280x800  --timeout 30  --profile 폴더
//! ```

mod cli;
mod downloads;
mod drag_search;
mod glass;
mod look;
mod media;
mod notes;
mod osprobe;
mod reader;
mod reveal;
mod sandbox;
mod settings;
mod site;
mod tabs;
mod themefile;
mod window;

use std::process::ExitCode;
use std::time::Duration;

use eve_engine::cef_backend::subprocess_dispatch;
use eve_engine::headless::{Headless, config};
use eve_engine::procs::{self, ProcKind};

fn main() -> ExitCode {
    // OS 엔진 확인은 크롬 엔진을 쓰지 않는다: 크롬 엔진을 불러오기 전에 (macOS에서 앱 번들 밖에서도 돌게).
    // 크롬 엔진 하위 프로세스는 이 플래그를 받지 않는다
    if std::env::args().skip(1).any(|a| a == "--os-probe")
        && let Ok(cli::Args { command: cli::Command::OsProbe, profile, .. }) = cli::parse(std::env::args().skip(1))
    {
        return osprobe::run(profile);
    }
    // 크롬 엔진이 이 실행 파일을 렌더러·GPU 프로세스로 다시 띄운 경우 (가장 먼저 해야 한다)
    if let Some(code) = subprocess_dispatch() {
        return ExitCode::from(code.clamp(0, 255) as u8);
    }

    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };

    match args.command {
        cli::Command::Version => {
            println!("Eve {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        cli::Command::Help => {
            println!("{}", cli::USAGE);
            ExitCode::SUCCESS
        }
        cli::Command::OsProbe => osprobe::run(args.profile.clone()),
        cli::Command::Window { url } => window_or_fail(window::run(url, args.profile.clone(), window::Mode::Window)),
        cli::Command::Smoke { url } => {
            window_or_fail(window::run(Some(url), args.profile.clone(), window::Mode::Smoke))
        }
        cli::Command::Video { url } => {
            window_or_fail(window::run(Some(url), args.profile.clone(), window::Mode::Video))
        }
        cli::Command::Screenshot { url, out } => {
            let mut h = match Headless::start(config()) {
                Ok(h) => h,
                Err(e) => return fail(e),
            };
            let shot = h
                .open(&url, args.size)
                .map(|p| {
                    h.pump_for(Duration::from_secs(1));
                    h.screenshot(p, args.size)
                })
                .and_then(|s| s.ok_or_else(|| "화면을 받지 못했습니다".to_string()));
            h.finish();
            match shot {
                Ok((rgba, w, hh)) => match image::save_buffer(&out, &rgba, w, hh, image::ColorType::Rgba8) {
                    Ok(()) => {
                        println!("저장했습니다: {} ({w}×{hh})", out.display());
                        ExitCode::SUCCESS
                    }
                    Err(e) => fail(format!("이미지를 저장하지 못했습니다: {e}")),
                },
                Err(e) => fail(e),
            }
        }
        cli::Command::Measure { url } => {
            let mut h = match Headless::start(config()) {
                Ok(h) => h,
                Err(e) => return fail(e),
            };
            let opened = h.open(&url, args.size);
            if opened.is_ok() {
                h.pump_for(Duration::from_secs(args.timeout_secs.min(3)));
            }
            let tree = procs::process_tree(std::process::id());
            h.finish();
            if let Err(e) = opened {
                return fail(e);
            }
            println!("주소: {url}");
            for p in &tree {
                let kind = match p.kind {
                    ProcKind::Browser => "앱(브라우저)",
                    ProcKind::Renderer => "렌더러",
                    ProcKind::Gpu => "GPU",
                    ProcKind::Utility => "유틸리티",
                    ProcKind::Other => "기타",
                };
                println!("  pid {:>7}  {kind:<10} 비공유 {:>9}", p.pid, eve_memory::format_bytes(p.private_bytes));
            }
            println!(
                "합계 (비공유): {}  · 프로세스 {}개",
                eve_memory::format_bytes(procs::total_private(&tree)),
                tree.len()
            );
            ExitCode::SUCCESS
        }
    }
}

fn fail(e: impl std::fmt::Display) -> ExitCode {
    eprintln!("{e}");
    ExitCode::FAILURE
}

fn window_or_fail(r: Result<(), Box<dyn std::error::Error>>) -> ExitCode {
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(format!("창: {e}")),
    }
}
