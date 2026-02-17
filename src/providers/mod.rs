//! Provider registry and agent detection for spawn subsystem.

pub mod detect;
pub mod registry;

pub use detect::{detect_provider, DetectionResult};
pub use registry::{get_provider, ProviderDefinition, PROVIDERS};
