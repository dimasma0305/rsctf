//! Narrow, audited exception to the scoring lock. Never accept a settings payload.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::controllers::game::{preview_zero_bonus, BonusImpact};
use crate::services::admin_accounts::require_actor;
use std::time::Duration;

const PREVIEW_SECONDS: u32 = 120;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(in crate::controllers::edit) struct Confirmation {
    preview_id: Uuid,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::controllers::edit) struct Preview {
    #[serde(flatten)]
    standings: Standings,
    #[serde(with = "crate::utils::datetime::millis")]
    expires_at: DateTime<Utc>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Standings {
    preview_id: Uuid,
    blood_bonus: i64,
    teams: Vec<BonusImpact>,
}

#[derive(Serialize, Deserialize)]
struct Ticket {
    digest: String,
    expires_at: DateTime<Utc>,
}

fn require_super(role: Role) -> AppResult<()> {
    if role != Role::SuperAdmin {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

fn stale() -> AppError {
    AppError::conflict("Preview expired or standings changed. Preview again.")
}

fn database(error: sqlx::Error) -> AppError {
    AppError::internal(error.to_string())
}

async fn snapshot(
    st: &SharedState,
    actor: &CurrentUser,
    id: i32,
    preview_id: Uuid,
) -> AppResult<(game::Model, Standings, String, String)> {
    require_super(actor.role)?;
    let game = {
        let mut conn = st.pg().acquire().await.map_err(database)?;
        require_actor(&mut conn, actor).await?;
        update_support::load_game_locked(&mut conn, id, false).await?
    };
    let now = Utc::now();
    if game.start_time_utc > now
        || game.end_time_utc <= now
        || game.freeze_time_utc.is_some_and(|time| time <= now)
    {
        return Err(AppError::conflict("The event must be live and unfrozen."));
    }
    if game.blood_bonus_value == 0 {
        return Err(AppError::conflict("All three bonuses are already zero."));
    }
    let preview = Standings {
        preview_id,
        blood_bonus: game.blood_bonus_value,
        teams: preview_zero_bonus(st, &game).await?,
    };
    let key = format!("live-bonus:v2:{id}:{}", actor.id);
    let payload = serde_json::to_vec(&(
        &key,
        game.configuration_revision,
        game.challenge_configuration_revision,
        &preview,
    ))
    .map_err(|error| AppError::internal(error.to_string()))?;
    Ok((
        game,
        preview,
        key,
        crate::utils::codec::sha256_hex(&payload),
    ))
}

pub(in crate::controllers::edit) async fn preview_bonus(
    State(st): State<SharedState>,
    actor: CurrentUser,
    Path(id): Path<i32>,
) -> AppResult<RequestResponse<Preview>> {
    let (_, standings, key, digest) = snapshot(&st, &actor, id, Uuid::new_v4()).await?;
    let expires_at = Utc::now() + chrono::Duration::seconds(i64::from(PREVIEW_SECONDS));
    let ticket = serde_json::to_vec(&Ticket { digest, expires_at })
        .map_err(|error| AppError::internal(error.to_string()))?;
    st.cache
        .set(
            &key,
            &ticket,
            Some(Duration::from_secs(u64::from(PREVIEW_SECONDS))),
        )
        .await;
    Ok(RequestResponse::ok(Preview {
        standings,
        expires_at,
    }))
}

async fn write_change(
    db: &mut sqlx::PgConnection,
    actor: &CurrentUser,
    game: &game::Model,
    ticket: &Ticket,
) -> AppResult<()> {
    require_super(actor.role)?;
    require_actor(db, actor).await?;
    // Cache TTL alone cannot fence a confirmation that waited on the event or row lock.
    sqlx::query(r#"SELECT id FROM "Games" WHERE id=$1 FOR UPDATE"#)
        .bind(game.id)
        .fetch_optional(&mut *db)
        .await
        .map_err(database)?
        .ok_or_else(stale)?;
    let revision: i64 = sqlx::query_scalar(
        r#"UPDATE "Games" SET blood_bonus_value=0,
        configuration_revision=configuration_revision+1,
        challenge_configuration_revision=challenge_configuration_revision+1
        WHERE id=$1 AND configuration_revision=$2 AND challenge_configuration_revision=$3
        AND blood_bonus_value=$4 AND blood_bonus_value<>0 AND NOT deletion_pending
        AND clock_timestamp() < $5
        AND start_time_utc<=clock_timestamp() AND end_time_utc>clock_timestamp()
        AND (freeze_time_utc IS NULL OR freeze_time_utc>clock_timestamp())
        RETURNING configuration_revision"#,
    )
    .bind(game.id)
    .bind(game.configuration_revision)
    .bind(game.challenge_configuration_revision)
    .bind(game.blood_bonus_value)
    .bind(ticket.expires_at)
    .fetch_optional(&mut *db)
    .await
    .map_err(database)?
    .ok_or_else(stale)?;
    sqlx::query(
        r#"INSERT INTO "Logs" (time_utc,level,logger,user_name,status,message)
        VALUES (clock_timestamp(),'Information','BloodBonus',$1,'Success',$2)"#,
    )
    .bind(&actor.name)
    .bind(format!(
        "actor={} game={} blood_bonus={} -> 0 preview_digest={}",
        actor.id, game.id, game.blood_bonus_value, ticket.digest
    ))
    .execute(&mut *db)
    .await
    .map_err(database)?;
    update_support::enqueue_effects(db, game.id, revision, true, false).await
}

pub(in crate::controllers::edit) async fn remove_bonus(
    State(st): State<SharedState>,
    actor: CurrentUser,
    Path(id): Path<i32>,
    Json(input): Json<Confirmation>,
) -> AppResult<RequestResponse<JsonValue>> {
    let (game, _, key, digest) = snapshot(&st, &actor, id, input.preview_id).await?;
    let ticket = st
        .cache
        .get(&key)
        .await
        .as_deref()
        .and_then(|bytes| serde_json::from_slice::<Ticket>(bytes).ok())
        .filter(|ticket| ticket.digest == digest && ticket.expires_at > Utc::now())
        .ok_or_else(stale)?;
    let mut control = crate::services::ad_engine::acquire_ad_game_lock(&st.db, id).await?;
    write_change(control.transaction_mut(), &actor, &game, &ticket).await?;
    control
        .release()
        .await
        .map_err(|error| AppError::internal(error.to_string()))?;
    tokio::spawn(async move {
        if let Err(error) = update_support::process_configuration_effects(&st).await {
            tracing::warn!(%error,game_id=id,"bonus effects deferred to maintenance");
        }
    });
    Ok(RequestResponse::ok(json!({"bloodBonus":0})))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn live_bonus_is_audited_and_revision_fenced() -> Result<(), Box<dyn std::error::Error>> {
        use sqlx::Connection;
        let database_url = std::env::var("RSCTF_TEST_DATABASE_URL")?;
        let mut db = sqlx::PgConnection::connect(&database_url).await?;
        let mut tx = db.begin().await?;
        sqlx::raw_sql(r#"
          CREATE TEMP TABLE "Games"(id int primary key, configuration_revision bigint, challenge_configuration_revision bigint,
            blood_bonus_value bigint, deletion_pending boolean, start_time_utc timestamptz, end_time_utc timestamptz,freeze_time_utc timestamptz);
          INSERT INTO "Games" VALUES(1,0,0,52459530,false,now()-interval '1 hour',now()+interval '1 hour',NULL);
          CREATE TEMP TABLE "AspNetUsers"(id uuid,role smallint,security_stamp text);
          CREATE TEMP TABLE "Logs"(time_utc timestamptz,level text,logger text,user_name text,status text,message text);
          CREATE TEMP TABLE "GameConfigurationEffects"(game_id int primary key, configuration_revision bigint,
            invalidate_game boolean,invalidate_scoreboards boolean,invalidate_policy boolean,claim_id uuid,
            claim_expires_at_utc timestamptz,updated_at_utc timestamptz);
        "#).execute(&mut *tx).await?;
        let mut event = update_support::tests::event_fixture();
        event.blood_bonus_value = 52459530;
        let mut actor = CurrentUser {
            id: Uuid::new_v4(),
            role: Role::SuperAdmin,
            name: "operator".into(),
            security_stamp: "old".into(),
        };
        sqlx::query(r#"INSERT INTO "AspNetUsers" VALUES ($1,$2,'new')"#)
            .bind(actor.id)
            .bind(actor.role as i16)
            .execute(&mut *tx)
            .await?;
        let mut ticket = Ticket {
            digest: "sample".into(),
            expires_at: Utc::now() + chrono::Duration::minutes(2),
        };
        assert!(matches!(
            write_change(&mut tx, &actor, &event, &ticket).await,
            Err(AppError::Forbidden)
        ));
        actor.security_stamp = "new".into();
        event.configuration_revision = 1;
        assert!(write_change(&mut tx, &actor, &event, &ticket)
            .await
            .is_err());
        event.configuration_revision = 0;
        event.challenge_configuration_revision = 1;
        assert!(write_change(&mut tx, &actor, &event, &ticket)
            .await
            .is_err());
        event.challenge_configuration_revision = 0;
        ticket.expires_at = Utc::now() - chrono::Duration::minutes(1);
        assert!(write_change(&mut tx, &actor, &event, &ticket)
            .await
            .is_err());
        ticket.expires_at = Utc::now() + chrono::Duration::minutes(2);
        sqlx::query(r#"UPDATE "Games" SET freeze_time_utc=now()"#)
            .execute(&mut *tx)
            .await?;
        assert!(write_change(&mut tx, &actor, &event, &ticket)
            .await
            .is_err());
        sqlx::query(r#"UPDATE "Games" SET freeze_time_utc=NULL"#)
            .execute(&mut *tx)
            .await?;

        // A failed audit must roll back the score change too.
        let mut rejected = tx.begin().await?;
        sqlx::query(r#"ALTER TABLE "Logs" ADD CONSTRAINT no_writes CHECK (false)"#)
            .execute(&mut *rejected)
            .await?;
        assert!(write_change(&mut rejected, &actor, &event, &ticket)
            .await
            .is_err());
        rejected.rollback().await?;
        let original: i64 =
            sqlx::query_scalar(r#"SELECT blood_bonus_value FROM "Games" WHERE id=1"#)
                .fetch_one(&mut *tx)
                .await?;
        assert_eq!(original, event.blood_bonus_value);

        write_change(&mut tx, &actor, &event, &ticket).await?;
        assert!(write_change(&mut tx, &actor, &event, &ticket)
            .await
            .is_err());
        let result: (i64, i64, i64, bool, bool) = sqlx::query_as(
            r#"SELECT blood_bonus_value,g.configuration_revision,
            (SELECT count(*) FROM "Logs" WHERE logger='BloodBonus'),invalidate_scoreboards,invalidate_policy
            FROM "Games" g JOIN "GameConfigurationEffects" e ON e.game_id=g.id"#,
        )
        .fetch_one(&mut *tx)
        .await?;
        assert_eq!(result, (0, 1, 1, true, false));
        let audit: (String, String) = sqlx::query_as(
            r#"SELECT user_name,message FROM "Logs" WHERE logger='BloodBonus' AND status='Success'"#,
        ).fetch_one(&mut *tx).await?;
        assert_eq!(audit.0, actor.name);
        assert_eq!(
            audit.1,
            format!(
                "actor={} game=1 blood_bonus=52459530 -> 0 preview_digest=sample",
                actor.id
            )
        );
        tx.rollback().await?;
        Ok(())
    }
    #[test]
    fn live_bonus_only_accepts_super_admin_and_preview_id() {
        for role in [Role::Admin, Role::Monitor, Role::User, Role::Banned] {
            assert!(require_super(role).is_err());
        }
        assert!(require_super(Role::SuperAdmin).is_ok());
        assert!(serde_json::from_value::<Confirmation>(
            json!({"previewId":Uuid::new_v4(),"bloodBonus":1})
        )
        .is_err());
    }
}
