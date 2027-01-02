<div align="center">

<img src="docs/app-icon.png" alt="Campus Weekly Sports Icon" width="88" height="88" />

# Campus Weekly Sports

### ✨ 过去一周国内外热门体育赛事采集 · 16:9 广播级模板 · 1080p60 一键渲染工作台 ✨

专为 **校园体育播报、每周体育快讯、社团短视频与大屏展示** 打造的原生跨平台广播级工具  
**Rust 原生独立桌面引擎** · **真 60fps 所见即所得导出** · **6 大常规赛事 + 2 大国际大赛预留** · **3D 金属转场 & 灵动延迟进度条**

<p>
  <a href="https://github.com/aikenwu-git/campus-weekly-sports/releases/latest">
    <img src="https://img.shields.io/github/v/release/aikenwu-git/campus-weekly-sports?style=flat-square&logo=github&color=2563eb&label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Rust-Native%20Desktop-f97316?style=flat-square&logo=rust&logoColor=white" alt="Rust Native Desktop" />
  <img src="https://img.shields.io/badge/Android-GPU%201080p60-10b981?style=flat-square&logo=android&logoColor=white" alt="Android GPU APK" />
  <img src="https://img.shields.io/badge/输出-1920%C3%971080%2025%2F30%2F50%2F60fps-e10600?style=flat-square" alt="1080p60 MP4 Export" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-f59e0b?style=flat-square" alt="MIT License" />
  </a>
</p>

<p>
  <a href="#-一键下载使用">⬇️ 一键下载</a> •
  <a href="#-界面与成片预览">🖼️ 界面预览</a> •
  <a href="#-覆盖赛事与亮点">✨ 核心亮点</a> •
  <a href="#-源码编译与运行">💻 源码运行</a> •
  <a href="#-项目结构">🗂️ 项目结构</a>
</p>

</div>

---

## 🖼️ 界面与成片预览

> 独立原生桌面窗口，左侧超椭圆控制板一键拉取过去一周活跃赛事，右侧严格锁定 **16:9** 广播级预览舞台，预览与导出 **100% 所见即所得**，一键输出 **1920×1080 · 60fps** 标准 H.264 MP4 成片。

<p align="center">
  <img src="docs/preview-workbench-v5.png" alt="主工作台与 16:9 广播舞台 1080p 预览" width="96%" />
</p>

<details open>
<summary>🎬 <strong>1920×1080 导出成片抽帧预览（F1 广播级分类表 & 3D 金属跨赛事转场）</strong></summary>
<br />
<p align="center">
  <img src="docs/preview-f1-board-v5.png" alt="F1 广播级前十完赛成绩表 1080p 导出帧" width="48%" />
  &nbsp;
  <img src="docs/preview-3d-stinger-v5.png" alt="3D 金属跨赛事转场 1080p 导出帧" width="48%" />
</p>
</details>

---

## ⬇️ 一键下载使用

前往右侧 **[📦 Releases（发布页）](https://github.com/aikenwu-git/campus-weekly-sports/releases/latest)** 下载对应版本：

| 平台 / 版本 | 文件名 | 特点 |
| :--- | :--- | :--- |
| 🪟 **Windows 完整单文件版 (Rust)** | `CampusWeeklySports-*-win64-full-ffmpeg.exe` | **强烈推荐**：原生 Rust 单文件内嵌便携 FFmpeg 与离线字体（首次自动释放至文档目录，不弄脏桌面），双击即享满速真 60fps 1080p MP4 导出 |
| 🪟 **Windows 轻量单文件版 (Rust)** | `CampusWeeklySports-*-win64-portable-lite.exe` | 约 22 MB 精简原生桌面版，不含 FFmpeg，适合快速预览与全屏播报（导出支持自动识别系统 FFmpeg 或内置 H.264） |
| 🪟 **Windows 完整压缩包版 (Rust)** | `CampusWeeklySports-*-win64-full.zip` | 解压即用，包含 Rust 原生 EXE 与外置 `tools/ffmpeg.exe` |
| 🤖 **Android 手机版 (APK)** | `CampusWeeklySports-*-android.apk` | **安卓 8.0+ 原生客户端**：Material 3 适配 + 横屏沉浸全屏播报 + 内置 OpenGL ES GPU 3D 转场与 MediaCodec 硬件编码，约 30 秒极速导出 1080p60 MP4 直存相册 |
| 🐧 **Linux 完整 / 轻量版 (Rust x86_64)** | `CampusWeeklySports-*-linux-x86_64-full.tar.gz` / `.zip` / `lite.tar.gz` | 原生 Rust + WebKitGTK 桌面应用，完整版内置静态 FFmpeg |
| 📦 **全平台源码绿色版 (macOS 可用)** | `CampusWeeklySports-*-portable-source.zip` | 零 `pip` 依赖、含离线字体与脚本，支持 macOS（双击 `.command` 启动器）/ Windows / Linux |

> 💡 **纯净稳定运行**：原生独立窗口关闭即自动清理全部渲染子进程与临时目录，无僵尸进程残留；智能检测可用内存动态调度并发渲染路数，彻底告别系统弹窗；所有运行缓存与配置统一保存在系统 **`文档\CampusWeeklySports`** 目录，绝不在程序旁边生成杂乱文件。

---

## ✨ 覆盖赛事与亮点

### 🏆 6 大常规赛事 + 2 大国际大赛预留

| 项目 | 播报模板内容 | 说明 |
| :--- | :--- | :--- |
| 🏎️ **F1 一级方程式** | 最近大奖赛前十完赛成绩 + **全员车手总积分榜** + **全部 11 支车队总积分榜** | 全中文译名、官方车队色条、第 1 名纯白反色冠军条 |
| 🏀 **NBA 美职篮** | 过去一周焦点比赛战报（含本场最佳球员） + 本周单场高分球星榜 | 自动筛选近 7 天完赛场次，2×2 广播卡片呈现 |
| ⚽ **UEFA 欧冠 & 英超** | 欧冠最新比赛日战报（含周六决赛覆盖） + **英超 20 队完整实时积分榜** + 英超本周赛果 | 主流豪门与俱乐部官方中文名及配色 |
| 🎮 **英雄联盟（LoL）** | 官方赛事近期战果 + **LPL / LCK 顶级战队五路首发阵容表** | 上 / 野 / 中 / 下 / 辅五路垂直对齐 |
| 🎯 **无畏契约（VCT）** | **CN 赛区战队实力榜** + 本周大赛赛果 | 覆盖 EDG / BLG / FPX / TE / WOL / XLG 等 CN 劲旅 |
| 🏅 **奥运会 / 冬奥会 & FIFA 世界杯** | 底部专属 **「重大国际大赛专题（预留）」** 分区 | 非大赛周期自动跳过并展示倒计时，正赛开打自动激活 |

### 🎬 广播级视觉与真 60fps 所见即所得渲染引擎

- **🦀 全新 Rust 原生桌面引擎 (v2.0)**：基于 `tokio` + `axum` + `tao` + `wry` 全量重构，8 路并发体育抓取仅约 `2s`，原生独立应用窗口无黑框、零外部 DLL 依赖。
- **🎥 原生真 60fps + 100% 预览导出一致**：移除旧版帧率上限与时间基量化，直接以原生帧率逐帧实拍 live DOM 并通过精确 `-framerate` 管道送入 FFmpeg，同时统一关键帧与动画帧 JPEG 编码消除接缝闪帧，确保 **每一帧（1/60s）都真实丝滑、预览与导出完全一致**。
- **✨ 灵动广播动效**：首帧自带 **3 秒「校园体育新闻」片头停顿**，接双扇斜切碳纤 3D 金属闸门 + 6 层 Z 轴晶曜徽标碑转场；排行榜得分/积分长条自带 **1.65s 延迟滑行 + 1.25s 镜面扫光**（转场闸门退场后继续优雅滑行约 1.4s），比分卡片自带弹性入场与比分胶囊微弹，结尾自带 **1.6 秒缓慢黑场** 收尾。
- **⚡ RAM 自适应并发 + 静帧零重编码拼接**：跳过 80%+ 静态停留帧（1s GOP 无损 `-c copy` 拼接），结合 NVIDIA NVENC / Intel QSV / AMD AMF / 多核 `libx264` 自动择优与实时内存余量感知（避免低内存设备 OOM），输出标准 `1920×1080 · 25/30/50/60fps · H.264 High · yuv420p · BT.709 · faststart` MP4，直接导入 **剪映 / Premiere / DaVinci / 校园导播台**。
- **📅 周五出稿友好 + 直连优先**：默认开启「仅展示过去一周有比赛的项目」，自动跳过休赛项；海外公开体育接口通常可直连，如遇校园网限速可在设置中填写本地 HTTP / SOCKS5 代理地址一键切换。

---

## 💻 源码编译与运行

### 🦀 编译 Rust 原生桌面版

```bash
git clone https://github.com/aikenwu-git/campus-weekly-sports.git
cd campus-weekly-sports/desktop-rust

# 轻量版（自动识别 tools/ffmpeg.exe 或系统 PATH）
cargo build --release

# 完整内嵌 FFmpeg 版（需先将 ffmpeg.exe / ffmpeg 放入项目根目录 tools/）
cargo build --release --features embed-ffmpeg
```

### 🐍 Python 零依赖通用运行（支持 macOS / Linux / Windows，仅需 Python 3.9+）

```bash
cd campus-weekly-sports
# macOS 可直接双击「启动体育模板工作台.command」，Windows 可双击 .vbs
python web_app.py
```

---

## 🗂️ 项目结构

```text
campus-weekly-sports/
├── .github/workflows/
│   └── release.yml             # 🏷️ 推送 v* 标签自动构建 Windows/Linux Rust 原生版 + Android APK + 源码绿色版
├── desktop-rust/               # 🦀 Rust 原生独立桌面引擎与真 60fps 渲染管线（tokio + axum + tao + wry）
├── android/                    # 🤖 Android 8.0+ 原生 Kotlin 客户端（OpenGL ES 2.0 GPU 3D 转场 + MediaCodec）
├── assets/                     # 🎨 多尺寸应用图标（app.ico / app.svg）
├── docs/                       # 🖼️ 项目图标与 1080p 界面 / 成片预览图
├── web/                        # 🎨 16:9 广播模板舞台、3D 转场、离线四层字体与 8 大赛事 Logo
├── web_app.py / renderer.py / mp4_muxer.py / fetchers.py / translations.py / storage.py
├── 启动体育模板工作台.command / .vbs / .bat
└── LICENSE / README.md
```

---

## 📄 开源协议

本项目基于 [MIT License](LICENSE) 开源，欢迎自由使用与二次定制。
