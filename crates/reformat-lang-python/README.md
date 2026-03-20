# reformat-lang-python

## 概述

Python formatter 实现。

## 责任边界

- 处理 `.py`
- 标准化引号、尾逗号和常见空行策略
- 处理 import、函数、类和控制流的基础格式化

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白、最大行宽
- Python 配置：
  - `python_quote_style`
  - `python_trailing_comma`
  - `python_magic_trailing_comma`
  - `python_blank_lines_after_imports`
  - `python_blank_lines_between_methods`
  - `python_blank_lines_between_top_level`

## 验证

```bash
cargo test -p reformat-lang-python
```
