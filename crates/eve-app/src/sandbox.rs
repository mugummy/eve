//! Linux 크로미움 샌드박스 확인 (계획 2 Task 10).
//!
//! 크롬 엔진은 웹 페이지를 샌드박스에 가둔다. Linux에서는 (1) 사용자 네임스페이스나 (2) setuid `chrome-sandbox`가 필요하다.
//! 둘 다 없으면 샌드박스 없이 돌지 않고, 설치 방법을 알려 주고 끝낸다 (보안을 조용히 끄지 않는다).

use std::path::Path;

/// 샌드박스를 쓸 수 없을 때 보여 줄 안내 (설치 폴더의 `install-sandbox.sh`)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // Linux에서만 쓴다
pub fn sandbox_help(dir: &Path) -> String {
    format!(
        "Eve는 웹 페이지를 크로미움 샌드박스에 가둬 실행합니다. 이 컴퓨터에서는 샌드박스를 쓸 수 없어 시작하지 않았습니다.\n\
         한 번만 다음을 실행해 주세요:\n\n    sudo sh {}\n",
        dir.join("install-sandbox.sh").display()
    )
}

/// 사용자 네임스페이스를 쓸 수 있는가: Debian식 `unprivileged_userns_clone`(0이면 막힘),
/// Ubuntu 24.04의 `apparmor_restrict_unprivileged_userns`(1이면 막힘)
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // Linux에서만 쓴다
pub fn userns_allowed(debian_clone: Option<&str>, apparmor_restrict: Option<&str>) -> bool {
    debian_clone.is_none_or(|v| v.trim() != "0") && apparmor_restrict.is_none_or(|v| v.trim() != "1")
}

/// setuid root인 `chrome-sandbox`가 실행 파일 옆에 있는가
#[cfg(target_os = "linux")]
fn suid_helper(dir: &Path) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    std::fs::metadata(dir.join("chrome-sandbox")).is_ok_and(|m| m.uid() == 0 && m.permissions().mode() & 0o4000 != 0)
}

/// 샌드박스를 쓸 수 있으면 `None`, 아니면 안내 글. Linux 밖에서는 늘 `None`
pub fn check() -> Option<String> {
    #[cfg(target_os = "linux")]
    {
        let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
        let read = |p: &str| std::fs::read_to_string(p).ok();
        let userns = userns_allowed(
            read("/proc/sys/kernel/unprivileged_userns_clone").as_deref(),
            read("/proc/sys/kernel/apparmor_restrict_unprivileged_userns").as_deref(),
        );
        if !userns && !suid_helper(&dir) {
            return Some(sandbox_help(&dir));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    // 샌드박스 안내는 Linux에서만 쓴다 (경로 구분자가 /)
    #[cfg(target_os = "linux")]
    #[test]
    fn sandbox_message_names_install_script() {
        let m = sandbox_help(Path::new("/opt/eve"));
        assert!(m.contains("/opt/eve/install-sandbox.sh"), "{m}");
        assert!(m.contains("sudo"), "{m}");
    }

    #[test]
    fn userns_flags_are_read() {
        // Debian식 스위치가 0이면 막힘, Ubuntu AppArmor 제한이 1이면 막힘
        assert!(!userns_allowed(Some("0"), None));
        assert!(!userns_allowed(None, Some("1")));
        assert!(userns_allowed(Some("1"), Some("0")));
        assert!(userns_allowed(None, None));
    }
}
