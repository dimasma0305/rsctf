//! Unified error type. Every handler returns `Result<_, AppError>`; the
//! `IntoResponse` impl renders the RSCTF `RequestResponse { title, status }`
//! envelope so error bodies match the original API shape.

use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Serialize;

/// True if a `sqlx` error is a Postgres unique-constraint violation (SQLSTATE 23505).
/// Lets a concurrent-insert race (e.g. a double-clicked round advance hitting
/// `ux_adrounds_game_number`) be treated as a no-op / 409 rather than a 500.
pub fn is_unique_violation(err: &sqlx::Error) -> bool {
    matches!(err, sqlx::Error::Database(d) if d.code().as_deref() == Some("23505"))
}

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{0}")]
    BadRequest(String),

    #[error("unauthorized")]
    Unauthorized,

    #[error("forbidden")]
    Forbidden,

    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    Conflict(String),

    #[error("too many requests")]
    TooManyRequests { retry_after: Option<u64> },

    #[error("{0}")]
    PayloadTooLarge(String),

    #[error("{0}")]
    ServiceUnavailable(String),

    #[error("{title}")]
    RetryableUnavailable { title: String, retry_after: u64 },

    /// Carries a RSCTF numeric `ErrorCode` in the response body distinct from the
    /// HTTP status (e.g. 10001/10002 for game-not-started/ended, which the React
    /// client keys on to redirect). `http` is the transport status; `code` is the
    /// numeric ErrorCode rendered into `ErrorBody.status`.
    #[error("{title}")]
    Coded {
        http: StatusCode,
        code: u16,
        title: String,
    },

    #[error("validation failed: {0}")]
    Validation(String),

    #[error(transparent)]
    Database(#[from] sea_orm::DbErr),

    #[error(transparent)]
    SqlDatabase(#[from] sqlx::Error),

    #[error(transparent)]
    Internal(#[from] anyhow::Error),
}

impl AppError {
    pub fn bad_request(msg: impl Into<String>) -> Self {
        AppError::BadRequest(msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        AppError::NotFound(msg.into())
    }
    pub fn conflict(msg: impl Into<String>) -> Self {
        AppError::Conflict(msg.into())
    }
    pub fn internal(msg: impl Into<String>) -> Self {
        AppError::Internal(anyhow::anyhow!(msg.into()))
    }
    pub fn payload_too_large(msg: impl Into<String>) -> Self {
        AppError::PayloadTooLarge(msg.into())
    }
    pub fn unavailable(msg: impl Into<String>) -> Self {
        AppError::ServiceUnavailable(msg.into())
    }
    pub fn too_many_requests(retry_after: u64) -> Self {
        AppError::TooManyRequests {
            retry_after: Some(retry_after.max(1)),
        }
    }
    pub fn retryable_unavailable(msg: impl Into<String>, retry_after: u64) -> Self {
        AppError::RetryableUnavailable {
            title: msg.into(),
            retry_after,
        }
    }
    pub fn overloaded(msg: impl Into<String>, retry_after_seconds: u64) -> Self {
        AppError::RetryableUnavailable {
            title: msg.into(),
            retry_after: retry_after_seconds.max(1),
        }
    }
    pub fn retry_after(seconds: u64) -> Self {
        Self::too_many_requests(seconds)
    }

    /// RSCTF `ErrorCode.GameEnded` (10002): 400 with the numeric code in the body.
    /// The React `TeamRank` redirects when `error.status === 10002`.
    pub fn game_ended() -> Self {
        AppError::Coded {
            http: StatusCode::BAD_REQUEST,
            code: 10002,
            title: "Game has ended".into(),
        }
    }

    /// RSCTF `ErrorCode.GameNotStarted` (10001): 400 with the numeric code in the body.
    pub fn game_not_started() -> Self {
        AppError::Coded {
            http: StatusCode::BAD_REQUEST,
            code: 10001,
            title: "Game has not started".into(),
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            AppError::BadRequest(_) | AppError::Validation(_) => StatusCode::BAD_REQUEST,
            AppError::Unauthorized => StatusCode::UNAUTHORIZED,
            AppError::Forbidden => StatusCode::FORBIDDEN,
            AppError::NotFound(_) => StatusCode::NOT_FOUND,
            AppError::Conflict(_) => StatusCode::CONFLICT,
            AppError::TooManyRequests { .. } => StatusCode::TOO_MANY_REQUESTS,
            AppError::PayloadTooLarge(_) => StatusCode::PAYLOAD_TOO_LARGE,
            AppError::ServiceUnavailable(_) | AppError::RetryableUnavailable { .. } => {
                StatusCode::SERVICE_UNAVAILABLE
            }
            AppError::Coded { http, .. } => *http,
            AppError::Database(_) | AppError::SqlDatabase(_) | AppError::Internal(_) => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
        }
    }
}

#[derive(Serialize, utoipa::ToSchema)]
pub(crate) struct ErrorBody {
    title: String,
    status: u16,
    #[serde(skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let status = self.status();
        // Never leak internal error details to clients.
        let title = match &self {
            AppError::Database(_) | AppError::SqlDatabase(_) | AppError::Internal(_) => {
                tracing::error!("internal request failure; use the request reference");
                "Internal server error".to_string()
            }
            other => other.to_string(),
        };
        // Coded errors carry a RSCTF numeric ErrorCode in the body, distinct from
        // the HTTP transport status; everything else reflects the HTTP status.
        let body_status = match &self {
            AppError::Coded { code, .. } => *code,
            _ => status.as_u16(),
        };
        let body = ErrorBody {
            title,
            status: body_status,
            reference: status
                .is_server_error()
                .then(crate::services::error_inbox::capture::reference)
                .flatten(),
        };
        let retry_after = match &self {
            AppError::TooManyRequests {
                retry_after: Some(retry_after),
            }
            | AppError::RetryableUnavailable { retry_after, .. } => Some(*retry_after),
            _ => None,
        };
        let mut response = (status, Json(body)).into_response();
        if status.is_server_error() {
            let code = match self {
                Self::Database(_) | Self::SqlDatabase(_) => "DatabaseFailure",
                Self::Internal(_) => "InternalFailure",
                _ => "ServiceUnavailable",
            };
            response
                .extensions_mut()
                .insert(crate::services::error_inbox::capture::FailureCode(code));
        }
        if let Some(retry_after) = retry_after {
            if let Ok(value) = HeaderValue::from_str(&retry_after.to_string()) {
                response.headers_mut().insert(header::RETRY_AFTER, value);
            }
        }
        response
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;

    use super::AppError;
    #[test]
    fn overload_responses_are_typed_and_retryable() {
        let response = AppError::overloaded("capacity is busy", 2).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "2");
    }

    #[test]
    fn overload_retry_delay_never_serializes_as_zero() {
        let response = AppError::overloaded("capacity is busy", 0).into_response();
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "1");
    }

    #[test]
    fn retryable_overload_carries_retry_after() {
        let response = AppError::too_many_requests(0).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "1");
    }

    #[test]
    fn retryable_unavailable_has_typed_status_and_retry_header() {
        let response = AppError::retryable_unavailable("busy", 3).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get(header::RETRY_AFTER).unwrap(), "3");
    }

    #[test]
    fn bounded_admission_errors_expose_retry_after() {
        let response = AppError::retry_after(300).into_response();
        assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(response.headers().get("retry-after").unwrap(), "300");
    }
}
