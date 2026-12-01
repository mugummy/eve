//! Windows 실행 파일에 아이콘과 버전 정보를 넣는다 (탐색기·작업 표시줄·설치 목록에 보인다).
//! Linux 실행 파일은 옆 폴더의 크롬 엔진 라이브러리를 찾게 한다.

fn main() {
    println!("cargo:rerun-if-changed=../../assets/icon/eve.ico");
    // Linux: 크롬 엔진(libcef.so)을 실행 파일 옆에서 찾는다 (설치 파일은 둘을 같은 폴더에 둔다)
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("linux") {
        println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN");
    }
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
