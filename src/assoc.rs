//! Windows 文件关联：把本程序注册为图片/视频文件的打开方式。
//!
//! 设计上只写 HKCU（当前用户），因此普通权限即可生效，不会污染系统。
//! 非 Windows 平台返回明确提示，避免误用。

use std::path::Path;

#[cfg(windows)]
use winreg::RegKey;

use crate::media::{IMAGE_EXTENSIONS, VIDEO_EXTENSIONS};

/// 图片 ProgID（与 tools/installer.iss 保持一致）。
const IMAGE_PROG_ID: &str = "PicOcrViewer.Image";
/// 视频 ProgID。
const VIDEO_PROG_ID: &str = "PicOcrViewer.Video";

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

    let exe = executable
        .canonicalize()
        .map_err(|error| format!("无法定位程序路径: {error}"))?;
    let exe_str = exe.to_string_lossy();
    let command = format!("\"{}\" \"%1\"", exe_str.replace('"', "\\\""));

    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey("Software\\Classes")
        .map_err(|error| format!("打开注册表失败: {error}"))?;

    register_prog_id(&classes, IMAGE_PROG_ID, "Pic OCR Viewer 图片", &exe_str, &command)?;
    register_prog_id(&classes, VIDEO_PROG_ID, "Pic OCR Viewer 视频", &exe_str, &command)?;

    // 把 ProgID 登记到各扩展名的「打开方式」列表。
    // 注意：Windows 8+ 的最终默认程序由 UserChoice（带哈希校验）决定，
    // 无法由普通程序静默修改；注册到这里后，用户即可在
    // 「设置 → 应用 → 默认应用 → 按文件类型」中一键选择本程序。
    for extension in IMAGE_EXTENSIONS {
        register_extension(&classes, extension, IMAGE_PROG_ID)?;
    }
    for extension in VIDEO_EXTENSIONS {
        register_extension(&classes, extension, VIDEO_PROG_ID)?;
    }

    Ok(())
}

#[cfg(windows)]
fn register_prog_id(
    classes: &RegKey,
    prog_id: &str,
    title: &str,
    exe_str: &str,
    command: &str,
) -> Result<(), String> {
    let (prog, _) = classes
        .create_subkey(prog_id)
        .map_err(|error| format!("注册 {prog_id} 失败: {error}"))?;
    prog.set_value("", &title.to_string())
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
        .set_value("", &command.to_string())
        .map_err(|error| format!("写入打开命令失败: {error}"))?;
    Ok(())
}

#[cfg(windows)]
fn register_extension(classes: &RegKey, extension: &str, prog_id: &str) -> Result<(), String> {
    let (ext_key, _) = classes
        .create_subkey(format!(".{extension}"))
        .map_err(|error| format!("注册 .{extension} 失败: {error}"))?;
    ext_key
        .set_value("", &prog_id.to_string())
        .map_err(|error| format!("写入 .{extension} 默认值失败: {error}"))?;
    let (progids, _) = ext_key
        .create_subkey("OpenWithProgids")
        .map_err(|error| format!("注册 .{extension} 打开方式失败: {error}"))?;
    progids
        .set_value(prog_id, &0u32)
        .map_err(|error| format!("写入 .{extension} ProgID 失败: {error}"))?;
    Ok(())
}

#[cfg(windows)]
pub fn uninstall() -> Result<(), String> {
    use winreg::enums::{HKEY_CURRENT_USER, KEY_ALL_ACCESS};

    let classes = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags("Software\\Classes", KEY_ALL_ACCESS)
        .map_err(|error| format!("打开注册表失败: {error}"))?;
    let _ = classes.delete_subkey_all(IMAGE_PROG_ID);
    let _ = classes.delete_subkey_all(VIDEO_PROG_ID);

    for (extensions, prog_id) in [
        (IMAGE_EXTENSIONS, IMAGE_PROG_ID),
        (VIDEO_EXTENSIONS, VIDEO_PROG_ID),
    ] {
        for extension in extensions {
            if let Ok(ext_key) =
                classes.open_subkey_with_flags(format!(".{extension}"), KEY_ALL_ACCESS)
            {
                if let Ok(progids) =
                    ext_key.open_subkey_with_flags("OpenWithProgids", KEY_ALL_ACCESS)
                {
                    let _ = progids.delete_value(prog_id);
                }
                // 仅当默认值确实指向本程序时才清除。
                if let Ok(value) = ext_key.get_value::<String, _>("") {
                    if value == prog_id {
                        let _ = ext_key.delete_value("");
                    }
                }
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn is_default(extension: &str) -> bool {
    use winreg::enums::HKEY_CURRENT_USER;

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
        .map(|value| value == IMAGE_PROG_ID || value == VIDEO_PROG_ID)
        .unwrap_or(false)
}
