use std::{io, mem};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::ProcessStatus::{
    GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};

use crate::{Pid, ProcessMemory};

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub fn measure(pid: Pid) -> io::Result<ProcessMemory> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let h = Handle(h);
        let mut c: PROCESS_MEMORY_COUNTERS_EX2 = mem::zeroed();
        c.cb = mem::size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32;
        if GetProcessMemoryInfo(h.0, &mut c as *mut _ as *mut PROCESS_MEMORY_COUNTERS, c.cb) == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ProcessMemory {
            pid,
            private_bytes: c.PrivateWorkingSetSize as u64,
            resident_bytes: c.WorkingSetSize as u64,
        })
    }
}

pub fn children(pid: Pid) -> io::Result<Vec<Pid>> {
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let snap = Handle(snap);
        let mut e: PROCESSENTRY32W = mem::zeroed();
        e.dwSize = mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut out = Vec::new();
        if Process32FirstW(snap.0, &mut e) != 0 {
            loop {
                if e.th32ParentProcessID == pid && e.th32ProcessID != pid {
                    out.push(e.th32ProcessID);
                }
                if Process32NextW(snap.0, &mut e) == 0 {
                    break;
                }
            }
        }
        Ok(out)
    }
}
