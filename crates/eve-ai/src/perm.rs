//! AI가 브라우저에서 할 수 있는 일의 범위 (권한).
//!
//! - 동작을 종류([`Act`])로 나누고, 종류마다 허용 / 묻기 / 막기([`Policy`])를 정한다
//! - **민감한 종류**(개인정보·비밀번호·결제)는 "허용"을 고를 수 없다: 늘 묻거나 막는다.
//!   "이 대화 동안 허용"도 민감한 종류에는 쓰이지 않는다 (매번 묻는다)
//! - 기본값: 읽기·이동·누르기·입력은 허용, 폼 보내기·메시지·삭제·탭 닫기·개인정보는 묻기, 비밀번호·결제는 막기
//! - AI를 아예 못 쓰게 할 사이트 목록 (은행 등). 그 사이트는 읽지도, 이동하지도 않는다
//! - 페이지를 AI에게 보낼 때 카드 번호·주민등록번호를 가린다 ([`mask_private`])

use std::collections::HashSet;

use serde_json::Value;

use crate::agent::Element;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Act {
    Read,
    Navigate,
    Click,
    Type,
    Submit,
    Send,
    Delete,
    CloseTab,
    Personal,
    Password,
    Payment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Policy {
    Allow,
    Ask,
    Block,
}

impl Policy {
    pub fn key(self) -> &'static str {
        match self {
            Policy::Allow => "allow",
            Policy::Ask => "ask",
            Policy::Block => "block",
        }
    }

    pub fn from_key(s: &str) -> Option<Policy> {
        match s {
            "allow" => Some(Policy::Allow),
            "ask" => Some(Policy::Ask),
            "block" => Some(Policy::Block),
            _ => None,
        }
    }
}

impl Act {
    pub const ALL: [Act; 11] = [
        Act::Read,
        Act::Navigate,
        Act::Click,
        Act::Type,
        Act::Submit,
        Act::Send,
        Act::Delete,
        Act::CloseTab,
        Act::Personal,
        Act::Password,
        Act::Payment,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Act::Read => "read",
            Act::Navigate => "navigate",
            Act::Click => "click",
            Act::Type => "type",
            Act::Submit => "submit",
            Act::Send => "send",
            Act::Delete => "delete",
            Act::CloseTab => "close_tab",
            Act::Personal => "personal",
            Act::Password => "password",
            Act::Payment => "payment",
        }
    }

    pub fn from_key(s: &str) -> Option<Act> {
        Act::ALL.into_iter().find(|a| a.key() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Act::Read => "페이지 읽기",
            Act::Navigate => "이동·탭 열기",
            Act::Click => "누르기",
            Act::Type => "글 입력",
            Act::Submit => "폼 보내기",
            Act::Send => "메시지 보내기·게시",
            Act::Delete => "삭제·탈퇴",
            Act::CloseTab => "탭 닫기",
            Act::Personal => "개인정보",
            Act::Password => "비밀번호·로그인",
            Act::Payment => "결제·송금",
        }
    }

    pub fn detail(self) -> &'static str {
        match self {
            Act::Read => "지금 페이지의 글과 버튼 목록을 읽습니다",
            Act::Navigate => "주소 이동, 새 탭, 탭 바꾸기, 뒤로, 스크롤",
            Act::Click => "링크·일반 버튼 누르기",
            Act::Type => "검색어 같은 일반 칸에 글 넣기",
            Act::Submit => "폼을 제출하는 버튼, 입력 뒤 Enter",
            Act::Send => "메시지·댓글·글 보내기, 게시하기",
            Act::Delete => "삭제·탈퇴·구독 취소처럼 되돌리기 어려운 동작",
            Act::CloseTab => "열려 있는 탭 닫기",
            Act::Personal => "이름·이메일·전화·주소·생년월일·주민번호 칸에 넣기",
            Act::Password => "비밀번호 칸에 넣기, 로그인 정보 보내기",
            Act::Payment => "카드 정보 입력, 결제·구매·주문·송금 버튼",
        }
    }

    /// 민감한 종류: "허용"을 고를 수 없고, 대화 동안 허용도 안 된다
    pub fn sensitive(self) -> bool {
        matches!(self, Act::Personal | Act::Password | Act::Payment)
    }

    pub fn default_policy(self) -> Policy {
        match self {
            Act::Read | Act::Navigate | Act::Click | Act::Type => Policy::Allow,
            Act::Submit | Act::Send | Act::Delete | Act::CloseTab | Act::Personal => Policy::Ask,
            Act::Password | Act::Payment => Policy::Block,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Permissions {
    policies: [Policy; 11],
    /// AI가 아예 다루지 않을 사이트 (호스트. 하위 도메인 포함)
    pub blocked_sites: Vec<String>,
    /// 페이지를 보낼 때 카드 번호·주민등록번호를 가린다
    pub mask_private: bool,
}

impl Default for Permissions {
    fn default() -> Self {
        Permissions { policies: Act::ALL.map(Act::default_policy), blocked_sites: Vec::new(), mask_private: true }
    }
}

fn idx(a: Act) -> usize {
    Act::ALL.iter().position(|x| *x == a).unwrap_or(0)
}

impl Permissions {
    pub fn policy(&self, a: Act) -> Policy {
        self.policies[idx(a)]
    }

    /// 정한다. 민감한 종류에 "허용"을 주면 "묻기"로 둔다
    pub fn set(&mut self, a: Act, p: Policy) {
        let p = if a.sensitive() && p == Policy::Allow { Policy::Ask } else { p };
        self.policies[idx(a)] = p;
    }

    pub fn site_blocked(&self, url: &str) -> bool {
        let host = host_of(url);
        !host.is_empty() && self.blocked_sites.iter().any(|b| host == *b || host.ends_with(&format!(".{b}")))
    }

    pub fn block_site(&mut self, host: &str) {
        let h = host.trim().trim_start_matches("www.").to_lowercase();
        if !h.is_empty() && !self.blocked_sites.contains(&h) {
            self.blocked_sites.push(h);
        }
    }

    pub fn unblock_site(&mut self, host: &str) {
        self.blocked_sites.retain(|b| b != host);
    }

    /// 설정 파일 줄 (`ai_perm.payment=block`, `ai_block_site=bank.com`, `ai_mask=false`). 기본값과 같은 것은 쓰지 않는다
    pub fn to_lines(&self) -> Vec<String> {
        let mut out: Vec<String> = Act::ALL
            .iter()
            .filter(|a| self.policy(**a) != a.default_policy())
            .map(|a| format!("ai_perm.{}={}", a.key(), self.policy(*a).key()))
            .collect();
        out.extend(self.blocked_sites.iter().map(|h| format!("ai_block_site={h}")));
        if !self.mask_private {
            out.push("ai_mask=false".into());
        }
        out
    }

    /// 설정 파일 한 줄. 알아들었으면 true
    pub fn apply_line(&mut self, k: &str, v: &str) -> bool {
        if let Some(a) = k.strip_prefix("ai_perm.").and_then(Act::from_key) {
            if let Some(p) = Policy::from_key(v.trim()) {
                self.set(a, p);
            }
            return true;
        }
        match k {
            "ai_block_site" => {
                self.block_site(v);
                true
            }
            "ai_mask" => {
                self.mask_private = !matches!(v.trim(), "false" | "0" | "off" | "no");
                true
            }
            _ => false,
        }
    }
}

fn host_of(url: &str) -> String {
    let rest = url.split("://").nth(1).unwrap_or(url);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = host.rsplit('@').next().unwrap_or("");
    host.split(':').next().unwrap_or("").trim_start_matches("www.").to_lowercase()
}

const PAYMENT_WORDS: &[&str] = &[
    "결제",
    "구매",
    "주문",
    "송금",
    "이체",
    "충전",
    "후원",
    "카드",
    "pay",
    "checkout",
    "purchase",
    "buy",
    "order",
    "transfer",
    "donate",
    "subscribe",
    "billing",
    "card",
];
const DELETE_WORDS: &[&str] = &[
    "삭제",
    "지우기",
    "탈퇴",
    "해지",
    "구독 취소",
    "계정 닫기",
    "delete",
    "remove",
    "unsubscribe",
    "deactivate",
    "close account",
    "cancel subscription",
];
const SEND_WORDS: &[&str] =
    &["보내기", "전송", "게시", "등록", "작성 완료", "댓글", "send", "post", "publish", "reply", "tweet", "share"];
const PERSONAL_HINTS: &[&str] = &[
    "email",
    "e-mail",
    "mail",
    "phone",
    "tel",
    "mobile",
    "address",
    "addr",
    "zip",
    "postal",
    "birth",
    "bday",
    "ssn",
    "name",
    "이메일",
    "전화",
    "휴대",
    "연락처",
    "주소",
    "우편",
    "생년",
    "생일",
    "주민",
    "이름",
    "성명",
];
const PAYMENT_HINTS: &[&str] =
    &["card", "cc-", "cvc", "cvv", "expiry", "카드", "유효기간", "account", "계좌", "iban", "routing"];

fn has_any(text: &str, words: &[&str]) -> bool {
    let t = text.to_lowercase();
    words.iter().any(|w| t.contains(w))
}

/// 이 도구 호출은 어떤 종류의 동작인가 (여럿일 수 있다)
pub fn classify(tool: &str, input: &Value, el: Option<&Element>) -> Vec<Act> {
    let mut acts = Vec::new();
    let mut add = |a: Act| {
        if !acts.contains(&a) {
            acts.push(a);
        }
    };
    match tool {
        "read_page" | "list_tabs" => add(Act::Read),
        "navigate" | "open_tab" | "switch_tab" | "go_back" | "scroll" => add(Act::Navigate),
        "close_tab" => add(Act::CloseTab),
        "click" => {
            add(Act::Click);
            if let Some(e) = el {
                if e.submits {
                    add(Act::Submit);
                    if e.form_password {
                        add(Act::Password);
                    }
                    if e.form_payment {
                        add(Act::Payment);
                    }
                    if e.form_personal {
                        add(Act::Personal);
                    }
                }
                if has_any(&e.text, PAYMENT_WORDS) {
                    add(Act::Payment);
                }
                if has_any(&e.text, DELETE_WORDS) {
                    add(Act::Delete);
                }
                if has_any(&e.text, SEND_WORDS) {
                    add(Act::Send);
                }
            }
        }
        "type_text" => {
            add(Act::Type);
            if input.get("submit").and_then(Value::as_bool).unwrap_or(false) {
                add(Act::Submit);
                if el.is_some_and(|e| e.form_password) {
                    add(Act::Password);
                }
            }
            if let Some(e) = el {
                let hint = format!("{} {} {}", e.autocomplete, e.hint, e.text);
                if e.password || e.autocomplete.contains("password") {
                    add(Act::Password);
                }
                if e.autocomplete.starts_with("cc-") || has_any(&hint, PAYMENT_HINTS) {
                    add(Act::Payment);
                }
                if matches!(e.kind.as_str(), "email" | "tel") || has_any(&hint, PERSONAL_HINTS) {
                    add(Act::Personal);
                }
            }
            let text = input.get("text").and_then(Value::as_str).unwrap_or("");
            if has_card_number(text) {
                add(Act::Payment);
            }
            if has_rrn(text) || looks_like_email(text) || looks_like_phone(text) {
                add(Act::Personal);
            }
        }
        _ => {}
    }
    acts
}

/// 결정: 종류들 중 가장 엄한 것을 따른다. "이 대화 동안 허용"한 종류는 묻지 않는다 (민감한 것은 예외)
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub policy: Policy,
    /// 묻거나 막은 이유가 된 종류들
    pub acts: Vec<Act>,
}

impl Decision {
    /// 민감한 종류가 들어 있는가 (확인 카드를 더 눈에 띄게, "대화 동안 허용" 숨김)
    pub fn sensitive(&self) -> bool {
        self.acts.iter().any(|a| a.sensitive())
    }

    pub fn labels(&self) -> String {
        self.acts.iter().map(|a| a.label()).collect::<Vec<_>>().join(" · ")
    }
}

pub fn decide(perms: &Permissions, acts: &[Act], session: &HashSet<Act>) -> Decision {
    let mut worst = Policy::Allow;
    let mut why = Vec::new();
    for &a in acts {
        let mut p = perms.policy(a);
        if p == Policy::Ask && !a.sensitive() && session.contains(&a) {
            p = Policy::Allow;
        }
        if p > Policy::Allow {
            why.push(a);
        }
        worst = worst.max(p);
    }
    // 막는 경우엔 막은 종류만 남긴다
    if worst == Policy::Block {
        why.retain(|a| perms.policy(*a) == Policy::Block);
    }
    Decision { policy: worst, acts: why }
}

fn digits_only(s: &str) -> String {
    s.chars().filter(|c| c.is_ascii_digit()).collect()
}

fn luhn(d: &str) -> bool {
    let mut sum = 0;
    for (i, c) in d.chars().rev().enumerate() {
        let mut n = c.to_digit(10).unwrap_or(0);
        if i % 2 == 1 {
            n *= 2;
            if n > 9 {
                n -= 9;
            }
        }
        sum += n;
    }
    sum % 10 == 0
}

/// 숫자·공백·하이픈으로 된 덩어리를 찾아 (시작, 끝) 바이트 위치로
fn number_runs(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    let mut last_digit_end = 0;
    for (i, c) in text.char_indices() {
        if c.is_ascii_digit() {
            if start.is_none() {
                start = Some(i);
            }
            last_digit_end = i + 1;
        } else if (c == ' ' || c == '-') && start.is_some() {
            continue;
        } else if let Some(s) = start.take() {
            out.push((s, last_digit_end));
        }
    }
    if let Some(s) = start {
        out.push((s, last_digit_end));
    }
    out
}

fn is_card(run: &str) -> bool {
    let d = digits_only(run);
    (13..=19).contains(&d.len()) && luhn(&d)
}

fn is_rrn(run: &str) -> bool {
    let d = digits_only(run);
    d.len() == 13 && matches!(d.as_bytes()[6], b'1'..=b'4') && {
        let m: u32 = d[2..4].parse().unwrap_or(0);
        let day: u32 = d[4..6].parse().unwrap_or(0);
        (1..=12).contains(&m) && (1..=31).contains(&day)
    }
}

pub fn has_card_number(text: &str) -> bool {
    number_runs(text).iter().any(|&(s, e)| is_card(&text[s..e]))
}

pub fn has_rrn(text: &str) -> bool {
    number_runs(text).iter().any(|&(s, e)| is_rrn(&text[s..e]))
}

fn looks_like_email(t: &str) -> bool {
    t.split_whitespace().any(|w| {
        let (a, b) = w.split_once('@').unwrap_or(("", ""));
        !a.is_empty() && b.contains('.') && !b.ends_with('.')
    })
}

fn looks_like_phone(t: &str) -> bool {
    number_runs(t).iter().any(|&(s, e)| {
        let d = digits_only(&t[s..e]);
        (d.starts_with("01") && (10..=11).contains(&d.len())) || (d.starts_with('0') && (9..=11).contains(&d.len()))
    })
}

/// 카드 번호·주민등록번호를 가린다 (페이지 글을 AI에게 보내기 전에)
pub fn mask_private(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    for (s, e) in number_runs(text) {
        let run = &text[s..e];
        let repl = if is_rrn(run) {
            Some("[주민등록번호 가림]")
        } else if is_card(run) {
            Some("[카드 번호 가림]")
        } else {
            None
        };
        if let Some(r) = repl {
            out.push_str(&text[at..s]);
            out.push_str(r);
            at = e;
        }
    }
    out.push_str(&text[at..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn el(text: &str) -> Element {
        Element { tag: "button".into(), text: text.into(), ..Default::default() }
    }

    #[test]
    fn defaults_are_careful() {
        let p = Permissions::default();
        assert_eq!(p.policy(Act::Read), Policy::Allow);
        assert_eq!(p.policy(Act::Submit), Policy::Ask);
        assert_eq!(p.policy(Act::Personal), Policy::Ask);
        assert_eq!(p.policy(Act::Password), Policy::Block);
        assert_eq!(p.policy(Act::Payment), Policy::Block);
        assert!(p.mask_private);
    }

    #[test]
    fn sensitive_can_never_be_always_allowed() {
        let mut p = Permissions::default();
        p.set(Act::Payment, Policy::Allow);
        assert_eq!(p.policy(Act::Payment), Policy::Ask);
        p.set(Act::Click, Policy::Block);
        assert_eq!(p.policy(Act::Click), Policy::Block);
        // 대화 동안 허용도 민감한 종류에는 안 먹는다
        let session: HashSet<Act> = [Act::Payment, Act::Submit].into();
        let d = decide(&p, &[Act::Click, Act::Submit], &session);
        assert_eq!(d.policy, Policy::Block);
        p.set(Act::Click, Policy::Allow);
        assert_eq!(decide(&p, &[Act::Click, Act::Submit], &session).policy, Policy::Allow);
        assert_eq!(decide(&p, &[Act::Payment], &session).policy, Policy::Ask);
    }

    #[test]
    fn clicks_are_classified() {
        let none = json!({});
        assert_eq!(classify("click", &none, Some(&el("다음 페이지"))), vec![Act::Click]);
        let mut b = el("로그인");
        b.submits = true;
        b.form_password = true;
        assert_eq!(classify("click", &none, Some(&b)), vec![Act::Click, Act::Submit, Act::Password]);
        assert!(classify("click", &none, Some(&el("지금 결제하기"))).contains(&Act::Payment));
        assert!(classify("click", &none, Some(&el("Place order"))).contains(&Act::Payment));
        assert!(classify("click", &none, Some(&el("회원 탈퇴"))).contains(&Act::Delete));
        assert!(classify("click", &none, Some(&el("댓글 등록"))).contains(&Act::Send));
    }

    #[test]
    fn typing_is_classified_by_field_and_text() {
        let t = |text: &str, e: Element| classify("type_text", &json!({"index": 1, "text": text}), Some(&e));
        let plain = Element { tag: "input".into(), kind: "search".into(), ..Default::default() };
        assert_eq!(t("rust servo", plain.clone()), vec![Act::Type]);
        let pw = Element { tag: "input".into(), kind: "password".into(), password: true, ..Default::default() };
        assert!(t("x", pw).contains(&Act::Password));
        let cc = Element { tag: "input".into(), autocomplete: "cc-number".into(), ..Default::default() };
        assert!(t("1", cc).contains(&Act::Payment));
        let mail = Element { tag: "input".into(), kind: "email".into(), ..Default::default() };
        assert!(t("a", mail).contains(&Act::Personal));
        let named = Element { tag: "input".into(), hint: "휴대폰 번호".into(), ..Default::default() };
        assert!(t("a", named).contains(&Act::Personal));
        // 일반 칸이라도 글이 카드 번호·주민번호·이메일·전화면
        assert!(t("4111 1111 1111 1111", plain.clone()).contains(&Act::Payment));
        assert!(t("900101-1234567", plain.clone()).contains(&Act::Personal));
        assert!(t("me@example.com", plain.clone()).contains(&Act::Personal));
        assert!(t("010-1234-5678", plain.clone()).contains(&Act::Personal));
        let sub = classify("type_text", &json!({"index": 1, "text": "q", "submit": true}), Some(&plain));
        assert_eq!(sub, vec![Act::Type, Act::Submit]);
    }

    #[test]
    fn decision_lists_reasons() {
        let p = Permissions::default();
        let d = decide(&p, &[Act::Click, Act::Submit, Act::Personal], &HashSet::new());
        assert_eq!(d.policy, Policy::Ask);
        assert_eq!(d.acts, vec![Act::Submit, Act::Personal]);
        assert!(d.sensitive());
        assert_eq!(d.labels(), "폼 보내기 · 개인정보");
        let d = decide(&p, &[Act::Click, Act::Submit, Act::Payment], &HashSet::new());
        assert_eq!(d.policy, Policy::Block);
        assert_eq!(d.acts, vec![Act::Payment]);
    }

    #[test]
    fn blocked_sites_include_subdomains() {
        let mut p = Permissions::default();
        p.block_site("www.mybank.com");
        assert!(p.site_blocked("https://mybank.com/login"));
        assert!(p.site_blocked("https://online.mybank.com/"));
        assert!(!p.site_blocked("https://notmybank.com/"));
        p.unblock_site("mybank.com");
        assert!(!p.site_blocked("https://mybank.com/"));
    }

    #[test]
    fn settings_lines_round_trip() {
        let mut p = Permissions::default();
        assert!(p.to_lines().is_empty());
        p.set(Act::Click, Policy::Ask);
        p.set(Act::Payment, Policy::Ask);
        p.block_site("bank.test");
        p.mask_private = false;
        let mut q = Permissions::default();
        for l in p.to_lines() {
            let (k, v) = l.split_once('=').unwrap();
            assert!(q.apply_line(k, v));
        }
        assert_eq!(p, q);
        assert!(!q.apply_line("other", "x"));
        // 파일을 고쳐 민감한 것을 허용으로 해도 묻기로
        q.apply_line("ai_perm.password", "allow");
        assert_eq!(q.policy(Act::Password), Policy::Ask);
    }

    #[test]
    fn masking_hides_cards_and_rrn_only() {
        let t = "카드 4111-1111-1111-1111, 주민 900101-1234567, 주문번호 2026112912345, 전화 010-1234-5678";
        let m = mask_private(t);
        assert_eq!(m, "카드 [카드 번호 가림], 주민 [주민등록번호 가림], 주문번호 2026112912345, 전화 010-1234-5678");
        assert_eq!(mask_private("가격 12,000원"), "가격 12,000원");
    }
}
