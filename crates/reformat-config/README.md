# reformat-config

`reformat` wasm 宿主的配置模型。

当前负责：

- 默认插件目录解析
- 项目级 `reformat-plugins.json` 清单解析
- 宿主插件来源配置聚合
- `.reformat` 的向上查找、`root = true` 截断和 section/glob 继承
- `.reformat` 顶层宿主键解析，例如 `wasm_parallelism`、`wasm_timeout_ms`、`wasm_cache_dir`
- 带语言前缀的插件配置键收集与透传，例如 `vue_block_spacing`

当前不负责语言 formatter 选项的语义校验；插件只要求键名带语言前缀，值校验由对应插件自己完成。

当前项目清单只支持本地来源：

- `plugin_dirs`
- `plugin_files`
