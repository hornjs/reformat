# reformat-lang-css

## 概述

CSS formatter 实现，并为 SCSS 和 LESS 提供可复用的 CSS 级格式化逻辑。

## 责任边界

- 处理 `.css`
- 规范化规则块、声明、选择器和值列表
- 为 `reformat-lang-scss` 和 `reformat-lang-less` 提供共享逻辑

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- CSS 家族配置：
  - `property_sort`
  - `selector_combinator_spacing`
  - `color_case`
  - `hex_short`
  - `newline_between_rules`
  - `declaration_colon_space`
  - `single_line_rule`
  - `selector_list_newline`
  - `value_list_newline`
  - `function_parentheses_space`
  - `css_quote_style`
  - `no_eol_semicolon`
  - `color_function_notation`
  - `shorthand_property`

## 验证

```bash
cargo test -p reformat-lang-css
```
