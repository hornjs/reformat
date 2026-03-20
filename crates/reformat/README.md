# reformat（CLI）

## 概述

`reformat` 是命令行入口，负责参数解析、文件收集、配置加载、formatter 分发和最终输出。

## 责任边界

- 解析 CLI 参数
- 按扩展名选择 formatter
- 收集文件、目录和 glob 结果
- 遵循 `.gitignore` 与 `.reformatignore`
- 将语言默认值、`.reformat` 和 CLI 覆盖合并后执行格式化

## 当前支持的输入方式

- 单文件
- 目录递归
- glob
- stdin
- `--write` 原地写回

## 关键说明

- stdin 模式需要 `--stdin-filepath` 或 `--ext`
- `--write` 与 stdin 组合时必须提供 `--stdin-filepath`
- CLI 参数只做覆盖，不定义新的配置语义

## 验证

```bash
cargo test -p reformat
```
