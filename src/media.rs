//! 媒体格式识别、图片旋转与视频帧解码。
//!
//! 图片通过 image crate 解码为 GPUI RenderImage，旋转在内存中完成，
//! 避免生成临时文件；视频通过外部 ffmpeg（PATH 或常见安装目录）解码为 MJPEG 帧流，
//! 逐帧送给界面播放。找不到 ffmpeg 时界面会提示改用系统播放器打开。

use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};

use gpui::RenderImage;
use image::{DynamicImage, Frame, GenericImageView, ImageFormat, RgbaImage};

/// 注册到 Windows「打开方式」列表的图片格式。
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "jpe", "jfif", "bmp", "gif", "webp", "tif", "tiff",
    "ico", "pnm", "ppm", "pgm", "pbm", "pam", "tga", "dds", "qoi", "avif", "exr", "ff",
];

/// 可播放的视频格式（需本机有 ffmpeg）。
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mov", "avi", "mkv", "webm", "flv", "wmv", "mpg", "mpeg",
    "3gp", "ogv", "ts", "m2ts", "vob", "rmvb", "asf",
];

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

pub fn is_image(path: &Path) -> bool {
    IMAGE_EXTENSIONS.contains(&extension(path).as_str())
}

pub fn is_video(path: &Path) -> bool {
    VIDEO_EXTENSIONS.contains(&extension(path).as_str())
}

pub fn is_supported(path: &Path) -> bool {
    is_image(path) || is_video(path)
}

/// 读取图片原始尺寸，优先用轻量的 imagesize，失败再完整解码。
pub fn image_dimensions(path: &Path) -> Result<(u32, u32), String> {
    if let Ok(dim) = imagesize::size(path) {
        return Ok((dim.width as u32, dim.height as u32));
    }
    let image = image::open(path).map_err(|error| format!("无法读取图片: {error}"))?;
    Ok(image.dimensions())
}

/// 把解码后的像素按角度旋转（角度必须是 0/90/180/270）。
pub fn rotate_image(image: RgbaImage, degrees: u32) -> RgbaImage {
    match degrees % 360 {
        90 => image::imageops::rotate90(&image),
        180 => image::imageops::rotate180(&image),
        270 => image::imageops::rotate270(&image),
        _ => image,
    }
}

/// 像素缓冲转为 GPUI 可直接绘制的图像。
pub fn render_image(buffer: RgbaImage) -> RenderImage {
    RenderImage::new(vec![Frame::new(buffer)])
}

/// 把原图坐标下的矩形映射到旋转后的显示坐标，返回 (min_x, min_y, max_x, max_y)。
pub fn map_box(
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    width: u32,
    height: u32,
    rotation: u32,
) -> (f32, f32, f32, f32) {
    let (w, h) = (width as f32, height as f32);
    let corners = [
        (min_x, min_y),
        (max_x, min_y),
        (min_x, max_y),
        (max_x, max_y),
    ];
    let mapped: Vec<(f32, f32)> = corners
        .into_iter()
        .map(|(x, y)| match rotation % 360 {
            90 => (h - y, x),
            180 => (w - x, h - y),
            270 => (y, w - x),
            _ => (x, y),
        })
        .collect();
    let min_x = mapped.iter().map(|point| point.0).fold(f32::INFINITY, f32::min);
    let min_y = mapped.iter().map(|point| point.1).fold(f32::INFINITY, f32::min);
    let max_x = mapped.iter().map(|point| point.0).fold(f32::NEG_INFINITY, f32::max);
    let max_y = mapped.iter().map(|point| point.1).fold(f32::NEG_INFINITY, f32::max);
    (min_x, min_y, max_x, max_y)
}

/// 从文件解码图片并按需旋转，返回可直接交给 `img()` 的图像与显示尺寸。
pub fn load_image(path: &Path, rotation: u32) -> Result<(RenderImage, (u32, u32)), String> {
    let decoded: DynamicImage = image::open(path).map_err(|error| format!("无法解码图片: {error}"))?;
    let buffer = decoded.to_rgba8();
    let rotated = rotate_image(buffer, rotation);
    let size = (rotated.width(), rotated.height());
    Ok((render_image(rotated), size))
}

/// 视频元信息。
#[derive(Clone, Debug)]
pub struct VideoMeta {
    pub width: u32,
    pub height: u32,
    pub duration: Option<f64>,
}

/// 正在运行的视频解码器：后台线程持续把帧送进通道。
pub struct VideoDecoder {
    pub frames: Receiver<RgbaImage>,
    pub meta: Option<VideoMeta>,
}

/// 在 PATH 和常见位置查找 ffmpeg / ffprobe。
pub fn find_tool(name: &str) -> Option<PathBuf> {
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    if let Some(path) = which(&exe) {
        return Some(path);
    }
    let mut candidates = Vec::new();
    if cfg!(windows) {
        candidates.push(PathBuf::from(r"D:\Tools\ffmpeg-master-latest-win64-gpl-shared\bin").join(&exe));
        candidates.push(PathBuf::from(r"C:\ffmpeg\bin").join(&exe));
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            candidates.push(PathBuf::from(local).join("ffmpeg").join("bin").join(&exe));
        }
    }
    candidates
        .into_iter()
        .find(|path| path.is_file())
}

fn which(exe: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var)
        .map(|dir| dir.join(exe))
        .find(|candidate| candidate.is_file())
}

fn ffprobe_meta(path: &Path) -> Option<VideoMeta> {
    let probe = find_tool("ffprobe")?;
    let output = std::process::Command::new(probe)
        .args([
            "-v", "error",
            "-select_streams", "v:0",
            "-show_entries", "stream=width,height:format=duration",
            "-of", "default=nw=1:nk=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let mut lines = text.lines().filter(|line| !line.is_empty());
    let width = lines.next()?.trim().parse().ok()?;
    let height = lines.next()?.trim().parse().ok()?;
    let duration = lines.next().and_then(|value| value.trim().parse().ok());
    Some(VideoMeta { width, height, duration })
}

/// 启动 ffmpeg，把视频以约 8fps、宽不超过 960 像素解码为 MJPEG 帧流。
pub fn start_video(path: &Path) -> Result<VideoDecoder, String> {
    let ffmpeg = find_tool("ffmpeg").ok_or_else(|| {
        "未找到 ffmpeg。请把 ffmpeg 加入 PATH，或用右下角按钮在系统播放器中打开。".to_string()
    })?;

    let mut command = std::process::Command::new(ffmpeg);
    command
        .args([
            "-nostdin", "-v", "error",
            "-i",
        ])
        .arg(path)
        .args([
            "-an", "-sn", "-vf", "fps=8,scale='min(960,iw)':-2",
            "-f", "image2pipe", "-vcodec", "mjpeg", "pipe:1",
        ])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null());

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = command.spawn().map_err(|error| format!("启动 ffmpeg 失败: {error}"))?;
    let stdout = child.stdout.take().ok_or_else(|| "无法读取 ffmpeg 输出".to_string())?;
    let (tx, frames): (SyncSender<RgbaImage>, Receiver<RgbaImage>) = sync_channel(2);

    std::thread::spawn(move || {
        let mut reader = BufReader::with_capacity(64 * 1024, stdout);
        let _ = pump_mjpeg(&mut reader, &tx);
        // 让 ffmpeg 自然结束；丢弃句柄避免僵尸进程。
        let _ = child.wait();
    });

    Ok(VideoDecoder { frames, meta: ffprobe_meta(path) })
}

/// 从 MJPEG 流中逐帧提取 JPEG 并解码。
fn pump_mjpeg(reader: &mut impl Read, tx: &SyncSender<RgbaImage>) -> Result<(), String> {
    let mut buffer: Vec<u8> = Vec::with_capacity(64 * 1024);
    let mut chunk = [0u8; 32 * 1024];
    loop {
        let read = reader.read(&mut chunk).map_err(|error| error.to_string())?;
        if read == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..read]);

        loop {
            // 丢弃 JPEG 起始标记之前的杂字节。
            let Some(start) = buffer.windows(2).position(|bytes| bytes == [0xFF, 0xD8]) else {
                buffer.clear();
                break;
            };
            if start > 0 {
                buffer.drain(..start);
            }
            let Some(end) = find_eoi(&buffer) else {
                break; // 当前帧尚未接收完整
            };
            let jpeg: Vec<u8> = buffer.drain(..end + 2).collect();
            if let Ok(image) = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg) {
                if tx.send(image.to_rgba8()).is_err() {
                    return Ok(()); // 界面已关闭
                }
            }
        }
    }
    Ok(())
}

fn find_eoi(data: &[u8]) -> Option<usize> {
    (2..data.len().saturating_sub(1)).find(|&index| data[index] == 0xFF && data[index + 1] == 0xD9)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgba};

    #[test]
    fn format_detection() {
        assert!(is_image(Path::new("a.PNG")));
        assert!(is_video(Path::new("clip.MP4")));
        assert!(!is_supported(Path::new("notes.txt")));
    }

    #[test]
    fn rotation_swaps_dimensions() {
        let buffer: RgbaImage = ImageBuffer::from_pixel(4, 2, Rgba([255, 0, 0, 255]));
        let rotated = rotate_image(buffer, 90);
        assert_eq!(rotated.dimensions(), (2, 4));
        assert_eq!(rotate_image(rotated, 270).dimensions(), (4, 2));
    }

    #[test]
    fn finds_jpeg_end() {
        let data = [0xFF, 0xD8, 1, 2, 0xFF, 0xD9, 0xFF, 0xD8];
        assert_eq!(find_eoi(&data), Some(4));
    }

    #[test]
    fn maps_box_after_rotation() {
        // 原图 100×50 中 (10,5)-(20,15)，顺时针 90° 后位于 (35,10)-(45,20)。
        assert_eq!(map_box(10.0, 5.0, 20.0, 15.0, 100, 50, 90), (35.0, 10.0, 45.0, 20.0));
    }
}
