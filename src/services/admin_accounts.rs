//! Serialize administrator edits with registration and operator bootstrap.
#![cfg_attr(not(test), deny(clippy::unwrap_used, clippy::expect_used))]

use crate::middlewares::privilege_authentication::CurrentUser;
use crate::utils::{
    enums::Role,
    error::{AppError, AppResult},
};
use sea_orm::ActiveEnum;
use serde::Deserialize;
use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

#[cfg(test)]
mod tests;

/// Admin user-mutation body (RSCTF `AdminUserInfoModel`).
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AdminUserInfoModel {
    #[serde(default)]
    pub user_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub bio: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub real_name: Option<String>,
    #[serde(default)]
    pub std_number: Option<String>,
    #[serde(default)]
    pub email_confirmed: Option<bool>,
    #[serde(default)]
    pub role: Option<Role>,
}

pub(crate) fn role_change_requires_stamp_rotation(current: Role, requested: Option<Role>) -> bool {
    requested.is_some_and(|role| role != current)
}

pub(crate) fn unban_requires_prior_shared_revocation(
    current: Role,
    requested: Option<Role>,
) -> bool {
    current == Role::Banned && requested.is_some_and(|role| role != Role::Banned)
}

pub(crate) fn email_change_requires_stamp_rotation(
    current_normalized_email: Option<&str>,
    requested_email: Option<&str>,
) -> bool {
    requested_email
        .map(str::trim)
        .filter(|email| !email.is_empty())
        .map(|email| email.to_uppercase())
        .is_some_and(|email| current_normalized_email != Some(email.as_str()))
}

pub(crate) struct Effects {
    pub user_name_changed: bool,
    pub credential_email_to_invalidate: Option<String>,
}

fn database(error: sqlx::Error) -> AppError {
    if error
        .as_database_error()
        .is_some_and(|e| e.is_unique_violation())
    {
        return AppError::conflict("Username or email already registered");
    }
    AppError::internal(error.to_string())
}

fn decode(role: i16) -> AppResult<Role> {
    Role::try_from_value(&role).map_err(|_| AppError::Forbidden)
}

// Recheck the current credential inside the write transaction. Managed tokens
// carry at most Admin authority, even for a Super Admin owner.
pub(crate) async fn require_actor(db: &mut PgConnection, actor: &CurrentUser) -> AppResult<()> {
    let live: Option<i16> = sqlx::query_scalar(
        r#"SELECT role FROM "AspNetUsers" WHERE id=$1 AND security_stamp=$2 FOR SHARE"#,
    )
    .bind(actor.id)
    .bind(&actor.security_stamp)
    .fetch_optional(db)
    .await
    .map_err(database)?;
    if !actor.role.is_admin() || live != Some(actor.role as i16) {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

async fn audit(
    db: &mut PgConnection,
    actor: &CurrentUser,
    id: Uuid,
    action: String,
) -> AppResult<()> {
    sqlx::query(
        r#"INSERT INTO "Logs" (time_utc,level,logger,user_name,status,message)
        VALUES (clock_timestamp(),'Information','AdminAccounts',$1,'Success',$2)"#,
    )
    .bind(&actor.name)
    .bind(format!("actor={} target={id} {action}", actor.id))
    .execute(db)
    .await
    .map_err(database)?;
    Ok(())
}

pub(crate) async fn setup_address(
    pool: &PgPool,
    actor: &CurrentUser,
    id: Uuid,
) -> AppResult<String> {
    let (email, role): (String, i16) = sqlx::query_as(
        r#"SELECT normalized_email, role FROM "AspNetUsers"
            WHERE id=$1 AND normalized_email IS NOT NULL AND role<>$2"#,
    )
    .bind(id)
    .bind(Role::Banned as i16)
    .fetch_optional(pool)
    .await
    .map_err(database)?
    .ok_or_else(|| AppError::not_found("User with a deliverable email was not found"))?;
    allow_setup(actor, id, role)?;
    Ok(email)
}

fn allow_setup(actor: &CurrentUser, id: Uuid, role: i16) -> AppResult<()> {
    match decode(role)? {
        Role::Admin if actor.role == Role::SuperAdmin && actor.id != id => Ok(()),
        Role::User | Role::Monitor if actor.role.is_admin() => Ok(()),
        _ => Err(AppError::Forbidden),
    }
}

// Called while the recipient row is locked, before committing the mail intent.
pub(crate) async fn record_setup(
    db: &mut PgConnection,
    actor: &CurrentUser,
    id: Uuid,
    operation: Uuid,
) -> AppResult<()> {
    require_actor(db, actor).await?;
    let role = sqlx::query_scalar(r#"SELECT role FROM "AspNetUsers" WHERE id=$1 FOR SHARE"#)
        .bind(id)
        .fetch_one(&mut *db)
        .await
        .map_err(database)?;
    allow_setup(actor, id, role)?;
    audit(
        db,
        actor,
        id,
        format!("password setup email queued operation={operation}"),
    )
    .await
}

fn allow_change(actor: Role, own: bool, current: Role, next: Role) -> AppResult<()> {
    let allowed = if own {
        actor == current
            && actor.is_admin()
            && (next == current || (current == Role::SuperAdmin && next == Role::Admin))
    } else {
        actor.is_admin()
            && current != Role::SuperAdmin
            && (actor == Role::SuperAdmin || (!current.is_admin() && !next.is_admin()))
    };
    if allowed {
        Ok(())
    } else {
        Err(AppError::Forbidden)
    }
}

#[derive(sqlx::FromRow)]
struct Account {
    role: i16,
    user_name: Option<String>,
    normalized_email: Option<String>,
    email_confirmed: bool,
}

/// None requests prior team revocation while the durable account is still banned.
pub(crate) async fn apply_update(
    pool: &PgPool,
    actor: &CurrentUser,
    id: Uuid,
    model: &AdminUserInfoModel,
    revoked: bool,
) -> AppResult<Option<Effects>> {
    let mut tx = crate::utils::database::begin_sqlx_transaction(pool)
        .await
        .map_err(database)?;
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
        .bind(super::mail_outbox::REGISTRATION_LOCK_ID)
        .execute(&mut *tx)
        .await
        .map_err(database)?;
    require_actor(&mut tx, actor).await?;
    let target: Account = sqlx::query_as(
        r#"SELECT role,user_name,normalized_email,email_confirmed
        FROM "AspNetUsers" WHERE id=$1 FOR UPDATE"#,
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await
    .map_err(database)?
    .ok_or_else(|| AppError::not_found("User not found"))?;
    let current = decode(target.role)?;
    let next = model.role.unwrap_or(current);
    allow_change(actor.role, actor.id == id, current, next)?;
    let confirmed = model.email_confirmed.unwrap_or(target.email_confirmed);
    if next.is_admin()
        && ((!target.email_confirmed && current != next)
            || (!confirmed && (target.email_confirmed || next == Role::SuperAdmin)))
    {
        return Err(AppError::bad_request(
            "Administrator access requires a confirmed account",
        ));
    }
    if current == Role::SuperAdmin && next != current {
        let other: bool = sqlx::query_scalar(
            r#"SELECT EXISTS(SELECT 1 FROM "AspNetUsers"
            WHERE id<>$1 AND role=$2 AND email_confirmed)"#,
        )
        .bind(id)
        .bind(Role::SuperAdmin as i16)
        .fetch_one(&mut *tx)
        .await
        .map_err(database)?;
        if !other {
            return Err(AppError::conflict(
                "Another confirmed Super Admin is required before stepping down",
            ));
        }
    }
    if !revoked && unban_requires_prior_shared_revocation(current, model.role) {
        tx.rollback().await.map_err(database)?;
        return Ok(None);
    }
    let name = model
        .user_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let email = model
        .email
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let normalized_name = name.map(str::to_uppercase);
    let normalized_email = email.as_deref().map(str::to_uppercase);
    let (name_used, email_used): (bool, bool) = sqlx::query_as(
        r#"SELECT
        EXISTS(SELECT 1 FROM "AspNetUsers" WHERE id<>$1 AND normalized_user_name=$2),
        EXISTS(SELECT 1 FROM "AspNetUsers" WHERE id<>$1 AND normalized_email=$3)"#,
    )
    .bind(id)
    .bind(&normalized_name)
    .bind(&normalized_email)
    .fetch_one(&mut *tx)
    .await
    .map_err(database)?;
    if name_used {
        return Err(AppError::conflict("Username already taken"));
    }
    if email_used {
        return Err(AppError::conflict("Email already registered"));
    }
    let email_changed =
        email_change_requires_stamp_rotation(target.normalized_email.as_deref(), email.as_deref());
    let rotate = role_change_requires_stamp_rotation(current, model.role)
        || email_changed
        || (target.email_confirmed && !confirmed);
    sqlx::query(
        r#"UPDATE "AspNetUsers" SET
        user_name=COALESCE($2,user_name),normalized_user_name=COALESCE($3,normalized_user_name),
        email=COALESCE($4,email),normalized_email=COALESCE($5,normalized_email),
        bio=COALESCE($6,bio),phone_number=COALESCE($7,phone_number),
        real_name=COALESCE($8,real_name),std_number=COALESCE($9,std_number),
        email_confirmed=$10,role=$11,security_stamp=COALESCE($12,security_stamp)
        WHERE id=$1"#,
    )
    .bind(id)
    .bind(name)
    .bind(normalized_name)
    .bind(email)
    .bind(normalized_email)
    .bind(&model.bio)
    .bind(&model.phone)
    .bind(&model.real_name)
    .bind(&model.std_number)
    .bind(confirmed)
    .bind(next as i16)
    .bind(rotate.then(|| Uuid::new_v4().to_string()))
    .execute(&mut *tx)
    .await
    .map_err(database)?;
    if current.is_admin() || next.is_admin() || current != next {
        audit(&mut tx,actor,id,format!("role={current:?}->{next:?} email_changed={email_changed} sessions_revoked={rotate}")).await?;
    }
    tx.commit().await.map_err(database)?;
    Ok(Some(Effects {
        user_name_changed: name.is_some() && name != target.user_name.as_deref(),
        credential_email_to_invalidate: target.normalized_email.filter(|_| email_changed),
    }))
}
