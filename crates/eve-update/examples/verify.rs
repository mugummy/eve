//! 릴리스 서명 확인 도구: `cargo run -p eve-update --example verify -- SHA256SUMS SHA256SUMS.sig <공개 키 16진수>`
//! CI가 만든 서명이 앱이 확인하는 방식과 맞는지 볼 때 쓴다.

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let [sums, sig, key] = &a[..] else {
        eprintln!("사용법: verify <SHA256SUMS> <SHA256SUMS.sig> <공개 키 16진수>");
        std::process::exit(2);
    };
    let sums = std::fs::read(sums).expect("SHA256SUMS 읽기");
    let sig = std::fs::read_to_string(sig).expect("서명 읽기");
    let key: [u8; 32] = eve_update::from_hex(key).and_then(|k| k.try_into().ok()).expect("공개 키는 16진수 64글자");
    if eve_update::verify_sums(&sums, sig.trim(), &key) {
        println!("서명이 맞습니다");
    } else {
        println!("서명이 맞지 않습니다");
        std::process::exit(1);
    }
}
