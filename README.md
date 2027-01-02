<div align="center">

<img src="docs/app-icon.png" alt="Campus Weekly Sports Icon" width="88" height="88" />

# Campus Weekly Sports

### ✨ 过去一周国内外热门体育赛事采集 · 16:9 广播级模板 · 1080p 一键渲染工作台 ✨

专为 **校园体育播报、每周体育快讯、社团短视频与大屏展示** 打造的轻量级工具  
**6 大核心赛事 + 2 大国际大赛预留** · **统一 F1 官方电视转播视觉** · **3D 金属曲线变速转场** · **一键渲染 1920×1080 MP4**

<p>
  <a href="https://github.com/aikenwu-git/campus-weekly-sports/releases/latest">
    <img src="https://img.shields.io/github/v/release/aikenwu-git/campus-weekly-sports?style=flat-square&logo=github&color=2563eb&label=%E6%9C%80%E6%96%B0%E7%89%88%E6%9C%AC" alt="Latest Release" />
  </a>
  <img src="https://img.shields.io/badge/Python-3.9%2B-3776ab?style=flat-square&logo=python&logoColor=white" alt="Python 3.9+" />
  <img src="https://img.shields.io/badge/依赖-零第三方库-10b981?style=flat-square" alt="Zero Dependencies" />
  <img src="https://img.shields.io/badge/输出-1920%C3%971080%2025%2F30%2F50%2F60fps-e10600?style=flat-square" alt="1080p MP4 Export" />
  <a href="LICENSE">
    <img src="https://img.shields.io/badge/License-MIT-f59e0b?style=flat-square" alt="MIT License" />
  </a>
</p>

<p>
  <a href="#-一键下载使用">⬇️ 一键下载</a> •
  <a href="#-界面与成片预览">🖼️ 界面预览</a> •
  <a href="#-覆盖赛事与亮点">✨ 核心亮点</a> •
  <a href="#-源码运行">💻 源码运行</a> •
  <a href="#-项目结构">🗂️ 项目结构</a>
</p>

</div>

---

## 🖼️ 界面与成片预览

> 左侧超椭圆控制板一键拉取过去一周活跃赛事，右侧严格锁定 **16:9** 广播级预览舞台，支持直接一键渲染输出 **1920×1080** 标准 H.264 MP4 成片。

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
| 🪟 **Windows 完整单文件版** | `CampusWeeklySports-*-win64-full-ffmpeg.exe` | **强烈推荐**：单文件内置原生便携 FFmpeg 与离线字体，放到桌面双击即可满速启用 **6 路并发 + 静帧零重编码拼接** 导出 1080p MP4 |
| 🪟 **Windows 轻量单文件版** | `CampusWeeklySports-*-win64-portable-lite.exe` | 体积小巧，不含 FFmpeg，适合快速预览与全屏播报（导出默认走浏览器内置 H.264） |
| 🪟 **Windows 完整压缩包版** | `CampusWeeklySports-*-win64-full.zip` | 解压即用，包含 EXE 与外置 `tools/ffmpeg.exe`（免单文件自解压，启动更快） |
| 🤖 **Android 手机版 (APK)** | `CampusWeeklySports-*-android.apk` | **安卓 8.0+ 原生客户端**：Material 3 适配 + 自适应图标 + 横屏全屏播报 + 内置 GPU 硬件编码，约 30 秒极速导出 1080p60 MP4 直存相册 |
| 🐧 **Linux 完整 / 轻量版 (x86_64)** | `CampusWeeklySports-*-linux-x86_64-full.tar.gz` / `.zip` / `lite.tar.gz` | 独立二进制可执行文件，完整版内置静态 FFmpeg |
| 📦 **全平台源码绿色版** | `CampusWeeklySports-*-portable-source.zip` | 零 `pip` 依赖、含离线字体与脚本，支持 Windows / macOS（含 `.command` 启动器）/ Linux |

> 💡 **贴心体验**：支持无黑框静默启动，关闭浏览器标签页后自动退出后台进程（渲染导出或选择目录期间自动保持运行不误退）；所有运行缓存与配置统一保存在系统 `文档\CampusWeeklySports` 目录中，绝不在 `.exe` 旁边生成杂乱文件。

---

## ✨ 覆盖赛事与亮点

### 🏆 6 大常规赛事 + 2 大国际大赛预留

| 项目 | 播报模板内容 | 说明 |
| :--- | :--- | :--- |
| 🏎️ **F1 一级方程式** | 最近大奖赛前十完赛成绩 + **全员车手总积分榜** + **全部 11 支车队总积分榜** | 全中文译名、官方车队色条、第 1 名纯白反色冠军条 |
| 🏀 **NBA 美职篮** | 过去一周焦点比赛战报（含本场最佳球员） + 本周单场高分球星榜 | 自动筛选近 7 天完赛场次，2×2 广播卡片呈现 |
| ⚽ **UEFA 欧冠 & 英超** | 欧冠最新比赛日战报 + **英超 20 队完整实时积分榜** + 英超本周赛果 | 主流豪门与俱乐部官方中文名及配色 |
| 🎮 **英雄联盟（LoL）** | 官方赛事近期战果 + **LPL / LCK 顶级战队五路首发阵容表** | 上 / 野 / 中 / 下 / 辅五路垂直对齐 |
| 🎯 **无畏契约（VCT）** | **CN 赛区战队实力榜** + 本周大赛赛果 | 覆盖 EDG / BLG / FPX / TE / WOL / XLG 等 CN 劲旅 |
| 🏅 **奥运会 / 冬奥会 & FIFA 世界杯** | 底部专属 **「重大国际大赛专题（预留）」** 分区 | 非大赛周期自动跳过并展示倒计时，正赛开打自动激活 |

### 🎬 广播级设计与高效渲染引擎

- **📅 周五出稿友好（近 7 天自动筛活）**：默认开启「仅展示过去一周有比赛的项目」，自动识别并跳过当前休赛项目（标注 `休赛` / `预留`），仍支持随时手动勾选预览。
- **📺 统一 F1 电视转播视觉**：全赛事统一 4 层几何斜切演播室背景、官方裁切正方形赛事 Logo（左上徽标 + 右下大水印）、冠军行/焦点战纯白反色高亮与自适应防裁切分页。
- **🌀 完整广播片头片尾 + 2.5s 3D 金属转场**：首帧自带 **3 秒「校园体育新闻」片头停顿**，接双扇斜切碳纤 3D 装甲闸门 + 6 层 Z 轴厚度晶曜徽标碑平滑入场，结尾自带 **1.6 秒缓慢黑场**收尾；全转场零闪帧无缝衔接。
- **⚡ 6 路动态并发 + 零重编码静帧复用 1080p MP4 导出**：严格锁定 **16:9 · 1920×1080 Full HD**，支持 **`25 / 30 / 50 / 60 fps`** 恒定帧率与 **`5 / 8 / 10 秒`**（默认 8 秒）轮播时长；内置内容哈希去重、静帧 1 秒 GOP 零重编码无损拼接与 NVIDIA NVENC / 多核 `libx264` 自动择优，默认导出至系统「下载」目录并支持自定义目录，输出标准 `H.264 High · yuv420p (TV) · BT.709 · faststart` MP4，可直接导入 **剪映 / Premiere / DaVinci / 校园导播台**。
- **🌐 直连优先 + 可选代理扩展**：所有赛事接口均为海外公开体育站，通常国内宽带可直接访问；如遇校园网海外限速，可在右上角「设置」中填入本地 HTTP 代理地址一键切换。

---

## 💻 源码运行

仅需 **Python 3.9+**（无需 `pip install` 任何第三方包）与 Windows 自带 **Microsoft Edge / Chrome**：

```bash
# 1. 克隆仓库
git clone https://github.com/aikenwu-git/campus-weekly-sports.git
cd campus-weekly-sports

# 2. 启动工作台（Windows 推荐直接双击「启动体育模板工作台.vbs」全程无黑框）
python web_app.py
```

> 可选提速：将 Windows 便携版 `ffmpeg.exe` 放入项目 `tools/ffmpeg.exe`，导出时即自动启用 **4 路并发 + FFmpeg `libx264` 广播级封装管道**；不放则自动使用浏览器内置 H.264 编码器。

---

## 🗂️ 项目结构

```text
campus-weekly-sports/
├── .github/workflows/
│   └── release.yml             # 🏷️ 推送 v* 标签自动构建含便携 FFmpeg 的 Windows 发布包
├── assets/
│   ├── app.ico                    # 🎨 多尺寸 Windows EXE 应用图标（16–256px）
│   └── app.svg                    # 📐 矢量图标源文件
├── docs/
│   ├── app-icon.png               # 🎨 项目展示图标
│   ├── preview-workbench-v5.png   # 🖼️ 主工作台与 16:9 舞台 1080p 预览图
│   ├── preview-f1-board-v5.png    # 🖼️ F1 1080p 导出帧预览
│   └── preview-3d-stinger-v5.png  # 🖼️ 3D 金属跨赛事转场 1080p 预览
├── web/
│   ├── index.html                 # 🎨 16:9 广播模板舞台、3D 转场与一键导出控制台
│   ├── favicon.png                # 🔖 网页标签页图标
│   ├── fonts/                     # 🔤 内嵌开源离线字体（得意黑 + 思源黑体 Regular/Bold + Chakra Petch）
│   └── logos/*.png                  # 🏅 8 大赛事正方形透明底广播 Logo
├── web_app.py                  # 🌐 本地多线程 HTTP 服务（含心跳防误退与目录选择接口）
├── renderer.py                 # 🎬 4 路并发离屏 1080p 渲染引擎（FFmpeg / WebCodecs 双引擎）
├── mp4_muxer.py                # 📦 纯 Python 标准库 ISO-BMFF H.264 MP4 封装器
├── fetchers.py                 # ⚡ 8 路并发体育赛事数据抓取器
├── translations.py             # 🔤 车手、车队、俱乐部、国家队官方中文译名与品牌色表
├── storage.py                  # 💾 本地数据缓存与用户设置持久化
├── 启动体育模板工作台.vbs       # 🚀 Windows 无黑框一键启动器（推荐）
├── 启动体育模板工作台.bat       # 🚀 Windows 快捷批处理启动器
├── .gitignore
├── LICENSE
└── README.md
```

---

## 📄 开源协议

本项目基于 [MIT License](LICENSE) 开源，欢迎自由使用与二次定制。
