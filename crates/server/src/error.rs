//! The app's error type is the shared platform contract (`zero-http`), so clients
//! and agents see consistent HTTP error shapes across every 0-suite backend.
pub use zero_http::{AppError, Result};
