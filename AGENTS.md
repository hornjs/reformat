# Reformat - AI Agent Guide

## Project Overview

Reformat 是一个基于 WebAssembly 插件运行时的多语言代码格式化器。它采用 Rust 编写的 CLI 宿主程序，通过 WASM 插件加载各语言的格式化能力，支持按需加载、任务调度、配置继承和结果缓存。

### Supported Languages

- JavaScript / TypeScript / TSX / JSX
- JSON / JSON5 / JSONC
- CSS / SCSS / LESS
- HTML / XML / Vue
- YAML
- TOML
- INI
- Python

## Architecture

### 三层架构

```
┌─────────────────────────────────────────────────────────────┐
│                      Plugin API Layer                       │
│  (crates/reformat-api) - WASM 协议、序列化结构、API 版本      │
├─────────────────────────────────────────────────────────────┤
│                     Plugin Host Layer                       │
│  (crates/reformat-host) - 插件发现、加载、任务中心、调度执行   │
│  (crates/reformat-config) - 配置解析、继承链、插件来源         │
├─────────────────────────────────────────────────────────────┤
│                    Plugin Crates Layer                      │
│  (crates/reformat-plugin-*) - 各语言独立 WASM 插件实现        │
└─────────────────────────────────────────────────────────────┘
```

### 核心组件

| Crate | 职责 |
|-------|------|
| `crates/reformat` | CLI 入口，参数解析，文件/目录/stdin 处理 |
| `crates/reformat-api` | WASM 插件协议、共享格式化协议、通用配置模型 |
| `crates/reformat-host` | 插件注册表、任务中心、WASM 运行时、缓存管理 |
| `crates/reformat-config` | `.reformat` 配置解析、继承链、`reformat-plugins.json` 支持 |
| `crates/reformat-plugin-*` | 各语言插件（JSON, Vue, JavaScript, CSS 等） |

### 任务调度模型

插件是无状态纯函数，宿主负责任务调度：

1. **Spawn 阶段**: 父插件分析输入，声明子任务（如 Vue 分解为 template/script/style）
2. **执行阶段**: 宿主并行执行所有子任务
3. **Resume 阶段**: 子任务完成后，宿主再次调用父插件，传入 `child_results`
4. **完成阶段**: 父插件基于子任务结果完成最终组装

## Technology Stack

- **Language**: Rust (Edition 2024)
- **WASM Runtime**: wasmtime (with WASI Preview 1)
- **Parser**: tree-sitter 系列 grammar
- **Serialization**: serde (JSON), serde_cbor (WASM 通信)
- **Concurrency**: rayon (并行子任务执行)
- **Build**: Cargo workspace + custom shell script
- **Documentation**: Nuxt Content (docs/)
- **NPM Distribution**: Node.js/Bun/Deno 跨运行时启动器

## Project Structure

```
reformat/
├── Cargo.toml                    # Workspace 定义
├── Cargo.lock                    # 依赖锁定
├── bin/build                     # 一键构建脚本
├── plugins/                      # WASM 插件输出目录
├── testdata/                     # 测试样本文件
├── crates/                       # Rust crate 源码
│   ├── reformat/                 # CLI 入口
│   ├── reformat-api/             # 协议与 API
│   ├── reformat-host/            # 宿主运行时
│   ├── reformat-config/          # 配置系统
│   ├── reformat-plugin-json/     # JSON 插件
│   ├── reformat-plugin-vue/      # Vue 插件（组合语言示例）
│   ├── reformat-plugin-javascript/
│   ├── reformat-plugin-typescript/
│   ├── reformat-plugin-css/
│   ├── reformat-plugin-html/
│   ├── reformat-plugin-yaml/
│   ├── reformat-plugin-toml/
│   ├── reformat-plugin-ini/
│   ├── reformat-plugin-python/
│   └── ...
├── packages/reformat/            # NPM 包
│   ├── cli.mjs                   # 跨运行时启动器
│   ├── bin/                      # 原生二进制
│   └── scripts/
├── editors/                      # 编辑器集成
│   ├── vscode/                   # VS Code 扩展
│   └── zed/                      # Zed 配置
└── docs/                         # 官方文档 (Nuxt)
```

## Build Commands

### 完整构建

```bash
./bin/build                    # 构建原生 CLI + WASM 插件 + stage npm
```

### 分阶段构建

```bash
./bin/build --native-only      # 仅构建原生 CLI（无 WASM 工具链时）
./bin/build --wasm-only        # 仅构建 WASM 插件
```

### Cargo 命令

```bash
cargo check                    # 快速检查
cargo build -p reformat        # 构建 CLI
cargo build --workspace        # 构建整个 workspace
cargo test --workspace         # 运行所有测试
cargo test -p reformat-plugin-json   # 测试单个 crate
```

### NPM 相关

```bash
cd packages/reformat
npm run stage:native           # stage 本地构建的二进制到 bin/
npm run check                  # 语法检查
npm run test                   # 测试
```

## Testing

### 测试组织

- 测试与代码同文件，通过 `#[cfg(test)]` 和 `#[test]` 声明
- 单元测试分布在各 crate 中
- 集成测试通过 CLI 手动验证（testdata/）

### 运行测试

```bash
# 全部测试
cargo test --workspace

# 单个 crate
cargo test -p reformat-plugin-json
cargo test -p reformat-host

# 验证格式化效果
cargo run -p reformat -- testdata/test.json --plugin-dir ./plugins
```

## Code Style Guidelines

### Rust 规范

- **Edition**: 2024
- **缩进**: 4 空格
- **命名**: `snake_case` 用于函数/变量，`PascalCase` 用于类型/ trait
- **格式化**: `cargo fmt`（无自定义 rustfmt.toml）
- **尾逗号**: 保留

### 插件 Crate 命名

- 语言插件: `reformat-plugin-<language>`（如 `reformat-plugin-toml`）
- 运行时 crate: `reformat-<component>`（如 `reformat-host`）

### WASM 插件结构

```rust
// 1. 实现格式化逻辑
pub struct MyFormatter;
impl Formatter for MyFormatter { ... }

// 2. 定义 metadata 函数
pub fn my_plugin_metadata() -> PluginMetadata { ... }

// 3. 定义 run 函数
pub fn my_plugin_run(request: PluginRequest) -> PluginResponse { ... }

// 4. 导出 WASM ABI
reformat_api::export_plugin!(my_plugin_metadata, my_plugin_run);
```

## Configuration System

### `.reformat` 文件

```ini
root = true                          # 停止向上搜索

[**/*.json]                          # glob 匹配
indent_style = space
indent_size = 2
json_sort_keys = false               # 语言前缀选项

[**/*.vue]
vue_block_spacing = true
```

### 配置继承规则

1. 从目标文件所在目录向上查找 `.reformat`
2. 多个配置文件按远到近合并
3. `root = true` 截断继承链
4. section 按 glob 命中叠加

### 宿主共享键

```ini
wasm_parallelism = 4                 # 线程池大小
wasm_timeout_ms = 1000               # 单次插件调用超时
wasm_cache_dir = .cache/reformat     # 缓存目录
```

### 项目级插件声明

`reformat-plugins.json`:

```json
{
  "plugin_dirs": ["./plugins"],
  "plugin_files": ["./custom.wasm"]
}
```

## CLI Usage

### 基本用法

```bash
# 格式化单文件到 stdout
cargo run -p reformat -- path/to/file.json --plugin-dir ./plugins

# 原地写回
cargo run -p reformat -- --write path/to/file.json --plugin-dir ./plugins

# 递归格式化目录
cargo run -p reformat -- --write src/ --plugin-dir ./plugins

# 从 stdin 格式化
cat file.js | cargo run -p reformat -- --stdin --stdin-filepath file.js --plugin-dir ./plugins

# 编辑器模式（容错）
cat file.js | cargo run -p reformat -- --stdin --stdin-filepath file.js --editor --plugin-dir ./plugins

# 查看运行时配置
cargo run -p reformat -- --show-runtime-config src/app.vue --plugin-dir ./plugins
```

### 常用选项

- `--write`: 原地写回文件
- `--stdin`: 从 stdin 读取输入
- `--stdin-filepath`: 为 stdin 输入指定文件路径（用于语言检测和配置查找）
- `--language`: 显式指定语言
- `--plugin-dir`: 添加插件目录（可多次指定）
- `--plugin-manifest`: 指定插件清单文件
- `--editor`: 编辑器模式（尽量格式化可确定部分，保留错误片段）
- `--strict-config`: 将未知插件选项视为错误而非警告
- `--show-runtime-config`: 打印解析后的运行时配置

## Plugin Development

### 添加新语言支持

1. 新建 `crates/reformat-plugin-<language>` crate 并加入 workspace
2. 选择对应 tree-sitter grammar，完成 parser 初始化
3. 通过 `reformat-api` 声明插件 metadata（语言名、扩展名、支持选项）
4. 通过 `reformat-api::export_plugin!` 导出 WASM ABI
5. 使用 `reformat-api::formatter::config_from_options` 解析配置
6. 添加单元测试
7. 在 `testdata/` 中放入基本样例
8. 更新 `bin/build` 中的 `PLUGIN_PACKAGES` 列表

### 示例：最小插件

```rust
use reformat_api::{
    FormatOutput, LanguageDescriptor, PLUGIN_API_VERSION, PluginMetadata,
    PluginRequest, PluginResponse,
};

pub fn metadata() -> PluginMetadata {
    PluginMetadata {
        name: "reformat-plugin-example".into(),
        version: env!("CARGO_PKG_VERSION").into(),
        api_version: PLUGIN_API_VERSION,
        languages: vec![LanguageDescriptor {
            name: "example".into(),
            extensions: vec!["ex".into()],
        }],
        supported_options: vec![],
    }
}

pub fn run(request: PluginRequest) -> PluginResponse {
    let source = match request.task.source_utf8() {
        Ok(s) => s,
        Err(e) => return PluginResponse::Error(e),
    };
    // 格式化逻辑...
    PluginResponse::Done(FormatOutput::from(source.to_string()))
}

reformat_api::export_plugin!(metadata, run);
```

## Editor Integrations

### VS Code

见 `editors/vscode/`:
- `extension.js`: 扩展实现
- `package.json`: 扩展配置

### Zed

见 `editors/zed/`:
- `settings.json`: 外部格式化器配置示例

### 推荐集成方式

```bash
# 走 stdin + --editor 模式
cat file.js | reformat --stdin --stdin-filepath file.js --editor
```

## NPM Distribution

### 工作原理

`packages/reformat/cli.mjs` 是一个跨运行时启动器：
- 自动检测 Node.js / Bun / Deno
- 根据平台架构选择对应原生二进制
- 本地开发时自动 fallback 到 `target/release/` 或 `target/debug/`

### 安装方式

```bash
npx reformat file.js
bunx reformat file.js
deno run -A npm:reformat file.js
```

## WASM Build Requirements

构建 WASM 插件需要 WASI C toolchain：

```bash
# macOS with Homebrew
brew install llvm wasi-libc

# 环境变量（可选，build 脚本会自动检测）
export CC_wasm32_wasip1="$(brew --prefix llvm)/bin/clang"
export AR_wasm32_wasip1="$(brew --prefix llvm)/bin/llvm-ar"
export CFLAGS_wasm32_wasip1="--target=wasm32-wasip1 --sysroot=$(brew --prefix wasi-libc)/share/wasi-sysroot"
```

若无 WASM 工具链，使用 `./bin/build --native-only` 仅构建 CLI。

## Documentation

- 官网源码: `docs/` (Nuxt Content)
- 文档首页: `docs/1.guide/01.index.md`
- 配置参考: `docs/2.reference/02.configuration-reference.md`
- 架构设计: `design.md`

启动文档站点：

```bash
cd docs
pnpm install
pnpm dev
```

## Key Design Principles

1. **插件无状态**: 插件是纯函数，不持有会话状态
2. **宿主调度**: 任务图和中间结果由宿主持有
3. **内容引用**: 任务间传递 `ContentRef` 而非完整文本
4. **配置继承**: 支持目录层级配置继承，`root = true` 截断
5. **语言前缀**: 插件专属配置使用 `{language}_option` 格式

## Troubleshooting

### 常见构建错误

```
fatal error: 'stdio.h' file not found
```
- 原因: 缺少 WASI C toolchain
- 解决: `brew install llvm wasi-libc` 或使用 `--native-only`

### 插件加载失败

- 检查 `plugins/` 目录是否存在 `.wasm` 文件
- 检查 `--plugin-dir` 路径是否正确
- 使用 `--show-runtime-config` 查看加载的插件

### 配置不生效

- 检查 `.reformat` 文件位置（从目标文件向上查找）
- 检查是否设置了 `root = true` 截断继承
- 检查 glob 模式是否匹配目标文件
