# 仓库贡献指南

## 项目结构与模块组织
- `crates/reformat/` 是 CLI 入口（`main.rs`）。
- `crates/reformat-core/` 提供配置解析与格式化核心抽象（`config.rs`、`formatter.rs`）。
- `crates/reformat-lang-*/` 为各语言独立 crate（如 `reformat-lang-json`、`reformat-lang-typescript`）。
- `testdata/` 存放示例输入（如 `test.json`、`test.js`、`test.css`），用于手动验证。

## 构建、测试与开发命令
- `cargo check` — 快速编译检查工作区。
- `cargo build -p reformat` — 构建 CLI crate。
- `cargo test --workspace` — 运行 workspace 内的单元测试。
- `cargo run -p reformat -- path/to/file.json` — 格式化文件并输出到 stdout。
- `cargo run -p reformat -- --write path/to/file.json` — 就地写回文件。
- `cargo run -p reformat -- --write src/` — 递归格式化目录下支持的文件。
- `cargo run -p reformat -- --write "src/**/*.ts"` — 使用 glob 批量格式化。
- `cat path/to/file.js | cargo run -p reformat -- --stdin --stdin-filepath path/to/file.js` — 从 stdin 格式化并使用文件路径决定语言与配置。

## 代码风格与命名约定
- Rust 2024 edition；遵循标准 Rust 风格（4 空格缩进、保留尾逗号、惯用 `snake_case`）。
- 语言 crate 命名为 `reformat-lang-<language>`，例如 `reformat-lang-toml`。
- 工具链支持时使用 `cargo fmt`；仓库内未定义自定义 `rustfmt.toml`。

## 测试指南
- 测试与代码同文件，通过 `#[cfg(test)]` 与 `#[test]` 声明，分布在 `reformat-core` 与各语言 crate 内。
- 修改 formatter 或配置逻辑时，在附近补充小而聚焦的用例。
- 提交 PR 前运行 `cargo test --workspace`，或针对语言 crate 执行 `cargo test -p reformat-lang-javascript`。

## 提交与 PR 规范
- 当前仓库尚无提交历史，因此没有固定的提交规范。
- 建议使用简短、祈使式提交信息（如 “Add TOML trailing comma handling”）。
- PR 需包含：清晰描述、影响的语言/模块、测试说明（执行的命令）。若输出行为变化，请附简短前后对比片段。

## 配置提示
- formatter 会从目标文件所在目录向上查找 `.reformat`；使用 `root = true` 可停止向上搜索。
- 分段使用 glob 匹配文件。示例：
  - `[**/*.json]` 搭配 `indent_size = 2`
- 批量格式化时遵循 `.gitignore`，并支持自定义 `.reformatignore`。
