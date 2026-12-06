//! 识别历史：把每次识别的图片副本与结果持久化到用户数据目录。
//!
//! 存储结构：
//!   <data>/pic-ocr-viewer/history/history.json
//!   <data>/pic-ocr-viewer/history/images/<id>.<ext>
//!
//! 图片使用副本而不是原始路径，这样原图被移动或删除后历史依然可查看。

use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};

use crate::ocr::RecognizedLine;

const MAX_ENTRIES: usize = 200;

/// 一条历史记录。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    /// 稳定标识，同时作为图片副本文件名。
    pub id: String,
    /// 识别发生的时间戳（毫秒）。
    pub created_ms: i64,
    /// 图片副本相对 history 目录的路径。
    pub image: String,
    /// 图片来源描述（原始路径或"剪贴板"）。
    pub source: String,
    pub width: u32,
    pub height: u32,
    pub lines: Vec<RecognizedLine>,
}

impl HistoryEntry {
    /// 供界面展示的本地时间字符串。
    pub fn time_text(&self) -> String {
        match DateTime::from_timestamp_millis(self.created_ms) {
            Some(utc) => utc
                .with_timezone(&Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string(),
            None => "未知时间".into(),
        }
    }

    /// 供界面展示的文本摘要。
    pub fn summary(&self) -> String {
        self.lines
            .first()
            .map(|line| {
                let text = line.text.trim();
                let short: String = text.chars().take(28).collect();
                if text.chars().count() > 28 {
                    format!("{short}…")
                } else {
                    short
                }
            })
            .unwrap_or_else(|| "（无识别文本）".into())
    }
}

/// 历史记录仓库。所有操作都是同步的，数据量很小（最多 200 条）。
pub struct HistoryStore {
    root: PathBuf,
    entries: Vec<HistoryEntry>,
}

impl HistoryStore {
    pub fn open() -> Self {
        let root = dirs::data_local_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("pic-ocr-viewer")
            .join("history");
        let _ = fs::create_dir_all(root.join("images"));

        let entries = fs::read_to_string(root.join("history.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<Vec<HistoryEntry>>(&text).ok())
            .unwrap_or_default();

        Self { root, entries }
    }

    pub fn entries(&self) -> &[HistoryEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// 返回历史图片副本的绝对路径。
    pub fn image_path(&self, entry: &HistoryEntry) -> PathBuf {
        self.root.join(&entry.image)
    }

    /// 新增一条历史记录。返回新记录的索引，失败时返回错误信息。
    pub fn add(
        &mut self,
        source: &Path,
        width: u32,
        height: u32,
        lines: &[RecognizedLine],
    ) -> Result<usize, String> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|error| format!("系统时间错误: {error}"))?;
        let millis = now.as_millis() as i64;
        let id = format!("{}-{:06}", millis, now.subsec_nanos() % 1_000_000);

        let extension = source
            .extension()
            .and_then(|value| value.to_str())
            .filter(|value| !value.is_empty() && value.len() <= 8)
            .unwrap_or("png");
        let file_name = format!("{id}.{extension}");
        let destination = self.root.join("images").join(&file_name);
        fs::copy(source, &destination)
            .map_err(|error| format!("保存历史图片失败: {error}"))?;

        let entry = HistoryEntry {
            id,
            created_ms: millis,
            image: format!("images/{file_name}"),
            source: source.display().to_string(),
            width,
            height,
            lines: lines.to_vec(),
        };

        self.entries.insert(0, entry);
        self.trim();
        self.persist()?;
        Ok(0)
    }

    /// 删除一条历史记录及其图片副本。
    pub fn remove(&mut self, id: &str) {
        if let Some(position) = self.entries.iter().position(|entry| entry.id == id) {
            let entry = self.entries.remove(position);
            let _ = fs::remove_file(self.root.join(&entry.image));
            let _ = self.persist();
        }
    }

    /// 清空全部历史。
    pub fn clear(&mut self) {
        for entry in &self.entries {
            let _ = fs::remove_file(self.root.join(&entry.image));
        }
        self.entries.clear();
        let _ = self.persist();
    }

    fn trim(&mut self) {
        while self.entries.len() > MAX_ENTRIES {
            if let Some(entry) = self.entries.pop() {
                let _ = fs::remove_file(self.root.join(&entry.image));
            }
        }
    }

    fn persist(&self) -> Result<(), String> {
        let text = serde_json::to_string_pretty(&self.entries)
            .map_err(|error| format!("序列化历史失败: {error}"))?;
        let path = self.root.join("history.json");
        let temp = self.root.join("history.json.tmp");
        fs::write(&temp, text).map_err(|error| format!("写入历史失败: {error}"))?;
        fs::rename(&temp, &path).map_err(|error| format!("更新历史失败: {error}"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::RecognizedLine;

    #[test]
    fn history_roundtrip() {
        let root = std::env::temp_dir().join(format!("pic-ocr-history-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // 直接构造 store 并操作其私有字段来避免依赖全局目录。
        let mut store = HistoryStore { root, entries: Vec::new() };
        fs::create_dir_all(store.root.join("images")).unwrap();

        let image = store.root.join("source.png");
        fs::write(&image, b"fake png").unwrap();
        let lines = vec![RecognizedLine {
            text: "离线OCR测试".into(),
            score: 0.95,
            points: [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]],
        }];
        store.add(&image, 100, 100, &lines).unwrap();
        assert_eq!(store.entries().len(), 1);
        assert_eq!(store.entries()[0].summary(), "离线OCR测试");

        // 重新从磁盘读取应持久化。
        let text = fs::read_to_string(store.root.join("history.json")).unwrap();
        let parsed: Vec<HistoryEntry> = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].lines[0].text, "离线OCR测试");
        fs::remove_dir_all(store.root).ok();
    }
}
