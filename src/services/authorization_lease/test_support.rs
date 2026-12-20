//! Exercise real transport lease owners, with two independent one-connection
//! pools on the same migrated schema. No in-memory disconnect is published.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::future::Future;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use sqlx::postgres::PgPoolOptions;
use sqlx::PgPool;
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};

use crate::app_state::SharedState;
use crate::services::ad::reset_fixture::runtime_state;
use crate::services::container::NoopContainerManager;

pub(crate) async fn live_fixture() -> crate::services::ad::scoring::test_fixture::AdScoringFixture {
    let fixture = crate::services::ad::scoring::test_fixture::ad_scoring_fixture().await;
    sqlx::query(r#"UPDATE "Games" SET end_time_utc = now() + interval '1 hour'"#)
        .execute(&fixture.pool)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1, security_stamp='live-stamp'"#)
        .bind(crate::utils::enums::Role::User as i16)
        .execute(&fixture.pool)
        .await
        .unwrap();
    fixture
}

async fn replica(db: &PgPool) -> SharedState {
    let pool = PgPoolOptions::new()
        .max_connections(1)
        .connect_with((*db.connect_options()).clone())
        .await
        .unwrap();
    runtime_state(&pool, Arc::new(NoopContainerManager))
}

async fn active(state: &SharedState, task: &JoinHandle<()>) {
    let samples = &state.authorization_changes.samples;
    let target = samples.load(Ordering::Relaxed) + 2;
    timeout(Duration::from_secs(6), async {
        while samples.load(Ordering::Relaxed) < target {
            assert!(!task.is_finished(), "a valid lease terminated early");
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("replica did not reconcile");
    assert!(!task.is_finished());
}

async fn closed(task: JoinHandle<()>) {
    timeout(Duration::from_secs(6), task)
        .await
        .expect("retained a revoked lease")
        .unwrap();
}

pub(crate) async fn replica_revocation<F, Fut>(
    db: &PgPool,
    watch: F,
    revoke: &'static str,
    restore: &'static str,
) where
    F: Fn(SharedState) -> Fut,
    Fut: Future<Output = ()> + Send + 'static,
{
    let a = replica(db).await;
    let b = replica(db).await;
    let start = |state: &SharedState| tokio::spawn(watch(state.clone()));
    let (first, second) = (start(&a), start(&b));
    tokio::join!(active(&a, &first), active(&b, &second));

    // A pool outage must close the affected transport, while a healthy
    // replica on the same database continues to serve its own connections.
    let held = a.pg().acquire().await.unwrap();
    closed(first).await;
    assert!(!second.is_finished());
    drop(held);
    let recovered = start(&a);
    active(&a, &recovered).await;
    assert!(!second.is_finished());

    assert_eq!(
        sqlx::query(revoke)
            .execute(db)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    tokio::join!(closed(recovered), closed(second));
    // A replacement session also rechecks the current state at subscription.
    tokio::join!(closed(start(&a)), closed(start(&b)));
    assert_eq!(
        sqlx::query(restore)
            .execute(db)
            .await
            .unwrap()
            .rows_affected(),
        1
    );
    let (first, second) = (start(&a), start(&b));
    tokio::join!(active(&a, &first), active(&b, &second));
    first.abort();
    second.abort();
    let _ = tokio::join!(first, second);
    a.pg().close().await;
    b.pg().close().await;
}
