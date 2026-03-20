# reformat-runtime

提供 wasm 插件运行时需要的基础桥接：

- 固定导出函数名
- 请求/响应字节编解码
- 元数据字节编解码

当前阶段只提供协议桥接，不引入具体 wasm 引擎。

当前 ABI 约定：

- `reformat_alloc(size) -> ptr`
- `reformat_dealloc(ptr, len)`
- `plugin_metadata() -> packed(ptr, len)`
- `plugin_run(request_ptr, request_len) -> packed(ptr, len)`

其中返回值用 `u64` 打包 `ptr/len`，低 32 位为 `ptr`，高 32 位为 `len`。
