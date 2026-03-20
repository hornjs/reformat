# reformat-lang-json

## 概述

JSON formatter 实现。

## 责任边界

- 处理 `.json`
- 处理 `.json5`
- 处理 `.jsonc`
- 控制对象和数组的缩进、排序与单行阈值

## 语法范围

- `.json` 使用严格 JSON parser
- `.json5` 使用 JSON5 parser
- `.jsonc` 当前复用 JSON5 parser 做解析，但会额外校验为 JSONC 语法
- `.json5` 当前支持宽松 key、单引号、数字字面量、输入尾随逗号和注释
- `.jsonc` 当前支持注释和尾随逗号，但会拒绝 JSON5 扩展语法，例如单引号、未加引号的 key 和 JSON5 数字字面量

## 当前支持的配置

- 通用配置：缩进、tab 宽度、行尾、最终换行、行尾空白
- JSON 配置：
  - `json_trailing_comma`
  - `json_sort_keys`
  - `json_single_line_threshold`

## 验证

```bash
cargo test -p reformat-lang-json
```
