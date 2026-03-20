# reformat-plugin-vue

`reformat` wasm 插件系统的第一个组合插件样例。

当前能力刻意保持最小：

- 暴露 `vue` 语言元数据
- 第一次执行只做拆块并返回 `Spawn`
- 第二次执行消费 `child_results` 并重新组装输出
- 当前只演示 `<script type="application/json">` 子任务回填链路

它当前直接持有 Vue SFC formatter 实现，并复用 wasm 侧的 HTML / JavaScript / TypeScript / CSS / SCSS / LESS formatter。
