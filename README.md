# Ciel

Ciel 是一款用 Rust 和 Rune 构建的轻量原生 Codex 桌面客户端，支持多项目会话、网页预览、终端、Git 变更审阅和动态壁纸。项目采用 [MIT 许可证](LICENSE)。

## 安装与更新

运行 Ciel 需要安装 [Codex CLI](https://github.com/openai/codex)。Ciel 会沿用本机的 Codex 配置，也可以在「设置 → 账户」中选择 ChatGPT 登录、设备码登录或填写 API Key。

- [Windows x64 安装包](https://github.com/isyuah/Ciel/releases/latest/download/CielApp-win-Setup.exe) 安装到 `%LOCALAPPDATA%\CielApp`，配置和草稿存放在 `%LOCALAPPDATA%\Ciel`。
- [macOS Apple 芯片安装包](https://github.com/isyuah/Ciel/releases/latest/download/Ciel-macos-arm64.dmg) 适用于 macOS 13 及以上版本。打开 DMG，把 Ciel 拖到“应用程序”。配置和草稿存放在 `~/Library/Application Support/Ciel`，日志存放在 `~/Library/Logs/Ciel`。
- [Linux amd64 安装包](https://github.com/isyuah/Ciel/releases/latest/download/ciel_amd64.deb) 面向 Ubuntu 24.04 和 Debian 13。在下载目录运行 `sudo apt install ./ciel_amd64.deb`，从应用菜单或终端执行 `ciel`。配置和草稿存放在 `$XDG_CONFIG_HOME/Ciel`，默认是 `~/.config/Ciel`。

macOS 版使用 Ad-hoc 本地签名，未通过 Apple Developer ID 签名和公证。首次打开若系统提示无法验证开发者，请先确认下载来源，再到“系统设置 → 隐私与安全性”中选择“仍要打开”。网页预览需要在“应用程序”中安装 Google Chrome、Chromium 或 Microsoft Edge。

Linux 支持 Wayland 和 X11。建议保留 apt 推荐依赖，中文显示使用 Noto CJK，音频和视频壁纸使用 GStreamer。网页预览需要 Chromium 或 Google Chrome。

如果从 Finder 或应用菜单启动时找不到 Codex，在「设置 → 通用 → Codex CLI 路径」填写 `command -v codex` 输出的完整路径，然后重启 Codex 服务。

安装版启动时及每 6 小时检查一次稳定版。点击顶栏的“更新”可阅读更新日志和下载更新，也可以从“帮助 → 检查更新”手动检查。Windows 可在任务结束后重启更新。macOS 和 Linux 下载完成后点击“打开所在文件夹”。macOS 用 ⌘Q 退出 Ciel，打开 DMG 并替换“应用程序”中的旧版。Linux 用系统软件包管理器安装已校验的 .deb 文件，再重新打开 Ciel。

在“设置 → 通用 → 软件更新”中可以切换自动检查、自动下载、预发布和 GitHub 下载代理。默认只开启自动检查。代理模板示例为 `https://gh-proxy.com/{url}`。客户端先用内置 Ed25519 公钥验签，再按清单校验更新包大小和 SHA-256。验证失败时可通过弹窗中的官方发布页手动下载安装。

## 从源码运行

安装 Git 和 Rustup，确保终端能运行 `codex`。Ciel 通过 `codex app-server --stdio` 连接本地服务。Windows x64 还需要 Visual Studio 的“使用 C++ 的桌面开发”工作负载和 Windows SDK。macOS 需要 Xcode 命令行工具，可运行 `xcode-select --install` 安装。Ubuntu 24.04 或 Debian 13 可用以下命令准备构建、测试和打包环境。

```bash
sudo apt update
sudo apt install build-essential cmake pkg-config libssl-dev dpkg-dev jq desktop-file-utils \
  libwayland-client0 libx11-6 libxkbcommon-x11-0 libvulkan1 mesa-vulkan-drivers fonts-noto-cjk \
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good gstreamer1.0-libav
```

```powershell
git clone https://github.com/isyuah/Ciel.git
cd Ciel
rustup toolchain install nightly --profile minimal
cargo +nightly run --release --locked
```

Cargo 会从 [Ciel 使用的 Rune Fork](https://github.com/isyuah/rune) 获取锁定版本。内存分析和基准复现步骤见 [MEMORY.md](MEMORY.md)。

## 构建与发布

[构建与发布工作流](.github/workflows/build.yml) 在推送到 main、提交 PR 或手动触发时运行测试并生成三个平台的安装包。Linux 在 Ubuntu 24.04 上构建，再用同一个包在 Ubuntu 24.04 和 Debian 13 中安装并渲染示例会话。macOS 在 Apple 芯片运行器上挂载 DMG、复制和验证应用，再启动示例会话检查界面树。

需要查看 macOS 实际界面时，在 Actions → Build and Release → Run workflow 选择分支并勾选 `macos_visuals`。该次只运行 macOS 任务，额外检查 Codex CLI 握手和 Chromium 集成。下载 `Ciel-macos-visuals` 并解压，打开 `index.html` 查看截图和操作视频。产物保留 14 天。日常 CI 默认关闭录制。

验收脚本在安装包中的 Ciel 窗口中操作示例会话和临时 Git 项目。PNG 和无声 MP4 取自 Rune 渲染帧。系统允许截屏时会额外保存带原生窗口控件的 `*-appkit.png`。渲染日志和录制统计也在压缩包内。

在 Apple 芯片 Mac 上安装 jq 后，运行 `bash tools/pack-macos.sh` 生成 `target/distribution/Ciel-macos-arm64.dmg`。打包脚本使用系统自带的 `codesign` 和 `hdiutil`，设置最低部署版本为 macOS 13。

本地构建 Linux amd64 包时，运行 `bash tools/pack-linux.sh`，默认输出到 Cargo 目标目录的 `distribution/ciel_amd64.deb`。脚本使用 `dpkg-shlibdeps` 按构建机生成依赖版本，面向上述两个系统分发时请在 Ubuntu 24.04 上构建。

本地构建 Windows x64 包时，用 PowerShell 7.3+ 和 .NET SDK 执行以下命令，输出目录为 `target/distribution`。再次打包时可通过 `-Destination` 指定新目录。

```powershell
cargo +nightly build --release --locked
dotnet tool install vpk --tool-path target/vpk --version 1.2.161
./tools/pack.ps1
```

发布者将与 [更新公钥](assets/update-public.pem) 配对的完整 PKCS#8 PEM 放入 Actions Secret `CIEL_UPDATE_PRIVATE_KEY`。更新 Cargo.toml 版本和 Cargo.lock 后，推送与版本一致的标签（如 `v0.1.0`），工作流自动签署清单并创建 Release。附注标签的内容用作 Markdown 更新日志，轻量标签使用提交摘要。带预发布版本号的标签（如 `v0.2.0-beta.1`）发布到预发布通道。

稳定版从 `releases/latest/download/` 获取清单及同名的 `.sig` 签名，Windows 使用 `latest.json`，macOS DMG 使用 `latest-macos-arm64-dmg.json`，Linux DEB 使用 `latest-linux-amd64-deb.json`。预发布通道另读 `releases/download/preview/` 下的同名附件。清单有效期为 365 天。Windows 用上一稳定版生成并复验增量包，增量不可用时下载完整包。macOS 和 Linux 下载完整安装包。更新清单签名与各平台的应用代码签名相互独立。

更换电脑时，已有 Secret 可继续用于发布。若私钥及其备份全部丢失且 Secret 也不可用，使用 [密钥生成脚本](tools/new-update-key.ps1) 在新目录生成密钥对，替换公钥和 Secret 后发布新版本。旧客户端需从官方发布页手动覆盖安装一次，以信任新公钥。
