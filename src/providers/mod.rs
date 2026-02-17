//! Provider registry and agent detection for spawn subsystem.

pub mod detect;
pub mod registry;

pub use detect::{DetectionResult, detect_provider};
pub use registry::{PROVIDERS, ProviderDefinition, get_provider};
