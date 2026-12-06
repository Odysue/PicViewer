//! Windows 文件关联：把本程序注册为图片文件的默认打开方式。
//!
//! 设计上只写 HKCU（当前用户），因此普通权限即可生效，不会污染系统。
//! 非 Windows 平台返回明确提示，避免误用。

use std::path::Path;

/// 支持的图片扩展名。
pub const EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "bmp", "gif", "webp", "tif", "tiff",
];

#[cfg(not(windows))]
pub fn install(_executable: &Path) -> Result<(), String> {
    Err("文件关联目前仅支持 Windows".into())
}

#[cfg(not(windows))]
pub fn uninstall() -> Result<(), String> {
    Err("文件关联目前仅支持 Windows".into())
}

#[cfg(not(windows))]
pub fn is_default(_extension: &str) -> bool {
    false
}

#[cfg(windows)]
pub fn install(executable: &Path) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let exe = executable
        .canonicalize()
        .map_err(|error| format!("无法定位程序路径: {error}"))?;
    let exe_str = exe.to_string_lossy();
    let command = format!("\"{}\" \"%1\"", exe_str.replace('"', "\\\""));

    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Classes")
        .map_err(|error| format!("打开注册表失败: {error}"))?;

    // 注册 ProgID。
    let (prog, _) = classes
        .create_subkey("PicOcrViewer.Image")
        .map_err(|error| format!("注册 ProgID 失败: {error}"))?;
    prog.set_value("", &"Pic OCR Viewer 图片".to_string())
        .map_err(|error| format!("写入 ProgID 名称失败: {error}"))?;
    let (default_icon, _) = prog
        .create_subkey("DefaultIcon")
        .map_err(|error| format!("注册图标失败: {error}"))?;
    default_icon
        .set_value("", &format!("{},0", exe_str))
        .map_err(|error| format!("写入图标路径失败: {error}"))?;
    let (shell, _) = prog
        .create_subkey("shell")
        .map_err(|error| format!("注册 shell 失败: {error}"))?;
    let (open, _) = shell
        .create_subkey("open")
        .map_err(|error| format!("注册 open 失败: {error}"))?;
    let (open_command, _) = open
        .create_subkey("command")
        .map_err(|error| format!("注册打开命令失败: {error}"))?;
    open_command
        .set_value("", &command)
        .map_err(|error| format!("写入打开命令失败: {error}"))?;

    // 把 ProgID 登记到各扩展名的 "打开方式" 列表。
    // 注意：Windows 8+ 的最终默认程序由 UserChoice（带哈希校验）决定，
    // 无法由普通程序静默修改；注册到这里后，用户即可在
    // 「设置 → 应用 → 默认应用 → 按文件类型」中一键选择本程序。
    for extension in EXTENSIONS {
        let (ext_key, _) = classes
            .create_subkey(format!(".{extension}"))
            .map_err(|error| format!("注册 .{extension} 失败: {error}"))?;
        ext_key
            .set_value("", &"PicOcrViewer.Image".to_string())
            .map_err(|error| format!("写入 .{extension} 默认值失败: {error}"))?;
        let (progids, _) = ext_key
            .create_subkey("OpenWithProgids")
            .map_err(|error| format!("注册 .{extension} 打开方式失败: {error}"))?;
        progids
            .set_value("PicOcrViewer.Image", &0u32)
            .map_err(|error| format!("写入 .{extension} ProgID 失败: {error}"))?;
    }

    Ok(())
}

#[cfg(windows)]
pub fn uninstall() -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes", winreg::enums::KEY_ALL_ACCESS)
        .map_err(|error| format!("打开注册表失败: {error}"))?;
    let _ = classes.delete_subkey_all("PicOcrViewer.Image");

    for extension in EXTENSIONS {
        if let Ok(ext_key) = classes.open_subkey_with_flags(
            format!(".{extension}"),
            winreg::enums::KEY_ALL_ACCESS,
        ) {
            if let Ok(progids) = ext_key.open_subkey_with_flags(
                "OpenWithProgids",
                winreg::enums::KEY_ALL_ACCESS,
            ) {
                let _ = progids.delete_value("PicOcrViewer.Image");
            }
            // 仅当默认值确实指向本程序时才清除。
            if let Ok(value) = ext_key.get_value::<String, _>("") {
                if value == "PicOcrViewer.Image" {
                    let _ = ext_key.delete_value("");
                }
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn is_default(extension: &str) -> bool {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let classes = match RegKey::predef(HKEY_CURRENT_USER).open_subkey("Software\\Classes") {
        Ok(key) => key,
        Err(_) => return false,
    };
    let ext_key = match classes.open_subkey(format!(".{extension}")) {
        Ok(key) => key,
        Err(_) => return false,
    };
    ext_key
        .get_value::<String, _>("")
        .map(|value| value == "PicOcrViewer.Image")
        .unwrap_or(false)
}
