use super::*;

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub(crate) struct History {
    id: Uuid,
    #[serde(serialize_with = "serialize_type")]
    previous_type: i16,
    #[serde(serialize_with = "serialize_type")]
    next_type: i16,
    action: String,
    actor_id: Uuid,
    reason: String,
    #[serde(with = "crate::utils::datetime::millis")]
    decided_at: DateTime<Utc>,
    restorable: bool,
    active: bool,
    source_id: Option<Uuid>,
}

fn serialize_type<S: serde::Serializer>(value: &i16, serializer: S) -> Result<S::Ok, S::Error> {
    use sea_orm::ActiveEnum;
    ChallengeType::try_from_value(value)
        .map_err(serde::ser::Error::custom)?
        .serialize(serializer)
}

pub(crate) async fn history(
    db: &mut PgConnection,
    scope: Scope,
    kind: ChallengeType,
    offset: i64,
) -> AppResult<Vec<History>> {
    sqlx::query_as(
        r#"SELECT d.id,d.action,d.actor_id,d.reason,d.decided_at,d.source_id,d.previous_type,d.next_type,
            (d.snapshot IS NOT NULL AND
             CASE WHEN d.previous_type<4 THEN 0 ELSE d.previous_type END = $3) AS restorable,
            (p.decision_id IS NOT NULL) AS active
          FROM "ChallengeScoreDecisions" d
          LEFT JOIN "ChallengeScorePolicies" p ON p.decision_id=d.id AND p.family=$3::integer
               AND p.game_id=d.game_id AND p.challenge_id=d.challenge_id
          WHERE d.game_id=$1 AND d.challenge_id=$2
          ORDER BY d.decided_at DESC,d.id DESC LIMIT 25 OFFSET $4"#,
    )
    .bind(scope.game)
    .bind(scope.challenge)
    .bind(i32::from(family(kind)))
    .bind(offset)
    .fetch_all(db)
    .await
    .map_err(database)
}

pub(crate) async fn selected(
    db: &mut PgConnection,
    scope: Scope,
    kind: ChallengeType,
    action: &Action,
) -> AppResult<Option<Snapshot>> {
    match action {
        Action::Live {} | Action::ChangeType { .. } => Ok(None),
        Action::Reset {} => Ok(Some(Snapshot::new())),
        Action::Restore { snapshot_id } => {
            let row = sqlx::query_scalar::<_, sqlx::types::Json<Snapshot>>(
                r#"SELECT snapshot FROM "ChallengeScoreDecisions"
                WHERE game_id=$1 AND challenge_id=$2 AND id=$3 AND snapshot IS NOT NULL
                AND CASE WHEN previous_type<4 THEN 0 ELSE previous_type END = $4"#,
            )
            .bind(scope.game)
            .bind(scope.challenge)
            .bind(snapshot_id)
            .bind(i32::from(family(kind)))
            .fetch_optional(db)
            .await
            .map_err(database)?
            .ok_or_else(|| {
                AppError::not_found("No matching scoring snapshot for this challenge")
            })?;
            Ok(Some(row.0))
        }
    }
}

pub(crate) struct Decision<'a> {
    pub id: Uuid,
    pub actor: Uuid,
    pub scope: Scope,
    pub kind: ChallengeType,
    pub action: &'a Action,
    pub reason: &'a str,
    pub digest: &'a str,
    pub expires: DateTime<Utc>,
    pub before: &'a Snapshot,
    pub after: Option<&'a Snapshot>,
}

/// Called only under the game, grading and challenge row fences. The ticket
/// is single use. A lost reply cannot create another restore point.
pub(crate) async fn append(db: &mut PgConnection, change: &Decision<'_>) -> AppResult<i64> {
    let scope = change.scope;
    let source = match change.action {
        Action::Restore { snapshot_id } => Some(*snapshot_id),
        _ => None,
    };
    let converting = matches!(change.action, Action::ChangeType { .. });
    let target = change.action.target(change.kind);
    let inserted = sqlx::query(
        r#"INSERT INTO "ChallengeScoreDecisions"
        (id,game_id,challenge_id,actor_id,reason,action,previous_type,next_type,
         source_id,preview_digest,snapshot)
        SELECT $1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11 WHERE clock_timestamp() < $12
        ON CONFLICT (id) DO NOTHING"#,
    )
    .bind(change.id)
    .bind(scope.game)
    .bind(scope.challenge)
    .bind(change.actor)
    .bind(change.reason)
    .bind(change.action.name())
    .bind(change.kind as i16)
    .bind(target as i16)
    .bind(source)
    .bind(change.digest)
    .bind((!converting).then_some(sqlx::types::Json(change.before)))
    .bind(change.expires)
    .execute(&mut *db)
    .await
    .map_err(database)?;
    if inserted.rows_affected() != 1 {
        return Err(stale());
    }
    if converting {
        super::conversion::convert(db, scope, change.kind, target).await?;
    } else if let Some(points) = change.after {
        sqlx::query(
            r#"INSERT INTO "ChallengeScorePolicies"
              (game_id,family,challenge_id,decision_id,points) VALUES ($1,$2,$3,$4,$5)
              ON CONFLICT (game_id,family,challenge_id) DO UPDATE
              SET points=EXCLUDED.points, decision_id=EXCLUDED.decision_id"#,
        )
        .bind(scope.game)
        .bind(family(change.kind))
        .bind(scope.challenge)
        .bind(change.id)
        .bind(sqlx::types::Json(points))
        .execute(&mut *db)
        .await
        .map_err(database)?;
    } else {
        sqlx::query(
            r#"DELETE FROM "ChallengeScorePolicies"
               WHERE game_id=$1 AND family=$2 AND challenge_id=$3"#,
        )
        .bind(scope.game)
        .bind(family(change.kind))
        .bind(scope.challenge)
        .execute(&mut *db)
        .await
        .map_err(database)?;
    }
    sqlx::query_scalar(
        r#"UPDATE "Games" SET configuration_revision=configuration_revision+1,
             challenge_configuration_revision=challenge_configuration_revision+1
           WHERE id=$1 AND NOT deletion_pending RETURNING configuration_revision"#,
    )
    .bind(scope.game)
    .fetch_optional(db)
    .await
    .map_err(database)?
    .ok_or_else(stale)
}
