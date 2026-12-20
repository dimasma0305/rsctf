//! Shared revocation leases for established proxy sessions.

use std::net::Ipv4Addr;
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use uuid::Uuid;

use super::authorization::lease_cache::LeaseCheck;
use super::authorization::{
    exercise_lease_is_valid, game_proxy_session_is_valid, GameProxyTargetIdentity,
};
use crate::services::authorization_lease::{AuthorizationFeed, Grant, LeaseGenerationCache, Topic};
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::enums::Role;

#[derive(Clone)]
pub(super) struct InstanceLease {
    pub(super) feed: Arc<AuthorizationFeed>,
    pub(super) pool: sqlx::PgPool,
    pub(super) user_id: Uuid,
    pub(super) security_stamp: String,
    pub(super) owner: LeaseOwner,
}

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) enum LeaseOwner {
    Game {
        game_id: i32,
        team_id: i32,
        participation_id: i32,
        challenge_id: i32,
        target_identity: GameProxyTargetIdentity,
        event_vpn_source: Option<Ipv4Addr>,
        bypass_event_vpn: bool,
    },
    Exercise {
        exercise_instance_id: i32,
        exercise_id: i32,
        container_id: Uuid,
    },
    Preview {
        container_id: Uuid,
    },
}

#[derive(Clone, Eq, Hash, PartialEq)]
struct LeaseGenerationKey {
    replica: Uuid,
    user_id: Uuid,
    security_stamp: String,
    owner: LeaseOwner,
}

static LEASE_GENERATIONS: LazyLock<Arc<LeaseGenerationCache<LeaseGenerationKey>>> =
    LazyLock::new(LeaseGenerationCache::new);

pub(super) async fn wait_for_revocation(lease: InstanceLease) {
    let key = LeaseGenerationKey {
        replica: lease.feed.id,
        user_id: lease.user_id,
        security_stamp: lease.security_stamp.clone(),
        owner: lease.owner.clone(),
    };
    let (mut subscription, owner) = LEASE_GENERATIONS.subscribe(key);
    if let Some(owner) = owner {
        drop(tokio::spawn(owner.drive(
            lease.feed.subscribe(&lease.pool),
            move || {
                let lease = lease.clone();
                async move { refresh_grant(&lease).await }
            },
        )));
    }
    subscription.invalidated().await;
}

pub(super) async fn lease_is_valid(lease: &InstanceLease) -> bool {
    validate(lease, LeaseCheck::Admission(lease.feed.id)).await
}

async fn refresh_grant(lease: &InstanceLease) -> Option<Grant> {
    let account = Topic::Account(lease.user_id);
    let grant = match &lease.owner {
        LeaseOwner::Game {
            game_id,
            team_id,
            participation_id,
            challenge_id,
            target_identity,
            ..
        } => {
            // Read deadlines first. A boundary crossed during validation
            // either changes the decision or immediately wakes this grant.
            let _permit = crate::services::authorization_lease::try_query_permit()?;
            Grant::new([
                account,
                Topic::Peer(lease.user_id),
                Topic::Game(*game_id),
                Topic::Team(*team_id),
                Topic::Participation(*participation_id),
                Topic::Challenge(*challenge_id),
                Topic::Container(target_identity.container_id),
            ])
            .game_deadline(&lease.pool, *game_id)
            .await?
        }
        LeaseOwner::Exercise {
            exercise_id,
            container_id,
            ..
        } => Grant::new([
            account,
            Topic::Exercise(*exercise_id),
            Topic::Container(*container_id),
        ]),
        LeaseOwner::Preview { container_id } => {
            Grant::new([account, Topic::Container(*container_id)])
        }
    };
    validate(lease, LeaseCheck::Refresh).await.then_some(grant)
}

async fn validate(lease: &InstanceLease, mode: LeaseCheck) -> bool {
    match &lease.owner {
        LeaseOwner::Game {
            game_id,
            team_id,
            participation_id,
            challenge_id,
            target_identity,
            event_vpn_source,
            bypass_event_vpn,
        } => {
            game_proxy_session_is_valid(
                mode,
                &lease.pool,
                LiveParticipationIdentity {
                    user_id: lease.user_id,
                    expected_security_stamp: &lease.security_stamp,
                    game_id: *game_id,
                    team_id: *team_id,
                    participation_id: *participation_id,
                },
                *challenge_id,
                target_identity,
                *event_vpn_source,
                *bypass_event_vpn,
            )
            .await
        }
        LeaseOwner::Exercise {
            exercise_instance_id,
            exercise_id,
            container_id,
        } => {
            exercise_lease_is_valid(
                mode,
                &lease.pool,
                lease.user_id,
                &lease.security_stamp,
                *exercise_instance_id,
                *exercise_id,
                *container_id,
            )
            .await
        }
        LeaseOwner::Preview { container_id } => {
            preview_lease_is_valid(
                &lease.pool,
                lease.user_id,
                &lease.security_stamp,
                *container_id,
            )
            .await
        }
    }
}

const PREVIEW_LEASE_SQL: &str = r#"SELECT EXISTS (
    SELECT 1
      FROM "AspNetUsers" account
      JOIN "Containers" container ON container.id = $3
     WHERE account.id = $1
       AND account.security_stamp = $2
       AND account.email_confirmed = TRUE
       AND account.role IN ($4, $5, $6)
       AND container.is_proxy = TRUE
       AND container.game_instance_id IS NULL
       AND container.exercise_instance_id IS NULL
       AND NOT EXISTS (
           SELECT 1 FROM "ExerciseInstances" exercise
            WHERE exercise.container_id = container.id
       )
)"#;

async fn preview_lease_is_valid(
    pool: &sqlx::PgPool,
    user_id: Uuid,
    expected_security_stamp: &str,
    container_id: Uuid,
) -> bool {
    let Some(_permit) = crate::services::authorization_lease::try_query_permit() else {
        return false;
    };
    tokio::time::timeout(
        Duration::from_secs(3),
        sqlx::query_scalar::<_, bool>(PREVIEW_LEASE_SQL)
            .bind(user_id)
            .bind(expected_security_stamp)
            .bind(container_id)
            .bind(Role::Admin as i16)
            .bind(Role::Monitor as i16)
            .bind(Role::SuperAdmin as i16)
            .fetch_one(pool),
    )
    .await
    .ok()
    .and_then(Result::ok)
    .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::PREVIEW_LEASE_SQL;

    #[tokio::test]
    #[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
    async fn durable_session_proxy_revokes_reassigned_target_and_reconnects() {
        use super::{wait_for_revocation, GameProxyTargetIdentity, InstanceLease, LeaseOwner};
        use crate::services::authorization_lease::test_support::{
            live_fixture, replica_revocation,
        };
        use uuid::Uuid;

        let fixture = live_fixture().await;
        let db = &fixture.pool;
        let user_id = Uuid::from_u128(0x11);
        let container_id = Uuid::new_v4();
        sqlx::query(
            r#"INSERT INTO "UserParticipations"(user_id,game_id,team_id,participation_id)
               VALUES ($1,900001,900011,900021)"#,
        )
        .bind(user_id)
        .execute(db)
        .await
        .unwrap();
        sqlx::query(r#"INSERT INTO "IdentityObservations"
               (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source)
               VALUES ($1,900001,900011,900021,'Fingerprint',decode(repeat('00',32),'hex'),'fixture','GameJoin')"#)
            .bind(user_id).execute(db).await.unwrap();
        sqlx::query(r#"INSERT INTO "Containers"
               (id, image, container_id, status, started_at, expect_stop_at, is_proxy, ip, port)
               VALUES ($1,'fixture','original',1,now(),now()+interval '1 hour',true,'127.0.0.1',8080)"#)
            .bind(container_id).execute(db).await.unwrap();
        sqlx::query(r#"UPDATE "GameChallenges" SET shared_container_id=$1 WHERE id=900031"#)
            .bind(container_id)
            .execute(db)
            .await
            .unwrap();
        replica_revocation(
            db,
            |st| {
                wait_for_revocation(InstanceLease {
                    feed: st.authorization_changes.clone(),
                    pool: st.pg().clone(),
                    user_id,
                    security_stamp: "live-stamp".into(),
                    owner: LeaseOwner::Game {
                        game_id: 900001,
                        team_id: 900011,
                        participation_id: 900021,
                        challenge_id: 900031,
                        target_identity: GameProxyTargetIdentity {
                            container_id,
                            runtime_id: "original".into(),
                            ip: "127.0.0.1".into(),
                            port: 8080,
                            game_instance_id: None,
                        },
                        event_vpn_source: None,
                        bypass_event_vpn: false,
                    },
                })
            },
            r#"UPDATE "Containers" SET container_id='moved' WHERE container_id='original'"#,
            r#"UPDATE "Containers" SET container_id='original' WHERE container_id='moved'"#,
        )
        .await;
        fixture.cleanup().await;
    }

    #[test]
    fn preview_lease_rechecks_identity_role_and_exact_unowned_container() {
        for gate in [
            "account.security_stamp = $2",
            "account.email_confirmed = TRUE",
            "account.role IN ($4, $5, $6)",
            "container.id = $3",
            "container.is_proxy = TRUE",
            "container.game_instance_id IS NULL",
            "container.exercise_instance_id IS NULL",
            "exercise.container_id = container.id",
        ] {
            assert!(
                PREVIEW_LEASE_SQL.contains(gate),
                "missing preview gate: {gate}"
            );
        }
    }
}
