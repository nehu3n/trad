#[path = "../../src/abi.rs"]
mod abi;

use abi::{Bytes, Output};
use ct2rs::tokenizers::auto::Tokenizer;
use ct2rs::{ComputeType, Config, Device, TranslationOptions, Translator};
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;

struct Engine(Translator<Tokenizer>);

fn require_thread_safe<T: Send + Sync>() {}

#[unsafe(no_mangle)]
pub extern "C" fn trad_runtime_abi_version() -> u32 {
    abi::VERSION
}

fn emit(output: Output, context: *mut c_void, text: &str) {
    // SAFETY: valid synchronous callback supplied by the caller; no allocation
    // ownership crosses the ABI and the callback must not unwind.
    unsafe { output(context, Bytes::from_str(text)) };
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn trad_runtime_create(
    path: Bytes,
    output: Output,
    context: *mut c_void,
) -> *mut c_void {
    require_thread_safe::<Engine>();
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<Engine, String> {
        let path = unsafe { path.as_str() }.map_err(|e| e.to_string())?;
        let config =
            Config { device: Device::CPU, compute_type: ComputeType::INT8, ..Default::default() };
        Translator::new(path, &config).map(Engine).map_err(|e| e.to_string())
    }));
    match result {
        Ok(Ok(engine)) => Box::into_raw(Box::new(engine)).cast(),
        Ok(Err(error)) => {
            emit(output, context, &error);
            ptr::null_mut()
        }
        Err(_) => {
            emit(output, context, "native runtime panicked during initialization");
            ptr::null_mut()
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn trad_runtime_translate(
    handle: *const c_void,
    text: Bytes,
    source: Bytes,
    target: Bytes,
    output: Output,
    context: *mut c_void,
) -> i32 {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<String, String> {
        let engine = unsafe { handle.cast::<Engine>().as_ref() }
            .ok_or_else(|| "null translator handle".to_string())?;
        let text = unsafe { text.as_str() }.map_err(|e| e.to_string())?;
        let source = unsafe { source.as_str() }.map_err(|e| e.to_string())?;
        let target = unsafe { target.as_str() }.map_err(|e| e.to_string())?;

        let input = format!("{source} {text}");
        let prefixes = vec![vec![target]];

        let options =
            TranslationOptions { beam_size: 4, max_decoding_length: 512, ..Default::default() };

        engine
            .0
            .translate_batch_with_target_prefix(&[input], &prefixes, &options, None)
            .map_err(|e| e.to_string())?
            .into_iter()
            .next()
            .map(|(text, _)| text)
            .ok_or_else(|| "no results".to_string())
    }));

    match result {
        Ok(Ok(text)) => {
            emit(output, context, &text);
            abi::OK
        }
        Ok(Err(error)) => {
            emit(output, context, &error);
            abi::ERROR
        }
        Err(_) => {
            emit(output, context, "native runtime panicked during translation");
            abi::ERROR
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn trad_runtime_destroy(handle: *mut c_void) {
    if !handle.is_null() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            // SAFETY: exactly one destroy for a handle returned by create.
            drop(unsafe { Box::from_raw(handle.cast::<Engine>()) });
        }));
    }
}
