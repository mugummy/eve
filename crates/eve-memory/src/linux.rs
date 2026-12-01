use std::{fs, io};

use crate::{Pid, ProcessMemory};

fn kb_field(text: &str, key: &str) -> u64 {
    text.lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|rest| rest.trim().trim_end_matches("kB").trim().parse::<u64>().ok())
        .unwrap_or(0)
        * 1024
}

pub fn measure(pid: Pid) -> io::Result<ProcessMemory> {
    let rollup = fs::read_to_string(format!("/proc/{pid}/smaps_rollup"))?;
    let private = kb_field(&rollup, "Private_Clean:") + kb_field(&rollup, "Private_Dirty:");
    let resident = kb_field(&rollup, "Rss:");
    Ok(ProcessMemory { pid, private_bytes: private, resident_bytes: resident })
}

pub fn children(pid: Pid) -> io::Result<Vec<Pid>> {
    // /proc/<pid>/task/<tid>/children 은 커널 설정에 따라 없을 수 있어 stat의 부모 pid를 본다
    let mut out = Vec::new();
    for entry in fs::read_dir("/proc")?.flatten() {
        let Ok(child) = entry.file_name().to_string_lossy().parse::<Pid>() else { continue };
        let Ok(stat) = fs::read_to_string(format!("/proc/{child}/stat")) else { continue };
        // 형식: pid (comm) state ppid ... — comm 안에 공백·괄호가 있을 수 있어 마지막 ')' 뒤를 읽는다
        let Some(after) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
        let ppid = after.split_whitespace().nth(1).and_then(|v| v.parse::<Pid>().ok());
        if ppid == Some(pid) {
            out.push(child);
        }
    }
    Ok(out)
}

pub fn system_total() -> Option<u64> {
    let text = fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find(|l| l.starts_with("MemTotal:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(target_env = "gnu")]
unsafe extern "C" {
    fn malloc_trim(pad: usize) -> i32;
}

pub fn release_free_memory() {
    // SAFETY: glibc 함수. 인자 0은 "남길 여유 없음"이며 언제 불러도 안전하다
    #[cfg(target_env = "gnu")]
    unsafe {
        malloc_trim(0);
    }
}
