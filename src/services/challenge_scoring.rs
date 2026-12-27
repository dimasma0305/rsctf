//! Official score decisions are reversible overlays on the normal evidence fold.
//! Held results never replace the solves, checks, epochs or rollups behind them.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use std::collections::{BTreeMap, HashMap};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::utils::enums::ChallengeType;
use crate::utils::error::{AppError, AppResult};

mod conversion;
mod decisions;
pub(crate) use conversion::{check_conversion, Conversion};
pub(crate) use decisions::{append, history, selected, Decision, History};

#[derive(Clone, Copy, Serialize)]
pub(crate) struct Scope {
    pub game: i32,
    pub challenge: i32,
}

impl Scope {
    pub async fn lock(
        self,
        db: &mut PgConnection,
    ) -> AppResult<crate::models::data::game_challenge::Model> {
        crate::utils::scoring::lock_jeopardy_flags_exclusive(db, self.challenge).await?;
        sqlx::query(
            r#"SELECT id FROM "GameChallenges"
            WHERE game_id=$1 AND id=$2 AND NOT deletion_pending FOR UPDATE"#,
        )
        .bind(self.game)
        .bind(self.challenge)
        .fetch_optional(&mut *db)
        .await?
        .ok_or_else(|| AppError::not_found("Challenge not found"))?;
        crate::services::challenge_mutations::reject_pending_mutation(
            &mut *db,
            self.game,
            self.challenge,
        )
        .await?;
        crate::services::challenge_mutations::load_challenge_locked(db, self.game, self.challenge)
            .await
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(tag = "action", deny_unknown_fields)]
pub(crate) enum Action {
    Reset {},
    Restore {
        #[serde(rename = "snapshotId")]
        snapshot_id: Uuid,
    },
    Live {},
    ChangeType {
        #[serde(rename = "targetType")]
        target_type: ChallengeType,
    },
}

impl Action {
    pub fn target(&self, current: ChallengeType) -> ChallengeType {
        match self {
            Self::ChangeType { target_type } => *target_type,
            _ => current,
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Self::Reset {} => "Reset",
            Self::Restore { .. } => "Restore",
            Self::Live {} => "Live",
            Self::ChangeType { .. } => "ChangeType",
        }
    }
}

pub(crate) fn family(kind: ChallengeType) -> i16 {
    if kind.uses_ad_engine() {
        kind as i16
    } else {
        0
    }
}

fn database(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

pub(crate) fn stale() -> AppError {
    AppError::conflict("The preview expired or the challenge or standings changed. Preview again.")
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Deserialize, Serialize)]
pub(crate) struct Points {
    pub settled: f64,
    pub projected: f64,
}

// The map is keyed by team (the identity in all three standings). A missing
// team earns zero in a historical result, including a late registration.
pub(crate) type Snapshot = BTreeMap<i32, Points>;
pub(crate) type Policies = HashMap<i32, Snapshot>;

pub(crate) fn held(policies: &Policies, challenge: i32, team: i32) -> Option<Points> {
    policies
        .get(&challenge)
        .map(|points| points.get(&team).copied().unwrap_or_default())
}

pub(crate) async fn policies(
    db: &mut PgConnection,
    game: i32,
    kind: ChallengeType,
    freeze: Option<DateTime<Utc>>,
    exclude: Option<i32>,
) -> AppResult<Policies> {
    // A frozen view must never use a decision (including a return to live
    // scoring) made after its cutoff. Reconstruct from immutable audit rows.
    let rows: Vec<(i32, sqlx::types::Json<Snapshot>)> = if let Some(at) = freeze {
        sqlx::query_as(
            r#"WITH latest AS (
                SELECT DISTINCT ON (challenge_id) challenge_id, action, source_id
                FROM "ChallengeScoreDecisions"
                WHERE game_id=$1 AND decided_at < $3 AND action <> 'ChangeType'
                  AND CASE WHEN previous_type < 4 THEN 0 ELSE previous_type END = $2
                ORDER BY challenge_id, decided_at DESC, id DESC
            )
            SELECT l.challenge_id, COALESCE(d.snapshot, '{}'::jsonb)
            FROM latest l LEFT JOIN "ChallengeScoreDecisions" d ON d.id=l.source_id
              AND d.challenge_id=l.challenge_id AND d.game_id=$1
            WHERE l.action <> 'Live'"#,
        )
        .bind(game)
        .bind(i32::from(family(kind)))
        .bind(at)
        .fetch_all(db)
        .await
        .map_err(database)?
    } else {
        sqlx::query_as(
            r#"SELECT challenge_id, points FROM "ChallengeScorePolicies"
               WHERE game_id=$1 AND family=$2"#,
        )
        .bind(game)
        .bind(family(kind))
        .fetch_all(db)
        .await
        .map_err(database)?
    };
    Ok(rows
        .into_iter()
        .filter(|(id, _)| Some(*id) != exclude)
        .map(|(id, points)| (id, points.0))
        .collect())
}

pub(crate) async fn read_policies(
    pool: &sqlx::PgPool,
    game: i32,
    kind: ChallengeType,
    freeze: Option<DateTime<Utc>>,
    exclude: Option<i32>,
) -> AppResult<Policies> {
    let mut db = pool.acquire().await.map_err(database)?;
    policies(&mut db, game, kind, freeze, exclude).await
}
