# reformat-host

宿主侧任务中心与插件调度骨架。

当前阶段提供：

- 语言到插件的注册表
- 任务调度状态机
- `Done / Spawn / Error` 的递归执行模型
- 基于 `wasmtime` 的最小 wasm 插件加载与执行
- 按 `reformat-config` 提供的宿主配置加载插件
- 支持从本地目录和显式文件加载 wasm 插件
- 在根任务和子任务两处按 `filepath + language` 重新解析插件配置
- `wasm_parallelism` 控制子任务线程池
- `wasm_timeout_ms` 控制单次插件调用超时
- `wasm_cache_dir` 控制任务结果缓存

当前阶段会把缓存写入：

- `task-results/` 保存任务结果缓存
