//! OS 엔진이 지원하는 저작권 보호(DRM) 방식을 묻는 시험 페이지.
//! 로그인 없이 알 수 있는 데까지만: 브라우저가 그 방식으로 키를 받을 준비가 되는지(EME `requestMediaKeySystemAccess`)

use serde_json::Value;

/// 시험 결과
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Probe {
    /// 마이크로소프트 PlayReady (Windows 엣지 엔진)
    pub playready: bool,
    /// 구글 Widevine
    pub widevine: bool,
    /// 애플 FairPlay (macOS 사파리 엔진)
    pub fairplay: bool,
    /// 보안 페이지(EME를 쓸 수 있는 조건)로 열렸는가
    pub secure: bool,
}

impl Probe {
    pub fn line(&self) -> String {
        let b = |v: bool| if v { "yes" } else { "no" };
        format!(
            "osweb: playready={} widevine={} fairplay={} secure={}",
            b(self.playready),
            b(self.widevine),
            b(self.fairplay),
            b(self.secure)
        )
    }
}

/// 결과를 `window.ipc.postMessage`로 보내는 페이지
pub const PROBE_HTML: &str = r#"<!doctype html><meta charset="utf-8"><title>Eve DRM</title><body>Eve DRM 확인
<script>
const v = [{ contentType: 'video/mp4; codecs="avc1.42E01E"' }];
const a = [{ contentType: 'audio/mp4; codecs="mp4a.40.2"' }];
const cenc = [{ initDataTypes: ['cenc'], videoCapabilities: v, audioCapabilities: a }];
async function has(key, cfg) {
  if (!navigator.requestMediaKeySystemAccess) return false;
  try { await navigator.requestMediaKeySystemAccess(key, cfg); return true; } catch (e) { return false; }
}
(async () => {
  const legacy = !!(window.WebKitMediaKeys && WebKitMediaKeys.isTypeSupported && WebKitMediaKeys.isTypeSupported('com.apple.fps.1_0', 'video/mp4'));
  const r = {
    playready: (await has('com.microsoft.playready.recommendation', cenc)) || (await has('com.microsoft.playready', cenc)),
    widevine: await has('com.widevine.alpha', cenc),
    fairplay: legacy || (await has('com.apple.fps', [{ initDataTypes: ['sinf'], videoCapabilities: v }])),
    secure: !!window.isSecureContext,
  };
  window.ipc.postMessage(JSON.stringify(r));
})();
</script>"#;

/// 페이지가 보낸 결과를 읽는다
pub fn parse(msg: &str) -> Option<Probe> {
    let v: Value = serde_json::from_str(msg).ok()?;
    let b = |k: &str| v.get(k).and_then(Value::as_bool);
    Some(Probe {
        playready: b("playready")?,
        widevine: b("widevine")?,
        fairplay: b("fairplay")?,
        secure: b("secure").unwrap_or(false),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_probe_result() {
        let p = parse(r#"{"playready":true,"widevine":false,"fairplay":false,"secure":true}"#).unwrap();
        assert_eq!(p, Probe { playready: true, widevine: false, fairplay: false, secure: true });
        assert_eq!(p.line(), "osweb: playready=yes widevine=no fairplay=no secure=yes");
        assert!(parse("garbage").is_none());
        assert!(parse(r#"{"playready":true}"#).is_none());
    }

    #[test]
    fn page_posts_through_ipc() {
        assert!(PROBE_HTML.contains("window.ipc.postMessage"));
    }
}
