# Reformat Wasm Plugin Design

## 背景

当前 `reformat` 采用内置语言 crate 的方式实现格式化能力：

- `crates/reformat` 负责 CLI、文件收集、配置加载与 formatter 分发
- `crates/reformat-core` 负责协议和通用配置模型
- `crates/reformat-lang-*` 负责各语言 formatter

这套实现已经可用，但语言能力与主仓库强绑定：

- 新语言需要直接进入 workspace
- npm / bun / deno / Rust CLI 共享的是同一个“大内置集合”
- 组合语言依赖宿主内建的静态分发逻辑

下一代设计目标是把语言能力迁移为可独立分发的 wasm 插件，同时保留现有实现不变，作为并行演进路径。

## 约束

- 现有代码不做替换式重构
- 新架构通过新 crate 落地
- 插件必须编译为 wasm
- 插件必须是无状态纯函数
- 插件之间不能直接互调
- 组合语言的子任务由宿主统一调度

## 目标

- 支持按需加载语言插件
- 支持本地发现、项目声明和远程下载的插件来源
- 让 Node / Bun / Deno / Rust CLI 共享同一套插件产物
- 让组合语言通过任务中心编排子任务
- 为后续并发执行、结果缓存、版本协商和隔离提供稳定基础

## 非目标

- 本阶段不删除现有 `reformat-lang-*` crate
- 本阶段不把现有 CLI 默认执行链路切换到插件系统
- 本阶段不实现插件之间的直接通信
- 本阶段不设计成长期驻留、有内部状态的插件实例

## 总体架构

新架构分成三层：

1. `Plugin API`
   - 定义 wasm 插件与宿主之间的稳定协议
   - 定义元数据、格式化请求、子任务请求、诊断信息等数据结构
2. `Plugin Host`
   - 加载 wasm 插件
   - 维护任务中心
   - 执行调度、并发、缓存、版本校验与错误封装
3. `Plugin Crates`
   - 每个语言一个独立 wasm 插件 crate
   - 只负责本语言解析、格式化，以及声明子任务需求

## 建议的 crate 划分

- `crates/reformat-wasm-api`
  - 协议定义
  - 序列化结构
  - API 版本常量
- `crates/reformat-wasm-host`
  - 插件发现
  - 插件加载
  - 任务中心
  - 调度执行
  - 缓存接口
- `crates/reformat-wasm-runtime`
  - wasm 运行时封装
  - 宿主与 wasm 之间的字节桥接
- `crates/reformat-plugin-json`
  - 第一个叶子插件样例
- `crates/reformat-plugin-vue`
  - 第一个组合插件样例

后续可以继续新增：

- `crates/reformat-plugin-ecma`
- `crates/reformat-plugin-html`
- `crates/reformat-plugin-css`

## 插件模型

插件是无状态纯函数。插件不持有会话，不等待通知，不直接调其他插件。

宿主每次调用插件时，都传入完整上下文：

- 当前任务输入
- 与当前任务相关的配置
- 已完成的子任务结果

插件只返回三类结果之一：

- `Done`
- `Spawn`
- `Error`

### 插件返回类型

```rust
pub enum PluginStep {
    Done(FormatOutput),
    Spawn(SpawnRequest),
    Error(PluginError),
}
```

### 叶子语言

`json`、`toml`、`ini` 这类语言通常直接返回 `Done`。

### 组合语言

`vue`、未来的 `markdown` 等组合语言通常先返回 `Spawn`，等宿主完成子任务后再次调用，再返回 `Done`。

## 宿主与插件的职责边界

### 插件负责

- 识别本语言语法结构
- 根据输入和配置生成输出
- 在需要时声明子任务
- 根据宿主回填的子任务结果完成最终组装

### 宿主负责

- 分配 `task_id`
- 维护任务状态
- 选择合适插件
- 执行插件
- 调度子任务
- 管理超时、并发、缓存和错误边界

## `task_id` 与 `slot` 的区别

两者必须分开：

- `task_id`
  - 由宿主生成
  - 仅用于宿主内部调度与追踪
- `slot`
  - 由插件定义
  - 用于表达父插件内部语义位置

例如 Vue 插件可以定义：

- `template`
- `script:0`
- `style:0`

宿主则把这些 `slot` 映射到具体子任务的 `task_id`。插件不感知实际调度 ID。

## 任务中心模型

任务中心持有全部执行状态。建议的核心状态：

```rust
pub enum TaskState {
    Pending,
    Running,
    WaitingChildren,
    Completed,
    Failed,
}
```

### 任务结构

```rust
pub struct FormatTask {
    pub task_id: TaskId,
    pub parent_task_id: Option<TaskId>,
    pub slot: Option<String>,
    pub language: String,
    pub filepath: Option<String>,
    pub source: String,
    pub options: serde_json::Value,
}
```

### 子任务结构

```rust
pub struct ChildTaskSpec {
    pub slot: String,
    pub language: String,
    pub filepath: Option<String>,
    pub source: String,
    pub options: serde_json::Value,
}
```

### 已完成子任务结果

```rust
pub struct ChildResult {
    pub slot: String,
    pub output: FormatOutput,
}
```

## 宿主协议建议

不要把 Rust trait object 直接暴露为 wasm ABI。宿主和插件之间应该只交换稳定的字节协议。

建议使用：

- `serde` 编码的数据结构
- 明确的 `api_version`
- 单一入口函数

示意：

```rust
pub struct PluginMetadata {
    pub name: String,
    pub version: String,
    pub api_version: u32,
    pub languages: Vec<LanguageDescriptor>,
}

pub struct PluginRequest {
    pub task: FormatTask,
    pub child_results: Vec<ChildResult>,
}

pub enum PluginResponse {
    Done(FormatOutput),
    Spawn(SpawnRequest),
    Error(PluginError),
}
```

wasm 导出函数可以收敛为：

- `plugin_metadata() -> bytes`
- `plugin_run(request_bytes) -> response_bytes`

## 配置传递

插件不直接读取 `.reformat` 文件。配置由宿主解析并下发。

原则：

- 宿主负责配置查找、继承和 CLI 覆盖
- 插件只消费当前任务已经解析好的配置
- 插件专用配置以结构化数据下发，不再让插件感知配置文件来源

第一阶段可以继续用 `serde_json::Value` 传递专用配置。等协议稳定后，再考虑更强类型的 schema。

## 插件发现与安装

建议支持三种来源：

1. 本地目录
   - 例如 `~/.reformat/plugins/*.wasm`
2. 项目级声明
   - 例如项目配置声明依赖哪些插件
3. 远程 registry
   - 用单独 GitHub 仓库托管插件索引和发布产物

GitHub 插件仓库更适合承担：

- 插件源码托管
- release 产物托管
- 机器可读索引

不建议把“GitHub 仓库地址”直接当作唯一安装协议。宿主应面向 registry 索引，而不是面向仓库页面。

## 组合语言执行模型

组合语言不直接调用其他插件，而是通过 `Spawn` 声明子任务。

建议流程：

1. 宿主创建根任务
2. 宿主调用对应插件
3. 插件返回 `Spawn(children)`
4. 宿主为每个子任务分配 `task_id`
5. 宿主调度子任务插件执行
6. 子任务全部完成后，宿主再次调用父插件
7. 父插件结合 `child_results` 返回 `Done`

## Vue 示例

以 `.vue` 文件为例：

1. 宿主把整份 SFC 作为 `language = "vue"` 的根任务交给 Vue 插件
2. Vue 插件解析出：
   - `template`
   - `script:0`
   - `style:0`
3. Vue 插件返回：

```json
{
  "kind": "spawn",
  "children": [
    { "slot": "template", "language": "html", "source": "..." },
    { "slot": "script:0", "language": "typescript", "source": "..." },
    { "slot": "style:0", "language": "css", "source": "..." }
  ]
}
```

4. 宿主执行这三个子任务
5. 宿主把结果按 `slot` 回填给 Vue 插件
6. Vue 插件完成最终 SFC 输出

这套机制同样适用于：

- Markdown 中的代码块
- HTML 中的 script/style 区块
- 未来其他嵌套语言场景

## 并发与缓存

由于插件是无状态纯函数，宿主可以安全地：

- 并发执行无依赖的子任务
- 对相同输入做结果缓存
- 在失败时重试单个子任务

缓存键可以包含：

- 插件名
- 插件版本
- API 版本
- 语言
- 规范化后的配置
- 源码内容哈希

## 错误与诊断

建议区分三类错误：

1. 插件加载错误
   - wasm 无法加载
   - API 版本不兼容
2. 执行错误
   - 插件 panic
   - 超时
   - 返回非法响应
3. 语言诊断
   - 输入语法错误
   - 不支持的语言特性

插件应尽量把语言问题表示为结构化诊断，而不是仅返回字符串。

## 版本协商

插件协议必须显式带版本：

- 宿主有 `HOST_API_VERSION`
- 插件元数据里带 `api_version`
- 宿主在加载时做兼容性检查

不兼容时直接拒绝加载，而不是执行期降级猜测。

## 分阶段落地

### 阶段 1：协议与宿主样板

- 新建 `reformat-wasm-api`
- 新建 `reformat-wasm-host`
- 新建 `reformat-wasm-runtime`
- 只实现内存内调用和本地 wasm 加载

### 阶段 2：叶子插件验证

- 新建 `reformat-plugin-json`
- 跑通：
  - 元数据读取
  - 单任务执行
  - 错误回传

### 阶段 3：组合插件验证

- 新建 `reformat-plugin-vue`
- 跑通：
  - `Spawn`
  - 子任务调度
  - 子任务结果回填
  - 最终组装

### 阶段 4：发现与安装

- 本地插件目录
- 项目级插件声明
- registry 索引、下载与缓存

### 阶段 5：CLI 集成

- 在不破坏现有实现的前提下，为 CLI 增加实验性插件执行入口
- 允许对比内置格式化器与插件格式化器的输出

## 当前建议

在开始写代码前，优先固定以下事项：

- `PluginRequest` / `PluginResponse` 的最小字段集
- `Done / Spawn / Error` 的语义边界
- `task_id` 与 `slot` 的职责分离
- 宿主回填子任务结果的方式
- 首批实验插件的范围：`json` 和 `vue`

这份文档的目标不是一次性设计最终所有细节，而是先把架构原则固定下来，确保后续新增 crate 时不会推翻核心模型。
