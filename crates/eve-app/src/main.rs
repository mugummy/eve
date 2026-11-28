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
mod keyutils;
mod look;
mod settings;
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
        cli::Command::Measure { url } => {
            let mut report = None;
            let me = std::process::id();
            let result = servo_backend::load_then(&request(url.clone()), Duration::from_secs(2), || {
                report = Some(eve_memory::measure_tree(me));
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
