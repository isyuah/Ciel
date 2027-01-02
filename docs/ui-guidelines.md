# Ciel UI 设计与实现规范

凡涉及界面布局、样式、弹窗、Tooltip、设置页、Hub、Git 面板或外观系统的改动，先遵循本文档。

---

## 1. 双模式表面架构（纯色优先 + 壁纸玻璃）

Ciel 同时支持**纯色深灰模式**（首次启动默认）与**壁纸玻璃模式**（`Soft / Liquid / Frosted / Plain`）：

- **单一状态源**：`Wallpaper::has_wallpaper()`（`src/wallpaper.rs`）返回 `background == Background::Wallpaper && current.is_some()`。首次加载期间使用纯色深灰。更换壁纸时继续显示原壁纸，等新资源就绪再切换。
- **帧级上下文**：`shell::view()` 每帧调用 `ui::begin_frame()`，将 `!s.wallpaper.has_wallpaper()` 与侧栏材质配置写入线程局部 `BACKDROP`。业务组件**不要直接判断壁纸路径或自己拼玻璃效果**，优先调用 `src/ui.rs` 的语义表面原语。
- **性能原则**：纯色模式下不挂载 `backdrop_blur`，`Wallpaper::view()` 也不执行模糊或 `glass.wgsl` 折射着色器。
- **第三方样式适配**：仅在无法直接包裹 `El` 原语处（如 `MarkdownStyle`、自定义滑轨、进度条轨道）通过 `ui::is_solid()` 分流取色。

---

## 2. 纯中性黑灰色阶（零墨蓝 / 藏蓝）

纯色模式下所有结构层严格使用**中性黑灰**（R = G = B），禁止给底色、画布、浮层、凹槽混入蓝紫色偏：

| 层级 | 纯色模式色值与描边 | 壁纸模式表现 | 对应原语 / 区域 |
| :--- | :--- | :--- | :--- |
| **L0 窗口基底** | `#0c0c0c` | 壁纸 + `dim` / `blur` | 窗口根背景、顶栏、分栏 6px 间隙 |
| **L1 结构画布** | 侧栏 `#131313` + `1px white/7.5%`<br>主画布 `#181818` + `1px white/8%` | `Surface::paint()` | `ui::sidebar_surface()`、`ui::surface()` |
| **L2 内容容器** | 输入框 `#212121` + 渐变描边与阴影<br>用户气泡 `#262626` + `1px white/9.5%`<br>代码/终端/Diff/Parts `#111111` + `1px white/9.5%`<br>音频/媒体占位 `#202020` + `1px white/9.5%`<br>设置外卡 `#1e1e1e` + 渐变描边 | 暗色半透明 + `0.8px white/8%~14%` 细描边 | `ui::composer_surface()`、`ui::bubble_surface()`、`ui::code_surface()`、`ui::media_surface()`、`ui::settings_card()` |
| **L3 凹槽 / 轨道** | `#111111 ~ #121212` + `1px white/9.5%~11%` | `BLACK.alpha(0.20~0.26)` + 细描边 | `ui::inset()`、`ui::search()`、`ui::segmented()`、进度条轨道 |
| **L4 浮层 / Tooltip** | 浮层 `#212121`（`0xff`）+ 顶部高光渐变描边 + 强阴影<br>内联浮卡 `#1f1f1f`（`0xff`）<br>原生 Tooltip `#2a2a2a`（`0xff`）+ `1px white/18%` 描边 | 中性 `#101010` 半透明玻璃 + 联动 `backdrop_blur` | `ui::floating_panel()`、`ui::inline_panel()`、`cx.help_look(...)`、`ui::modal_scrim()` |

> **线性合成注意**：纯色模式下浮层和 Tooltip 必须保持 **100% 不透明（`0xff`）**。即使只留 2% 透明（`0xfa`），盖在白色代码上经线性空间混合仍会出现肉眼可见的透字重影。

---

## 3. `src/ui.rs` 语义组件原语速查

新增界面元素时优先复用以下原语，保持全站视觉一致：

| 场景 | 应使用的原语 |
| :--- | :--- |
| 主操作 / 次操作 / 轻量操作 / 危险操作 | `ui::primary()` / `ui::secondary()` / `ui::ghost()` / `ui::danger()` |
| 状态、来源、阶段、类别标签 | `ui::badge(title, Tone::{Neutral, Accent, Success, Warning, Danger})` |
| 信息分组卡片 | `ui::section_card()` |
| 键值对展示行 | `ui::kv_row(key, value_el)`、`ui::kv_text(key, value)` |
| 关键指标（KPI）卡 | `ui::stat_card(title, value, sub)` |
| 可选条目卡片（权限、迁移项、分支等） | `ui::option_card(selected)` |
| 布尔开关 | `ui::toggle(checked, disabled)` |
| 快捷键提示 | `ui::keycap(key)` |
| 分段控件 | `ui::segmented(ui::segments(...))` |
| 单行/搜索输入框 | `ui::search(edit, key, placeholder)` |
| 内嵌等宽日志/代码/输入凹槽 | `ui::inset(el)` |
| 弹出菜单与模态遮罩 | `ui::popup(...)`、`ui::floating_panel()`、`ui::modal_scrim(light)` |

---

## 4. 明确禁止的反模式

- **禁止**直接用 `Color::BLACK.alpha(...)` 不加边框作为容器背景（纯色模式下会直接隐身）。
- **禁止**用 `" · "` 拼接状态、类型、配置来源或键值对文字；用 `badge`、`kv_row` 和合理间距表达信息层级。
- **禁止**在表单、弹窗、设置页、Hub 等操作区把裸 `ui::button()` 当万能按钮（裸 `ui::button()` 仅限顶栏菜单项、紧凑文字触发器等无框轻量入口）。
- **禁止**自绘状态小圆点（如 `el().size(6., 6.).radius(3.)`）；用不带圆点的 `ui::badge()` 或 `rune_theme_opencode::icons` 图标。
- **禁止**在 `field("标签", control)` 里给右侧控件传无约束的 `.w_full()`（例如 `ui::search()`），否则会把左侧 `.shrink()` 标签挤到 0 宽；右侧输入框需显式 `.w(...)`。

---

## 5. Rune 布局与视觉验证注意事项

- **纵向居中**：`col()` 沿主轴垂直居中必须用 `.justify_center()`（配合显式 `.py(...)`），不要误用 `.center_y()`（在 `col()` 下不会把子项垂直居中，容易导致内容贴顶边框）。
- **动态同级节点加 Key**：在 `col()` / `row()` 中按条件增删兄弟节点（例如切换设置项显隐）时，为同级动态节点补充 `.key(...)`，避免 debug 构建触发 `unkeyed sibling shift` 并导致状态错位。
- **离屏 GPU 视觉验收**：验证 UI 效果优先使用 Rune 离屏 GPU 渲染，不要拉起真实桌面窗口或操控用户主桌面：
  ```rust
  use rune::render::{Gpu, OFFSCREEN_FORMAT, Offscreen, Renderer, write_png};
  let gpu = Gpu::headless();
  let offscreen = Offscreen::new(&gpu.device, w as u32, h as u32);
  let mut renderer = Renderer::new(&gpu.device, OFFSCREEN_FORMAT);
  rt.frame(0.05);
  rt.settle_all();
  rt.frame(0.05);
  renderer.render_runtime_to_offscreen(&gpu.device, &gpu.queue, &offscreen, &mut rt);
  let pixels = offscreen.read(&gpu.device);
  write_png(path, w as u32, h as u32, &pixels)?;
  ```
- **临时截图代码不入库**：验收完成后清理临时测试代码，保持工作区干净。
