//! Typed error enums for `vnotch-core`, mapped to `VnStatus` at the FFI edge.

use thiserror::Error;

/// Core domain error propagated throughout `vnotch-core` via `?`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum VnCoreError {
    /// Caller supplied an invalid argument, malformed UTF-8, or out-of-range value.
    #[error("invalid argument: {0}")]
    InvalidArg(&'static str),
    /// Caller-supplied buffer is smaller than required (`*out_written = required`).
    #[error("buffer too small: required {required} bytes")]
    BufferTooSmall {
        /// Required buffer capacity in bytes or elements.
        required: u32,
    },
    /// General I/O, OS, or subsystem operation failure.
    #[error("operation failed: {0}")]
    Failure(String),
    /// Queue, payload, or handle capacity limit was exceeded.
    #[error("limit exceeded: {0}")]
    LimitExceeded(&'static str),
    /// Operation was cancelled via cooperative cancellation.
    #[error("operation cancelled")]
    Cancelled,
    /// Operation timed out waiting on an OS synchronization primitive or I/O.
    #[error("operation timed out: {0}")]
    TimedOut(&'static str),
    /// Authentication, passcode, DPAPI, or signature verification failed.
    #[error("unauthorized: {0}")]
    Unauthorized(&'static str),
}
