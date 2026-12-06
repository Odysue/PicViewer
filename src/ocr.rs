//! 基于 rapidocr-core 的离线 OCR 封装。
//!
//! 运行时只使用 `ModelDownloadMode::Never`，不会发起任何网络请求。
//! 模型文件需要通过 `fetch-models` 工具提前准备到本地目录；
//! ONNX Runtime 动态库通过 `fetch-runtime` 工具准备。

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use rapidocr_core::{
    OcrRuntime, RapidOcr,
    model::{ModelCache, ModelDownloadMode, ModelSetSpec, PPOCRV5_CH_MOBILE},
};

/// 一行识别结果，包含原图坐标下的四点文本框。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecognizedLine {
    pub text: String,
    pub score: f32,
    /// 原图像素坐标下的四个角点 `[x, y]`。
    pub points: [[f32; 2]; 4],
}

/// 当前使用的模型集：PP-OCRv5 中文 mobile，兼顾中文识别与体积。
pub fn model_set() -> &'static ModelSetSpec {
    &PPOCRV5_CH_MOBILE
}

/// 定位随程序分发的 ONNX Runtime 动态库。
pub fn runtime_library_path() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("ORT_DYLIB_PATH") {
        if !path.is_empty() {
            return Some(PathBuf::from(path));
        }
    }

    let name = format!("onnxruntime{}", std::env::consts::DLL_SUFFIX);
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let candidate = parent.join(&name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    let candidate = PathBuf::from(&name);
    candidate.is_file().then_some(candidate)
}

/// 线程安全的 OCR 引擎。ONNX session 在首次识别时惰性初始化。
pub struct OcrEngine {
    cache: ModelCache,
    runner: Mutex<Option<RapidOcr>>,
}

impl OcrEngine {
    pub fn new(model_dir: PathBuf) -> Self {
        Self {
            cache: ModelCache::new(model_dir),
            runner: Mutex::new(None),
        }
    }

    pub fn model_dir(&self) -> &Path {
        self.cache.root()
    }

    pub fn model_set_name(&self) -> &'static str {
        model_set().name
    }

    /// 快速检查模型集是否完整（只读，不下载）。
    pub fn check_models(&self) -> Result<(), String> {
        let missing = self.cache.missing_assets(model_set());
        if missing.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "缺少 {} 个模型文件，请先运行 fetch-models",
                missing.len()
            ))
        }
    }

    /// 对图片执行 OCR，返回阅读顺序的文本行。
    pub fn recognize(&self, image: &Path) -> Result<Vec<RecognizedLine>, String> {
        let mut guard = self
            .runner
            .lock()
            .map_err(|error| format!("OCR 引擎状态错误: {error}"))?;

        if guard.is_none() {
            // Never = 严格离线：缺失模型直接报错，绝不联网。
            self.cache
                .ensure_model_set(model_set(), ModelDownloadMode::Never)
                .map_err(|error| format!("模型校验失败: {error}"))?;

            let runtime = match runtime_library_path() {
                Some(path) => OcrRuntime::load_from(path)
                    .map_err(|error| format!("ONNX Runtime 加载失败: {error}"))?,
                None => OcrRuntime::new().map_err(|error| {
                    format!("ONNX Runtime 初始化失败: {error}（请先运行 fetch-runtime）")
                })?,
            };
            let config = self.cache.config_for(model_set());
            let runner = RapidOcr::new_with_runtime(config, &runtime)
                .map_err(|error| format!("OCR 初始化失败: {error}"))?;
            *guard = Some(runner);
        }

        let output = guard
            .as_mut()
            .expect("runner 已在上面初始化")
            .run_path(image)
            .map_err(|error| format!("OCR 识别失败: {error}"))?;

        Ok(output
            .lines
            .into_iter()
            .map(|line| RecognizedLine {
                text: line.text,
                score: line.score,
                points: line.bbox.points,
            })
            .collect())
    }
}
