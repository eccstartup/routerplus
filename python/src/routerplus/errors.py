"""Stable error codes shared with the TypeScript and Rust implementations."""

from typing import Literal

ErrorCode = Literal[
    "PROVIDER_NOT_FOUND",
    "ENDPOINT_NOT_FOUND",
    "MISSING_API_KEY",
    "MISSING_MODEL",
    "MISSING_PARAM",
    "INVALID_PARAM",
    "INVALID_PROVIDER",
    "MODEL_DISCOVERY_UNAVAILABLE",
    "HTTP_ERROR",
    "INVALID_RESPONSE",
    "UNSUPPORTED_API_STYLE",
    "IO_ERROR",
    "FILE_EXISTS",
]

PROVIDER_NOT_FOUND: ErrorCode = "PROVIDER_NOT_FOUND"
ENDPOINT_NOT_FOUND: ErrorCode = "ENDPOINT_NOT_FOUND"
MISSING_API_KEY: ErrorCode = "MISSING_API_KEY"
MISSING_MODEL: ErrorCode = "MISSING_MODEL"
MISSING_PARAM: ErrorCode = "MISSING_PARAM"
INVALID_PARAM: ErrorCode = "INVALID_PARAM"
INVALID_PROVIDER: ErrorCode = "INVALID_PROVIDER"
MODEL_DISCOVERY_UNAVAILABLE: ErrorCode = "MODEL_DISCOVERY_UNAVAILABLE"
HTTP_ERROR: ErrorCode = "HTTP_ERROR"
INVALID_RESPONSE: ErrorCode = "INVALID_RESPONSE"
UNSUPPORTED_API_STYLE: ErrorCode = "UNSUPPORTED_API_STYLE"
IO_ERROR: ErrorCode = "IO_ERROR"
FILE_EXISTS: ErrorCode = "FILE_EXISTS"


class ModelConfigError(Exception):
    """Every failure raised by this library carries a stable ``code``."""

    def __init__(self, code: ErrorCode, message: str) -> None:
        super().__init__(message)
        self.code = code
        self.message = message
