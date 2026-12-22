//! Windows and file helpers, logs, updates and the image cache. It uses none of Prime's other
//! crates.

pub mod file_dialog;
pub mod files;
pub mod http_error;
pub mod image_cache;
pub mod log_export;
pub mod logging;
pub mod real_pc;
pub mod secret_clipboard;
pub mod single_instance;
mod unknown_fields;
pub mod updater;

pub use unknown_fields::UnknownFields;

pub fn non_empty_string(value: String) -> Option<String> {
    let trimmed = value.trim();

    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}
