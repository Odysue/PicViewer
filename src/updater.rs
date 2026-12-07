//! GitHub Releases 版本检查。
//!
//! 仅在用户主动点击「检查更新」时联网；正常运行（OCR）完全离线。
//! 请求失败时返回错误由 UI 显示，不影响任何本地功能。

use serde::Deserialize;

/// 当前编译版本（来自 Cargo.toml）。
pub const CURRENT_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const REPO_SLUG: &str = "Odysue/PicViewer";
pub const LATEST_API: &str = "https://api.github.com/repos/Odysue/PicViewer/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/Odysue/PicViewer/releases";

/// QQ 交流群邀请链接。
pub const QQ_GROUP_URL: &str = "http://qm.qq.com/cgi-bin/qm/qr?_wv=1027&k=tG3f2dGBE46gZxQeVfCJhWScKEG8Z4mK&authKey=U9bBEE9uvGt6zJRtHmig63qCB1iXLNG4NQNRU9WqNmHfX%2FAROdZFNDW9pDegAGgY&noverify=0&group_code=916838930";

#[derive(Clone, Debug, Deserialize)]
pub struct ReleaseInfo {
    pub tag_name: String,
    pub name: Option<String>,
    pub html_url: String,
    pub published_at: Option<String>,
    pub body: Option<String>,
    #[serde(default)]
    pub assets: Vec<ReleaseAsset>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ReleaseAsset {
    pub name: String,
    pub browser_download_url: String,
    #[serde(default)]
    pub size: u64,
}

impl ReleaseInfo {
    /// 从 `v0.1.0` 之类的标签中提取版本号。
    pub fn version(&self) -> &str {
        self.tag_name.strip_prefix('v').unwrap_or(&self.tag_name)
    }

    /// 该版本是否比当前运行的版本新。
    pub fn is_newer(&self) -> bool {
        version_gt(self.version(), CURRENT_VERSION)
    }

    /// 找到适合当前平台的安装包下载地址。
    pub fn preferred_asset(&self) -> Option<&ReleaseAsset> {
        #[cfg(target_os = "windows")]
        let extension = ".msi";
        #[cfg(target_os = "macos")]
        let extension = ".dmg";
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        let extension = ".deb";

        self.assets
            .iter()
            .find(|asset| asset.name.ends_with(extension))
            .or_else(|| self.assets.first())
    }
}

/// 比较 `a > b`，按点分数字版本逐段比较；无法解析的段按 0 处理。
pub fn version_gt(a: &str, b: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.split('.')
            .map(|part| {
                part.trim_start_matches(|c: char| !c.is_ascii_digit())
                    .parse::<u64>()
                    .unwrap_or(0)
            })
            .collect()
    };
    let left = parse(a);
    let right = parse(b);
    let len = left.len().max(right.len());
    for i in 0..len {
        let l = left.get(i).copied().unwrap_or(0);
        let r = right.get(i).copied().unwrap_or(0);
        if l != r {
            return l > r;
        }
    }
    false
}

/// 同步请求最新 release（调用方需放到后台线程执行）。
pub fn check_latest() -> Result<ReleaseInfo, String> {
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("pic-ocr-viewer")
        .build()
        .map_err(|error| format!("创建 HTTP 客户端失败: {error}"))?;

    let response = client
        .get(LATEST_API)
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|error| format!("检查更新失败（网络错误）: {error}"))?;

    if !response.status().is_success() {
        return Err(format!("检查更新失败：GitHub 返回 {}", response.status()));
    }

    response
        .json::<ReleaseInfo>()
        .map_err(|error| format!("解析更新信息失败: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_comparison() {
        assert!(version_gt("0.2.0", "0.1.0"));
        assert!(version_gt("0.1.1", "0.1.0"));
        assert!(!version_gt("0.1.0", "0.1.0"));
        assert!(!version_gt("0.0.9", "0.1.0"));
        assert!(version_gt("1.0.0", "0.9.9"));
    }
}
