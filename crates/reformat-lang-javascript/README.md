# reformat-lang-javascript

## 概述

JavaScript formatter 实现，底层依赖 `reformat-lang-ecma`。

## 责任边界

- 处理 `.js` `.mjs` `.cjs` `.jsx`
- 为 JavaScript 和 JSX 提供语言入口
- 复用 ECMA 公共逻辑，不单独维护另一套遍历器

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- ECMA 配置：
  - `semicolons`
  - `quote_style`
  - `trailing_comma`
  - `arrow_parens`
  - `jsx_bracket_same_line`
  - `bracket_spacing`
  - `object_curly_newline`
  - `array_bracket_newline`
  - `quote_props`
  - `single_attribute_per_line`
  - `operator_linebreak`
  - `brace_style`

## 验证

```bash
cargo test -p reformat-lang-javascript
```
