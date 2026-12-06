//! 解析离线模型目录。
//!
//! 优先级：
//! 1. 环境变量 `PIC_OCR_MODELS`
//! 2. 可执行文件旁边的 `models/`（发布部署推荐）
//! 3. 开发时当前工作目录下的 `models/`
//! 4. 用户数据目录下的 `pic-ocr-viewer/models/`

use std::path::{Path, PathBuf};

/// 返回用于存放 ONNX 模型文件的目录。
pub fn resolve_model_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PIC_OCR_MODELS") {
        let path = PathBuf::from(dir);
        let _ = std::fs::create_dir_all(&path);
        return path;
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let dir = parent.join("models");
            if dir.is_dir() {
                return dir;
            }
        }
    }

    if let Ok(cwd) = std::env::current_dir() {
        let dir = cwd.join("models");
        if dir.is_dir() {
            return dir;
        }
    }

    let fallback = dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("pic-ocr-viewer")
        .join("models");
    let _ = std::fs::create_dir_all(&fallback);
    fallback
}

/// 判断某个目录是否包含已准备好的模型（以是否非空作为快速判断）。
pub fn looks_provisioned(dir: &Path) -> bool {
    std::fs::read_dir(dir)
        .ok()
        .and_then(|mut entries| entries.next())
        .is_some()
}
