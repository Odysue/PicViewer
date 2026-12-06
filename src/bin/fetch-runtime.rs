//! 下载与当前平台匹配的 ONNX Runtime 共享库，放到可执行文件旁边。
//!
//! ```bash
//! cargo run --bin fetch-runtime
//! ```
//!
//! 这是唯一需要联网的准备步骤之一；之后主程序完全离线运行。

use std::error::Error;
use std::fs::File;
use std::path::PathBuf;

use zip::ZipArchive;

const ORT_VERSION: &str = "1.24.4";

fn runtime_rid() -> &'static str {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", "x86_64") => "win-x64",
        ("windows", "x86") => "win-x86",
        ("windows", "aarch64") => "win-arm64",
        ("macos", "x86_64") => "osx-x64",
        ("macos", "aarch64") => "osx-arm64",
        ("linux", "x86_64") => "linux-x64",
        ("linux", "aarch64") => "linux-arm64",
        _ => "unsupported",
    }
}

fn library_name() -> String {
    format!("onnxruntime{}", std::env::consts::DLL_SUFFIX)
}

fn destination() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.join(library_name());
        }
    }
    PathBuf::from(library_name())
}

fn main() -> Result<(), Box<dyn Error>> {
    let rid = runtime_rid();
    if rid == "unsupported" {
        return Err(format!(
            "暂不支持的平台: {}-{}",
            std::env::consts::OS,
            std::env::consts::ARCH
        )
        .into());
    }

    let target = destination();
    if target.is_file() {
        println!("已存在 {}", target.display());
        return Ok(());
    }

    let url = format!(
        "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/{v}/microsoft.ml.onnxruntime.{v}.nupkg",
        v = ORT_VERSION
    );
    let package = target.with_extension("nupkg");

    println!("下载 ONNX Runtime {ORT_VERSION}（{rid}）…");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(600))
        .build()?;
    let mut response = client.get(&url).send()?.error_for_status()?;
    let mut output = File::create(&package)?;
    std::io::copy(&mut response, &mut output)?;
    drop(output);

    let entry = format!("runtimes/{}/native/{}", rid, library_name());
    let mut archive = ZipArchive::new(File::open(&package)?)?;
    let mut source = archive
        .by_name(&entry)
        .map_err(|_| format!("压缩包中找不到 {entry}；请确认平台与包版本是否匹配"))?;
    let mut output = File::create(&target)?;
    std::io::copy(&mut source, &mut output)?;
    drop(output);

    let _ = std::fs::remove_file(&package);
    println!("已写入 {}", target.display());
    println!("现在主程序可完全离线运行。");
    Ok(())
}
