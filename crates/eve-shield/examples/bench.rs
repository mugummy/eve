//! 필터 엔진 크기·속도 측정: cargo run --release -p eve-shield --example bench -- <목록 파일>...
use std::time::Instant;

use adblock::Engine;
use adblock::lists::{FilterSet, ParseOptions};
use adblock::request::Request;

fn private_mb() -> u64 {
    eve_memory::measure(std::process::id()).map(|m| m.private_bytes / (1024 * 1024)).unwrap_or(0)
}

fn main() {
    let files: Vec<String> = std::env::args().skip(1).collect();
    let before = private_mb();
    let t = Instant::now();
    let mut set = FilterSet::new(false);
    let mut texts = Vec::new();
    for f in &files {
        texts.push(std::fs::read_to_string(f).expect("목록"));
    }
    for t in texts {
        set.add_filter_list(t, ParseOptions::default());
    }
    let engine = Engine::new_with_filter_set(set);
    let build = t.elapsed();
    eve_memory::release_free_memory();
    let after = private_mb();
    let t = Instant::now();
    let bytes = engine.serialize();
    let ser = t.elapsed();
    println!(
        "엔진 만들기 {build:?}, 메모리 +{} MB (앞 {before} MB, 뒤 {after} MB), 직렬화 {} KB ({ser:?})",
        after - before,
        bytes.len() / 1024
    );

    let t = Instant::now();
    let mut e2 = Engine::default();
    e2.deserialize(&bytes).expect("역직렬화");
    println!("역직렬화 {:?}", t.elapsed());

    let cases = [
        ("https://www.googletagmanager.com/gtm.js?id=x", "https://news.example/", "script"),
        ("https://pagead2.googlesyndication.com/pagead/js/adsbygoogle.js", "https://news.example/", "script"),
        ("https://www.google-analytics.com/analytics.js", "https://news.example/", "script"),
        ("https://news.example/static/app.js", "https://news.example/", "script"),
        ("https://upload.wikimedia.org/wikipedia/commons/a.png", "https://ko.wikipedia.org/", "image"),
        ("https://securepubads.g.doubleclick.net/tag/js/gpt.js", "https://news.example/", "script"),
    ];
    for (u, src, ty) in cases {
        let r = Request::new(u, src, ty, "GET").expect("요청");
        let res = engine.check_network_request(&r);
        println!("  {:5} {u}", if res.should_block() { "차단" } else { "통과" });
    }
    let r = Request::new("https://news.example/static/app.js", "https://news.example/", "script", "GET").unwrap();
    let t = Instant::now();
    for _ in 0..100_000 {
        std::hint::black_box(engine.check_network_request(&r));
    }
    println!("검사 1회 평균 {:?}", t.elapsed() / 100_000);
    let c = engine.url_cosmetic_resources("https://news.example/");
    println!("요소 숨기기 선택자 {}개", c.hide_selectors.len());
}
