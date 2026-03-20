# reformat-lang-ecma

## 概述

ECMA 语言族共享实现，供 JavaScript 和 TypeScript formatter 调用。

## 责任边界

- 处理 JS / TS 共享语法树遍历与输出
- 统一对象、数组、控制流、JSX/TSX 和花括号风格
- 为 TS 保留类型相关空格控制

## 当前支持的配置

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
cargo test -p reformat-lang-ecma
```
