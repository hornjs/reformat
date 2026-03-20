# reformat-lang-html

## 概述

HTML formatter 实现。

## 责任边界

- 处理 `.html` 和 `.htm`
- 控制属性换行、属性排序、空元素风格和块级空行
- 为 Vue template 部分提供底层 HTML 格式化能力

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- HTML 配置：
  - `html_attribute_wrap`
  - `html_attribute_wrap_threshold`
  - `html_void_style`
  - `html_quote_style`
  - `html_indent_inner`
  - `html_indent_script_style`
  - `html_single_line_element`
  - `html_sort_attributes`
  - `html_self_closing_tag`
  - `html_blank_line_between_blocks`
  - `html_max_attributes_per_line`

## 验证

```bash
cargo test -p reformat-lang-html
```
