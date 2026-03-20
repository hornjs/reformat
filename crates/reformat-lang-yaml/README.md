# reformat-lang-yaml

## 概述

YAML formatter 实现。

## 责任边界

- 处理 `.yaml` `.yml`
- 控制 flow 集合、引号、键排序和文档起止标记

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白
- YAML 配置：
  - `yaml_quote_style`
  - `yaml_bracket_spacing`
  - `yaml_trailing_comma`
  - `yaml_sort_keys`
  - `yaml_flow_sequence`
  - `yaml_flow_mapping`
  - `yaml_document_start`
  - `yaml_document_end`

## 验证

```bash
cargo test -p reformat-lang-yaml
```
