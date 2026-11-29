//! Eve 실행 파일.
//!
//! ```text
//! eve [주소]                                  창을 열고 페이지를 보여준다
//! eve --screenshot out.png [옵션] 주소         창 없이 페이지를 그려 PNG로 저장한다
//! eve --measure [옵션] 주소                    창 없이 페이지를 열고 프로세스별 메모리를 잰다
//!
//! 옵션: --size 1280x800  --timeout 30  --single-process  --lean
//! ```

mod cli;
mod glass;
mod keyutils;
mod look;
mod settings;
mod site;
mod tabs;
mod window;

use std::process::ExitCode;
use std::time::Duration;

use eve_engine::servo_backend;
use eve_engine::{CaptureRequest, EngineOptions, MemoryProfile, ProcessModel};

fn main() -> ExitCode {
    // Servo가 웹 콘텐츠 프로세스로 이 실행 파일을 다시 띄운 경우
    if servo_backend::run_content_process_if_requested() {
        return ExitCode::SUCCESS;
    }

    let args = match cli::parse(std::env::args().skip(1)) {
        Ok(a) => a,
        Err(msg) => {
            eprintln!("{msg}\n\n{}", cli::USAGE);
            return ExitCode::from(2);
        }
    };

    let options = EngineOptions {
        process_model: if args.single_process { ProcessModel::SingleProcess } else { ProcessModel::MultiProcess },
        memory: if args.lean { MemoryProfile::Lean } else { MemoryProfile::Default },
    };
    let request = |url: String| CaptureRequest {
        url,
        width: args.size.0,
        height: args.size.1,
        timeout: Duration::from_secs(args.timeout_secs),
        options: options.clone(),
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
        cli::Command::Window { url } => match window::run(url, args.profile.clone(), options) {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("창을 열지 못했습니다: {e}");
                ExitCode::FAILURE
            }
        },
        cli::Command::Screenshot { url, out } => match servo_backend::capture(&request(url)) {
            Ok(img) => match img.save(&out) {
                Ok(()) => {
                    println!("저장했습니다: {} ({}×{})", out.display(), img.width(), img.height());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("이미지를 저장하지 못했습니다: {e}");
                    ExitCode::FAILURE
                }
            },
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        },
        cli::Command::Measure { url, detail } => {
            let mut report = None;
            let me = std::process::id();
            let mut breakdown = None;
            let result = servo_backend::load_then(&request(url.clone()), Duration::from_secs(2), |servo| {
                report = Some(eve_memory::measure_tree(me));
                if detail {
                    let slot = servo_backend::request_memory_report(servo);
                    let start = std::time::Instant::now();
                    while start.elapsed() < Duration::from_secs(10) {
                        servo.spin_event_loop();
                        if let Some(r) = slot.lock().ok().and_then(|mut g| g.take()) {
                            breakdown = Some(r);
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(10));
                    }
                }
            });
            if let Err(e) = result {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
            match report {
                Some(Ok(tree)) => {
                    println!("주소: {url}");
                    println!("프로세스 모델: {:?} · 메모리 성향: {:?}", options.process_model, options.memory);
                    for (i, p) in tree.processes.iter().enumerate() {
                        let role = if i == 0 { "앱(코어)" } else { "웹 콘텐츠" };
                        println!(
                            "  pid {:>7}  {:<10} 비공유 {:>9}  상주 {:>9}",
                            p.pid,
                            role,
                            eve_memory::format_bytes(p.private_bytes),
                            eve_memory::format_bytes(p.resident_bytes)
                        );
                    }
                    println!(
                        "합계 (비공유): {}  · 프로세스 {}개",
                        eve_memory::format_bytes(tree.total_private()),
                        tree.count()
                    );
                    if let Some(entries) = breakdown {
                        print_breakdown(&entries);
                    } else if detail {
                        eprintln!("Servo 메모리 보고서를 받지 못했습니다");
                    }
                    ExitCode::SUCCESS
                }
                Some(Err(e)) => {
                    eprintln!("메모리를 재지 못했습니다: {e}");
                    ExitCode::FAILURE
                }
                None => ExitCode::FAILURE,
            }
        }
    }
}

/// `--measure --report`: Servo가 스스로 잰 메모리 내역
fn print_breakdown(entries: &[eve_engine::MemoryEntry]) {
    let fmt = |b: u64| eve_memory::format_bytes(b);
    println!("\nServo 메모리 보고서 (명시적 할당, 경로 첫 부분별):");
    for (k, v) in eve_engine::summarize(entries).iter().take(15) {
        println!("  {:>9}  {k}", fmt(*v));
    }
    println!("\n페이지별:");
    for (k, v) in eve_engine::by_url(entries) {
        println!("  {:>9}  {k}", fmt(v));
    }
    println!("\n전체 측정값 (프로세스별):");
    for e in entries.iter().filter(|e| !e.explicit) {
        println!(
            "  pid {:>7}{}  {:>9}  {}",
            e.pid,
            if e.main_process { "*" } else { " " },
            fmt(e.bytes),
            e.path.join("/")
        );
    }
    println!("\n큰 항목 20개:");
    let mut big: Vec<&eve_engine::MemoryEntry> = entries.iter().filter(|e| e.explicit).collect();
    big.sort_by_key(|e| std::cmp::Reverse(e.bytes));
    for e in big.iter().take(20) {
        println!("  {:>9}  pid {:>7}  {}", fmt(e.bytes), e.pid, e.path.join("/"));
    }
}
