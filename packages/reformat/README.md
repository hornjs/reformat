# reformat npm package

这个包不重新实现 formatter。它只是一个跨运行时 launcher，把参数原样转发给预编译的原生 `reformat` CLI；实际格式化能力仍来自本地 wasm 插件和宿主运行时。

支持的运行时：

- Node
- Bun
- Deno

当前 CI 会随 npm 包一起发布这些预编译目标：

- macOS x64
- macOS arm64
- Linux x64
- Windows x64

## 使用

```bash
npx reformat testdata/test.js --plugin-dir ./plugins
bunx reformat --write testdata/test.js --plugin-dir ./plugins
deno run -A npm:reformat --stdin --stdin-filepath testdata/test.js --plugin-dir ./plugins
npx reformat --stdin --stdin-filepath testdata/test.js --editor --plugin-dir ./plugins
```

如果要接编辑器，推荐统一走 `--stdin --stdin-filepath ... --editor`。`--editor` 会尽量格式化可确定部分，并保留语法错误片段原文。

也可以通过项目级 `reformat-plugins.json` 声明本地插件目录：

```json
{
  "plugin_dirs": ["./plugins"]
}
```

行为与 Rust CLI 保持一致，参数语义以 [`crates/reformat/src/main.rs`](../../crates/reformat/src/main.rs) 为准。

## 本地开发

先构建原生 CLI：

```bash
cargo build -p reformat --release
```

再把当前平台二进制放进包目录：

```bash
cd packages/reformat
npm run stage:native
```

完成后可以直接运行：

```bash
node ./cli.mjs testdata/test.js --plugin-dir ./plugins
bun ./cli.mjs --write testdata/test.js --plugin-dir ./plugins
deno run -A ./cli.mjs testdata/test.js --plugin-dir ./plugins
```

也可以直接跑包内回归测试；测试会使用仓库里的 `testdata/test.json` 作为期望数据：

```bash
cd packages/reformat
npm test
```

`stage:native` 只处理当前平台；正式发布由 [`.github/workflows/release-npm.yml`](../../.github/workflows/release-npm.yml) 负责收集各平台产物并发布 npm 包。
