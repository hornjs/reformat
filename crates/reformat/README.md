# reformat

基于 wasm 插件运行时的正式 CLI 入口。

当前能力：

- 从默认插件目录加载插件
- 从项目级 `reformat-plugins.json` 清单加载插件
- 从本地插件目录和本地 wasm 文件加载插件
- 直接格式化文件、目录或 stdin
- 支持 `--editor`，适合编辑器通过 stdin 传入未落盘文本
- 按已加载插件 metadata 的扩展名声明自动识别语言并调度执行
- 对有文件路径的任务按 `.reformat` 继承链加载插件前缀配置
- 支持 `--show-runtime-config` 输出最终宿主配置和插件配置

当前阶段还没有完全补齐旧 CLI 的 glob 或 ignore 行为，但已经支持目录遍历，并复用了 `.reformat` 的向上查找和 `root = true` 继承语义。
