# reformat npm package

这个包不重新实现 formatter，也不走 wasm。它只是一个跨运行时 launcher，把参数原样转发给预编译的原生 `reformat` CLI。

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
npx reformat testdata/test.js
bunx reformat --write testdata/test.js
deno run -A npm:reformat --stdin --stdin-filepath testdata/test.js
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
node ./cli.mjs testdata/test.js
bun ./cli.mjs --write testdata/test.js
deno run -A ./cli.mjs testdata/test.js
```

`stage:native` 只处理当前平台；正式发布由 [`.github/workflows/release-npm.yml`](../../.github/workflows/release-npm.yml) 负责收集各平台产物并发布 npm 包。
