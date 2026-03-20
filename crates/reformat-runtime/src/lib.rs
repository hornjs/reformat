use anyhow::Context;
use reformat_api::{PluginMetadata, PluginRequest, PluginResponse};

pub const PLUGIN_METADATA_EXPORT: &str = "plugin_metadata";
pub const PLUGIN_RUN_EXPORT: &str = "plugin_run";
pub const PLUGIN_ALLOC_EXPORT: &str = "reformat_alloc";
pub const PLUGIN_DEALLOC_EXPORT: &str = "reformat_dealloc";

pub fn encode_metadata(metadata: &PluginMetadata) -> anyhow::Result<Vec<u8>> {
    serde_json::to_vec(metadata).context("failed to encode plugin metadata")
}

pub fn decode_metadata(bytes: &[u8]) -> anyhow::Result<PluginMetadata> {
    serde_json::from_slice(bytes).context("failed to decode plugin metadata")
}

pub fn encode_request(request: &PluginRequest) -> anyhow::Result<Vec<u8>> {
    serde_json::to_vec(request).context("failed to encode plugin request")
}

pub fn decode_request(bytes: &[u8]) -> anyhow::Result<PluginRequest> {
    serde_json::from_slice(bytes).context("failed to decode plugin request")
}

pub fn encode_response(response: &PluginResponse) -> anyhow::Result<Vec<u8>> {
    serde_json::to_vec(response).context("failed to encode plugin response")
}

pub fn decode_response(bytes: &[u8]) -> anyhow::Result<PluginResponse> {
    serde_json::from_slice(bytes).context("failed to decode plugin response")
}

pub fn pack_abi_buffer(ptr: u32, len: u32) -> u64 {
    ((len as u64) << 32) | ptr as u64
}

pub fn unpack_abi_buffer(handle: u64) -> (u32, u32) {
    let ptr = (handle & 0xffff_ffff) as u32;
    let len = (handle >> 32) as u32;
    (ptr, len)
}

pub fn alloc(size: u32) -> u32 {
    let mut bytes = Vec::<u8>::with_capacity(size as usize);
    let ptr = bytes.as_mut_ptr() as u32;
    std::mem::forget(bytes);
    ptr
}

/// # Safety
///
/// `ptr` and `len` must come from `alloc` or from an ABI buffer previously
/// returned by this crate.
pub unsafe fn dealloc(ptr: u32, len: u32) {
    let ptr = ptr as *mut u8;
    let len = len as usize;

    if len == 0 {
        return;
    }

    // SAFETY: caller guarantees the pointer/length pair came from `alloc`
    // or a previous ABI buffer allocation in this crate.
    unsafe {
        drop(Vec::from_raw_parts(ptr, len, len));
    }
}

pub fn store_abi_buffer(bytes: Vec<u8>) -> u64 {
    let len = bytes.len() as u32;
    let ptr = alloc(len);

    if len > 0 {
        let ptr = ptr as *mut u8;
        let src = bytes.as_ptr();
        let len = len as usize;

        // SAFETY: `ptr` comes from `alloc(len)`, so it points to a writable
        // allocation of exactly `len` bytes. `src` is valid for `len` bytes
        // because it comes from `bytes`.
        unsafe {
            std::ptr::copy_nonoverlapping(src, ptr, len);
        }
    }

    pack_abi_buffer(ptr, len)
}

pub fn encode_error_response(message: impl Into<String>) -> Vec<u8> {
    encode_response(&PluginResponse::Error(reformat_api::PluginError::new(
        message,
    )))
    .expect("error response encoding should succeed")
}

pub fn run_request_handler<F>(request_ptr: u32, request_len: u32, handler: F) -> u64
where
    F: FnOnce(PluginRequest) -> PluginResponse,
{
    let request_bytes = {
        let ptr = request_ptr as *const u8;
        let len = request_len as usize;

        if len == 0 {
            Vec::new()
        } else {
            // SAFETY: the host passes a valid pointer/length pair to the plugin.
            unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec()
        }
    };

    let response_bytes = match decode_request(&request_bytes) {
        Ok(request) => match encode_response(&handler(request)) {
            Ok(response) => response,
            Err(error) => encode_error_response(error.to_string()),
        },
        Err(error) => encode_error_response(error.to_string()),
    };

    store_abi_buffer(response_bytes)
}

#[macro_export]
macro_rules! export_plugin {
    ($metadata_fn:path, $run_fn:path) => {
        #[unsafe(no_mangle)]
        pub extern "C" fn reformat_alloc(size: u32) -> u32 {
            $crate::alloc(size)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn reformat_dealloc(ptr: u32, len: u32) {
            // SAFETY: the host is required to call this only with pointers
            // allocated by `reformat_alloc` or previously returned ABI buffers.
            unsafe { $crate::dealloc(ptr, len) }
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn plugin_metadata() -> u64 {
            let bytes = match $crate::encode_metadata(&$metadata_fn()) {
                Ok(bytes) => bytes,
                Err(error) => $crate::encode_error_response(error.to_string()),
            };

            $crate::store_abi_buffer(bytes)
        }

        #[unsafe(no_mangle)]
        pub extern "C" fn plugin_run(request_ptr: u32, request_len: u32) -> u64 {
            $crate::run_request_handler(request_ptr, request_len, $run_fn)
        }
    };
}

#[cfg(test)]
mod tests {
    use reformat_api::{
        ContentRef, FormatOutput, FormatTask, PLUGIN_API_VERSION, PluginMetadata, PluginRequest,
        PluginResponse, ResolvedTask,
    };

    use super::*;

    #[test]
    fn request_response_round_trip() {
        let request = PluginRequest {
            task: ResolvedTask {
                task: FormatTask {
                    task_id: 1,
                    parent_task_id: None,
                    slot: None,
                    language: "json".into(),
                    filepath: Some("test.json".into()),
                    source_ref: ContentRef {
                        content_id: 1,
                        start: 0,
                        end: 7,
                    },
                    options: serde_json::json!({ "indent_size": 2 }),
                },
                source: "{\"a\":1}".into(),
            },
            child_results: Vec::new(),
        };
        let response = PluginResponse::Done(FormatOutput {
            code: "{\n  \"a\": 1\n}".into(),
        });
        let metadata = PluginMetadata {
            name: "reformat-plugin-json".into(),
            version: "0.0.1".into(),
            api_version: PLUGIN_API_VERSION,
            languages: Vec::new(),
        };

        assert_eq!(
            decode_request(&encode_request(&request).unwrap()).unwrap(),
            request
        );
        assert_eq!(
            decode_response(&encode_response(&response).unwrap()).unwrap(),
            response
        );
        assert_eq!(
            decode_metadata(&encode_metadata(&metadata).unwrap()).unwrap(),
            metadata
        );
    }

    #[test]
    fn abi_buffer_pack_round_trip() {
        let handle = pack_abi_buffer(7, 19);
        let (ptr, len) = unpack_abi_buffer(handle);

        assert_eq!(ptr, 7);
        assert_eq!(len, 19);
    }
}
