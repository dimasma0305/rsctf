#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::services::authorization_lease::{
    test_support::live_fixture, LeaseGenerationCache, Topic,
};
use std::sync::atomic::{AtomicUsize, Ordering};

fn rows(revision: i64, topics: &[i32]) -> Vec<(i32, i64, Vec<i32>, i64)> {
    (0..512)
        .map(|index| match index {
            0 => (0, revision, topics.to_vec(), 100_000),
            _ => (index, 0, vec![], 0),
        })
        .collect()
}

#[test]
fn skipped_slot_and_missed_watch_frame_force_authoritative_rechecks() {
    let mut cursor = Cursor {
        revisions: vec![0; SLOTS],
        ..Cursor::default()
    };
    let grant = Grant::new([Topic::Game(8)]);
    let now = Instant::now();
    let other = Topic::Game(9).code();
    let frame = cursor.advance(now, rows(1, &[other])).unwrap();
    assert!(!frame.affects(0, &grant));
    let frame = cursor.advance(now, rows(2, &[other])).unwrap();
    assert!(!frame.affects(1, &grant));
    assert!(frame.affects(0, &grant));
    assert!(cursor
        .advance(now, rows(4, &[other]))
        .unwrap()
        .affects(2, &grant));
    assert!(cursor
        .advance(now, rows(5, &[0]))
        .unwrap()
        .affects(3, &grant));
    assert!(cursor
        .advance(now, rows(6, &[]))
        .unwrap()
        .affects(4, &grant));
    assert!(
        cursor
            .advance(now + Duration::from_secs(10), rows(6, &[]))
            .unwrap()
            .all
    );
    assert!(cursor.advance(now, vec![]).is_none());
}

#[tokio::test]
async fn grant_expires_without_a_notification_and_closed_feed_fails_closed() {
    for end_feed in [false, true] {
        let cache = LeaseGenerationCache::new();
        let (mut subscription, owner) = cache.subscribe(7);
        let mut frame = Frame::initial();
        frame.serial = 1;
        let (sender, changes) = watch::channel(Arc::new(frame));
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let (ready, barrier) = tokio::sync::oneshot::channel();
        let mut signal = Some(ready);
        let task = tokio::spawn(owner.unwrap().drive(changes, move || {
            let first = counter.fetch_add(1, Ordering::Relaxed) == 0;
            if let Some(ready) = signal.take() {
                let _ = ready.send(());
            }
            async move {
                let grant = Grant::new([Topic::Game(7)]);
                if end_feed {
                    Some(grant)
                } else if first {
                    grant.until(Instant::now(), 50)
                } else {
                    None
                }
            }
        }));
        barrier.await.unwrap();
        if end_feed {
            drop(sender);
        }
        timeout(Duration::from_secs(2), subscription.invalidated())
            .await
            .unwrap();
        task.await.unwrap();
        assert_eq!(calls.load(Ordering::Relaxed), if end_feed { 1 } else { 2 });
    }
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn postgres_transactions_publish_only_committed_bounded_changes() {
    let fixture = live_fixture().await;
    let db = &fixture.pool;
    sqlx::raw_sql(crate::migrations::m0412_session_authorization::UP_SQL)
        .execute(db)
        .await
        .unwrap();
    let mut cursor = Cursor::default();
    cursor.read(db).await.unwrap();
    let mut early = db.begin().await.unwrap();
    sqlx::query(r#"UPDATE "Teams" SET invite_token='rotation' WHERE id=900011"#)
        .execute(&mut *early)
        .await
        .unwrap();
    let mut late = db.begin().await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET security_stamp='rotation' WHERE id=$1"#)
        .bind(Uuid::from_u128(0x11))
        .execute(&mut *late)
        .await
        .unwrap();
    late.commit().await.unwrap();
    let account = cursor.read(db).await.unwrap();
    assert!(!account.all);
    assert_eq!(
        account.topics,
        HashSet::from([Topic::Account(Uuid::from_u128(0x11)).code()])
    );
    early.commit().await.unwrap();
    let team = cursor.read(db).await.unwrap();
    assert_eq!(team.topics, HashSet::from([Topic::Team(900011).code()]));

    let mut rejected = db.begin().await.unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=false WHERE id=900031"#)
        .execute(&mut *rejected)
        .await
        .unwrap();
    rejected.rollback().await.unwrap();
    sqlx::raw_sql(
        r#"
        UPDATE "AspNetUsers" SET last_visited_utc=clock_timestamp();
        UPDATE "GameChallenges" SET submission_count=submission_count+1;
        UPDATE "AdTeamServices" SET status=status, host=host;
        UPDATE "AdRounds" SET finalized=finalized;
    "#,
    )
    .execute(db)
    .await
    .unwrap();
    let quiet = cursor.read(db).await.unwrap();
    assert!(quiet.topics.is_empty() && !quiet.all);

    let user = Uuid::from_u128(0x11);
    let peer = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "EventVpnUserPeers"
                (id,game_id,user_id,participation_id,public_key,private_key_ciphertext,private_key_nonce,address)
                VALUES ($1,900001,$2,900021,repeat('a',44),decode(repeat('00',48),'hex'),
                        decode(repeat('00',12),'hex'),'192.0.2.7')"#)
        .bind(peer).bind(user).execute(db).await.unwrap();
    let peer_topic = HashSet::from([Topic::Peer(user).code()]);
    assert_eq!(cursor.read(db).await.unwrap().topics, peer_topic);
    sqlx::query(r#"UPDATE "EventVpnUserPeers" SET revoked_at_utc=clock_timestamp() WHERE id=$1"#)
        .bind(peer)
        .execute(db)
        .await
        .unwrap();
    assert_eq!(cursor.read(db).await.unwrap().topics, peer_topic);

    sqlx::query("SELECT rsctf_touch_session_topic(2, n) FROM generate_series(1,33) n")
        .execute(db)
        .await
        .unwrap();
    assert!(cursor.read(db).await.unwrap().all);
    let size = sqlx::query_as::<_, (i64, i32)>(
        r#"SELECT count(*),max(cardinality(topics)) FROM "SessionAuthorizationGenerations""#,
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(size.0, 512);
    assert!(size.1 <= 32);
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn postgres_idle_authorization_cost_is_independent_of_session_count() {
    let fixture = live_fixture().await;
    let db = &fixture.pool;
    let feed = Arc::new(AuthorizationFeed::default());
    let calls = Arc::new(AtomicUsize::new(0));
    let cache = LeaseGenerationCache::new();
    let mut tasks = Vec::new();
    let mut subscriptions = Vec::new();
    // 128 independent owners and 16 sockets each. No timer per socket SQL.
    for key in 1..=128 {
        for _ in 0..16 {
            let (subscription, owner) = cache.subscribe(key);
            subscriptions.push(subscription);
            if let Some(owner) = owner {
                let checks = calls.clone();
                tasks.push(tokio::spawn(owner.drive(feed.subscribe(db), move || {
                    checks.fetch_add(1, Ordering::Relaxed);
                    async move { Some(Grant::new([Topic::Game(key)])) }
                })));
            }
        }
    }
    let mut watch = feed.subscribe(db);
    timeout(Duration::from_secs(7), async {
        while watch.borrow_and_update().serial < 3 {
            watch.changed().await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(tasks.len(), 128);
    assert!(tasks.iter().all(|task| !task.is_finished()));
    assert_eq!(calls.load(Ordering::Relaxed), 128);
    assert_eq!(feed.samples.load(Ordering::Relaxed), 3);
    sqlx::query("SELECT rsctf_touch_session_topic(2, 17)")
        .execute(db)
        .await
        .unwrap();
    timeout(Duration::from_secs(4), async {
        while calls.load(Ordering::Relaxed) == 128 {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    assert_eq!(calls.load(Ordering::Relaxed), 129);
    drop(watch);
    drop(subscriptions);
    timeout(Duration::from_secs(4), async {
        for task in tasks {
            task.await.unwrap();
        }
        while feed.current.lock().unwrap().is_some() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    assert!(cache.entries.is_empty());
    fixture.cleanup().await;
}
