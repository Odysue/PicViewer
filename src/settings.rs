//! 用户设置（持久化到用户数据目录的 settings.json）。
//!
//! 目前包含：
//! - 模型目录覆盖：解决安装包把模型平铺、或用户想改用其他模型目录的问题。
//! - QQ 群等入口链接在 UI 中直接使用常量，无需持久化。

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model_dir::resolve_model_dir;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 用户指定的模型目录；为空表示使用自动探测逻辑。
    pub model_dir: Option<PathBuf>,
}

impl Default for Settings {
    fn default() -> Self {
        Self { model_dir: None }
    }
}

impl Settings {
    fn file_path() -> PathBuf {
        dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("pic-ocr-viewer")
            .join("settings.json")
    }

    pub fn load() -> Self {
        let path = Self::file_path();
        std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<(), String> {
        let path = Self::file_path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|error| format!("创建设置目录失败: {error}"))?;
        }
        let text = serde_json::to_string_pretty(self)
            .map_err(|error| format!("序列化设置失败: {error}"))?;
        std::fs::write(&path, text).map_err(|error| format!("保存设置失败: {error}"))
    }

    /// 实际生效的模型目录。
    pub fn effective_model_dir(&self) -> PathBuf {
        match &self.model_dir {
            Some(dir) if dir.is_dir() => dir.clone(),
            _ => resolve_model_dir(),
        }
    }

    /// 设置模型目录并立即持久化。
    pub fn set_model_dir(&mut self, dir: PathBuf) -> Result<(), String> {
        if !dir.is_dir() {
            return Err(format!("目录不存在: {}", dir.display()));
        }
        self.model_dir = Some(dir);
        self.save()
    }

    /// 恢复自动探测。
    pub fn clear_model_dir(&mut self) -> Result<(), String> {
        self.model_dir = None;
        self.save()
    }

    /// 设置文件所在路径（供 UI 显示）。
    pub fn path() -> PathBuf {
        Self::file_path()
    }
}

/// 判断某个目录是否包含本程序需要的 4 个模型文件。
pub fn model_dir_ready(dir: &Path) -> bool {
    let needed = [
        "ch_PP-OCRv5_det_mobile.onnx",
        "ch_PP-OCRv5_rec_mobile.onnx",
        "ch_PP-LCNet_x0_25_textline_ori_cls_mobile.onnx",
        "ppocrv5_dict.txt",
    ];
    needed.iter().all(|name| dir.join(name).is_file())
}
