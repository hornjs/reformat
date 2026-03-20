# reformat-lang-toml

## 概述

TOML formatter 实现。

## 责任边界

- 处理 `.toml`
- 控制数组、内联表和表之间空行
- 支持键排序与数组自动展开或收起

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- TOML 配置：
  - `toml_trailing_comma`
  - `toml_sort_keys`
  - `toml_inline_table_expand`
  - `toml_array_auto_expand`
  - `toml_array_auto_collapse`
  - `toml_compact_arrays`
  - `toml_blank_lines_between_tables`

## 验证

```bash
cargo test -p reformat-lang-toml
```
