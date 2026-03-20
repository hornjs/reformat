# Reformat

Reformat 是一个基于 tree-sitter 和 CST 的多语言代码格式化器。每种语言都实现独立的 formatter，直接遍历语法树输出格式化结果，而不是先转换到统一 IR。

## 支持语言

- JavaScript / TypeScript / TSX / JSX
- JSON / JSON5 / JSONC
- CSS / SCSS / LESS
- HTML / XML / Vue
- YAML
- TOML
- INI
- Python

## 快速开始

```bash
cargo run -p reformat -- testdata/test.js
cargo run -p reformat -- --write testdata/test.js
cargo run -p reformat -- --write "src/**/*.ts"
cat testdata/test.py | cargo run -p reformat -- --stdin --stdin-filepath testdata/test.py
npx reformat testdata/test.js
bunx reformat --write testdata/test.js
deno run -A npm:reformat testdata/test.js
```

## 最小配置

```ini
root = true

[*]
indent_style = space
indent_size = 2
end_of_line = lf
trim_trailing_whitespace = true
insert_final_newline = true

[**/*.ts]
quote_style = single
trailing_comma = all
```

## 关键行为

- 配置文件为 `.reformat`，从目标文件所在目录向上查找
- `root = true` 可停止继续向上搜索
- 配置按“远到近”顺序合并，最近配置覆盖更远配置
- CLI 参数始终覆盖语言默认值和 `.reformat`
- 批量格式化默认遵循 `.gitignore` 和 `.reformatignore`

## 常用命令

- 构建 CLI：`cargo build -p reformat`
- 快速检查：`cargo check`
- 运行测试：`cargo test --workspace`
- 单文件格式化：`cargo run -p reformat -- path/to/file.json`
- 目录格式化：`cargo run -p reformat -- --write src/`
- glob 格式化：`cargo run -p reformat -- --write "src/**/*.ts"`
- stdin：`cat file.js | cargo run -p reformat -- --stdin --stdin-filepath path/to/file.js`

## 文档

- 官网内容位于 [`docs/`](docs/)
- 文档首页：[`docs/1.guide/01.index.md`](docs/1.guide/01.index.md)
- 配置参考：[`docs/2.reference/02.configuration-reference.md`](docs/2.reference/02.configuration-reference.md)
- npm 包目录：[`packages/reformat/`](packages/reformat/)
- npm 发布流程：[`release-npm.yml`](.github/workflows/release-npm.yml)

## 当前边界

- 语法错误输入会返回错误，不做容错格式化
- 文档描述以当前实现为准，不把路线图当作已支持能力
