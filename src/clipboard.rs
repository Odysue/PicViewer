//! 剪贴板图片导入。
//!
//! GPUI 的剪贴板条目支持图片与外部文件路径两种形式：
//! - 截图类软件通常放入图片字节（ClipboardEntry::Image）；
//! - 文件管理器里复制图片通常放入文件路径（ClipboardEntry::ExternalPaths）。
//!
//! 两种形式都统一落盘为本地文件，再交给现有的图片显示与 OCR 流程。

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};

/// 从剪贴板内容中提取一张图片，保存为临时文件并返回路径。
pub fn image_from_clipboard(item: &ClipboardItem) -> Result<PathBuf, String> {
    for entry in &item.entries {
        match entry {
            ClipboardEntry::Image(image) => {
                if image.bytes.is_empty() {
                    continue;
                }
                // 以 PNG 落盘最稳妥：GPUI 与 rapidocr 都支持，且无损。
                let extension = image_extension(image.format);
                let path = temp_image_path(extension);
                fs::write(&path, &image.bytes)
                    .map_err(|error| format!("保存剪贴板图片失败: {error}"))?;
                return Ok(path);
            }
            ClipboardEntry::ExternalPaths(paths) => {
                if let Some(path) = paths.0.iter().find(|path| is_image(path)) {
                    return Ok(path.clone());
                }
            }
            ClipboardEntry::String(_) => {}
        }
    }
    Err("剪贴板中没有图片；请先截图或复制图片文件".into())
}

fn image_extension(format: ImageFormat) -> &'static str {
    match format {
        ImageFormat::Png => "png",
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Webp => "webp",
        ImageFormat::Gif => "gif",
        ImageFormat::Bmp => "bmp",
        ImageFormat::Tiff => "tiff",
        ImageFormat::Ico => "ico",
        ImageFormat::Pnm => "pnm",
        // SVG 转成 PNG 落盘并不正确，但保持扩展名一致，由后续读取报错提示。
        ImageFormat::Svg => "svg",
    }
}

fn temp_image_path(extension: &str) -> PathBuf {
    let root = dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("pic-ocr-viewer")
        .join("clipboard");
    let _ = fs::create_dir_all(&root);
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|value| value.as_millis())
        .unwrap_or(0);
    root.join(format!("paste-{stamp}.{extension}"))
}

fn is_image(path: &PathBuf) -> bool {
    path.extension()
        .and_then(|value| value.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "tif" | "tiff" | "ico"
            )
        })
}
