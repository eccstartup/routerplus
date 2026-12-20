//! Stable error codes shared with the TypeScript and Python implementations.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Machine-readable failure code. String values are identical across languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ErrorCode {
    ProviderNotFound,
    EndpointNotFound,
    MissingApiKey,
    MissingModel,
    MissingParam,
    InvalidParam,
    InvalidProvider,
    ModelDiscoveryUnavailable,
    HttpError,
    InvalidResponse,
    UnsupportedApiStyle,
    IoError,
    FileExists,
}

impl ErrorCode {
    /// The stable wire string, e.g. `PROVIDER_NOT_FOUND`.
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::ProviderNotFound => "PROVIDER_NOT_FOUND",
            ErrorCode::EndpointNotFound => "ENDPOINT_NOT_FOUND",
            ErrorCode::MissingApiKey => "MISSING_API_KEY",
            ErrorCode::MissingModel => "MISSING_MODEL",
            ErrorCode::MissingParam => "MISSING_PARAM",
            ErrorCode::InvalidParam => "INVALID_PARAM",
            ErrorCode::InvalidProvider => "INVALID_PROVIDER",
            ErrorCode::ModelDiscoveryUnavailable => "MODEL_DISCOVERY_UNAVAILABLE",
            ErrorCode::HttpError => "HTTP_ERROR",
            ErrorCode::InvalidResponse => "INVALID_RESPONSE",
            ErrorCode::UnsupportedApiStyle => "UNSUPPORTED_API_STYLE",
            ErrorCode::IoError => "IO_ERROR",
            ErrorCode::FileExists => "FILE_EXISTS",
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Every failure returned by this crate carries a stable [`ErrorCode`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfigError {
    pub code: ErrorCode,
    pub message: String,
}

impl ModelConfigError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        ModelConfigError {
            code,
            message: message.into(),
        }
    }

    pub fn provider_not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ProviderNotFound, message)
    }

    pub fn endpoint_not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::EndpointNotFound, message)
    }

    pub fn missing_api_key(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::MissingApiKey, message)
    }

    pub fn missing_model(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::MissingModel, message)
    }

    pub fn missing_param(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::MissingParam, message)
    }

    pub fn invalid_param(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidParam, message)
    }

    pub fn invalid_provider(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidProvider, message)
    }

    pub fn model_discovery_unavailable(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::ModelDiscoveryUnavailable, message)
    }

    pub fn http_error(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::HttpError, message)
    }

    pub fn invalid_response(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidResponse, message)
    }

    pub fn unsupported_api_style(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnsupportedApiStyle, message)
    }

    pub fn io_error(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::IoError, message)
    }

    pub fn file_exists(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::FileExists, message)
    }
}

impl fmt::Display for ModelConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ModelConfigError {}
