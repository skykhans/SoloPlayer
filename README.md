# Solo Player

Solo Player 是用 Rust、GPUI 和 libmpv 开发的 Windows 与 macOS 音视频播放器。支持打开本地文件或媒体链接、旋转、字幕、多音轨、画中画和历史续播。格式取决于所用的 libmpv 构建。

## 播放操作

- 点按进度条可跳转。拖动时显示目标时间，松手后跳转。本地视频支持在进度条上悬停和拖动预览（带章节标记与 A-B 区间标记），并缓存最近查看的缩略图。音量条及播放画面均支持用滚轮调节音量，播放画面按住 `Ctrl` 滚动滚轮可自由缩放画面（50%–200%）。
- 在播放画面右键可打开快捷菜单，支持打开文件/文件夹/链接、播放控制、置顶、画中画、画质增强、画面比例/尺寸/缩放/旋转翻转、音轨与字幕切换、播放顺序、A-B 区间重复、截图、截取视频、导出视频、截取 GIF、打开所在文件夹及媒体信息。
- 在「设置 → 常规」可开启「无痕播放」，播放时不记录本地历史。
- 默认页提供「打开媒体」「打开图片」「打开链接」。最近播放最多显示 4 张缩略图，点击可续播，点击「更多」可查看完整历史。
- 双击播放画面可最大化主窗口，再双击可恢复原尺寸。
- 上下工具栏默认隐藏。鼠标移入播放区域时，两条工具栏以透明背景浮在画面上。全屏播放时，鼠标静止 2 秒后自动隐藏。
- 播放时点击底栏音量与全屏之间的齿轮打开设置。音量和倍速菜单分别从对应按钮上方打开。
- 将鼠标移入窗口后，点击画面右缘的箭头展开或收起侧边栏，也可按 `P`。侧边栏提供播放列表、播放历史、音轨、章节和媒体信息。
- 播放列表和播放历史以缩略图显示，鼠标悬停可查看文件名。单击播放列表的缩略图即可播放，拖动缩略图可调整顺序。单击历史缩略图可续播，按住 `Shift` 单击可从头播放。
- 在「设置 → 画面比例」选择原始比例、`16:9`、`4:3`、`1:1` 或 `21:9`。选择会应用到视频主窗口和画中画，并在重启后保留。按 `Z` 切换原始尺寸与适应窗口。普通窗口会随画面调整，超出屏幕可用空间时会等比缩小画面。
- 单项播放在当前项结束后停止，单项循环从头重播当前项，列表循环从队尾回到第一项。单项模式下仍可手动切换上一项和下一项。
- 本地音视频和可跳转的网络媒体会保存播放位置，BT 和 eD2k 也使用同一套历史记录。重新打开媒体或切换到队列中的媒体时默认续播。
- 同目录下的同名 SRT、ASS、VTT 会随视频加载。按 `S` 打开字幕面板。「字幕轨」可切换字幕、导入文件或粘贴 HTTPS 字幕直链。隐藏后重新显示时会恢复当前字幕轨。
- 按 `I` 打开画中画并隐藏主窗口。小窗默认在屏幕右下方置顶，单击画面可播放或暂停，拖动画面可移动小窗。鼠标移入时，右上角显示 `1×` / `2×` 尺寸、置顶、恢复主窗口和关闭按钮。关闭小窗也会恢复主窗口。
- 视频截图直接取自视频帧。视频文件画面里已有的黑边会随画面保存。

## 照片幻灯片

- 在默认页点击「打开图片」选择一张或多张照片，也可以把文件夹或照片拖入窗口。照片按文件名排序，也可在侧边栏直接选片。鼠标移入照片界面时，画面左右两侧显示翻页箭头。打开上次浏览过的照片文件夹会回到当时的位置。
- 默认每张停留 5 秒。在「设置」中调整停留时间，按空格或点击照片暂停，按 `←` / `→` 翻页。顺序播放停在末张，列表循环回到首张。
- 照片按 EXIF 方向显示。按 `R` 或 `Shift+R` 向右或向左旋转，点击恢复方向图标复位。按 `F` 切换全屏。

## 在线字幕

在 OpenSubtitles 注册账号并取得 API 密钥。启动播放器前设置 `SOLO_OPENSUBTITLES_API_KEY`，下载时还需设置 `SOLO_OPENSUBTITLES_USERNAME` 和 `SOLO_OPENSUBTITLES_PASSWORD`。 [OpenSubtitles API](https://opensubtitles.stoplight.io/docs/opensubtitles-api/e3750fd63a100-getting-started)

播放媒体时按 `S`，打开「在线搜索」并点击「搜索当前媒体」。播放器优先按本地文件哈希查找，随后按片名和首选字幕语言查找。点击结果后才会下载并加载字幕。

## 链接播放

- 在默认页点击「打开链接」，输入或粘贴 HTTP、HTTPS、FTP、远程 `.torrent`、`magnet:`、`ed2k://|file|…` 或 `thunder://` 链接，再点击「播放」即可边下边播。打开链接的快捷键为 `Ctrl+Shift+O`（Windows）或 `⌘⇧O`（macOS）。
- 本地 `.torrent` 可直接打开或拖进窗口。BT 链接或种子含有多个可播放文件时，会弹出列表。单击文件开始下载，其他可播放文件也会加入队列。只有一个可播放文件时直接开始。
- eD2k 通过本机 aMule 下载并在校验完成后播放。启用 aMule 的本地外部连接，配置 `amulecmd` 能从命令行连接，并在启动播放器前将 `SOLO_AMULE_INCOMING` 指向 aMule 的已完成下载目录。

## 智能字幕

普通播放和加载现有字幕无需安装 AI 组件。智能字幕适用于带音轨的本地媒体。组件只需安装一次，开始语音识别时播放器会启动本机 Whisper，退出播放器时自动关闭。

### 安装识别组件

Windows x64 构建 Release 后，在项目目录执行以下命令。脚本把 whisper.cpp 与多语言 `ggml-base.bin` 安装到 `target\release\whisper`。移动 `solo-player.exe` 时一同移动 `whisper` 文件夹。 [whisper.cpp](https://github.com/ggml-org/whisper.cpp)

```powershell
.\scripts\install-whisper.ps1
```

macOS 可用 Homebrew 安装 CMake，再从 whisper.cpp 源码构建 `whisper-server`。将可执行文件和模型放到用户应用支持目录。适用于 Apple Silicon 和 Intel 本机构建，待 Mac 真机验收。

```bash
brew install cmake
git clone --branch v1.8.3 --depth 1 https://github.com/ggml-org/whisper.cpp.git
cmake -S whisper.cpp -B whisper.cpp/build -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF -DWHISPER_BUILD_SERVER=ON
cmake --build whisper.cpp/build --config Release --target whisper-server --parallel
whisper_dir="$HOME/Library/Application Support/Solo Player/whisper"
mkdir -p "$whisper_dir"
install -m 755 whisper.cpp/build/bin/whisper-server "$whisper_dir/"
curl --fail --location https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin -o "$whisper_dir/ggml-base.bin"
```

### 生成和翻译

打开媒体并按 `S`，切到「语音识别」。在「识别设置」里选择语言和输出方式，默认「自动 · 原文」。返回面板后点击「开启实时字幕」或「识别整段并加载字幕」。

选择「简体中文」或「中外双语」时，可切换翻译引擎。

- **在线 DeepSeek**。启动播放器前设置 `DEEPSEEK_API_KEY`。默认模型为 `deepseek-v4-flash`，可用 `SOLO_DEEPSEEK_MODEL` 指定。DeepSeek 接收 Whisper 识别出的字幕文本。 [DeepSeek API](https://api-docs.deepseek.com/)
- **离线 Ollama**。仅在使用本地翻译时安装 Ollama，执行 `ollama pull qwen2.5:7b`，并确保 Ollama 服务正在本机 `11434` 端口运行。 [Ollama](https://ollama.com/)

## 提取视频音频

1. 打开带音轨的本地视频。如果有多条音轨，先在侧边栏的音轨页选择要导出的一条。
2. 点击左侧工具栏的音符下载图标，悬停提示为「提取音轨」。
3. 选择保存位置。默认采用视频文件名，导出整条音轨为 16 位 PCM `.wav`。可在导出期间继续播放，状态栏会显示结果。

选择尚未使用的文件名。遇到同名文件时，状态栏会提示文件已存在。

## 导出视频

1. 打开本地视频，点击工具栏的画面下载图标，悬停提示为「导出视频为 MP4」。独立窗口会显示打开时的源视频及当前音轨。macOS 也可以从「文件」菜单打开。
2. 直接点击分辨率、帧率和音轨选项。选择「自定义」可输入宽高。
3. 默认使用「画质优先」，可直接选择画质档位。选择「目标大小」后输入目标 MB，导出结果会显示实际大小。
4. 默认保存到源视频目录。点击文件夹图标可更改位置或文件名。点击导出图标或按 `Enter` 开始导出。主窗口可以继续播放，进度旁的关闭图标可取消编码。已有的同名文件会保留。
5. 导出完成后，点击「打开文件」播放成品，或点击「打开所在文件夹」在文件管理器中定位成品。

播放器使用随应用加载的 libmpv，将整段视频编码为 H.264 MP4。有选中的音轨时随视频导出为 AAC，无声视频可直接导出。视频导出要求 libmpv 构建提供 `libx264` 和 `aac` 编码器。

## 在 Windows 上运行

将 `Solo-Player-Windows-x64.zip` 解压到同一个目录，双击 `solo-player.exe`。便携包已包含 `libmpv-2.dll`，也可以将本地媒体路径作为第一个命令行参数。

从源码打包需要 x64 MSVC Rust 工具链、Visual Studio C++ Build Tools、Windows SDK 和 x64 `libmpv-2.dll`。脚本输出 `target\Solo-Player-Windows-x64.zip`。 [mpv Windows 构建](https://github.com/shinchiro/mpv-winbuild-cmake/releases)

```powershell
.\scripts\package-windows.ps1 -MpvDll 'C:\path\to\libmpv-2.dll'
```

当前实测平台为 Windows x64。常用输入包括 MP4、MKV、MOV、WebM、AVI、MP3、AAC、FLAC、WAV，以及 JPEG、PNG、BMP、TIFF、WebP 照片。音视频解码能力随 libmpv 构建而定，实测结果见开发计划。

## 在 macOS 上构建和安装

在目标架构的 Mac 上安装 Rust、Homebrew 和 Xcode Command Line Tools。Apple Silicon 使用原生 arm64 工具链，Intel 使用 x86_64 工具链。

```bash
brew install mpv dylibbundler
bash scripts/package-macos.sh
open 'target/Solo Player.app'
```

将生成的 `Solo Player.app` 拖到「应用程序」。脚本会把 libmpv 及其动态依赖放入 `.app` 并进行本机临时签名。macOS 构建和安装待真机验收。分发到其他 Mac 时需要 Developer ID 签名和公证。

## 快捷键

| 快捷键 | 操作 |
| --- | --- |
| `Ctrl+O`（Windows）或 `⌘O`（macOS） | 打开媒体 |
| `空格` | 播放、暂停或重播 |
| `←` / `→` | 后退或前进 5 秒 |
| `↑` / `↓` | 调高或调低音量 |
| `M` | 切换静音 |
| `F` / `Esc` | 切换全屏或退出全屏 |
| `R` / `Shift+R` | 向右或向左旋转 90° |
| `S` / `P` | 显示或隐藏字幕面板、侧边栏 |
| `Page Up` / `Page Down` | 上一个或下一个媒体 |
| `X` | 停止 |
| `C` / `I` / `Z` | 截图、切换画中画、切换原始尺寸 |
| `[` / `]` | 上一章或下一章 |
| `⌘Q`（macOS） | 退出播放器 |

[开发计划和验收进度](PLAN.md)
