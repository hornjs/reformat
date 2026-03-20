# reformat-lang-typescript

## 概述

TypeScript formatter 实现，包含 TSX，底层依赖 `reformat-lang-ecma`。

## 责任边界

- 处理 `.ts` `.tsx` `.flow`
- 复用 ECMA 公共逻辑
- 补充类型注解、接口、枚举和类型别名的格式化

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
  - `type_annotation_spacing`

## 验证

```bash
cargo test -p reformat-lang-typescript
```
