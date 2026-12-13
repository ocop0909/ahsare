//! Ahsare in the browser: the interpreter and the static checker compiled to WebAssembly
//! (`wasm32-unknown-unknown`), with no imports, so the module runs offline in any browser or
//! in Node. `web/ahsare.js` is the loader; `scripts/build_web.sh` builds the module and a
//! single-file page.
//!
//! The interface is four functions over linear memory: the host copies UTF-8 text into a
//! buffer from `ahsare_alloc`, calls `ahsare_run` or `ahsare_check`, which return the length
//! of a JSON result readable at `ahsare_result_ptr`, and releases the buffer with
//! `ahsare_free`.
//!
//! What the browser build does not have, it says so: file built-ins fail with their usual
//! error, `import` has no files to read, and `tensor_t158_bench` has no clock.

use serde_json::json;
use std::cell::RefCell;

thread_local! {
    static RESULT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Runs `source` like `ahsare run --no-return-value` and returns
/// `{"ok", "stdout", "error", "return_value"}`; `stdout` holds every printed line, each
/// followed by `\n`, also those printed before an error.
pub fn run_json(source: &str) -> String {
    let run = ahsare_lang::run_source(source);
    let mut stdout = String::new();
    for line in &run.stdout {
        stdout.push_str(line);
        stdout.push('\n');
    }
    json!({
        "ok": run.error.is_none(),
        "stdout": stdout,
        "error": run.error.as_ref().map(ToString::to_string),
        "return_value": match &run.return_value {
            ahsare_lang::Value::Unit => serde_json::Value::Null,
            v => json!(v.to_string()),
        },
    })
    .to_string()
}

/// The static check report of `source`, as `ahsare check --json` prints it.
pub fn check_json(source: &str) -> String {
    ahsare_lang::check_report(source, "main.ahs").to_string()
}

/// `{"ahsare_version", "check_report_version", "engine"}`.
pub fn version_json() -> String {
    json!({
        "ahsare_version": env!("CARGO_PKG_VERSION"),
        "check_report_version": ahsare_lang::CHECK_REPORT_VERSION,
        "engine": "interpreter (WebAssembly)",
    })
    .to_string()
}

fn store(text: String) -> usize {
    let len = text.len();
    RESULT.with(|r| *r.borrow_mut() = text.into_bytes());
    len
}

/// Reads the UTF-8 text the host placed at `ptr`.
///
/// # Safety
/// `ptr` must point to `len` readable bytes (a buffer from [`ahsare_alloc`]).
unsafe fn input(ptr: *const u8, len: usize) -> Result<String, String> {
    if len == 0 {
        return Ok(String::new());
    }
    let bytes = std::slice::from_raw_parts(ptr, len);
    String::from_utf8(bytes.to_vec()).map_err(|_| "the source is not UTF-8".to_string())
}

/// A buffer of `len` bytes for the host to write into.
#[no_mangle]
pub extern "C" fn ahsare_alloc(len: usize) -> *mut u8 {
    let mut buf = Vec::<u8>::with_capacity(len.max(1));
    let ptr = buf.as_mut_ptr();
    std::mem::forget(buf);
    ptr
}

/// Releases a buffer from [`ahsare_alloc`].
///
/// # Safety
/// `ptr` and `len` must be exactly those of one [`ahsare_alloc`] call, released once.
#[no_mangle]
pub unsafe extern "C" fn ahsare_free(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

/// Where the last result is; valid until the next call.
#[no_mangle]
pub extern "C" fn ahsare_result_ptr() -> *const u8 {
    RESULT.with(|r| r.borrow().as_ptr())
}

/// Runs the program at `ptr`; returns the length of the JSON result.
///
/// # Safety
/// `ptr` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ahsare_run(ptr: *const u8, len: usize) -> usize {
    store(match input(ptr, len) {
        Ok(src) => run_json(&src),
        Err(e) => {
            json!({ "ok": false, "stdout": "", "error": e, "return_value": null }).to_string()
        }
    })
}

/// Checks the program at `ptr`; returns the length of the JSON report.
///
/// # Safety
/// `ptr` must point to `len` readable bytes.
#[no_mangle]
pub unsafe extern "C" fn ahsare_check(ptr: *const u8, len: usize) -> usize {
    store(match input(ptr, len) {
        Ok(src) => check_json(&src),
        Err(e) => json!({ "ok": false, "error": e }).to_string(),
    })
}

/// The build's version; returns the length of the JSON result.
#[no_mangle]
pub extern "C" fn ahsare_version() -> usize {
    store(version_json())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(s: &str) -> serde_json::Value {
        serde_json::from_str(s).unwrap()
    }

    #[test]
    fn a_run_reports_its_output_and_where_it_stopped() {
        let r = parse(&run_json("for 1 to 3: it * it\n"));
        assert_eq!(r["ok"], true);
        assert_eq!(r["stdout"], "1\n4\n9\n");
        let r = parse(&run_json("print(1)\nprint(10 / 0)\n"));
        assert_eq!(r["ok"], false);
        assert_eq!(r["stdout"], "1\n");
        assert!(
            r["error"].as_str().unwrap().contains("ivision by zero"),
            "{r}"
        );
        let r = parse(&run_json("main():\n    print(\"hi\")\n    return 7\n"));
        assert_eq!(r["stdout"], "hi\n");
        assert_eq!(r["return_value"], "7");
    }

    #[test]
    fn the_buffer_interface_round_trips_text() {
        let src = "print(\"ışık\".upper())\n";
        let ptr = ahsare_alloc(src.len());
        unsafe {
            std::ptr::copy_nonoverlapping(src.as_ptr(), ptr, src.len());
            let n = ahsare_run(ptr, src.len());
            let out = std::slice::from_raw_parts(ahsare_result_ptr(), n);
            let r = parse(std::str::from_utf8(out).unwrap());
            assert_eq!(r["stdout"], "IŞIK\n");
            ahsare_free(ptr, src.len());
            let bad = ahsare_alloc(1);
            *bad = 0xff;
            let n = ahsare_check(bad, 1);
            let out = std::slice::from_raw_parts(ahsare_result_ptr(), n);
            assert!(std::str::from_utf8(out).unwrap().contains("not UTF-8"));
            ahsare_free(bad, 1);
        }
        let n = ahsare_version();
        assert!(n > 0);
        let r = parse(&check_json("print(nope)\n"));
        assert_eq!(r["ok"], false);
        assert_eq!(r["diagnostics"][0]["kind"], "unknown_symbol");
    }
}
