//! Read-only summaries of global audit activity. Never join hits to a roster.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::PgPool;

const PAGE_SIZE: usize = 20;

#[derive(Deserialize)]
pub struct ActivityQuery {
    source: Option<String>,
    #[serde(default)]
    offset: u32,
}

#[derive(Serialize)]
#[serde(untagged)]
pub enum Report {
    Summary(Activity),
    History(History),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Activity {
    unique_sources: i64,
    identified_accounts: i64,
    unattributed_hits: i64,
    updated_at: i64,
    estimated_hits: i64,
    active_minutes: usize,
    recent: Vec<Minute>,
    sources: Vec<Source>,
    has_more: bool,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Source {
    ip_hint: Option<String>,
    attribution: String,
    session_owner: Option<String>,
    shared: bool,
    teams: Vec<String>,
    key: String,
    source_label: Option<String>,
    username: Option<String>,
    first_seen: i64,
    last_seen: i64,
    estimated_hits: i64,
    active_minutes: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct History {
    history: Vec<Observation>,
    has_more: bool,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Observation {
    id: i32,
    username: Option<String>,
    first_seen: i64,
    last_seen: i64,
    estimated_hits: i64,
    user_agent: Option<String>,
    category: String,
}

#[derive(Serialize, sqlx::FromRow)]
#[serde(rename_all = "camelCase")]
struct Minute {
    last_hit_at: i64,
    estimated_hits: i64,
}

pub(crate) async fn recent(pool: &PgPool, query: ActivityQuery) -> Result<Report, sqlx::Error> {
    let offset = i64::from(query.offset.min(100_000));
    let now = Utc::now();
    match query.source {
        Some(key) => history(pool, now, &key, offset).await.map(Report::History),
        None => at_time(pool, now, offset).await.map(Report::Summary),
    }
}

// Separate each account, session context and anonymous bucket on a network.
// Legacy records without a source cannot safely be combined with each other.
const WINDOW: &str = r#"WITH hits AS (
    SELECT id, user_id, bait, user_agent, hit_at_utc, hit_count, ip_hint, session_owner,
           CASE WHEN user_id IS NOT NULL THEN 'verified' ELSE attribution END AS attribution,
           COALESCE(last_hit_at_utc, hit_at_utc) AS last_seen,
           date_trunc('minute', COALESCE(bucket_start_utc, hit_at_utc)) AS minute,
           left(encode(sha256('rsctf-review-network'::bytea || source_hash), 'hex'), 12) AS source_label,
           left(encode(sha256('rsctf-review-group'::bytea ||
               COALESCE(source_hash, int4send(id)) ||
               convert_to(attribution, 'UTF8') ||
               COALESCE(uuid_send(user_id), uuid_send(session_owner), ''::bytea)), 'hex'), 32) AS key
      FROM "HoneypotHits"
     WHERE game_id IS NULL AND participation_id IS NULL
       AND COALESCE(bucket_start_utc, hit_at_utc) >= date_trunc('minute', $1::timestamptz) - interval '1439 minutes'
       AND COALESCE(bucket_start_utc, hit_at_utc) <= $1
       AND hit_at_utc <= $1
)"#;

async fn history(
    pool: &PgPool,
    now: DateTime<Utc>,
    key: &str,
    offset: i64,
) -> Result<History, sqlx::Error> {
    let sql = format!(
        r#"{WINDOW}
        SELECT h.id, u.user_name AS username,
               floor(extract(epoch FROM h.hit_at_utc) * 1000)::bigint AS first_seen,
               floor(extract(epoch FROM h.last_seen) * 1000)::bigint AS last_seen,
               h.hit_count AS estimated_hits, left(h.user_agent, 512) AS user_agent,
               CASE WHEN h.bait NOT LIKE '/%' THEN 'protocol'
                    WHEN h.bait LIKE '/.git/%' OR h.bait LIKE '/.svn/%' THEN 'repository'
                    WHEN h.bait LIKE '/.%' OR h.bait = '/actuator/env' THEN 'configuration'
                    WHEN h.bait LIKE '%backup%' OR h.bait LIKE '%.sql' OR h.bait LIKE '/db-%' THEN 'backup'
                    WHEN h.bait LIKE '%debug%' OR h.bait LIKE '/actuator%' OR h.bait = '/server-status'
                         OR h.bait LIKE '/_ignition/%' THEN 'diagnostics'
                    WHEN h.bait LIKE '%admin%' OR h.bait LIKE '%login%' THEN 'administration'
                    ELSE 'web' END AS category
          FROM hits h LEFT JOIN "AspNetUsers" u ON u.id = h.user_id
         WHERE h.key = $2
         ORDER BY h.last_seen DESC, h.id DESC LIMIT $3 OFFSET $4"#
    );
    let mut history = sqlx::query_as::<_, Observation>(&sql)
        .bind(now)
        .bind(key)
        .bind((PAGE_SIZE + 1) as i64)
        .bind(offset)
        .fetch_all(pool)
        .await?;
    let has_more = history.len() > PAGE_SIZE;
    history.truncate(PAGE_SIZE);
    for row in &mut history {
        if let Some(agent) = &mut row.user_agent {
            agent.retain(|c| {
                !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            });
        }
    }
    Ok(History { history, has_more })
}

async fn at_time(pool: &PgPool, now: DateTime<Utc>, offset: i64) -> Result<Activity, sqlx::Error> {
    // Read at most 1,440 minute buckets, including the current partial minute.
    // Older global rows predate the aggregate writer and have no bucket.
    let sql = format!(
        r#"{WINDOW}
           SELECT floor(extract(epoch FROM max(last_seen)) * 1000)::bigint AS last_hit_at,
                  sum(hit_count)::bigint AS estimated_hits
             FROM hits GROUP BY minute
            ORDER BY 1 DESC LIMIT 1440"#,
    );
    let mut minutes = sqlx::query_as::<_, Minute>(&sql)
        .bind(now)
        .fetch_all(pool)
        .await?;
    let totals = format!(
        r#"{WINDOW}
           SELECT count(DISTINCT source_label), count(DISTINCT user_id),
                  COALESCE(sum(hit_count) FILTER (WHERE user_id IS NULL), 0)::bigint
             FROM hits"#
    );
    let (unique_sources, identified_accounts, unattributed_hits) =
        sqlx::query_as::<_, (i64, i64, i64)>(&totals)
            .bind(now)
            .fetch_one(pool)
            .await?;
    let sql = format!(
        r#"{WINDOW}, groups AS (
           SELECT key, source_label, user_id, attribution, session_owner, max(ip_hint) AS ip_hint,
                  source_label IS NOT NULL AND count(user_id) OVER (PARTITION BY source_label) > 1 AS shared,
                  floor(extract(epoch FROM min(hit_at_utc)) * 1000)::bigint AS first_seen,
                  floor(extract(epoch FROM max(last_seen)) * 1000)::bigint AS last_seen,
                  sum(hit_count)::bigint AS estimated_hits, count(DISTINCT minute) AS active_minutes
             FROM hits GROUP BY key, source_label, user_id, attribution, session_owner
            ORDER BY last_seen DESC, key LIMIT $2 OFFSET $3
        )
        SELECT g.key, g.source_label, u.user_name AS username, g.first_seen, g.last_seen,
               g.estimated_hits, g.active_minutes, g.ip_hint, g.attribution, g.shared,
               owner.user_name AS session_owner,
               ARRAY(SELECT t.name::text FROM "Teams" t WHERE g.user_id IS NOT NULL AND
                     (t.captain_id = g.user_id OR t.id IN
                      (SELECT m.team_id FROM "TeamMembers" m WHERE m.user_id = g.user_id))
                     ORDER BY t.id LIMIT 3) AS teams
          FROM groups g LEFT JOIN "AspNetUsers" u ON u.id = g.user_id
          LEFT JOIN "AspNetUsers" owner ON owner.id = g.session_owner
         ORDER BY g.last_seen DESC, g.key"#
    );
    let mut sources = sqlx::query_as::<_, Source>(&sql)
        .bind(now)
        .bind((PAGE_SIZE + 1) as i64)
        .bind(offset)
        .fetch_all(pool)
        .await?;
    let has_more = sources.len() > PAGE_SIZE;
    sources.truncate(PAGE_SIZE);
    for source in &mut sources {
        source.ip_hint = source
            .ip_hint
            .as_deref()
            .map(|hint| crate::services::anti_cheat::redacted_identity_hint("Ip", hint));
    }
    let estimated_hits = minutes.iter().map(|row| row.estimated_hits).sum();
    let active_minutes = minutes.len();
    minutes.truncate(50);
    Ok(Activity {
        unique_sources,
        identified_accounts,
        unattributed_hits,
        updated_at: now.timestamp_millis(),
        estimated_hits,
        active_minutes,
        recent: minutes,
        sources,
        has_more,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn postgres_activity_is_global_bounded_and_anonymous() {
        let pool = sqlx::postgres::PgPoolOptions::new()
            .max_connections(1)
            .connect(&std::env::var("RSCTF_TEST_DATABASE_URL").unwrap())
            .await
            .unwrap();
        let now = DateTime::from_timestamp(1_800_000_040, 0).unwrap();
        sqlx::raw_sql(
            r#"CREATE TEMP TABLE "AspNetUsers" (id uuid PRIMARY KEY, user_name text);
            CREATE TEMP TABLE "Teams" (id integer, name text, captain_id uuid);
            CREATE TEMP TABLE "TeamMembers" (team_id integer, user_id uuid);
            CREATE TEMP TABLE "HoneypotHits" (
                ip_hint text, attribution text DEFAULT 'legacy', session_owner uuid,
                id serial PRIMARY KEY, user_id uuid, source_hash bytea, bait text, user_agent text,
                game_id int, participation_id int, hit_at_utc timestamptz,
                bucket_start_utc timestamptz, last_hit_at_utc timestamptz, hit_count bigint
            )"#,
        )
        .execute(&pool)
        .await
        .unwrap();
        assert!(at_time(&pool, now, 0).await.unwrap().recent.is_empty());
        sqlx::query(
            r#"INSERT INTO "HoneypotHits"
              (game_id, participation_id, hit_at_utc, bucket_start_utc, last_hit_at_utc, hit_count) VALUES
              (1, NULL, $1, NULL, NULL, 100),
              (NULL, 2, $1, NULL, NULL, 200),
              (NULL, NULL, $1::timestamptz - interval '24 hours', NULL, NULL, 300),
              (NULL, NULL, $1 + interval '1 minute', NULL, NULL, 400),
              (NULL, NULL, $1 - interval '5 seconds', date_trunc('minute', $1), $1, 32),
              (NULL, NULL, $1 - interval '7 seconds', NULL, NULL, 1)"#,
        )
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        let summary = at_time(&pool, now, 0).await.unwrap();
        assert_eq!(summary.sources.len(), 2);
        assert!(summary.sources.iter().all(|s| s.source_label.is_none()));
        assert_eq!(summary.recent[0].last_hit_at, now.timestamp_millis());
        assert_eq!(summary.estimated_hits, 33);
        sqlx::query(
            r#"INSERT INTO "HoneypotHits" (hit_at_utc, hit_count)
               SELECT $1::timestamptz - n * interval '1 minute', 1 FROM generate_series(1, 60) n"#,
        )
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        let summary = at_time(&pool, now, 0).await.unwrap();
        assert_eq!(summary.estimated_hits, 93);
        assert_eq!(summary.active_minutes, 61);
        assert_eq!(summary.recent.len(), 50);
        assert_eq!(summary.recent[0].estimated_hits, 33);
        assert!(summary.has_more);
        assert_eq!(summary.sources.len(), PAGE_SIZE);
        assert_eq!(at_time(&pool, now, 60).await.unwrap().sources.len(), 2);

        let user = uuid::Uuid::new_v4();
        sqlx::query(r#"INSERT INTO "AspNetUsers" VALUES ($1, 'Alice')"#)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            r#"INSERT INTO "HoneypotHits"
                (hit_at_utc, hit_count, user_id, source_hash, user_agent, bait, game_id)
               SELECT $1::timestamptz - n * interval '1 minute', 2,
                      CASE WHEN n = 0 THEN NULL ELSE $2::uuid END, sha256('fixture'::bytea),
                      E'Browser\nTest', '/server-status', CASE WHEN n = 1 THEN 1 END
                 FROM generate_series(0, 22) n"#,
        )
        .bind(now)
        .bind(user)
        .execute(&pool)
        .await
        .unwrap();
        let summary = at_time(&pool, now, 0).await.unwrap();
        let mut shared = summary.sources.iter().filter(|s| s.source_label.is_some());
        let anonymous = shared.next().unwrap();
        let alice = shared.next().unwrap();
        assert_eq!(anonymous.source_label, alice.source_label);
        assert_ne!(anonymous.key, alice.key);
        assert!(anonymous.username.is_none());
        assert_eq!(alice.username.as_deref(), Some("Alice"));
        assert_eq!(alice.estimated_hits, 42);
        assert_eq!(summary.identified_accounts, 1);
        assert_eq!(summary.unique_sources, 1);
        assert_eq!(summary.unattributed_hits, 95);
        let page = history(&pool, now, &alice.key, 0).await.unwrap();
        assert!(page.has_more);
        assert_eq!(page.history.len(), PAGE_SIZE);
        assert_eq!(page.history[0].category, "diagnostics");
        assert_eq!(page.history[0].user_agent.as_deref(), Some("BrowserTest"));
        assert_eq!(page.history[0].last_seen, now.timestamp_millis() - 120_000);
        let json = serde_json::to_string(&page).unwrap();
        assert!(!json.contains(&user.to_string()) && !json.contains("/server-status"));
        let last = history(&pool, now, &alice.key, 20).await.unwrap();
        assert_eq!(last.history.len(), 1);
        assert!(!last.has_more);
        let anon = history(&pool, now, &anonymous.key, 0).await.unwrap();
        assert_eq!(anon.history.len(), 1);
        assert!(anon.history[0].username.is_none());
        sqlx::query(r#"INSERT INTO "Teams" VALUES (1, 'Test Team', $1)"#)
            .bind(user)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query(
            r#"INSERT INTO "HoneypotHits" (session_owner, attribution, ip_hint, source_hash, hit_at_utc, hit_count)
               VALUES ($1, 'sessionOnly', '192.0.2.25', sha256('fixture'::bytea), $2, 1)"#,
        )
        .bind(user)
        .bind(now)
        .execute(&pool)
        .await
        .unwrap();
        let updated = at_time(&pool, now, 0).await.unwrap();
        let direct = updated
            .sources
            .iter()
            .find(|row| row.attribution == "sessionOnly")
            .unwrap();
        assert_eq!(direct.ip_hint.as_deref(), Some("192.0.2.x"));
        assert_eq!(direct.session_owner.as_deref(), Some("Alice"));
        assert!(direct.teams.is_empty() && direct.username.is_none());
        assert_ne!(direct.key, alice.key);
        assert!(updated.sources.iter().any(|row| row.teams == ["Test Team"]));
    }
}
