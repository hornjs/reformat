# reformat-api

定义 `reformat` wasm 插件系统的稳定协议：

- 插件元数据
- 任务输入与子任务请求
- 诊断与错误结构
- `Done / Spawn / Error` 插件返回模型

这个 crate 不负责加载 wasm，也不负责调度任务。
