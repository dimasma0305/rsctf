//! Closed diagnostics for a single occurrence. Never format an error or a request here.
use crate::{
    services::control_jobs::ControlJobKind,
    utils::error::{AppError, InternalMessage},
};
use axum::http::{Method, StatusCode};
use serde::{Deserialize, Serialize};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub(crate) enum Verb {
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
    Other,
}

impl From<&Method> for Verb {
    fn from(method: &Method) -> Self {
        match *method {
            Method::GET => Self::Get,
            Method::POST => Self::Post,
            Method::PUT => Self::Put,
            Method::PATCH => Self::Patch,
            Method::DELETE => Self::Delete,
            Method::HEAD => Self::Head,
            Method::OPTIONS => Self::Options,
            _ => Self::Other,
        }
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
enum Cause {
    Database,
    PoolTimeout,
    DatabaseConnection,
    DatabaseConflict,
    QueryCancelled,
    MissingRow,
    DependencyTimeout,
    DependencyConnection,
    Internal,
    Unavailable,
    Runtime,
    MissingImage,
    StateConflict,
    JobTimeout,
    Rejected,
}

fn database(error: &sqlx::Error) -> Cause {
    use sqlx::Error;
    match error {
        Error::PoolTimedOut => Cause::PoolTimeout,
        Error::PoolClosed | Error::Io(_) | Error::Tls(_) | Error::WorkerCrashed => {
            Cause::DatabaseConnection
        }
        Error::RowNotFound => Cause::MissingRow,
        Error::Database(db) => match db.code().as_deref() {
            Some("40001" | "40P01" | "55P03" | "23505" | "23503") => Cause::DatabaseConflict,
            Some("57014") => Cause::QueryCancelled,
            Some("57P01" | "57P02" | "57P03" | "53300") => Cause::DatabaseConnection,
            Some(code) if code.starts_with("08") => Cause::DatabaseConnection,
            _ => Cause::Database,
        },
        _ => Cause::Database,
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Trace {
    #[serde(skip_serializing_if = "Option::is_none")]
    method: Option<Verb>,
    #[serde(skip_serializing_if = "Option::is_none")]
    http_status: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    elapsed_ms: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    retry_after_seconds: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cause: Option<Cause>,
    #[serde(skip_serializing_if = "Option::is_none")]
    job_kind: Option<ControlJobKind>,
    #[serde(skip_serializing_if = "Option::is_none")]
    service_id: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    site: Option<String>,
}

fn millis(elapsed: Duration) -> u32 {
    u32::try_from(elapsed.as_millis()).unwrap_or(u32::MAX)
}

impl Trace {
    pub(crate) fn failure(error: &AppError) -> Self {
        let mut site = None;
        let cause = match error {
            AppError::Database(_) => Cause::Database,
            AppError::SqlDatabase(error) => database(error),
            AppError::Internal(error) => {
                if let Some(internal) = error.downcast_ref::<InternalMessage>() {
                    site = Some(internal.site.clone());
                }
                if let Some(db) = error.downcast_ref::<sqlx::Error>() {
                    database(db)
                } else if let Some(client) = error.downcast_ref::<reqwest::Error>() {
                    if client.is_timeout() {
                        Cause::DependencyTimeout
                    } else if client.is_connect() {
                        Cause::DependencyConnection
                    } else {
                        Cause::Internal
                    }
                } else {
                    Cause::Internal
                }
            }
            AppError::ServiceUnavailable(_) | AppError::RetryableUnavailable { .. } => {
                Cause::Unavailable
            }
            AppError::ContainerRuntimeUnavailable { .. } => Cause::Runtime,
            AppError::ChallengeAssetUnavailable { .. } => Cause::MissingImage,
            AppError::Conflict(_) => Cause::StateConflict,
            AppError::Coded { http, .. } if http.is_server_error() => Cause::Internal,
            _ => Cause::Rejected,
        };
        Self {
            cause: Some(cause),
            site,
            ..Self::default()
        }
    }

    pub(super) fn http(
        &mut self,
        method: Verb,
        status: StatusCode,
        elapsed: Duration,
        retry_after: Option<u32>,
    ) {
        self.method = Some(method);
        self.http_status = Some(status.as_u16());
        self.elapsed_ms = Some(millis(elapsed));
        self.retry_after_seconds = retry_after;
    }

    pub(super) fn job(kind: &str, elapsed: Duration, error: Option<&AppError>) -> Self {
        let mut trace = error.map(Self::failure).unwrap_or_else(|| Self {
            cause: Some(Cause::JobTimeout),
            ..Self::default()
        });
        // Only admit defined kinds, even if a stored job row is malformed.
        if kind.len() <= 32 {
            trace.job_kind = serde_json::from_value(serde_json::Value::String(kind.into())).ok();
        }
        trace.elapsed_ms = Some(millis(elapsed));
        trace
    }

    pub(crate) fn patch(service_id: i32, revision: i32, elapsed: Duration) -> Self {
        Self {
            service_id: Some(service_id),
            revision: Some(revision),
            elapsed_ms: Some(millis(elapsed)),
            ..Self::default()
        }
    }

    pub(super) fn at(file: &str, line: u32, column: u32) -> Self {
        Self {
            site: Some(crate::utils::error::site_id(file, line, column)),
            ..Self::default()
        }
    }
}
