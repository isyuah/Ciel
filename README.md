# Ciel

Ciel 是一个用 Rust 和 Rune 开发的 Windows 原生 Codex 桌面客户端，支持多项目会话、草稿、Git 变更审阅、桌面通知和动态壁纸。

## 从源码运行

在 Windows x64 上安装 Visual Studio 的“使用 C++ 的桌面开发”工作负载、Windows SDK、Git 和 Rustup。安装并登录 [Codex CLI](https://github.com/openai/codex)，确保终端能运行 `codex`。Ciel 通过 `codex app-server --stdio` 连接本地服务。

```powershell
git clone https://github.com/isyuah/Ciel.git
cd Ciel
rustup toolchain install nightly --profile minimal
cargo +nightly run --release --locked
```

Cargo 会从 [Ciel 使用的 Rune Fork](https://github.com/isyuah/rune) 获取锁定版本。内存分析和基准复现步骤见 [MEMORY.md](MEMORY.md)。
