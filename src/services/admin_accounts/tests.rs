use super::*;
use Role::{Admin, Banned, Monitor, SuperAdmin, User};

fn account(role: Role) -> CurrentUser {
    CurrentUser {
        id: Uuid::new_v4(),
        role,
        name: format!("{role:?}"),
        security_stamp: Uuid::new_v4().to_string(),
    }
}

#[test]
fn only_super_admin_can_grant_or_revoke_administrator_access() {
    let roles = [Banned, User, Monitor, Admin, SuperAdmin];
    for actor in roles {
        for target in roles {
            for next in roles {
                let permitted = allow_change(actor, false, target, next).is_ok();
                if target == SuperAdmin || !actor.is_admin() {
                    assert!(!permitted);
                } else if target.is_admin() || next.is_admin() {
                    assert_eq!(permitted, actor == SuperAdmin);
                } else {
                    assert!(permitted);
                }
            }
        }
    }
    assert!(allow_change(Admin, true, Admin, Admin).is_ok());
    assert!(allow_change(Admin, true, Admin, SuperAdmin).is_err());
    assert!(allow_change(Admin, true, Admin, User).is_err());
    assert!(allow_change(SuperAdmin, true, SuperAdmin, Banned).is_err());
    let operator = account(SuperAdmin);
    assert!(operator.require_role(Admin).is_ok());
    assert!(operator.is_monitor());
    assert!(account(Admin).require_role(SuperAdmin).is_err());
    assert_eq!(
        serde_json::to_string(&SuperAdmin).unwrap(),
        r#""SuperAdmin""#
    );
}

fn change(role: Role) -> AdminUserInfoModel {
    AdminUserInfoModel {
        role: Some(role),
        ..Default::default()
    }
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn bootstrap_requires_a_confirmed_admin_and_runs_only_once() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("RSCTF_TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    let mut db = pool.acquire().await.unwrap();
    sqlx::raw_sql(r#"
        CREATE TEMP TABLE "AspNetUsers"(id uuid PRIMARY KEY,role smallint,email_confirmed boolean,security_stamp text);
        CREATE TEMP TABLE "Logs"(time_utc timestamptz,level text,logger text,user_name text,status text,message text);
    "#).execute(&mut *db).await.unwrap();
    let id = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "AspNetUsers" VALUES ($1,3,false,'before')"#)
        .bind(id)
        .execute(&mut *db)
        .await
        .unwrap();
    let source = include_str!("../../../scripts/bootstrap-super-admin.sql");
    assert!(source.contains(&super::super::mail_outbox::REGISTRATION_LOCK_ID.to_string()));
    let script = source
        .split_once("BEGIN;")
        .unwrap()
        .1
        .replace(":'admin_id'", &format!("'{id}'"));
    let script = format!("BEGIN;{script}");
    assert!(sqlx::raw_sql(&script).execute(&mut *db).await.is_err());
    sqlx::query("ROLLBACK").execute(&mut *db).await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET email_confirmed=true"#)
        .execute(&mut *db)
        .await
        .unwrap();
    sqlx::raw_sql(&script).execute(&mut *db).await.unwrap();
    assert!(sqlx::raw_sql(&script).execute(&mut *db).await.is_err());
    sqlx::query("ROLLBACK").execute(&mut *db).await.unwrap();
    let result: (i16, bool, i64) = sqlx::query_as(
        r#"SELECT role,security_stamp<>'before',
        (SELECT count(*) FROM "Logs" WHERE logger='AdminAccounts') FROM "AspNetUsers""#,
    )
    .fetch_one(&mut *db)
    .await
    .unwrap();
    assert_eq!(result, (SuperAdmin as i16, true, 1));
}

#[tokio::test]
#[ignore = "requires RSCTF_TEST_DATABASE_URL"]
async fn role_changes_revocation_recovery_and_audit_are_atomic() {
    let pool = sqlx::postgres::PgPoolOptions::new()
        .max_connections(1)
        .connect(&std::env::var("RSCTF_TEST_DATABASE_URL").unwrap())
        .await
        .unwrap();
    sqlx::raw_sql(r#"
        CREATE TEMP TABLE "AspNetUsers"(id uuid PRIMARY KEY,role smallint,security_stamp text,
            normalized_email text,email_confirmed boolean DEFAULT true,user_name text,normalized_user_name text,
            email text,bio text,phone_number text,real_name text,std_number text);
        CREATE TEMP TABLE "Logs"(time_utc timestamptz,level text,logger text,user_name text,status text,message text);
    "#).execute(&pool).await.unwrap();
    let operator = account(SuperAdmin);
    let admin = account(Admin);
    let player = account(User);
    let peer = account(Admin);
    for user in [&operator, &admin, &player, &peer] {
        sqlx::query(r#"INSERT INTO "AspNetUsers"(id,role,security_stamp) VALUES ($1,$2,$3)"#)
            .bind(user.id)
            .bind(user.role as i16)
            .bind(&user.security_stamp)
            .execute(&pool)
            .await
            .unwrap();
    }
    let edit = AdminUserInfoModel {
        email: Some("new@example.test".into()),
        ..Default::default()
    };
    assert!(apply_update(&pool, &admin, peer.id, &edit, false)
        .await
        .is_err());
    assert!(
        apply_update(&pool, &admin, player.id, &change(Admin), false)
            .await
            .is_err()
    );
    assert!(
        apply_update(&pool, &operator, operator.id, &change(Admin), false)
            .await
            .is_err()
    );
    assert!(apply_update(
        &pool,
        &operator,
        operator.id,
        &AdminUserInfoModel {
            email_confirmed: Some(false),
            ..Default::default()
        },
        false
    )
    .await
    .is_err());
    let mut capped = account(Admin);
    capped.id = operator.id;
    capped.security_stamp = operator.security_stamp.clone();
    assert!(
        apply_update(&pool, &capped, player.id, &change(Admin), false)
            .await
            .is_err()
    );
    apply_update(&pool, &operator, admin.id, &edit, false)
        .await
        .unwrap()
        .unwrap();
    assert!(
        apply_update(&pool, &admin, player.id, &change(Monitor), false)
            .await
            .is_err()
    );
    assert!(setup_address(&pool, &peer, admin.id).await.is_err());
    assert_eq!(
        setup_address(&pool, &operator, admin.id).await.unwrap(),
        "NEW@EXAMPLE.TEST"
    );
    let mut tx = pool.begin().await.unwrap();
    assert!(record_setup(&mut tx, &peer, admin.id, Uuid::new_v4())
        .await
        .is_err());
    assert!(
        record_setup(&mut tx, &operator, operator.id, Uuid::new_v4())
            .await
            .is_err()
    );
    record_setup(&mut tx, &operator, admin.id, Uuid::new_v4())
        .await
        .unwrap();
    tx.commit().await.unwrap();
    apply_update(&pool, &operator, peer.id, &change(SuperAdmin), false)
        .await
        .unwrap()
        .unwrap();
    assert!(apply_update(&pool, &operator, peer.id, &edit, false)
        .await
        .is_err());
    assert!(
        apply_update(&pool, &operator, peer.id, &change(User), false)
            .await
            .is_err()
    );
    apply_update(&pool, &operator, operator.id, &change(Admin), false)
        .await
        .unwrap()
        .unwrap();
    assert!(apply_update(&pool, &operator, admin.id, &edit, false)
        .await
        .is_err());
    let events: Vec<String> = sqlx::query_scalar(r#"SELECT message FROM "Logs""#)
        .fetch_all(&pool)
        .await
        .unwrap();
    assert_eq!(events.len(), 4);
    assert!(events
        .iter()
        .any(|s| s.contains("password setup email queued")));
    assert!(events.iter().all(|s| s.contains(&operator.id.to_string())
        && !s.contains('@')
        && !s.contains(&operator.security_stamp)));
    let mut successor = peer;
    successor.role = SuperAdmin;
    successor.security_stamp =
        sqlx::query_scalar(r#"SELECT security_stamp FROM "AspNetUsers" WHERE id=$1"#)
            .bind(successor.id)
            .fetch_one(&pool)
            .await
            .unwrap();
    sqlx::query(r#"ALTER TABLE "Logs" ADD CHECK(false) NOT VALID"#)
        .execute(&pool)
        .await
        .unwrap();
    assert!(
        apply_update(&pool, &successor, player.id, &change(Admin), false)
            .await
            .is_err()
    );
    let unchanged: i16 = sqlx::query_scalar(r#"SELECT role FROM "AspNetUsers" WHERE id=$1"#)
        .bind(player.id)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(unchanged, User as i16);
}
