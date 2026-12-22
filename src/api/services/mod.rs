pub(super) mod accounts;
pub(super) mod config;
pub(super) mod drives;
pub(super) mod pools;
pub(super) mod webhooks;

pub(super) enum ServiceError {
    BadRequest(String),
    NotFound(String),
    Conflict(String),
    TooManyRequests(String),
    GatewayTimeout(String),
    ServiceUnavailable(String),
    Internal(String),
    FileManager(String),
}

pub(super) fn internal_service_err(e: impl std::fmt::Display) -> ServiceError {
    ServiceError::Internal(e.to_string())
}

pub(super) fn bad_request_service_err(e: impl std::fmt::Display) -> ServiceError {
    ServiceError::BadRequest(e.to_string())
}

pub(super) fn fm_service_err(e: impl std::fmt::Display) -> ServiceError {
    ServiceError::FileManager(e.to_string())
}

#[cfg(test)]
#[allow(clippy::too_many_lines)]
#[path = "../tests/services.rs"]
mod tests;
