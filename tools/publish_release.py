#!/usr/bin/env python3
"""Create a GitHub release and upload local installer assets.

Uses the GitHub token already stored in git's credential helper (no extra
dependency). Idempotent: re-running updates the existing release's assets.

Usage:
    python tools/publish_release.py                 # use defaults
    python tools/publish_release.py --tag v0.1.2 --notes "..."
"""
from __future__ import annotations

import argparse
import json
import os
import subprocess
import sys
import urllib.error
import urllib.request
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parent.parent
OWNER = "Odysue"
REPO = "PicViewer"
API = "https://api.github.com"
UPLOADS = "https://uploads.github.com"
TAG = "v0.1.2"
TITLE = "v0.1.2 · 图片/视频查看器 + 离线 OCR"
NOTES = """基于 Rust + GPUI 的跨平台离线图片/视频查看器，内置 PP-OCRv5 中文模型。

## 下载
- **pic-ocr-viewer-0.1.2-windows-x64-setup.exe** — Inno Setup 安装程序，默认安装到 D:\\Pic OCR Viewer
- **pic-ocr-viewer-0.1.2-windows-x64-setup.msi** — MSI 安装程序（企业部署用）
- **pic-ocr-viewer-0.1.2-windows-x64-portable.zip** — 便携版（exe + 运行时 + 模型，解压即用）

macOS / Linux 版本请用仓库中的 `tools/package.py` 自行构建，或在 Actions 下载多端产物。

## 本次更新
- 工具栏移到底部，设置按钮移到右上角，QQ 群入口仅保留在设置面板
- 修复打开设置/QQ 群时闪出 cmd 控制台窗口的问题（改用 ShellExecuteW）
- 图片支持 0/90/180/270 度旋转，识别框随旋转同步映射
- 扩展图片格式支持（PNG/JPG/WebP/GIF/TIFF/AVIF/QOI 等）并注册右键「打开方式」
- 增加常见视频格式播放能力（需本机 ffmpeg，或一键用系统播放器打开）
- 视频/图片均可通过「打开方式关联」按钮加入 Windows 右键菜单

## 主要功能
- 打开本地图片 / 视频 / 剪贴板粘贴截图（Ctrl+V）
- 离线 OCR（PP-OCRv5），识别框叠加、结果列表与置信度
- 右键或双击结果行：复制 / 复制全部 / 网址用浏览器打开
- 历史解析记录、缩放适应、图片旋转、视频播放/暂停
- 设置面板：自定义模型目录、GitHub Release 版本检查、QQ 交流群入口

需要 Windows 10 x64。OCR 完全离线；视频帧解码需本机有 ffmpeg。"""


def github_token() -> str:
    p = subprocess.run(
        ["git", "credential", "fill"],
        input="protocol=https\nhost=github.com\n",
        capture_output=True,
        text=True,
    )
    creds = dict(
        line.split("=", 1)
        for line in p.stdout.strip().splitlines()
        if "=" in line
    )
    token = creds.get("password", "")
    if not token:
        raise RuntimeError("未找到 GitHub 凭据（git credential fill 为空）")
    return token


def request(method: str, url: str, token: str, payload=None, raw: bytes | None = None,
            content_type: str | None = None):
    headers = {
        "Authorization": f"Bearer {token}",
        "User-Agent": "pic-ocr-viewer-release",
        "Accept": "application/vnd.github+json",
        "X-GitHub-Api-Version": "2022-11-28",
    }
    data = raw
    if payload is not None:
        data = json.dumps(payload).encode()
        headers["Content-Type"] = "application/json"
    if content_type:
        headers["Content-Type"] = content_type
    req = urllib.request.Request(url, data=data, headers=headers, method=method)
    try:
        with urllib.request.urlopen(req, timeout=600) as resp:
            body = resp.read().decode(errors="replace")
            return resp.status, json.loads(body) if body else {}
    except urllib.error.HTTPError as e:
        detail = e.read().decode(errors="replace")
        raise RuntimeError(f"{method} {url} -> HTTP {e.code}: {detail[:500]}") from e


def ensure_tag(token: str, sha: str, tag: str):
    path = f"/repos/{OWNER}/{REPO}/git/refs/tags/{tag}"
    try:
        request("GET", API + path, token)
        print(f"tag {tag} already exists")
    except RuntimeError:
        request("POST", API + f"/repos/{OWNER}/{REPO}/git/refs", token,
                {"ref": f"refs/tags/{tag}", "sha": sha})
        print(f"created tag {tag} -> {sha[:8]}")


def ensure_release(token: str, tag: str, title: str, notes: str) -> int:
    try:
        _, data = request("GET", API + f"/repos/{OWNER}/{REPO}/releases/tags/{tag}", token)
        print(f"release {tag} exists (id={data['id']})")
        return data["id"]
    except RuntimeError:
        _, data = request("POST", API + f"/repos/{OWNER}/{REPO}/releases", token, {
            "tag_name": tag,
            "name": title,
            "body": notes,
            "draft": False,
            "prerelease": False,
        })
        print(f"created release {tag} (id={data['id']})")
        return data["id"]


def upload_asset(token: str, release_id: int, path: Path, name: str | None = None):
    name = name or path.name
    # GitHub 不允许同名资产重复上传；先删除已有同名资产，保证脚本可重复执行。
    try:
        _, existing = request(
            "GET", API + f"/repos/{OWNER}/{REPO}/releases/{release_id}/assets", token)
        for old in existing:
            if old.get("name") == name:
                request("DELETE", API + f"/repos/{OWNER}/{REPO}/releases/assets/{old['id']}", token)
                print(f"  removed stale asset {name}")
                break
    except RuntimeError as error:
        print(f"  warning: could not list assets: {error}")

    url = f"{UPLOADS}/repos/{OWNER}/{REPO}/releases/{release_id}/assets?name={name}"
    print(f"uploading {name} ({path.stat().st_size / 1048576:.1f} MiB) ...", flush=True)
    with path.open("rb") as f:
        raw = f.read()
    _, data = request("POST", url, token, raw=raw, content_type="application/octet-stream")
    print(f"  -> {data.get('browser_download_url')}")
    return data


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--tag", default=TAG)
    parser.add_argument("--title", default=TITLE)
    parser.add_argument("--notes", default=NOTES)
    parser.add_argument("--dist", default=str(REPO_ROOT / "dist" / "all"))
    args = parser.parse_args()

    token = github_token()
    dist = Path(args.dist)
    assets = [
        dist / "pic-ocr-viewer-0.1.2-windows-x64-setup.exe",
        dist / "pic-ocr-viewer-0.1.2-windows-x64-setup.msi",
        dist / "pic-ocr-viewer-0.1.2-windows-x64-portable.zip",
        dist / "manifest.json",
    ]
    for asset in assets:
        if not asset.is_file():
            raise SystemExit(f"missing asset: {asset}")

    # 用远端 main 的提交建标签：即使本地分支尚未与远端同步也不会指向不存在的对象。
    _, remote = request("GET", f"{API}/repos/{OWNER}/{REPO}/git/ref/heads/main", token)
    sha = remote["object"]["sha"]
    print(f"tagging remote main at {sha[:12]}")
    ensure_tag(token, sha, args.tag)
    release_id = ensure_release(token, args.tag, args.title, args.notes)

    for asset in assets:
        upload_asset(token, release_id, asset)

    print(f"\nRelease URL: https://github.com/{OWNER}/{REPO}/releases/tag/{args.tag}")


if __name__ == "__main__":
    main()
