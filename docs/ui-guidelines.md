# Ciel UI 设计与实现规范

凡涉及界面布局、样式、弹窗、Tooltip、设置页、Hub、Git 面板或外观系统的改动，先遵循本文档。

---

## 1. 颜色主题与背景

在「设置 → 外观」独立选择颜色主题和背景模式。首次启动使用深色主题与纯色背景。

- **主题**由 `ThemeMode::{System, Light, Dark}` 表示，保存在 `interface.json`。启动时窗口读取偏好，手动切换时同步调用 `tx.set_color_scheme`。`ui::begin_frame` 每帧结合 `cx.system_dark()` 解析实际明暗，组件使用 `ui::is_dark()` 和 `ui::kit()` 取值。
- **背景**由 `Wallpaper::has_wallpaper()` 判断。首次加载期间使用当前主题的纯色表面，更换时保留原壁纸直到新资源就绪。纯色下浮层、Tooltip 和表面均不挂载 `backdrop_blur`，壁纸层跳过模糊和 `glass.wgsl` 折射。
- **玻璃**沿用 `Soft / Liquid / Frosted / Plain` 四种材质。壁纸、侧栏和内容区的遮罩在深色下压暗背景，在浅色下提亮背景。浅色按材质设置最低遮罩，兼顾暗色图片和视频中的亮度变化。浮层从 `BACKDROP` 读取侧栏材质参数。
- **缓存**中保存了颜色的 `memo` 节点须将 `ui::theme_key(s)` 纳入键，覆盖实际明暗、纯色或壁纸、原始强调色。切换主题时保留消息 ID、虚拟行标识、滚动位置和交互状态。

---

## 2. 中性灰阶与语义色

结构层采用中性灰阶（R = G = B），禁止在底色、画布、浮层和凹槽中混入蓝紫色偏。统一通过 `src/ui.rs` 导出的表面原语绘制结构层。

| 层级 | 深色纯色 | 浅色纯色 | 原语与位置 |
| :--- | :--- | :--- | :--- |
| 窗口基底 | `#0c0c0c` | `#eeeeee` | 窗口根背景、顶栏、分栏间隙 |
| 侧栏 / 主画布 | `#131313` / `#181818` | `#f6f6f6` / `#fdfdfd` | `sidebar_surface()` / `surface()` |
| 输入区 / 用户气泡 | `#212121` / `#262626` | `#ffffff` / `#f0f0f0` | `composer_surface()` / `bubble_surface()` |
| 代码、终端与凹槽 | `#111111` | `#f5f5f5` | `code_surface()`、`inset()`、`search()`、`segmented()` |
| 媒体占位 / 设置外卡 | `#202020` / `#1e1e1e` | `#f4f4f4` / `#ffffff` | `media_surface()` / `settings_card()` |
| 浮层 / 内联浮卡 / Tooltip | `#212121` / `#1f1f1f` / `#2a2a2a` | `#ffffff` | `floating_panel()`、`inline_panel()`、`cx.help_look(...)` |

纯色下浮层和 Tooltip 的背景必须 **100% 不透明（`0xff`）**，防止底层代码透字。正文、次要文字、辅助文字和反色文字分别用 `ink()`、`muted()`、`faint()`、`inverse()`。悬停、选中、边界和阴影用 `hover()`、`selected_fill()`、`border()`、`shadow()`。状态色使用 `Tone`。自定义强调色保留用户输入的 RGBA，绘制时使用按参考底色校正对比度的 `accent()`。

Markdown、Diff、终端和自定义着色器均需读取当前主题。终端保留应用显式指定的颜色，工具补丁允许单独切换明暗。图像像素、标注颜色和品牌图标按内容呈现，有两套图标时在渲染时选择对应版本。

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
| 弹出菜单与模态遮罩 | `ui::popup(...)`、`ui::floating_panel()`、`ui::modal_scrim(subtle)` |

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
- **切换验收**：交叉检查深浅主题与纯色、壁纸背景。在同一运行时模拟系统明暗变化，核对长列表、已展开的工具输出、终端和全屏图表。检查最低遮罩下的文字可读性。
- **临时截图代码不入库**：验收完成后清理临时测试代码，保持工作区干净。
