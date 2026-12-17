//! Zero-dependency linear-memory WASM ABI for `merloom-core`.
//!
//! ## Calling Convention
//! - Allocate input buffers with `alloc(len)` and write UTF-8 bytes into WASM linear memory.
//! - Invoke an exported function, then free the input buffer with `dealloc(in_ptr, in_len)`.
//! - Unpack the returned `u64`:
//!   `out_ptr = (packed >> 32) as u32`, `out_len = (packed & 0xffff_ffff) as u32`.
//!   A value of `0` (or `out_ptr == 0 || out_len == 0`) indicates an allocation failure.
//! - Decode the response buffer according to the export's wire protocol, then free it with
//!   `dealloc(out_ptr, out_len)`.
//!
//! ## Active Exports & Wire Protocols
//! - Memory management: `alloc`, `dealloc`.
//! - **Raw tagged-byte exports** (`render_svg_raw`, `render_ascii_raw`):
//!   - Leading byte `0x00` followed by raw UTF-8 SVG or Unicode/ASCII text on success
//!     (avoids JSON string escaping and `JSON.parse()` on large outputs).
//!   - Leading byte `0x01` followed by a UTF-8 JSON error envelope
//!     (`{"ok":false,"error":...,"detail"?:...}`) on failure.
//! - **JSON-envelope exports** (`render_svg_detailed`, `parse_mermaid`, `layout_diagram`,
//!   `from_shiki_theme`, `builtin_themes`):
//!   - UTF-8 JSON envelope (`{"ok":true,"value":...}` or `{"ok":false,"error":...,"detail"?:...}`).

use serde::{Deserialize, Deserializer, Serialize};
use std::alloc::{Layout, alloc as std_alloc, dealloc as std_dealloc};

use merloom_core::{AsciiRenderOptions, MermaidError, RenderOptions, ShikiThemeLike};

const SERIALIZATION_ERROR_JSON: &[u8] = br#"{"ok":false,"error":"internal serialization error"}"#;

fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderSvgRequest {
    source: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    options: RenderOptions,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RenderAsciiRequest {
    source: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    options: AsciiRenderOptions,
}

#[derive(Serialize)]
struct WireOk<T: Serialize> {
    ok: bool,
    value: T,
}

#[derive(Serialize)]
struct WireErr {
    ok: bool,
    error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<MermaidError>,
}

type WireResult<T> = Result<T, (String, Option<MermaidError>)>;

fn pack_ptr_len(ptr: *mut u8, len: usize) -> u64 {
    ((ptr as usize as u64) << 32) | (len as u64)
}

fn write_output(bytes: &[u8]) -> u64 {
    let len = bytes.len();
    if len == 0 {
        return 0;
    }
    let ptr = alloc(len);
    if ptr.is_null() {
        return 0;
    }
    // SAFETY: `ptr` was allocated via `alloc(len)` for `len > 0` bytes with align = 1.
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), ptr, len);
    }
    pack_ptr_len(ptr, len)
}

fn encode_err_json(error: String, detail: Option<MermaidError>) -> Vec<u8> {
    serde_json::to_vec(&WireErr {
        ok: false,
        error,
        detail,
    })
    .unwrap_or_else(|_| SERIALIZATION_ERROR_JSON.to_vec())
}

fn write_raw_parts(res: WireResult<String>) -> Option<(*mut u8, usize)> {
    match res {
        Ok(text) => {
            let src = text.as_bytes();
            let total = src.len().checked_add(1)?;
            let ptr = alloc(total);
            if ptr.is_null() {
                return None;
            }
            // SAFETY: `ptr` has `1 + src.len()` allocated writable bytes with align = 1.
            unsafe {
                *ptr = 0u8;
                if !src.is_empty() {
                    std::ptr::copy_nonoverlapping(src.as_ptr(), ptr.add(1), src.len());
                }
            }
            Some((ptr, total))
        }
        Err((error, detail)) => {
            let err_json = encode_err_json(error, detail);
            let total = err_json.len().checked_add(1)?;
            let ptr = alloc(total);
            if ptr.is_null() {
                return None;
            }
            // SAFETY: `ptr` has `1 + err_json.len()` allocated writable bytes with align = 1.
            unsafe {
                *ptr = 1u8;
                std::ptr::copy_nonoverlapping(err_json.as_ptr(), ptr.add(1), err_json.len());
            }
            Some((ptr, total))
        }
    }
}

/// Write a tagged raw-byte response: `0x00` + raw UTF-8 payload on `Ok`, or `0x01` + JSON error
/// envelope on `Err`. Avoids JSON string escaping & V8 `JSON.parse()` on large SVG/ASCII outputs.
fn write_raw_result(res: WireResult<String>) -> u64 {
    match write_raw_parts(res) {
        Some((ptr, total)) => pack_ptr_len(ptr, total),
        None => 0,
    }
}

/// Borrow a UTF-8 string slice directly from WASM linear memory without copying.
///
/// # Safety
/// When `len > 0` and `ptr` is non-null, `ptr` must point to `len` valid, readable,
/// initialized bytes that remain immutable for the lifetime `'a`.
unsafe fn read_input<'a>(ptr: *const u8, len: usize) -> Result<&'a str, String> {
    if len == 0 {
        return Ok("");
    }
    if ptr.is_null() {
        return Err("null input pointer".to_string());
    }
    if len > isize::MAX as usize {
        return Err("input length exceeds addressable memory".to_string());
    }
    // SAFETY: Caller guarantees `ptr` points to `len` readable initialized bytes for `'a`,
    // and we verified `ptr` is non-null and `len <= isize::MAX as usize`.
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    std::str::from_utf8(slice).map_err(|e| format!("invalid UTF-8 input: {e}"))
}

fn encode_json<T: Serialize>(res: WireResult<T>) -> Vec<u8> {
    match res {
        Ok(value) => serde_json::to_vec(&WireOk { ok: true, value }),
        Err((error, detail)) => serde_json::to_vec(&WireErr {
            ok: false,
            error,
            detail,
        }),
    }
    .unwrap_or_else(|_| SERIALIZATION_ERROR_JSON.to_vec())
}

fn encode_result<T: Serialize>(res: WireResult<T>) -> u64 {
    write_output(&encode_json(res))
}

fn handle_render_svg_raw(input: Result<&str, String>) -> WireResult<String> {
    input
        .map_err(|e| (e, None))
        .and_then(|s| {
            serde_json::from_str::<RenderSvgRequest>(s)
                .map_err(|e| (format!("invalid render_svg request JSON: {e}"), None))
        })
        .and_then(|req| {
            merloom_core::render_svg(&req.source, &req.options)
                .map_err(|e| (e.to_string(), Some(e)))
        })
}

fn handle_render_ascii_raw(input: Result<&str, String>) -> WireResult<String> {
    input
        .map_err(|e| (e, None))
        .and_then(|s| {
            serde_json::from_str::<RenderAsciiRequest>(s)
                .map_err(|e| (format!("invalid render_ascii request JSON: {e}"), None))
        })
        .and_then(|req| {
            merloom_core::render_ascii(&req.source, &req.options)
                .map_err(|e| (e.to_string(), Some(e)))
        })
}

fn handle_render_svg_detailed(input: Result<&str, String>) -> Vec<u8> {
    let res = input
        .map_err(|e| (e, None))
        .and_then(|s| {
            serde_json::from_str::<RenderSvgRequest>(s).map_err(|e| {
                (
                    format!("invalid render_svg_detailed request JSON: {e}"),
                    None,
                )
            })
        })
        .and_then(|req| {
            merloom_core::render_svg_detailed(&req.source, &req.options)
                .map_err(|e| (e.to_string(), Some(e)))
        });
    encode_json(res)
}

fn handle_layout_diagram(input: Result<&str, String>) -> Vec<u8> {
    let res = input
        .map_err(|e| (e, None))
        .and_then(|s| {
            serde_json::from_str::<RenderSvgRequest>(s)
                .map_err(|e| (format!("invalid layout_diagram request JSON: {e}"), None))
        })
        .and_then(|req| {
            merloom_core::layout_diagram(&req.source, &req.options)
                .map_err(|e| (e.to_string(), Some(e)))
        });
    encode_json(res)
}

fn handle_parse_mermaid(input: Result<&str, String>) -> Vec<u8> {
    let res = input
        .map_err(|e| (e, None))
        .and_then(|s| merloom_core::parse_mermaid(s).map_err(|e| (e.to_string(), Some(e))));
    encode_json(res)
}

fn handle_from_shiki_theme(input: Result<&str, String>) -> Vec<u8> {
    let res = input
        .map_err(|e| (e, None))
        .and_then(|s| {
            let trimmed = s.trim();
            if trimmed.is_empty() || trimmed == "null" {
                Ok(ShikiThemeLike::default())
            } else {
                serde_json::from_str::<ShikiThemeLike>(trimmed)
                    .map_err(|e| (format!("invalid Shiki theme JSON: {e}"), None))
            }
        })
        .map(|theme| merloom_core::from_shiki_theme(&theme));
    encode_json(res)
}

/// Allocate `len` bytes in WASM linear memory (1-byte aligned).
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return std::ptr::dangling_mut();
    }
    let Ok(layout) = Layout::from_size_align(len, 1) else {
        return std::ptr::null_mut();
    };
    // SAFETY: `len > 0` and align = 1 is always valid.
    unsafe { std_alloc(layout) }
}

/// Free a buffer previously allocated by `alloc(len)`.
///
/// # Safety
/// `ptr` must be null, `len == 0`, or a pointer previously returned by `alloc(len)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
    if len == 0 || ptr.is_null() {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        // SAFETY: Caller frees buffers allocated by `alloc(len)`.
        unsafe { std_dealloc(ptr, layout) };
    }
}

/// Render a Mermaid diagram to a standalone SVG string using the zero-JSON-escape raw wire format
/// (`0x00` + raw UTF-8 SVG bytes on success, `0x01` + JSON error on failure).
/// Input JSON: `{"source": "...", "options"?: RenderOptions}`
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn render_svg_raw(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_raw_result(handle_render_svg_raw(input))
}

/// Render a Mermaid diagram to Unicode/ASCII text using the zero-JSON-escape raw wire format
/// (`0x00` + raw UTF-8 text on success, `0x01` + JSON error on failure).
/// Input JSON: `{"source": "...", "options"?: AsciiRenderOptions}`
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn render_ascii_raw(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_raw_result(handle_render_ascii_raw(input))
}

/// Render a Mermaid diagram to `{ svg, width, height, diagramType, warnings }`.
/// Input JSON: `{"source": "...", "options"?: RenderOptions}`
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn render_svg_detailed(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_output(&handle_render_svg_detailed(input))
}

/// Parse Mermaid diagram source text into its typed AST.
/// Input: raw UTF-8 Mermaid source string.
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn parse_mermaid(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_output(&handle_parse_mermaid(input))
}

/// Parse and lay out a Mermaid diagram into positioned layout IR JSON.
/// Input JSON: `{"source": "...", "options"?: RenderOptions}`
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn layout_diagram(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_output(&handle_layout_diagram(input))
}

/// Return the map of all built-in theme palettes (`Record<string, DiagramColors>`).
#[unsafe(no_mangle)]
pub extern "C" fn builtin_themes() -> u64 {
    let themes = merloom_core::builtin_themes();
    encode_result(Ok(themes))
}

/// Extract `DiagramColors` from a Shiki / VS Code theme JSON object.
/// Input JSON: `ShikiThemeLike`
///
/// # Safety
/// `ptr` must point to `len` valid readable bytes (or `len == 0`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn from_shiki_theme(ptr: *const u8, len: usize) -> u64 {
    let input = unsafe { read_input(ptr, len) };
    write_output(&handle_from_shiki_theme(input))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    /// Helper to read a raw tagged buffer produced by `write_raw_parts` and free it cleanly.
    fn decode_raw_response(res: WireResult<String>) -> (u8, String) {
        let (ptr, len) = write_raw_parts(res).expect("non-empty raw buffer");
        assert!(len >= 1);
        let (tag, body) = unsafe {
            let slice = std::slice::from_raw_parts(ptr, len);
            let tag = slice[0];
            let body = std::str::from_utf8(&slice[1..])
                .expect("valid UTF-8 payload")
                .to_string();
            dealloc(ptr, len);
            (tag, body)
        };
        (tag, body)
    }

    #[test]
    fn raw_render_svg_success_and_error_tags() {
        let req = r##"{"source": "graph LR\n  A[Start] --> B[End]", "options": {"bg": "#272e33", "fg": "#dfd5be"}}"##;
        let (tag, body) = decode_raw_response(handle_render_svg_raw(Ok(req)));
        assert_eq!(tag, 0x00);
        assert!(body.starts_with("<svg "));
        assert!(body.ends_with("</svg>"));
        assert!(body.contains("#272e33"));

        // Null options are accepted; empty Mermaid source returns tag 0x01 + structured JSON error.
        let empty_req = r#"{"source": "   ", "options": null}"#;
        let (err_tag, err_body) = decode_raw_response(handle_render_svg_raw(Ok(empty_req)));
        assert_eq!(err_tag, 0x01);
        let parsed: Value = serde_json::from_str(&err_body).expect("valid error json");
        assert_eq!(parsed["ok"], Value::Bool(false));
        assert_eq!(parsed["detail"]["kind"], "emptyInput");

        // Invalid request JSON returns tag 0x01 + structured JSON error.
        let (bad_tag, bad_body) = decode_raw_response(handle_render_svg_raw(Ok("{not json")));
        assert_eq!(bad_tag, 0x01);
        let bad_parsed: Value = serde_json::from_str(&bad_body).expect("valid error json");
        assert_eq!(bad_parsed["ok"], Value::Bool(false));
        assert!(
            bad_parsed["error"]
                .as_str()
                .unwrap_or_default()
                .contains("invalid render_svg request JSON")
        );
    }

    #[test]
    fn raw_render_ascii_success_and_errors() {
        let req =
            r#"{"source": "graph LR\n  A[Build] --> B[Ship]", "options": {"useAscii": true}}"#;
        let (tag, body) = decode_raw_response(handle_render_ascii_raw(Ok(req)));
        assert_eq!(tag, 0x00);
        assert!(body.contains("Build"));
        assert!(body.contains("Ship"));

        let (bad_tag, bad_body) = decode_raw_response(handle_render_ascii_raw(Ok("{not json")));
        assert_eq!(bad_tag, 0x01);
        let parsed: Value = serde_json::from_str(&bad_body).expect("valid error json");
        assert_eq!(parsed["ok"], Value::Bool(false));
        assert!(
            parsed["error"]
                .as_str()
                .unwrap_or_default()
                .contains("invalid render_ascii request JSON")
        );

        let (empty_tag, empty_body) = decode_raw_response(handle_render_ascii_raw(Ok(
            r#"{"source": "", "options": null}"#,
        )));
        assert_eq!(empty_tag, 0x01);
        let empty_parsed: Value = serde_json::from_str(&empty_body).expect("valid error json");
        assert_eq!(empty_parsed["ok"], Value::Bool(false));
        assert_eq!(empty_parsed["detail"]["kind"], "emptyInput");
    }

    #[test]
    fn wire_render_svg_detailed_returns_geometry_and_svg() {
        let req = r#"{"source": "graph TD\n  A[Alpha] --> B[Beta]", "options": null}"#;
        let bytes = handle_render_svg_detailed(Ok(req));
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["value"]["diagramType"], "flowchart");
        assert!(parsed["value"]["width"].as_f64().unwrap_or(0.0) > 0.0);
        assert!(parsed["value"]["height"].as_f64().unwrap_or(0.0) > 0.0);
        assert!(
            parsed["value"]["svg"]
                .as_str()
                .unwrap_or_default()
                .starts_with("<svg ")
        );
        assert!(parsed["value"]["warnings"].is_array());

        let err_bytes = handle_render_svg_detailed(Ok("{bad"));
        let err_parsed: Value = serde_json::from_slice(&err_bytes).expect("valid error json");
        assert_eq!(err_parsed["ok"], Value::Bool(false));
        assert!(
            err_parsed["error"]
                .as_str()
                .unwrap_or_default()
                .contains("invalid render_svg_detailed request JSON")
        );
    }

    #[test]
    fn wire_layout_diagram_returns_positioned_ir() {
        let req =
            r#"{"source": "flowchart LR\n  A[Parse] --> B[Render]", "options": {"padding": 24}}"#;
        let bytes = handle_layout_diagram(Ok(req));
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["value"]["diagramType"], "flowchart");
        assert!(parsed["value"]["width"].as_f64().unwrap_or(0.0) > 0.0);
        assert_eq!(parsed["value"]["nodes"].as_array().map(Vec::len), Some(2));
        assert_eq!(parsed["value"]["edges"].as_array().map(Vec::len), Some(1));

        let err_bytes = handle_layout_diagram(Ok(r#"{"source": "   "}"#));
        let err_parsed: Value = serde_json::from_slice(&err_bytes).expect("valid error json");
        assert_eq!(err_parsed["ok"], Value::Bool(false));
        assert_eq!(err_parsed["detail"]["kind"], "emptyInput");
    }

    #[test]
    fn wire_parse_mermaid_success_and_structured_errors() {
        let bytes = handle_parse_mermaid(Ok("graph LR\n  A[One] --> B[Two]"));
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["value"]["diagramType"], "flowchart");
        assert_eq!(parsed["value"]["edges"].as_array().map(Vec::len), Some(1));

        // Empty input produces structured detail.kind == emptyInput.
        let empty_bytes = handle_parse_mermaid(Ok("   \n  "));
        let empty_parsed: Value = serde_json::from_slice(&empty_bytes).expect("valid json");
        assert_eq!(empty_parsed["ok"], Value::Bool(false));
        assert!(empty_parsed["error"].as_str().is_some());
        assert_eq!(empty_parsed["detail"]["kind"], "emptyInput");

        // Unsupported diagram type preserves header in detail.
        let unsup_bytes = handle_parse_mermaid(Ok("unknownDiagramXYZ\n  A --> B"));
        let unsup_parsed: Value = serde_json::from_slice(&unsup_bytes).expect("valid json");
        assert_eq!(unsup_parsed["ok"], Value::Bool(false));
        assert_eq!(unsup_parsed["detail"]["kind"], "unsupportedDiagram");
        assert_eq!(unsup_parsed["detail"]["header"], "unknownDiagramXYZ");
    }

    #[test]
    fn wire_from_shiki_theme_extracts_colors_and_handles_empty() {
        let input = r##"{
            "type": "dark",
            "colors": {
                "editor.background": "#272e33",
                "editor.foreground": "#dfd5be",
                "focusBorder": "#a7c080"
            },
            "tokenColors": [
                { "scope": ["comment", "punctuation.definition.comment"], "settings": { "foreground": "#859289" } }
            ]
        }"##;
        let bytes = handle_from_shiki_theme(Ok(input));
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["value"]["bg"], "#272e33");
        assert_eq!(parsed["value"]["fg"], "#dfd5be");
        assert_eq!(parsed["value"]["accent"], "#a7c080");
        assert_eq!(parsed["value"]["muted"], "#859289");

        for raw in ["", "null", "{}"] {
            let empty_bytes = handle_from_shiki_theme(Ok(raw));
            let empty_parsed: Value = serde_json::from_slice(&empty_bytes).expect("valid json");
            assert_eq!(empty_parsed["ok"], Value::Bool(true));
            assert_eq!(empty_parsed["value"]["bg"], "#ffffff");
            assert_eq!(empty_parsed["value"]["fg"], "#333333");
        }
    }

    #[test]
    fn wire_builtin_themes_encodes_all_palettes() {
        let bytes = encode_json(Ok(merloom_core::builtin_themes()));
        let parsed: Value = serde_json::from_slice(&bytes).expect("valid json");
        assert_eq!(parsed["ok"], Value::Bool(true));
        assert_eq!(parsed["value"]["everforest-dark"]["bg"], "#272e33");
        assert_eq!(parsed["value"]["zinc-light"]["bg"], "#FFFFFF");
    }

    #[test]
    fn read_input_validates_utf8_empty_null_and_bounds() {
        let valid = b"graph LR\n  A --> B";
        let borrowed = unsafe { read_input(valid.as_ptr(), valid.len()) }.expect("valid UTF-8");
        assert_eq!(borrowed, "graph LR\n  A --> B");

        // Empty slice succeeds even with a null pointer.
        let empty = unsafe { read_input(std::ptr::null(), 0) }.expect("empty input");
        assert_eq!(empty, "");

        // Non-zero length with null pointer returns an error.
        let null_err = unsafe { read_input(std::ptr::null(), 4) }.unwrap_err();
        assert!(null_err.contains("null input pointer"));

        // Length exceeding isize::MAX returns an error without invoking UB.
        let dummy: u8 = 0;
        let overflow_err =
            unsafe { read_input(&dummy as *const u8, (isize::MAX as usize) + 1) }.unwrap_err();
        assert!(overflow_err.contains("exceeds addressable memory"));

        // Invalid UTF-8 propagates cleanly into structured error JSON.
        let bad_utf8: [u8; 3] = [0xff, 0xfe, 0x80];
        let utf8_res = unsafe { read_input(bad_utf8.as_ptr(), bad_utf8.len()) };
        assert!(utf8_res.as_ref().unwrap_err().contains("invalid UTF-8"));

        let (tag, body) = decode_raw_response(handle_render_svg_raw(utf8_res.clone()));
        assert_eq!(tag, 0x01);
        let err_json: Value = serde_json::from_str(&body).expect("valid json");
        assert_eq!(err_json["ok"], Value::Bool(false));
        assert!(
            err_json["error"]
                .as_str()
                .unwrap_or_default()
                .contains("invalid UTF-8")
        );

        let parse_bytes = handle_parse_mermaid(utf8_res);
        let parse_json: Value = serde_json::from_slice(&parse_bytes).expect("valid json");
        assert_eq!(parse_json["ok"], Value::Bool(false));
        assert!(
            parse_json["error"]
                .as_str()
                .unwrap_or_default()
                .contains("invalid UTF-8")
        );
    }

    #[test]
    fn alloc_and_dealloc_roundtrip() {
        let ptr = alloc(64);
        assert!(!ptr.is_null());
        unsafe {
            dealloc(ptr, 64);
            // Zero-length alloc/dealloc must not crash.
            let z = alloc(0);
            dealloc(z, 0);
            dealloc(std::ptr::null_mut(), 10);
        }
    }
}
