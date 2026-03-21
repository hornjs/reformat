# 仓库贡献指南

## 项目结构与模块组织
- `crates/reformat/` 是 CLI 入口（`main.rs`）。
- `crates/reformat-api/` 提供 wasm 插件协议、共享格式化协议与通用配置模型。
- `crates/reformat-*/` 与 `crates/reformat-plugin-*/` 分别承载运行时基础设施和语言插件（如 `reformat-api`、`reformat-host`、`reformat-plugin-json`）。
- `testdata/` 存放示例输入（如 `test.json`、`test.js`、`test.css`），用于手动验证。

## 构建、测试与开发命令
- `./bin/build` — 一键构建原生 CLI、wasm 插件并 stage npm launcher。
- `./bin/build --native-only` — 仅构建原生 CLI 并 stage npm launcher；适用于本机尚未配置 wasm C toolchain 的情况。
- `./bin/build --wasm-only` — 仅构建 wasm 插件并复制到仓库根目录 `plugins/`。
- `cargo check` — 快速编译检查工作区。
- `cargo build -p reformat` — 构建 CLI crate。
- `cargo test --workspace` — 运行 workspace 内的单元测试。
- `cargo run -p reformat -- path/to/file.json --plugin-dir ./plugins` — 格式化文件并输出到 stdout。
- `cargo run -p reformat -- --write path/to/file.json --plugin-dir ./plugins` — 就地写回文件。
- `cargo run -p reformat -- --write src/ --plugin-dir ./plugins` — 递归格式化目录下支持的文件。
- `cat path/to/file.js | cargo run -p reformat -- --stdin --stdin-filepath path/to/file.js --plugin-dir ./plugins` — 从 stdin 格式化并使用文件路径决定语言与配置。

## 代码风格与命名约定
- Rust 2024 edition；遵循标准 Rust 风格（4 空格缩进、保留尾逗号、惯用 `snake_case`）。
- 语言插件 crate 命名为 `reformat-plugin-<language>`，例如 `reformat-plugin-toml`。
- 工具链支持时使用 `cargo fmt`；仓库内未定义自定义 `rustfmt.toml`。

## 测试指南
- 测试与代码同文件，通过 `#[cfg(test)]` 与 `#[test]` 声明，分布在 `reformat-api`、运行时 crate 与各语言插件内。
- 修改 formatter 或配置逻辑时，在附近补充小而聚焦的用例。
- 提交 PR 前运行 `cargo test --workspace`，或针对语言 crate 执行 `cargo test -p reformat-plugin-javascript`。

## 提交与 PR 规范
- 当前仓库尚无提交历史，因此没有固定的提交规范。
- 建议使用简短、祈使式提交信息（如 “Add TOML trailing comma handling”）。
- PR 需包含：清晰描述、影响的语言/模块、测试说明（执行的命令）。若输出行为变化，请附简短前后对比片段。

## 配置提示
- formatter 会从目标文件所在目录向上查找 `.reformat`；使用 `root = true` 可停止向上搜索。
- 项目级插件来源放在 `reformat-plugins.json`，格式化规则放在 `.reformat`。
- 分段使用 glob 匹配文件。示例：
  - `[**/*.json]` 搭配 `indent_size = 2`
