fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    // 圖示與版本資訊嵌進執行檔（檔案總管、工作列、Alt+Tab、內容頁）。
    println!("cargo:rerun-if-changed=resources/app.rc");
    println!("cargo:rerun-if-changed=resources/app.ico");
    let part = |name: &str| std::env::var(format!("CARGO_PKG_VERSION_{name}")).unwrap();
    let version = std::env::var("CARGO_PKG_VERSION").unwrap();
    let macros = [
        format!("VERSION_NUMBER={},{},{},0", part("MAJOR"), part("MINOR"), part("PATCH")),
        format!("VERSION_TEXT=\"{version}\""),
    ];
    embed_resource::compile("resources/app.rc", &macros).manifest_optional().unwrap();
}
