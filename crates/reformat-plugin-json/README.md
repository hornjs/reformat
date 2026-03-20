# reformat-plugin-json

`reformat` wasm 插件系统的第一个叶子插件样例。

当前能力刻意保持最小：

- 暴露 `json` 语言元数据
- 作为无状态纯函数消费 `PluginRequest`
- 返回 `Done / Error`
- 导出 wasm ABI 入口，可直接编译为 `wasm32-unknown-unknown`

它当前已经直接持有 JSON / JSON5 / JSONC formatter 实现，并通过 wasm 插件协议导出。
