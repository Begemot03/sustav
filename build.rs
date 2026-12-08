//! Встраивает иконку и сведения о версии в exe под Windows (assets/app.rc).
//! Нужен компилятор ресурсов: windres из mingw/llvm-mingw или rc.exe из Windows SDK.
//! Если его нет — сборка продолжается без иконки (с предупреждением).

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("assets").join("app.rc");
    let arch = std::env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc") {
        let res = out.join("app.res");
        let ok = Command::new("rc.exe").arg("/nologo").arg("/fo").arg(&res).arg(&rc).status().is_ok_and(|s| s.success());
        if ok {
            println!("cargo:rustc-link-arg-bins={}", res.display());
        } else {
            println!("cargo:warning=rc.exe не найден — exe будет без иконки (запустите из Developer Command Prompt)");
        }
        return;
    }

    let obj = out.join("app_res.o");
    let candidates = [format!("{arch}-w64-mingw32-windres"), "windres".into(), "llvm-windres".into()];
    for tool in &candidates {
        let status = Command::new(tool)
            .arg("--input-format=rc")
            .arg("--output-format=coff")
            .arg("-i")
            .arg(&rc)
            .arg("-o")
            .arg(&obj)
            .status();
        if status.is_ok_and(|s| s.success()) {
            println!("cargo:rustc-link-arg-bins={}", obj.display());
            return;
        }
    }
    println!("cargo:warning=windres не найден — exe будет без иконки");
}
