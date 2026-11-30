// Windows：把圖示與版本資訊嵌進 .exe
fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "HomeDrop");
        res.set("FileDescription", "HomeDrop 區網檔案分享");
        res.set("CompanyName", "matt");
        res.set("LegalCopyright", "© matt");
        res.set("ProductVersion", env!("CARGO_PKG_VERSION"));
        if let Err(e) = res.compile() {
            println!("cargo:warning=無法嵌入圖示：{e}");
        }
    }
}
