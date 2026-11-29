//! Windows 실행 파일에 아이콘과 버전 정보를 넣는다 (탐색기·작업 표시줄·설치 목록에 보인다).

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/eve.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut res = winresource::WindowsResource::new();
    res.set_icon("../../assets/icon/eve.ico");
    res.set("ProductName", "Eve");
    res.set("FileDescription", "Eve 브라우저");
    res.set("CompanyName", "Eve");
    res.set("LegalCopyright", "MPL-2.0");
    if let Err(e) = res.compile() {
        // 리소스 컴파일러가 없는 환경에서도 빌드는 되게 한다 (아이콘만 빠진다)
        println!("cargo:warning=실행 파일 아이콘을 넣지 못했습니다: {e}");
    }
}
