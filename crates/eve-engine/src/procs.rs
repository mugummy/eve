//! 엔진의 프로세스 목록과 메모리 (브라우저·렌더러·GPU·유틸리티).
//!
//! 메모리는 `eve-memory`의 비공유(private) 메모리를 쓴다. 공유 메모리를 프로세스마다 더하면 크게 부풀기 때문이다.
//! 종류는 크로미움 하위 프로세스의 명령줄 `--type=…`로 가른다.

use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProcKind {
    Browser,
    Renderer,
    Gpu,
    Utility,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProcInfo {
    pub pid: u32,
    pub kind: ProcKind,
    pub private_bytes: u64,
    /// 실행 파일 이름 (진단용)
    pub exe: String,
}

/// 명령줄로 프로세스 종류를 정한다
pub fn kind_of(cmdline: &[&str]) -> ProcKind {
    match cmdline.iter().find_map(|a| a.strip_prefix("--type=")) {
        None => ProcKind::Browser,
        Some("renderer") => ProcKind::Renderer,
        Some("gpu-process") => ProcKind::Gpu,
        Some("utility") => ProcKind::Utility,
        Some(_) => ProcKind::Other,
    }
}

/// 부모의 명령줄까지 보고 종류를 정한다. 리눅스에서 렌더러는 zygote가 복제해 명령줄이 `--type=zygote` 그대로 남으므로,
/// 샌드박스 zygote가 복제한 자식은 렌더러, 샌드박스 없는 zygote(`--no-zygote-sandbox`)의 자식은 기타로 본다
pub fn kind_in_tree(cmdline: &[&str], parent: Option<&[&str]>) -> ProcKind {
    let own = kind_of(cmdline);
    let is_zygote = |c: &[&str]| c.contains(&"--type=zygote");
    match parent {
        Some(p) if is_zygote(cmdline) && is_zygote(p) => {
            if p.contains(&"--no-zygote-sandbox") {
                ProcKind::Other
            } else {
                ProcKind::Renderer
            }
        }
        _ => own,
    }
}

/// 명령줄을 인자 목록으로. 크롬처럼 명령줄을 공백으로 이은 문자열 하나로 바꿔 쓴 프로세스는 공백으로 나눈다
pub fn split_cmdline(cmd: &[String]) -> Vec<&str> {
    match cmd {
        [one] if one.contains(' ') => one.split_whitespace().collect(),
        _ => cmd.iter().map(String::as_str).collect(),
    }
}

pub fn total_private(procs: &[ProcInfo]) -> u64 {
    procs.iter().map(|p| p.private_bytes).sum()
}

/// `root`와 그 자손 프로세스 전체. 재는 사이에 끝난 프로세스는 빠진다
pub fn process_tree(root: u32) -> Vec<ProcInfo> {
    let mut sys = System::new();
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always),
    );
    let cmd_of = |pid: u32| -> Vec<String> {
        sys.process(Pid::from_u32(pid))
            .map(|p| p.cmd().iter().map(|s| s.to_string_lossy().into_owned()).collect())
            .unwrap_or_default()
    };
    let mut out = Vec::new();
    // (pid, 부모 명령줄)
    let mut stack: Vec<(u32, Option<Vec<String>>)> = vec![(root, None)];
    while let Some((pid, parent)) = stack.pop() {
        let Ok(mem) = eve_memory::measure(pid) else { continue };
        let cmd = cmd_of(pid);
        let args = split_cmdline(&cmd);
        let parent_args: Option<Vec<&str>> = parent.as_ref().map(|p| split_cmdline(p));
        let kind = if pid == root { ProcKind::Browser } else { kind_in_tree(&args, parent_args.as_deref()) };
        let exe = sys.process(Pid::from_u32(pid)).map(|p| p.name().to_string_lossy().into_owned()).unwrap_or_default();
        out.push(ProcInfo { pid, kind, private_bytes: mem.private_bytes, exe });
        for c in eve_memory::children(pid).unwrap_or_default() {
            stack.push((c, Some(cmd.clone())));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_from_cmdline() {
        assert_eq!(kind_of(&["eve", "--type=renderer", "--x"]), ProcKind::Renderer);
        assert_eq!(kind_of(&["eve", "--type=gpu-process"]), ProcKind::Gpu);
        assert_eq!(
            kind_of(&["eve", "--type=utility", "--utility-sub-type=network.mojom.NetworkService"]),
            ProcKind::Utility
        );
        assert_eq!(kind_of(&["eve", "--type=zygote"]), ProcKind::Other);
        assert_eq!(kind_of(&["eve"]), ProcKind::Browser);
    }

    #[test]
    fn zygote_children_are_renderers_on_linux() {
        let zygote = ["eve", "--type=zygote", "--no-sandbox"];
        let unsandboxed = ["eve", "--type=zygote", "--no-zygote-sandbox"];
        // 리눅스에서 렌더러는 zygote가 복제해 명령줄이 zygote 그대로 남는다
        assert_eq!(kind_in_tree(&zygote, Some(&zygote)), ProcKind::Renderer);
        assert_eq!(kind_in_tree(&unsandboxed, Some(&unsandboxed)), ProcKind::Other);
        assert_eq!(kind_in_tree(&zygote, Some(&["eve"])), ProcKind::Other);
        assert_eq!(kind_in_tree(&["eve", "--type=renderer"], Some(&["eve"])), ProcKind::Renderer);
    }

    #[test]
    fn single_string_cmdline_is_split() {
        // 크롬은 하위 프로세스의 명령줄을 공백으로 이은 문자열 하나로 바꿔 쓴다 (setproctitle)
        let one = vec!["/opt/google/chrome/chrome --type=renderer --enable-features=x".to_string()];
        assert_eq!(kind_of(&split_cmdline(&one)), ProcKind::Renderer);
        let many = vec!["eve".to_string(), "--type=gpu-process".to_string()];
        assert_eq!(kind_of(&split_cmdline(&many)), ProcKind::Gpu);
    }

    #[test]
    fn total_sums() {
        let p = [
            ProcInfo { pid: 1, kind: ProcKind::Browser, private_bytes: 10, exe: String::new() },
            ProcInfo { pid: 2, kind: ProcKind::Renderer, private_bytes: 5, exe: String::new() },
        ];
        assert_eq!(total_private(&p), 15);
    }

    #[test]
    fn own_process_is_in_tree() {
        let me = std::process::id();
        let t = process_tree(me);
        assert!(t.iter().any(|p| p.pid == me && p.kind == ProcKind::Browser && p.private_bytes > 0));
    }
}
