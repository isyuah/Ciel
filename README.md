# Ciel

Ciel 是一款用 Rust 和 Rune 构建的轻量原生 Codex 桌面客户端，支持多项目会话、网页预览、终端、Git 变更审阅和动态壁纸。项目采用 [MIT 许可证](LICENSE)。

## 安装与更新

目前提供 [Windows x64 安装包](https://github.com/isyuah/Ciel/releases/latest/download/CielApp-win-Setup.exe)。运行 Ciel 需要安装 [Codex CLI](https://github.com/openai/codex)。Ciel 会沿用本机的 Codex 配置，也可以在「设置 → 账户」中选择 ChatGPT 登录、设备码登录或填写 API Key。程序安装在 `%LOCALAPPDATA%\CielApp`，配置和草稿存放在 `%LOCALAPPDATA%\Ciel`。

安装版启动时及每 6 小时检查一次稳定版。点击顶栏的“更新”可阅读更新日志和下载更新。任务结束后点击“重启并更新”完成安装。也可以从“帮助 → 检查更新”手动检查。

在“设置 → 诊断与维护”中可以切换自动检查、自动下载、预发布和 GitHub 下载代理。默认只开启自动检查。代理模板示例为 `https://gh-proxy.com/{url}`。客户端先用内置 Ed25519 公钥验签，再按清单校验更新包大小和 SHA-256。验证失败时可通过弹窗中的官方发布页手动下载安装。

## 从源码运行

在 Windows x64 上安装 Visual Studio 的“使用 C++ 的桌面开发”工作负载、Windows SDK、Git 和 Rustup。安装 [Codex CLI](https://github.com/openai/codex)，确保终端能运行 `codex`。Ciel 通过 `codex app-server --stdio` 连接本地服务。

```powershell
git clone https://github.com/isyuah/Ciel.git
cd Ciel
rustup toolchain install nightly --profile minimal
cargo +nightly run --release --locked
```

Cargo 会从 [Ciel 使用的 Rune Fork](https://github.com/isyuah/rune) 获取锁定版本。内存分析和基准复现步骤见 [MEMORY.md](MEMORY.md)。

## 构建与发布

[Windows 工作流](.github/workflows/windows.yml) 在推送到 main、提交 PR 或手动触发时运行测试，并生成可下载的安装包。需要在本地打包时，用 PowerShell 7.3+ 和 .NET SDK 执行以下命令，输出目录为 `target/distribution`。再次打包时可通过 `-Destination` 指定新目录。

```powershell
cargo +nightly build --release --locked
dotnet tool install vpk --tool-path target/vpk --version 1.2.161
./tools/pack.ps1
```

发布者将与 [更新公钥](assets/update-public.pem) 配对的完整 PKCS#8 PEM 放入 Actions Secret `CIEL_UPDATE_PRIVATE_KEY`。更新 Cargo.toml 版本和 Cargo.lock 后，推送与版本一致的标签（如 `v0.1.0`），工作流自动签署清单并创建 Release。附注标签的内容用作 Markdown 更新日志，轻量标签使用提交摘要。带预发布版本号的标签（如 `v0.2.0-beta.1`）发布到预发布通道。

稳定版使用 `releases/latest/download/latest.json` 和 `latest.json.sig`，预发布通道另读 `releases/download/preview/` 下的同名附件。清单有效期为 365 天。工作流用上一稳定版生成并复验增量包，客户端在增量不可用时下载完整包。更新清单签名与 Windows Authenticode 代码签名相互独立。

更换电脑时，已有 Secret 可继续用于发布。若私钥及其备份全部丢失且 Secret 也不可用，使用 [密钥生成脚本](tools/new-update-key.ps1) 在新目录生成密钥对，替换公钥和 Secret 后发布新版本。旧客户端需从官方发布页手动覆盖安装一次，以信任新公钥。
