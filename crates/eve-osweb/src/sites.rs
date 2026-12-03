//! 서명(VMP)이 없는 크롬 엔진에서 재생을 거부하는 OTT. 이 사이트에 들어가면 그 탭을 OS 엔진으로 연다

/// 주소의 호스트가 이 도메인이거나 그 하위 도메인
const DRM_SITES: &[&str] = &[
    "netflix.com",
    "disneyplus.com",
    "tving.com",
    "wavve.com",
    "coupangplay.com",
    "primevideo.com",
    "watcha.com",
    "laftel.net",
    "tv.apple.com",
    "max.com",
    "paramountplus.com",
];

pub fn drm_site(host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    DRM_SITES.iter().any(|d| h == *d || h.strip_suffix(d).is_some_and(|p| p.ends_with('.')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_domain_and_subdomains_only() {
        assert!(drm_site("netflix.com"));
        assert!(drm_site("www.netflix.com"));
        assert!(drm_site("WWW.Disneyplus.com."));
        assert!(drm_site("tv.apple.com"));
        assert!(!drm_site("apple.com"));
        assert!(!drm_site("netflix.com.evil.test"));
        assert!(!drm_site("notnetflix.com"));
        assert!(!drm_site("youtube.com"));
    }
}
