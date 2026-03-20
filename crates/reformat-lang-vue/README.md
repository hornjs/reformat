# reformat-lang-vue

## 概述

Vue SFC formatter 实现。顶层使用社区维护的 `tree-sitter-vue` grammar 解析 SFC 结构，再把 `template`、`script`、`style` 分发到对应 formatter。

## 责任边界

- 处理 `.vue`
- 顶层块识别基于 Vue grammar，而不是 HTML parser
- template 复用 HTML formatter
- script 根据 `lang` 选择 JavaScript 或 TypeScript formatter
- style 根据 `lang` 选择 CSS、SCSS 或 LESS formatter
- 保留 Vue 模板语法，例如插值和指令属性

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- 继承 HTML、JavaScript、TypeScript、CSS、SCSS、LESS 的相关配置
- Vue 专用配置：
  - `vue_indent_script_and_style`
  - `vue_component_order`
  - `vue_block_spacing`

## 验证

```bash
cargo test -p reformat-lang-vue
```
