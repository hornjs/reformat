# reformat-lang-ini

## 概述

INI formatter 实现。

## 责任边界

- 处理 `.ini`
- 规范化节、键值对和节之间空行
- 支持键排序、节排序和注释风格控制

## 当前支持的配置

- 通用配置：行尾、最终换行、行尾空白
- INI 配置：
  - `ini_space_around_equals`
  - `ini_sort_sections`
  - `ini_sort_keys`
  - `ini_blank_lines_between_sections`
  - `ini_comment_style`

## 验证

```bash
cargo test -p reformat-lang-ini
```
