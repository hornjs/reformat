# reformat-lang-scss

## 概述

SCSS formatter 实现，复用 CSS 家族的通用能力并扩展 SCSS 语法。

## 责任边界

- 处理 `.scss`
- 复用 CSS 规则块、颜色和选择器相关格式化
- 增加 SCSS 自有语法的遍历处理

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
cargo test -p reformat-lang-scss
```
