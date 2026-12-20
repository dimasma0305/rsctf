//! Discovery collisions must never change a download's authorization class.
use super::super::authorization::cached_asset_gate;
use super::{finalize_public_grant_for_test, AssetAuthorizationHarness, AssetGate, AssetTarget};
use crate::services::asset_invalidation::{AssetGateSlot, ASSET_GATE_SLOTS};
use crate::services::cache::{Cache, CacheBackendHealth, RedisCache, RedisTestProxy, TieredCache};
use crate::services::observability::{ASSET_GATE_QUERIES, ASSET_GATE_UNAVAILABLE};
use std::collections::HashMap;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

fn collision() -> (String, String, AssetGateSlot) {
    let prefix = Uuid::new_v4().simple().to_string();
    let mut seen = HashMap::new();
    for n in 0..=ASSET_GATE_SLOTS {
        let hash = format!("{prefix}{n:032x}");
        let slot = AssetGateSlot::for_hash(&hash).unwrap();
        if let Some(first) = seen.insert(slot.data_key(), hash.clone()) {
            return (first, hash, slot);
        }
    }
    unreachable!("more hashes than slots")
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and loopback Redis via RSCTF_TEST_DATABASE_URL and RSCTF_TEST_REDIS_URL"]
async fn discovery_generation_changes_while_a_replica_waits_for_sql() {
    let url = std::env::var("RSCTF_TEST_REDIS_URL").unwrap();
    let proxy = RedisTestProxy::new(&url).await;
    let publisher = RedisCache::connect(&url).await.unwrap();
    let reader: Arc<dyn Cache> = Arc::new(TieredCache::new(
        Arc::new(RedisCache::connect(&proxy.url).await.unwrap()),
        Duration::from_secs(30),
    ));
    let harness = AssetAuthorizationHarness::new().await;
    let hash = format!("{}{:032x}", Uuid::new_v4().simple(), 1);
    let slot = AssetGateSlot::for_hash(&hash).unwrap();
    slot.invalidate(&publisher).await;
    let initial = slot.generation(&publisher).await;
    assert_ne!(initial, "0");
    // Seed the replica's ordinary L1 to model an already warm server.
    let local = reader.get(&slot.generation_key()).await.unwrap();
    assert_eq!(local.as_ref(), initial.as_bytes());

    // This lock is local to the disposable fixture schema. Wait for an actual
    // reader before changing generation, independent of the one-second window.
    let mut owner = harness.pool.begin().await.unwrap();
    sqlx::query(r#"LOCK TABLE "Files" IN ACCESS EXCLUSIVE MODE"#)
        .execute(&mut *owner)
        .await
        .unwrap();
    let publish = async {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let waiting: bool = sqlx::query_scalar(
                    r#"SELECT EXISTS (
                       SELECT 1 FROM pg_locks
                        WHERE relation = '"Files"'::regclass
                          AND mode = 'AccessShareLock' AND NOT granted)"#,
                )
                .fetch_one(&mut *owner)
                .await
                .unwrap();
                if waiting {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        slot.invalidate(&publisher).await;
        owner.commit().await.unwrap();
    };
    let before_queries = ASSET_GATE_QUERIES.load(Relaxed);
    let before_retries = ASSET_GATE_UNAVAILABLE.load(Relaxed);
    let (outcome, ()) = tokio::join!(cached_asset_gate(&harness.pool, &reader, &hash), publish);
    assert_eq!(
        outcome.unwrap_err().status(),
        axum::http::StatusCode::SERVICE_UNAVAILABLE
    );
    assert!(ASSET_GATE_QUERIES.load(Relaxed) > before_queries);
    assert!(ASSET_GATE_UNAVAILABLE.load(Relaxed) > before_retries);
    assert!(publisher.get(&slot.data_key()).await.is_none());
    let current = slot.generation(&publisher).await;
    assert_ne!(current, initial);
    assert_ne!(current, "0");
    assert_eq!(slot.generation(reader.as_ref()).await, current);
    assert_eq!(
        cached_asset_gate(&harness.pool, &reader, &hash)
            .await
            .unwrap(),
        AssetGate::Private { file_size: None }
    );
    assert!(publisher.get(&slot.data_key()).await.is_some());
    harness.cleanup().await;
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL and loopback Redis via RSCTF_TEST_DATABASE_URL and RSCTF_TEST_REDIS_URL"]
async fn discovery_slot_protects_collisions_revocations_expiry_and_redis_loss() {
    let url = std::env::var("RSCTF_TEST_REDIS_URL").unwrap();
    let proxy = RedisTestProxy::new(&url).await;
    let direct = RedisCache::connect(&url).await.unwrap();
    let cache: Arc<dyn Cache> = Arc::new(TieredCache::new(
        Arc::new(RedisCache::connect(&proxy.url).await.unwrap()),
        Duration::from_secs(1),
    ));
    let harness = AssetAuthorizationHarness::new().await;
    let pool = &harness.pool;
    let (public, protected, slot) = collision();
    let owner = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "AspNetUsers" (id,avatar_hash) VALUES ($1,$2)"#)
        .bind(owner)
        .bind(&public)
        .execute(pool)
        .await
        .unwrap();
    sqlx::query(r#"INSERT INTO "Files" (id,hash,file_size,reference_count) VALUES (1,$1,32,1)"#)
        .bind(&protected)
        .execute(pool)
        .await
        .unwrap();
    sqlx::raw_sql(
        r#"
        INSERT INTO "Attachments" (id,local_file_id) VALUES (10,1);
        INSERT INTO "Games" (id,hidden) VALUES (20,TRUE);
        INSERT INTO "GameChallenges" (id,game_id,is_enabled,review_status,attachment_id)
        VALUES (30,20,TRUE,0,10);
    "#,
    )
    .execute(pool)
    .await
    .unwrap();
    let private = AssetGate::Protected {
        file_size: Some(32),
        targets: vec![AssetTarget {
            game_id: 20,
            source_team: None,
            challenge_id: Some(30),
        }],
    };
    let public_gate = AssetGate::Public { file_size: None };
    let missing = AssetGate::Private { file_size: None };

    // Cold callers must never share the same single-flight just because their slots collide.
    let (first, second) = tokio::join!(
        cached_asset_gate(pool, &cache, &public),
        cached_asset_gate(pool, &cache, &protected)
    );
    assert_eq!(first.unwrap(), public_gate);
    assert_eq!(second.unwrap(), private);
    for _ in 0..2 {
        assert_eq!(
            cached_asset_gate(pool, &cache, &protected).await.unwrap(),
            private
        );
        assert_eq!(
            cached_asset_gate(pool, &cache, &public).await.unwrap(),
            public_gate
        );
    }
    let old = direct.get(&slot.data_key()).await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET avatar_hash=NULL WHERE id=$1"#)
        .bind(owner)
        .execute(pool)
        .await
        .unwrap();
    // The final SQL decision applies even while another replica holds a public L1 hit.
    slot.invalidate(&direct).await;
    let denied = finalize_public_grant_for_test(pool, &public)
        .await
        .unwrap_err();
    assert_eq!(denied.status(), axum::http::StatusCode::FORBIDDEN);
    assert!(direct.get(&slot.data_key()).await.is_none());
    assert_ne!(slot.generation(&direct).await, "0");
    // A late, pre-invalidation write cannot resurrect the previous discovery.
    direct
        .set(&slot.data_key(), &old, Some(Duration::from_secs(2)))
        .await;
    let fresh: Arc<dyn Cache> = Arc::new(RedisCache::connect(&url).await.unwrap());
    assert_eq!(
        cached_asset_gate(pool, &fresh, &public).await.unwrap(),
        missing
    );
    assert!(!direct.compare_and_remove(&slot.data_key(), &old).await);
    tokio::time::sleep(Duration::from_millis(2150)).await;
    assert!(direct.get(&slot.data_key()).await.is_none());
    assert_eq!(
        cached_asset_gate(pool, &cache, &public).await.unwrap(),
        missing
    );

    // Interrupt this fixture's connections only. SQL still resolves the protected
    // owner and no operation can use an unrelated cached public result.
    proxy.online(false).await;
    assert_eq!(
        cache.backend_health().await,
        CacheBackendHealth::Unavailable
    );
    let cold: Arc<dyn Cache> = Arc::new(RedisCache::disconnected(&proxy.url).unwrap());
    assert_eq!(
        cached_asset_gate(pool, &cold, &protected).await.unwrap(),
        private
    );
    assert_eq!(
        cached_asset_gate(pool, &cold, &public).await.unwrap(),
        missing
    );
    proxy.online(true).await;
    tokio::time::timeout(Duration::from_secs(10), async {
        while cache.backend_health().await != CacheBackendHealth::Ready {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        cached_asset_gate(pool, &cache, &protected).await.unwrap(),
        private
    );
    harness.cleanup().await;
}
