//! 一次性模型准备工具（需要联网）。
//!
//! ```bash
//! cargo run --bin fetch-models
//! ```
//!
//! 下载的 ONNX 模型会按 SHA-256 校验后写入模型目录。
//! 之后发布/运行主程序时无需网络。

use std::path::PathBuf;

use pic_ocr_viewer::{model_dir::resolve_model_dir, ocr::model_set};
use rapidocr_core::model::{ModelCache, ModelDownloadMode};

fn main() {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(resolve_model_dir);
    if let Err(error) = std::fs::create_dir_all(&dir) {
        eprintln!("无法创建模型目录: {error}");
        std::process::exit(1);
    }
    let cache = ModelCache::new(&dir);
    let set = model_set();

    println!("模型集: {}", set.name);
    println!("目录: {}", dir.display());
    println!("正在检查并下载缺失的模型文件…");

    match cache.ensure_model_set(set, ModelDownloadMode::Missing) {
        Ok(()) => println!("完成。模型已就绪，主程序可离线运行。"),
        Err(error) => {
            eprintln!("模型准备失败: {error}");
            std::process::exit(1);
        }
    }
}
