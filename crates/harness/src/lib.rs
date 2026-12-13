//! StudyPal's AI harness: the context, tools, memory and model protocol client behind
//! the tutor. The app (the root crate) depends on it and supplies the native pieces.
//!
//! This crate must stay free of native libraries (OpenCV, sherpa-onnx, ort, Tauri) so
//! that its tests run in PR CI on Linux.

pub mod agent;
pub mod channels;
pub mod embedding;
pub mod llm;
pub mod modules;
pub mod pdf;
pub mod registry;
pub mod runtime;
pub mod store;
#[cfg(any(debug_assertions, test, feature = "testing"))]
pub mod testing;

/// The harness version, for diagnostics.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn version_is_set() {
        assert!(!super::VERSION.is_empty());
    }
}
