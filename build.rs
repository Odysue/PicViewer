//! Windows 构建脚本：把图标与版本信息嵌入可执行文件。
//! 直接调用 Windows SDK 的 rc.exe，不依赖 winres（后者会用 reg.exe 探测 SDK，
//! 在受限环境下不可用）。非 Windows 平台不做任何操作。

use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let Some(rc) = find_rc_exe() else {
        println!("cargo:warning=未找到 rc.exe，跳过图标嵌入（功能不受影响）");
        return;
    };

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let rc_file = manifest_dir.join("assets").join("app.rc");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap_or_else(|_| ".".into()));
    let res_file = out_dir.join("app.res");

    // 用 - 前缀而不是 /，避免某些 shell 把 /nologo 当作路径转换。
    // 工作目录设为 .rc 所在目录，使 ICON "app.ico" 相对路径可解析。
    let status = Command::new(&rc)
        .current_dir(rc_file.parent().unwrap_or(&manifest_dir))
        .arg("-nologo")
        .arg("-fo")
        .arg(&res_file)
        .arg(&rc_file)
        .status();

    match status {
        Ok(status) if status.success() => {
            println!("cargo:rustc-link-arg={}", res_file.display());
        }
        other => {
            println!("cargo:warning=rc.exe 编译资源失败: {other:?}（功能不受影响）");
        }
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("WINDOWS_SDK_BIN") {
        candidates.push(PathBuf::from(dir).join("rc.exe"));
    }
    let program_files = std::env::var("ProgramFiles(x86)")
        .or_else(|_| std::env::var("ProgramFiles"))
        .unwrap_or_else(|_| r"C:\Program Files (x86)".into());
    let kits = PathBuf::from(program_files).join("Windows Kits").join("10").join("bin");
    if let Ok(entries) = std::fs::read_dir(&kits) {
        for entry in entries.flatten() {
            candidates.push(entry.path().join("x64").join("rc.exe"));
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
}
