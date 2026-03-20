# Reformat

Reformat 是一个基于 wasm 插件运行时的多语言代码格式化器。语言能力以 `reformat-plugin-*` crate 形式存在，CLI 负责插件发现、任务调度、配置继承和结果输出。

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

先准备本地插件目录或项目级 `reformat-plugins.json`，再运行：

```bash
cargo run -p reformat -- testdata/test.js --plugin-dir ./plugins
cargo run -p reformat -- --write testdata/test.js --plugin-dir ./plugins
cat testdata/test.py | cargo run -p reformat -- --stdin --stdin-filepath testdata/test.py --plugin-dir ./plugins
npx reformat testdata/test.js
bunx reformat --write testdata/test.js
deno run -A npm:reformat testdata/test.js
```

## 最小配置

`.reformat` 继续负责格式化规则继承：

```ini
root = true

[**/*.json]
indent_style = space
indent_size = 2
json_sort_keys = false

[**/*.vue]
vue_block_spacing = true
```

`reformat-plugins.json` 负责声明插件来源：

```json
{
  "plugin_dirs": ["./plugins"]
}
```

## 关键行为

- 插件可从默认目录、额外 `--plugin-dir` 和项目级 `reformat-plugins.json` 加载
- `.reformat` 仍按“从当前目录向上查找，`root = true` 截断”的方式继承
- 宿主只解释通用宿主键和插件来源；语言前缀键由对应插件自行消费
- 当前 CLI 支持文件、目录和 stdin；还没有恢复旧 CLI 的 glob / ignore 行为

## 常用命令

- 构建 CLI：`cargo build -p reformat`
- 快速检查：`cargo check`
- 运行测试：`cargo test --workspace`
- 单文件格式化：`cargo run -p reformat -- path/to/file.json --plugin-dir ./plugins`
- 目录格式化：`cargo run -p reformat -- --write src/ --plugin-dir ./plugins`
- stdin：`cat file.js | cargo run -p reformat -- --stdin --stdin-filepath path/to/file.js --plugin-dir ./plugins`
- 查看最终运行时配置：`cargo run -p reformat -- --show-runtime-config src/app.vue --plugin-dir ./plugins`

## 文档

- 官网内容位于 [`docs/`](docs/)
- 文档首页：[`docs/1.guide/01.index.md`](docs/1.guide/01.index.md)
- 配置参考：[`docs/2.reference/02.configuration-reference.md`](docs/2.reference/02.configuration-reference.md)
- npm 包目录：[`packages/reformat/`](packages/reformat/)
- npm 发布流程：[`release-npm.yml`](.github/workflows/release-npm.yml)

## 当前边界

- 语法错误输入会返回错误，不做容错格式化
- 当前插件来源只支持本地目录和本地 wasm 文件
- 文档描述以当前实现为准，不把路线图当作已支持能力
