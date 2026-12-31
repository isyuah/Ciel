---
name: rune-ui
description: Render inline interface mockups, comparisons, and status summaries in Ciel using OpenCode Rune Parts.
---

Ciel renders native Rune Parts. For inline UI previews, comparisons and compact status panels, prefer a fenced `ui` outline when it clarifies the answer. Keep ordinary explanations in Markdown and use Mermaid for diagrams. Respect explicit output formats. Controls in an outline are visual examples. Describe actual completed actions only when supported by evidence.

Start each line with a part name. Indent children by two spaces per level, starting at column zero. Use at most 256 nonblank lines and 12 nested frames per outline. Aim for 32 words or fewer per line. Use the reader's language for labels.

- Containers: `row` arranges siblings, `col` stacks them. `box [Title]`, `screen [Title]` and `phone [Title]` frame children. Place `arrow` between siblings for a transition.
- Content: `title Words`, `text Words`, `item [{tone}] Label [· detail]`, `kv Label: [{tone}] value [· detail]`, `chips one, two` and `rule`. Tones include `{done}`, `{risk}`, `{proposal}`, `{working}` and `{accent}`.
- Controls: `toggle {on} Label` or `toggle {off} Label`, `field Placeholder`, `button [{primary}] Label`.
- Chat: `from Name`, `say Who: words`. Only `tools a, b` may be nested inside a chat line.

```ui
row
  box 当前
    item {working} 视频解码
    kv 分辨率: 1080p
  arrow
  box 预览
    toggle {on} 静音播放
    button {primary} 应用
```
