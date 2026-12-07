# Pic OCR Viewer · 离线 OCR 图片查看器

基于 Rust + GPUI 的跨平台图片查看器，内置完全离线的 OCR（PP-OCRv5 中文模型 + ONNX Runtime）。不联网、不上传图片，所有识别都在本机完成。

## 功能

- 打开本地图片文件、从剪贴板粘贴截图（Ctrl+V）
- 后台线程 OCR 识别，按原图坐标绘制识别框，点击结果高亮对应框
- 一键复制识别文本；每行都有独立「复制」按钮和「复制全部」
- **识别结果操作菜单**：右键或**双击**结果行 → 复制此行 / 复制全部 / 检测到网址时用系统默认浏览器打开
- **历史解析**：每次成功识别自动保存图片副本与结果，可随时回看、删除
- **设置面板**（Ctrl+, 或「设置」按钮）：
  - 自定义模型目录，或使用「恢复自动探测」（exe 同级 `models/` → 用户目录）
  - GitHub Release 版本检查与下载入口
  - QQ 交流群一键加入
- 缩放 / 适应窗口
- Windows 下可注册为图片文件的默认打开程序
- Release 构建隐藏控制台窗口，带专属应用图标
- 一键打包为可安装程序（Windows Inno Setup EXE / MSI、macOS DMG、Linux DEB）+ 便携包

## 快捷键

| 快捷键 | 功能 |
|---|---|
| Ctrl/Cmd + O | 打开图片 |
| Ctrl/Cmd + V | 粘贴剪贴板图片 |
| Ctrl/Cmd + R | 开始 OCR |
| Ctrl/Cmd + C | 复制识别文本 |
| Ctrl/Cmd + H | 切换历史面板 |
| Ctrl/Cmd + , | 打开设置 |
| + / - | 放大 / 缩小 |
| 0 | 适应窗口 |
| 双击识别行 | 弹出复制 / 浏览器打开菜单 |

## 从源码构建

需要 Rust 1.95+。首次构建需联网准备模型与运行时，之后运行完全离线。

```bash
# 1. 一次性准备（联网）
cargo run --bin fetch-runtime     # 下载 ONNX Runtime 动态库到 target/debug
cargo run --bin fetch-models      # 下载 PP-OCRv5 模型到用户数据目录

# 2. 构建
cargo build --release

# 3. 把运行时与模型放到 release 目录（打包脚本会自动完成）
cp target/debug/onnxruntime.dll target/release/
cargo run --bin fetch-models -- target/release/models

# 4. 运行
target/release/pic-ocr-viewer.exe your-image.png
```

无界面命令行识别：

```bash
target/release/pic-ocr-viewer.exe --ocr your-image.png
```

## 设为默认图片查看器

```bash
# 注册（普通用户权限即可，只写 HKCU）
pic-ocr-viewer.exe --install-assoc
# 卸载
pic-ocr-viewer.exe --uninstall-assoc
```

注册后到「设置 → 应用 → 默认应用 → 按文件类型选择默认值」中，把 `.png/.jpg/...` 选为 Pic OCR Viewer。程序界面上也有「设为图片默认程序」按钮。

Windows 8+ 的默认程序由 UserChoice（带哈希校验）保护，任何程序都无法静默改写，因此最后一步必须由用户在系统设置中确认。

## 一键打包

单平台本机打包：

```bash
python tools/package.py
# 产物在 dist/<platform>-<arch>/：可安装程序 + 便携包
```

多端同步（在 CI 中三平台分别跑 `package.py`，再汇总）：

```bash
python tools/package_all.py sync    # 汇总 dist/* 到 dist/all/ 并生成 SHA-256 清单
python tools/package_all.py verify  # 校验清单
```

发布到 GitHub Releases（复用本机 git 凭据，自动建 tag、上传安装包；可重复执行更新资产）：

```bash
python tools/publish_release.py
python tools/publish_release.py --tag v0.1.1 --notes "本次更新说明"
```

仓库自带 `.github/workflows/package.yml`，推送 `v*` 标签或在 Actions 手动触发，会自动在 Windows/macOS/Linux 三个 runner 上构建、打包并汇总为单一发布包。

### Windows 安装器

- **首选：Inno Setup**（`tools/installer.iss`，生成带安装路径选择的 EXE）。安装 Inno Setup 6 后 `package.py` 会自动找到 `ISCC.exe`；也可把它放到 `tools/vendor/inno/ISCC.exe`。模型会安装到 `{app}\models`，与 exe 同级。
- **兼容：WiX MSI**。WiX 6 及 UI 扩展：

```bash
dotnet tool install --global wix --version 6.0.2
wix extension add WixToolset.UI.wixext/6.0.2
```

MSI 安装向导中的「Installation Folder」页允许自定义安装路径。macOS DMG 需要 `hdiutil`；Linux DEB 需要 `dpkg-deb`。这些工具缺失时脚本会跳过对应格式，仍生成便携包。

### 模型目录优先级

程序按以下顺序查找模型，**优先使用安装目录内的模型**：

1. 设置面板中用户指定的目录（保存到 `%LOCALAPPDATA%/pic-ocr-viewer/settings.json`）
2. 环境变量 `PIC_OCR_MODELS`
3. **exe 同级的 `models/`**（安装包和便携版都把模型放在这里）
4. 当前工作目录的 `models/`（源码运行）
5. `%LOCALAPPDATA%/pic-ocr-viewer/models/`（兜底）

> 旧版 MSI 曾把模型文件平铺到安装根目录（没有 `models/` 子目录），导致程序回退到 AppData 里的模型。现已修复打包脚本；若你已安装旧版，可在「设置 → 常规 → 选择模型目录」指向安装目录下的 `models` 文件夹，或重新安装新版。

## 版本管控与 QQ 群

- 设置面板「更新」页通过 GitHub Releases API 检查新版本，可一键打开下载页；仅检查时联网，OCR 始终离线。
- 设置面板「常规」页和工具栏都有 QQ 交流群入口：点击用默认浏览器打开群邀请链接。

图标由 `tools/make_icon.py` 用纯 Python 标准库生成（相框 + 扫描线 + OCR 徽章）：

```bash
python tools/make_icon.py
```

## 离线说明

运行时强制使用 `ModelDownloadMode::Never`，缺失模型直接报错，绝不联网。发布包内已包含 `models/` 与 ONNX Runtime 动态库，解压后即可完全离线使用。
