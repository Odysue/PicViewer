//! 识别文本的辅助操作：URL 检测与用系统默认程序打开。
//!
//! Windows 上通过 ShellExecuteW 直接调用系统 shell，不经过 cmd.exe，
//! 避免启动外部链接时闪出控制台窗口。

/// 从一段识别文本中提取第一个 URL。
///
/// OCR 结果常常把网址和周围文字连在一起（例如"官网 https://example.com 更多"），
/// 这里用简单的边界扫描提取，够用且零依赖。
pub fn first_url(text: &str) -> Option<String> {
    for scheme in ["https://", "http://"] {
        if let Some(start) = text.find(scheme) {
            let rest = &text[start..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '；' | '、' | '）' | ')' | '】' | ']' | '"' | '\''))
                .unwrap_or(rest.len());
            let candidate = &rest[..end];
            if candidate.len() > scheme.len() {
                return Some(candidate.trim_end_matches('.').to_string());
            }
        }
    }

    // 仅有 www. 前缀时补 https://
    if let Some(start) = text.find("www.") {
        let rest = &text[start..];
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '，' | '。' | '；' | '、' | '）' | ')' | '】' | ']' | '"' | '\''))
            .unwrap_or(rest.len());
        let candidate = &rest[..end];
        if candidate.len() > 4 {
            return Some(format!("https://{}", candidate.trim_end_matches('.')));
        }
    }
    None
}

/// 用系统默认浏览器打开 URL。
pub fn open_in_browser(url: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        shell_open(url)
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开浏览器: {error}"))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(url)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开浏览器: {error}"))
    }
}

/// 用系统默认程序打开任意文件或 URL（视频、图片等）。
pub fn open_with_system(target: &str) -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        shell_open(target)
    }

    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开: {error}"))
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        std::process::Command::new("xdg-open")
            .arg(target)
            .spawn()
            .map(|_| ())
            .map_err(|error| format!("无法打开: {error}"))
    }
}

#[cfg(target_os = "windows")]
fn shell_open(target: &str) -> Result<(), String> {
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let mut wide: Vec<u16> = target.encode_utf16().chain(std::iter::once(0)).collect();
    let mut verb: Vec<u16> = "open\0".encode_utf16().collect();
    // ShellExecuteW 返回值 > 32 表示成功；HINSTANCE 是指针，转 usize 判断。
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut::<std::ffi::c_void>() as HWND,
            verb.as_mut_ptr(),
            wide.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if result as usize > 32 {
        Ok(())
    } else {
        Err(format!("无法打开（系统 Shell 错误码 {}）", result as usize))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_https_url() {
        assert_eq!(
            first_url("官网 https://example.com/path 欢迎访问"),
            Some("https://example.com/path".into())
        );
    }

    #[test]
    fn extracts_www_url() {
        assert_eq!(first_url("www.rust-lang.org"), Some("https://www.rust-lang.org".into()));
    }

    #[test]
    fn no_url() {
        assert_eq!(first_url("这是一段普通文字"), None);
    }

    #[test]
    fn stops_at_chinese_punctuation() {
        assert_eq!(
            first_url("访问https://example.com，然后继续"),
            Some("https://example.com".into())
        );
    }
}
