//! 免安裝版（`.cargo/portable.toml`）的連結準備；一般建置什麼都不做。
//!
//! 預先編譯的 ONNX Runtime 以 /MD 編譯，會依賴 VCRUNTIME140.dll 與 MSVCP140.dll。免安裝版把兩者換成靜態函式庫：
//! 1. `portable/crt.cpp` 提供 C++ 串流類別成員的獨立定義，連結器會把 ONNX Runtime 的匯入改接到它們。
//! 2. 靜態的 C++ 標準函式庫 libcpmt.lib 帶有「只能和 /MT 的物件一起連結」的檢查指令。
//!    在輸出資料夾複製一份、只清掉這行指令；程式碼不變，Visual Studio 的原檔也不動。

use std::path::PathBuf;
use std::{env, fs};

const CHECK: &[u8] = b"/FAILIFMISMATCH:\"RuntimeLibrary=MT_StaticRelease\"";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=portable/crt.cpp");
    let is = |name: &str, value: &str| {
        env::var(name).is_ok_and(|v| v.split(',').any(|part| part == value))
    };
    if !is("CARGO_CFG_TARGET_ENV", "msvc") || !is("CARGO_CFG_TARGET_FEATURE", "crt-static") {
        return;
    }

    cc::Build::new()
        .cpp(true)
        .std("c++17")
        .flag("/utf-8")
        .flag("/EHsc")
        .file("portable/crt.cpp")
        .link_lib_modifier("+whole-archive")
        .compile("piculet_portable_crt");

    let target = env::var("TARGET").unwrap();
    let source = cc::windows_registry::find_tool(&target, "cl.exe")
        .expect("找不到 Visual C++ 編譯器")
        .get_envs()
        .find(|(name, _)| name.eq_ignore_ascii_case("LIB"))
        .map(|(_, value)| value.to_owned())
        .or_else(|| env::var_os("LIB"))
        .and_then(|dirs| env::split_paths(&dirs).map(|dir| dir.join("libcpmt.lib")).find(|path| path.is_file()))
        .expect("找不到 libcpmt.lib");
    let mut library = fs::read(&source).expect("無法讀取 libcpmt.lib");
    let mut cleared = 0;
    let mut at = 0;
    while let Some(found) = library[at..].windows(CHECK.len()).position(|window| window == CHECK) {
        library[at + found..at + found + CHECK.len()].fill(b' ');
        at += found + CHECK.len();
        cleared += 1;
    }
    assert!(cleared > 0, "{} 沒有預期的檢查指令", source.display());

    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    fs::write(out.join("piculet_cpmt.lib"), library).expect("無法寫入 piculet_cpmt.lib");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static:-bundle=piculet_cpmt");
}
