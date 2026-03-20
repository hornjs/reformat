# reformat-lang-xml

## 概述

XML formatter 实现，基于 `tree-sitter-xml`。

## 责任边界

- 处理 `.xml`
- 处理 XML declaration、doctype、element、comment、CDATA
- 不再复用 HTML parser

## 当前支持的配置

- 通用配置：缩进、行尾、最终换行、行尾空白

## 验证

```bash
cargo test -p reformat-lang-xml
```
