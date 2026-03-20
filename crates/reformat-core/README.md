# reformat-core

## 概述

`reformat-core` 提供整个 workspace 的公共抽象和通用配置模型。

## 责任边界

- 定义 `FormatConfig`
- 定义 `Formatter` trait
- 定义 `Language` 与默认配置
- 维护通用配置 merge 规则
- 承载语言专用配置的统一容器 `language_options`

## 当前支持的能力

- 通用配置：缩进、tab 宽度、行尾、最终换行、最大行宽、行尾空白
- 各语言专用配置键的统一承载与 merge
- 语言默认值分发

## 验证

```bash
cargo test -p reformat-core
```

`.reformat` 的查找、glob 匹配和多层合并逻辑现在位于 `crates/reformat/src/config.rs`。完整配置清单见 `docs/2.reference/02.configuration-reference.md`。
