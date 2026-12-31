# Ciel Agent 开发规范

Ciel 是基于 Rust（nightly）与 Rune 构建的原生 Codex 桌面客户端。

## 全局硬约束

- **安全与边界**：全仓启用 `#![forbid(unsafe_code)]`，禁止引入 `unsafe`；严禁在代码、测试或日志中暴露 `~/.codex/*` 凭据、令牌或发布私钥。
- **结构化日志** 使用 `tracing` 记录关键操作的失败、超时和降级原因，用字段标注阶段、请求 ID 和错误码，避免写入对话正文、附件内容或完整 RPC 报文。排查时查看「设置 → 诊断与维护 → 运行日志」。
- **构建与测试**：按改动影响面运行针对性测试，例如 `cargo test --bin ciel -- <模块前缀>`；合并主干或触及全局边界时运行全量测试（Windows CI 使用串行 `--test-threads=1`）。

## 按任务阅读专项文档

| 任务类型 | 必读文档 |
| :--- | :--- |
| 修改界面、组件、样式、弹窗、Tooltip、设置页或外观 | [`docs/ui-guidelines.md`](docs/ui-guidelines.md) |
| 涉及内存占用、视频壁纸解码或滚动帧率优化 | [`MEMORY.md`](MEMORY.md) |
| 涉及安装包构建、Ed25519 更新清单签名或发布流程 | [`README.md`](README.md) |

## UI 改动快速红线（详见 `docs/ui-guidelines.md`）

1. **双模式表面优先复用原语**：首次启动默认为纯色深灰模式，禁止手写 `Color::BLACK.alpha(...)` 无边框容器；统一使用 `src/ui.rs` 语义表面原语（`floating_panel`、`inline_panel`、`composer_surface`、`bubble_surface`、`code_surface`、`inset`、`search`、`segmented` 等）。
2. **纯中性黑灰，零藏蓝**：纯色背景、画布、浮层与凹槽统一使用中性灰黑阶梯，禁止混入墨蓝/藏蓝色偏；纯色模式下浮层与 Tooltip 必须 100% 不透明（`0xff`）且不挂 `backdrop_blur`。
3. **拒绝敷衍排版**：禁止用 `" · "` 拼接状态/类型/键值，禁止在表单与弹窗里把裸 `ui::button()` 当万能按钮，禁止自绘状态小圆点；改用 `ui::badge`、`ui::kv_row`、`ui::primary/secondary/ghost/danger` 和内置图标。
