//! Routing hints never authorize a connection. They only identify which
//! authoritative checks may need to run again.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use sqlx::PgPool;
use tokio::time::Instant;
use uuid::Uuid;

/// Keep the family numbers aligned with m0412_session_authorization.sql.
pub(crate) enum Topic {
    Account(Uuid),
    Game(i32),
    Team(i32),
    Participation(i32),
    Challenge(i32),
    Container(Uuid),
    Exercise(i32),
    Key(i32),
    Round(i32),
    Peer(Uuid),
    SharedCredentials,
    Proof(i32),
    Evidence,
    Workload(Uuid),
    Service(i32),
}

impl Topic {
    pub(super) fn code(self) -> i32 {
        let bucket = |u: Uuid| i32::from(u16::from_be_bytes([u.as_bytes()[0], u.as_bytes()[1]]));
        let (family, id) = match self {
            Self::Account(u) => (1, bucket(u)),
            Self::Game(id) => (2, id),
            Self::Team(id) => (3, id),
            Self::Participation(id) => (4, id),
            Self::Challenge(id) => (5, id),
            Self::Container(u) => (6, bucket(u)),
            Self::Exercise(id) => (7, id),
            Self::Key(id) => (8, id),
            Self::Round(id) => (9, id),
            Self::Peer(u) => (10, bucket(u)),
            Self::SharedCredentials => (11, 0),
            Self::Proof(id) => (12, id),
            Self::Evidence => (13, 0),
            Self::Workload(u) => (14, bucket(u)),
            Self::Service(id) => (15, id),
        };
        (family << 16) | (id & 65535)
    }
}

pub(crate) struct Grant {
    pub(super) topics: Vec<i32>,
    pub(super) deadline: Option<Instant>,
}

impl Grant {
    pub(crate) fn new(topics: impl IntoIterator<Item = Topic>) -> Self {
        Self {
            topics: topics.into_iter().map(Topic::code).collect(),
            deadline: None,
        }
    }

    /// Measure from before the query, so queuing and lock waits never add
    /// time to an authorization. Recheck very distant dates conservatively.
    pub(crate) fn until(mut self, started: Instant, remaining_ms: i64) -> Option<Self> {
        let window = Duration::from_millis(u64::try_from(remaining_ms).ok()?)
            .min(Duration::from_secs(365 * 86_400));
        let deadline = started + window;
        if deadline <= Instant::now() {
            return None;
        }
        self.deadline = Some(deadline);
        Some(self)
    }

    /// The game proxy also has a practice mode outside the scoring window.
    /// At a boundary, always ask the existing policy for a new decision.
    pub(crate) async fn game_deadline(self, pool: &PgPool, game_id: i32) -> Option<Self> {
        let started = Instant::now();
        let remaining = sqlx::query_scalar::<_, Option<i64>>(
            r#"
            SELECT floor(extract(epoch FROM (LEAST(
                CASE WHEN start_time_utc > statement_timestamp() THEN start_time_utc
                     WHEN end_time_utc > statement_timestamp() THEN end_time_utc END,
                (SELECT min(expires_at_utc) FROM "EventVpnGateOverrides"
                  WHERE game_id=$1 AND revoked_at_utc IS NULL
                    AND expires_at_utc > statement_timestamp())
            ) - statement_timestamp())) * 1000)::bigint
            FROM "Games" WHERE id=$1"#,
        )
        .bind(game_id)
        .fetch_one(pool)
        .await
        .ok()?;
        match remaining {
            Some(ms) => self.until(started, ms),
            None => Some(self),
        }
    }
}
