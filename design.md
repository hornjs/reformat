# Reformat Wasm Plugin Design

## 背景

当前 `reformat` 已经采用插件化 workspace 组织：

- `crates/reformat` 负责正式 CLI 入口
- `crates/reformat-api` 负责 wasm 协议、共享格式化协议和通用配置模型
- `crates/reformat-plugin-*` 负责各语言插件实现
- `crates/reformat-*` 负责 API、配置、宿主和运行时基础设施

当前阶段的重点已经从“验证插件架构可行性”转到“收敛插件运行时和正式 CLI”。

## 约束

- 现有代码不做替换式重构
- 新架构通过新 crate 落地
- 插件必须编译为 wasm
- 插件必须是无状态纯函数
- 插件之间不能直接互调
- 组合语言的子任务由宿主统一调度

## 目标

- 支持按需加载语言插件
- 支持本地发现和项目声明的插件来源
- 让 Node / Bun / Deno / Rust CLI 共享同一套插件产物
- 让组合语言通过任务中心编排子任务
- 为后续并发执行、结果缓存、版本协商和隔离提供稳定基础

## 非目标

- 本阶段不实现远程插件仓库与网络下载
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

- `crates/reformat-api`
  - 协议定义
  - 序列化结构
  - API 版本常量
- `crates/reformat-host`
  - 插件发现
  - 插件加载
  - 任务中心
  - 调度执行
  - 缓存接口
- `crates/reformat-config`
  - 默认插件目录
  - 项目清单
  - 宿主插件来源配置
  - `.reformat` 继承链与前缀化插件键解析
- `crates/reformat-api` 持有 ABI 与插件协议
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

任务图层默认通过宿主内容仓库引用文本，而不是在任务之间长期拷贝整段字符串。真正进入 wasm 插件执行边界时，宿主再把对应片段解析成字符串并写入目标插件内存。

项目级格式化配置继续沿用 `.reformat` 的继承模型：

- 从当前文件目录向上查找 `.reformat`
- 多个配置文件按远到近合并
- `root = true` 截断继承链
- section 继续按 glob 命中叠加

在 wasm 路线里，宿主只解释通用宿主配置和配置来源；语言专用配置要求以语言前缀命名，例如 `vue_block_spacing`、`html_quote_style`。这些键由宿主透传，值语义由对应插件自行校验。

当前已经接入的宿主共享键包括：

- `wasm_parallelism`
- `wasm_timeout_ms`
- `wasm_cache_dir`

其中：

- `wasm_parallelism` 用于构建任务中心线程池
- `wasm_timeout_ms` 用于限制单次插件调用执行时间
- `wasm_cache_dir` 用于宿主缓存根目录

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
    pub source_ref: ContentRef,
    pub options: serde_json::Value,
}
```

```rust
pub struct ContentRef {
    pub content_id: u64,
    pub start: u32,
    pub end: u32,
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

子任务的最终 `options` 不是简单继承父任务内存状态，而是：

- 宿主先根据 `child.language + child.filepath` 重新解析 `.reformat`
- 再与 `ChildTaskSpec.options` 合并
- `ChildTaskSpec.options` 作为更近一层覆盖

这样组合语言在第二阶段 resume 时，看到的是“原始结构 + 子任务实际输出”，而不是父任务第一次拆分时看到的旧文本快照。

## 插件来源与缓存

当前宿主支持三类插件来源：

- 本地插件目录
- 本地 wasm 文件
- 项目级 `reformat-plugins.json`

当前阶段只做本地插件加载，不做网络下载和插件仓库。任务结果缓存放在 `wasm_cache_dir/task-results/`，避免把执行缓存和其他宿主文件混在同一层目录。后续如果重新引入远程插件，再单独设计 registry、下载、校验和二进制缓存。

### 已完成子任务结果

```rust
pub struct ChildResult {
    pub slot: String,
    pub output_ref: ContentRef,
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
    pub task: ResolvedTask,
    pub child_results: Vec<ChildResult>,
}

pub struct ResolvedTask {
    pub task: FormatTask,
    pub source: String,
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

## 内容仓库模型

这套模型分成两层：

- 任务图和缓存图层传递 `ContentRef`
- wasm 插件执行时仍然接收实际字符串

也就是：

1. 宿主持有完整内容仓库
2. 父任务、子任务、缓存和结果记录主要传 `content_id + range`
3. 进入某个具体插件执行前，宿主按 `ContentRef` 取出文本
4. 宿主把这段文本复制到目标 wasm 实例内存

这样可以避免在任务调度层反复复制大文本，同时不依赖跨插件共享裸指针。

## 调度语义

这套执行模型的核心不是“插件互相调用”，而是：

- 向下 `spawn`
- 向上 `resume`
- 全程由宿主调度

也就是：

1. 父插件第一次执行，只负责分析输入和声明子任务
2. 宿主执行所有子任务
3. 子任务完成后，宿主再次调用父插件
4. 父插件第二次执行时，收到原始输入和 `child_results`
5. 父插件基于子任务结果完成最终组装

### 树形示意

```text
        a
       / \
      b   c
     / \ / \
    d  e f  g
```

第一阶段是向下拆分：

- `a -> b`
- `a -> c`
- `b -> d`
- `b -> e`
- `c -> f`
- `c -> g`

第二阶段是结果回填：

- `d -> b`
- `e -> b`
- `f -> c`
- `g -> c`
- `b -> a`
- `c -> a`

这里的“`x -> y`”不表示 `x` 直接调用 `y`，而表示：

- `x` 的结果由宿主收集
- 宿主随后以 `child_results` 的形式恢复执行 `y`

所以更准确的理解是：

- `a --spawn--> b`
- `a --spawn--> c`
- `d --result--> b`
- `e --result--> b`
- `f --result--> c`
- `g --result--> c`
- `b --result--> a`
- `c --result--> a`

### 状态机含义

对组合插件来说，典型状态变化是：

```text
Running -> WaitingChildren -> Running -> Completed
```

对叶子插件来说，通常就是：

```text
Running -> Completed
```

这也是为什么插件必须是无状态纯函数：

- 父插件不持有等待中的内部状态
- 宿主持有 task graph 和中间结果
- 父插件在第二次执行时，靠 `child_results` 恢复上下文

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

当前实现进度：

- 已支持本地目录扫描和自动注册 `.wasm` 插件
- 已支持项目级 `reformat-plugins.json` 清单
- 已支持默认插件目录解析
- 还没有接入缓存目录和远程下载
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

- 新建 `reformat-api`
- 新建 `reformat-host`
- 将 ABI 导出与协议编解码放进 `reformat-api`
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
