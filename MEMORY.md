# Windows 内存与视频壁纸基准

## 缓存预算

- [会话历史](src/sessions/history_cache.rs) 中，活动会话以 16 MiB 为回收目标，按游标回收已读且滚出视口的历史前缀。后台可回收会话合计最多 16 MiB、64 个，空闲订阅上限为 8。进行中的任务、待审批、编辑和草稿需保留。
- [视频转码缓存](src/wallpaper/cache/files.rs) 是磁盘缓存，上限为 6 个文件、512 MiB。测试原片解码时关闭转码缓存，避免命中较低分辨率的副本。

## 参考数据

[官网数据](website/src/components/Memory.astro) 使用提交 `687cdd0` 的 Windows 11 x64 Release 构建。每轮运行 16 秒，约每 450 ms 采样一次，取第 8 秒起的主进程私有工作集中位数，再取三轮中位数。示例会话跳过 Codex 服务、草稿数据库和托盘。单位为 MiB。

| 场景 | 第 1 轮 | 第 2 轮 | 第 3 轮 | 中位数 |
| --- | ---: | ---: | ---: | ---: |
| 纯色背景普通对话 | 60.04 | 59.84 | 59.19 | 59.84 |
| 纯色背景万行流式滚动 | 62.10 | 62.73 | 63.28 | 62.73 |
| 对话与 4K60 视频壁纸 | 177.11 | 181.97 | 180.21 | 180.21 |

视频为 3840 × 2160、60 fps 的 H.264 原片，三轮均使用 GPU 硬解。解码器、GPU 驻留页和片源分辨率会显著影响私有工作集。冷启动卡顿与循环点重开解码器会影响帧间隔，比较时同时记录启动峰值、解码方式和开流次数。

## 复现

在仓库根目录用 PowerShell 7 运行。将 `-Video` 参数换成本地片源路径。脚本为每轮创建隔离配置，固定背景模式，除 `default` 外沿用本机字体。`static` 使用内置静态壁纸，`plain` 播放原片并关闭玻璃效果。视频场景未观测到取帧或 GPU 解码活动时会报错并跳过该轮写入。

```powershell
cargo +nightly build --release --locked
./tools/memory.ps1 -KeepVisible -Cases chat,stress,video-chat -Video .\sample.mp4 -Runs 3 -Seconds 16
./tools/memory.ps1 -KeepVisible -Cases stress,video-stress -Video .\sample.mp4 -Trace -Runs 1 -Seconds 12
./tools/memory.ps1 -KeepVisible -Cases restore -Video .\sample.mp4 -Runs 1 -Seconds 23
```

结果追加到 `target/memory.jsonl`。`private` 是稳态私有工作集，`peak_private` 是采样峰值，`ws` 包括共享页，`commit` 是私有提交量。稳态起点取 10 秒和单轮时长一半中的较早值。排查启动峰值可用 `-SampleMs 50`，分析原生内存用 `-Native`，分析界面帧与提交次数用 `-Trace`。视频场景在 300 秒内记录逐帧日志，可检查 `interval_ms`、`over_50ms`、`decoderOpens` 与 `hardware`。
