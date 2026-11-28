use std::{io, mem};

use crate::{Pid, ProcessMemory};

pub fn measure(pid: Pid) -> io::Result<ProcessMemory> {
    unsafe {
        let mut info: libc::rusage_info_v2 = mem::zeroed();
        let r =
            libc::proc_pid_rusage(pid as i32, libc::RUSAGE_INFO_V2, &mut info as *mut _ as *mut libc::rusage_info_t);
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(ProcessMemory {
            pid,
            private_bytes: info.ri_phys_footprint,
            resident_bytes: info.ri_resident_size.max(info.ri_phys_footprint),
        })
    }
}

pub fn children(pid: Pid) -> io::Result<Vec<Pid>> {
    unsafe {
        let mut buf = vec![0 as libc::pid_t; 256];
        let n = libc::proc_listchildpids(
            pid as i32,
            buf.as_mut_ptr() as *mut libc::c_void,
            (buf.len() * mem::size_of::<libc::pid_t>()) as i32,
        );
        if n < 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(n as usize);
        Ok(buf.into_iter().filter(|&p| p > 0).map(|p| p as Pid).collect())
    }
}
