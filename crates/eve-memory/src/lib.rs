//! Eve 메모리 측정.
//!
//! 프로세스마다 **비공유(private) 메모리**를 잰다. 여러 프로세스가 함께 쓰는 공유 메모리를
//! 프로세스마다 더하면 실제보다 30~40% 크게 나오기 때문이다 (`docs/architecture.md` 4장).
//!
//! | OS | 값 |
//! |---|---|
//! | Linux | `/proc/<pid>/smaps_rollup`의 Private_Clean + Private_Dirty, 참고로 Pss·Rss |
//! | Windows | `PROCESS_MEMORY_COUNTERS_EX2.PrivateWorkingSetSize` |
//! | macOS | `proc_pid_rusage`의 `ri_phys_footprint` (활동 모니터의 "메모리" 값과 같음) |

use std::io;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as imp;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as imp;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as imp;

pub type Pid = u32;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ProcessMemory {
    pub pid: Pid,
    /// 이 프로세스만 쓰는 메모리. 합계를 낼 때는 이 값을 더한다.
    pub private_bytes: u64,
    /// 공유 메모리를 포함한 상주 메모리 (참고용)
    pub resident_bytes: u64,
}

/// 한 프로세스의 메모리.
pub fn measure(pid: Pid) -> io::Result<ProcessMemory> {
    imp::measure(pid)
}

/// 컴퓨터의 전체 RAM (메모리 예산 기본값 = 25%에 쓴다)
pub fn system_total() -> Option<u64> {
    imp::system_total()
}

/// 해제했지만 할당기가 쥐고 있는 메모리를 OS에 돌려준다 (탭을 재운 뒤 부른다).
/// Linux(glibc) `malloc_trim`, macOS `malloc_zone_pressure_relief`, Windows `HeapCompact`.
/// 돌려줄 것이 없으면 아무 일도 하지 않는다.
pub fn release_free_memory() {
    imp::release_free_memory()
}

/// 바로 아래 자식 프로세스 목록 (Servo 콘텐츠 프로세스를 찾는 데 쓴다).
pub fn children(pid: Pid) -> io::Result<Vec<Pid>> {
    imp::children(pid)
}

/// 프로세스와 그 자손 전체.
#[derive(Clone, Debug, Default)]
pub struct TreeMemory {
    pub processes: Vec<ProcessMemory>,
}

impl TreeMemory {
    pub fn total_private(&self) -> u64 {
        self.processes.iter().map(|p| p.private_bytes).sum()
    }
    pub fn count(&self) -> usize {
        self.processes.len()
    }
}

/// `root`와 모든 자손 프로세스를 잰다. 재는 사이에 끝난 프로세스는 건너뛴다.
pub fn measure_tree(root: Pid) -> io::Result<TreeMemory> {
    let mut out = TreeMemory { processes: vec![measure(root)?] };
    let mut stack = children(root)?;
    while let Some(pid) = stack.pop() {
        if let Ok(m) = measure(pid) {
            out.processes.push(m);
            stack.extend(children(pid).unwrap_or_default());
        }
    }
    Ok(out)
}

/// 사람이 읽기 좋은 크기 (예: "182 MB", "1.2 GB").
pub fn format_bytes(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    let mb = bytes as f64 / MB;
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else if mb >= 10.0 {
        format!("{mb:.0} MB")
    } else {
        format!("{mb:.1} MB")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn system_total_is_plausible() {
        let t = system_total().expect("RAM 크기");
        assert!(t > 256 * 1024 * 1024 && t < 64 * 1024 * 1024 * 1024 * 1024, "{t}");
    }

    #[test]
    fn release_is_safe_to_call() {
        let v: Vec<Vec<u8>> = (0..64).map(|_| vec![1u8; 256 * 1024]).collect();
        drop(v);
        release_free_memory();
        release_free_memory();
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_bytes(5 * 1024 * 1024 + 300_000), "5.3 MB");
        assert_eq!(format_bytes(182 * 1024 * 1024), "182 MB");
        assert_eq!(format_bytes(1229 * 1024 * 1024), "1.2 GB");
    }

    #[test]
    fn measures_self() {
        let me = measure(std::process::id()).expect("measure self");
        assert!(me.private_bytes > 0);
        assert!(me.resident_bytes >= me.private_bytes);
    }

    #[test]
    fn finds_child_process() {
        // 잠깐 살아 있는 자식 프로세스를 띄워 트리에 잡히는지 본다
        #[cfg(windows)]
        let mut child = std::process::Command::new("cmd").args(["/C", "ping -n 3 127.0.0.1 >NUL"]).spawn().unwrap();
        #[cfg(not(windows))]
        let mut child = std::process::Command::new("sleep").arg("2").spawn().unwrap();
        let tree = measure_tree(std::process::id()).unwrap();
        let found = tree.processes.iter().any(|p| p.pid == child.id());
        child.kill().ok();
        child.wait().ok();
        assert!(found, "child {} not in {:?}", child.id(), tree.processes.iter().map(|p| p.pid).collect::<Vec<_>>());
        assert!(tree.total_private() >= tree.processes[0].private_bytes);
    }
}
