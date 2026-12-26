use super::*;
use crate::utils::error::{AppError, AppResult};
use sqlx::{PgPool, Postgres, Transaction};

const LOCK: i64 = 0x455252494e424f58;
pub(crate) const MAX_OCCURRENCES: i64 = 20_000;
pub(crate) const MAX_ISSUES: i64 = 2_000;
pub(crate) const MAX_FEEDBACK: i64 = 2_000;
const DAY: i64 = 86_400_000;

async fn lock(tx: &mut Transaction<'_, Postgres>) -> Result<(), sqlx::Error> {
    sqlx::query("SET LOCAL statement_timeout='1500ms'")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SET LOCAL lock_timeout='100ms'")
        .execute(&mut **tx)
        .await?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(LOCK)
        .execute(&mut **tx)
        .await?;
    Ok(())
}
pub(crate) async fn write_batch(pool: &PgPool, events: &[Event]) -> Result<(), sqlx::Error> {
    // Only the background writer may retry a contended advisory lock. A
    // timeout aborts the transaction, so release it before waiting. Never
    // replay writes or a commit with an uncertain result.
    let mut backoff = [15, 45].into_iter();
    let mut tx = loop {
        let mut tx = crate::utils::database::begin_sqlx_transaction(pool).await?;
        let Err(error) = lock(&mut tx).await else {
            break tx;
        };
        if events.is_empty()
            || error.as_database_error().and_then(|e| e.code()).as_deref() != Some("55P03")
        {
            return Err(error);
        }
        let Some(delay) = backoff.next() else {
            return Err(error);
        };
        tx.rollback().await?;
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    };
    write_events(&mut tx, events).await?;
    tx.commit().await
}

async fn write_events(tx: &mut sqlx::PgConnection, events: &[Event]) -> Result<(), sqlx::Error> {
    let now = chrono::Utc::now().timestamp_millis();
    // All replicas share a short writer lock. Keep expiry and capacity
    // enforcement to one round trip each, including for an empty batch.
    sqlx::query(
        r#"WITH expired_samples AS (DELETE FROM "ErrorOccurrences" WHERE seen < $1),
                expired_feedback AS (DELETE FROM "ErrorFeedback" WHERE seen < $1)
           DELETE FROM "ErrorIssues" WHERE last_seen < $2"#,
    )
    .bind(now - 30 * DAY)
    .bind(now - 90 * DAY)
    .execute(&mut *tx)
    .await?;
    for event in events.iter().take(32) {
        // Enforce the same sliding window across control replicas and restarts.
        let issue:Option<Uuid>=sqlx::query_scalar(r#"INSERT INTO "ErrorIssues"
            (id,fingerprint,source,code,route,location,first_seen,last_seen,first_release,last_release,occurrences)
            VALUES($1,$2,$3,$4,$5,$6,$7,$7,$8,$8,0)
            ON CONFLICT(fingerprint) DO UPDATE SET fingerprint=excluded.fingerprint
            WHERE excluded.source <> 'Configuration'
               OR "ErrorIssues".last_seen <= excluded.last_seen - $9
            RETURNING id"#)
            .bind(Uuid::new_v4()).bind(event.fingerprint()).bind(event.source).bind(event.code)
            .bind(&event.route).bind(&event.location).bind(now).bind(&event.release)
            .bind(super::CONFIG_COOLDOWN_MS).fetch_optional(&mut *tx).await?;
        let Some(issue) = issue else { continue };
        // RETURNING gates the summary update on insertion, even after a replay.
        sqlx::query(
            r#"WITH added AS (
                INSERT INTO "ErrorOccurrences"(id,issue_id,seen,release,git_sha,session_hash,context)
                VALUES($1,$2,$3,$4,$5,$6,$7) ON CONFLICT(id) DO NOTHING RETURNING issue_id
            )
            UPDATE "ErrorIssues" SET last_seen=$3,last_release=$4,
                occurrences=LEAST(occurrences,9223372036854775806)+1,
                status=CASE WHEN status='Resolved' THEN 'Recurring' ELSE status END
            FROM added WHERE id=added.issue_id"#,
        )
        .bind(event.id)
        .bind(issue)
        .bind(now)
        .bind(&event.release)
        .bind(&event.git_sha)
        .bind(&event.session_hash)
        .bind(sqlx::types::Json(&event.context))
        .execute(&mut *tx)
        .await?;
    }
    // A reclassified replay can leave an empty group. Exclude it from
    // ranking so its removal cannot evict a real issue at the limit.
    sqlx::query(
        r#"WITH excess_samples AS (
             DELETE FROM "ErrorOccurrences" WHERE id IN
             (SELECT id FROM "ErrorOccurrences" ORDER BY seen DESC,id DESC OFFSET $1)
           )
           DELETE FROM "ErrorIssues" WHERE occurrences=0 OR id IN
           (SELECT id FROM "ErrorIssues" WHERE occurrences>0
            ORDER BY last_seen DESC,id DESC OFFSET $2)"#,
    )
    .bind(MAX_OCCURRENCES)
    .bind(MAX_ISSUES)
    .execute(&mut *tx)
    .await?;
    Ok(())
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Issue {
    pub id: Uuid,
    pub source: String,
    pub code: String,
    pub route: String,
    pub location: String,
    pub status: String,
    pub first_seen: i64,
    pub last_seen: i64,
    pub occurrences: i64,
    pub first_release: String,
    pub last_release: String,
    pub affected_sessions: i64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListQuery {
    pub status: Option<String>,
    pub reference: Option<Uuid>,
    pub before: Option<i64>,
    pub before_id: Option<Uuid>,
}
pub async fn list(pool: &PgPool, query: ListQuery) -> AppResult<Vec<Issue>> {
    if query.status.as_deref().is_some_and(|s| !valid_status(s)) {
        return Err(AppError::bad_request("Invalid issue status"));
    }
    if query.before.is_some() != query.before_id.is_some() {
        return Err(AppError::bad_request("Incomplete pagination cursor"));
    }
    sqlx::query_as(r#"SELECT i.*,(SELECT count(DISTINCT session_hash) FROM "ErrorOccurrences" o WHERE o.issue_id=i.id) AS affected_sessions
        FROM "ErrorIssues" i WHERE ($1::text IS NULL OR status=$1) AND ($2::bigint IS NULL OR (last_seen,id)<($2,$3::uuid))
        AND ($4::uuid IS NULL OR i.id = (SELECT issue_id FROM "ErrorOccurrences" WHERE id=$4))
        ORDER BY last_seen DESC,id DESC LIMIT 50"#)
        .bind(query.status).bind(query.before).bind(query.before_id).bind(query.reference).fetch_all(pool).await.map_err(Into::into)
}
#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Occurrence {
    pub id: Uuid,
    pub seen: i64,
    pub release: String,
    pub git_sha: String,
    pub context: serde_json::Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trace: Option<sqlx::types::Json<trace::Trace>>,
}
#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Feedback {
    pub reference: Uuid,
    pub seen: i64,
    pub trying: String,
    pub expected: String,
    pub contact_user: Option<Uuid>,
}
#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
pub struct Trend {
    pub hour: i64,
    pub count: i64,
}
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Detail {
    pub occurrences: Vec<Occurrence>,
    pub feedback: Vec<Feedback>,
    pub trend: Vec<Trend>,
}
pub async fn detail(pool: &PgPool, id: Uuid, reference: Option<Uuid>) -> AppResult<Detail> {
    if !sqlx::query_scalar::<_, bool>(r#"SELECT EXISTS(SELECT 1 FROM "ErrorIssues" WHERE id=$1)"#)
        .bind(id)
        .fetch_one(pool)
        .await?
    {
        return Err(AppError::not_found("Issue not found"));
    }
    // Keep the context shape stable for existing clients. An exact reference
    // must be selected before applying the recent-occurrence limit.
    let occurrences = sqlx::query_as(
        r#"SELECT id,seen,release,git_sha,context - 'trace' AS context,context->'trace' AS trace
           FROM "ErrorOccurrences" WHERE issue_id=$1 AND ($2::uuid IS NULL OR id=$2)
           ORDER BY seen DESC,id DESC LIMIT 50"#,
    )
    .bind(id)
    .bind(reference)
    .fetch_all(pool)
    .await?;
    if reference.is_some() && occurrences.is_empty() {
        return Err(AppError::not_found("Occurrence not found for this issue"));
    }
    let feedback = sqlx::query_as(
        r#"SELECT reference,seen,trying,expected,contact_user FROM "ErrorFeedback"
           WHERE issue_id=$1 AND ($2::uuid IS NULL OR reference=$2)
           ORDER BY seen DESC,reference DESC LIMIT 50"#,
    )
    .bind(id)
    .bind(reference)
    .fetch_all(pool)
    .await?;
    let mut trend: Vec<Trend> = sqlx::query_as(
        r#"SELECT seen/3600000*3600000 AS hour,count(*)::bigint AS count FROM "ErrorOccurrences"
        WHERE issue_id=$1 AND seen>$2 GROUP BY hour ORDER BY hour DESC LIMIT 24"#,
    )
    .bind(id)
    .bind(chrono::Utc::now().timestamp_millis() - DAY)
    .fetch_all(pool)
    .await?;
    trend.reverse();
    Ok(Detail {
        occurrences,
        feedback,
        trend,
    })
}
pub fn valid_status(status: &str) -> bool {
    matches!(status, "New" | "Recurring" | "Resolved" | "Ignored")
}
pub async fn set_status(pool: &PgPool, id: Uuid, status: &str) -> AppResult<()> {
    if !valid_status(status) {
        return Err(AppError::bad_request("Invalid issue status"));
    }
    let changed = sqlx::query(r#"UPDATE "ErrorIssues" SET status=$2 WHERE id=$1"#)
        .bind(id)
        .bind(status)
        .execute(pool)
        .await?;
    if changed.rows_affected() == 0 {
        return Err(AppError::not_found("Issue not found"));
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FeedbackInput {
    pub reference: Uuid,
    pub trying: String,
    pub expected: String,
    #[serde(default)]
    pub contact: bool,
}
pub async fn feedback(
    pool: &PgPool,
    session: &str,
    user: Option<Uuid>,
    input: FeedbackInput,
) -> AppResult<()> {
    validate_feedback(&input, user)?;
    let mut tx = crate::utils::database::begin_sqlx_transaction(pool).await?;
    lock(&mut tx).await?;
    write_feedback(&mut tx, session, user, input).await?;
    tx.commit().await?;
    Ok(())
}

fn validate_feedback(input: &FeedbackInput, user: Option<Uuid>) -> AppResult<()> {
    if input.contact && user.is_none() {
        return Err(AppError::Unauthorized);
    }
    if input.trying.len() > 2000 || input.expected.len() > 2000 || input.trying.trim().is_empty() {
        return Err(AppError::bad_request(
            "Describe the problem in at most 2000 bytes per field",
        ));
    }
    Ok(())
}

async fn write_feedback(
    tx: &mut sqlx::PgConnection,
    session: &str,
    user: Option<Uuid>,
    input: FeedbackInput,
) -> AppResult<()> {
    let issue: Option<Uuid> = sqlx::query_scalar(
        r#"SELECT issue_id FROM "ErrorOccurrences" WHERE id=$1 AND session_hash=$2"#,
    )
    .bind(input.reference)
    .bind(session)
    .fetch_optional(&mut *tx)
    .await?;
    let Some(issue) = issue else {
        return Err(AppError::not_found(
            "Report is not available for this session. Try again shortly.",
        ));
    };
    let now = chrono::Utc::now().timestamp_millis();
    // A response can be lost on the last allowed submission. Replaying it
    // must still return the original receipt without spending another slot.
    let (count, replay): (i64, bool) = sqlx::query_as(
        r#"SELECT count(*), COALESCE(bool_or(reference=$3),false)
             FROM "ErrorFeedback" WHERE session_hash=$1 AND seen>$2"#,
    )
    .bind(session)
    .bind(now - 60_000)
    .bind(input.reference)
    .fetch_one(&mut *tx)
    .await?;
    if replay {
        return Ok(());
    }
    if count >= 3 {
        return Err(AppError::too_many_requests(60));
    }
    sqlx::query(r#"INSERT INTO "ErrorFeedback"(id,issue_id,reference,session_hash,seen,trying,expected,contact_user)
        VALUES($1,$2,$3,$4,$5,$6,$7,$8) ON CONFLICT(reference,session_hash) DO NOTHING"#)
        .bind(Uuid::new_v4()).bind(issue).bind(input.reference).bind(session).bind(now)
        .bind(scrub_feedback(&input.trying)).bind(scrub_feedback(&input.expected))
        .bind(input.contact.then_some(user).flatten()).execute(&mut *tx).await?;
    sqlx::query(r#"DELETE FROM "ErrorFeedback" WHERE id IN (SELECT id FROM "ErrorFeedback" ORDER BY seen DESC,id DESC OFFSET $1)"#)
        .bind(MAX_FEEDBACK).execute(&mut *tx).await?;
    Ok(())
}

/// A player submission is durable only when both the issue and its details commit.
/// Keep the same retention, feedback quota and sanitization as automatic reports.
pub(super) async fn write_player_report(
    tx: &mut Transaction<'_, Postgres>,
    event: Event,
    user: Uuid,
    input: FeedbackInput,
) -> AppResult<()> {
    validate_feedback(&input, Some(user))?;
    let session = event.session_hash.as_deref().ok_or(AppError::Forbidden)?;
    lock(tx).await?;
    write_events(tx, std::slice::from_ref(&event)).await?;
    write_feedback(tx, session, Some(user), input).await
}

fn scrub_feedback(text: &str) -> String {
    // Free-form feedback is explicitly provided, not automatic diagnostics. Redact
    // recognizable sensitive tokens; arbitrary challenge answers cannot be inferred.
    text.split_whitespace()
        .map(|word| {
            let lower = word.to_ascii_lowercase();
            if word.contains('{')
                || word.contains('}')
                || word.contains("://")
                || word.contains('@')
                || word.contains('=')
                || word.len() > 80
                || lower.contains("token")
                || lower.contains("password")
            {
                "[redacted]"
            } else {
                word
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}
