use super::*;

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn durable_session_ssh_revokes_rotated_keys_and_reconnects() {
    use crate::services::authorization_lease::test_support::{live_fixture, replica_revocation};
    let fixture = live_fixture().await;
    sqlx::query(r#"INSERT INTO "AdSshKeys"
          (id, participation_id, algorithm, public_key, fingerprint, platform_generated, created_at_utc)
          VALUES (1,900021,'ssh-ed25519','fixture','original',false,now())"#)
        .execute(&fixture.pool).await.unwrap();
    replica_revocation(
        &fixture.pool,
        |st| wait_for_ssh_revocation(st, 1, 900021, 900031, "original".into()),
        r#"UPDATE "AdSshKeys" SET fingerprint='changed' WHERE id=1"#,
        r#"UPDATE "AdSshKeys" SET fingerprint='original' WHERE id=1"#,
    )
    .await;
    fixture.cleanup().await;
}

#[test]
fn live_ssh_lease_is_one_bounded_roster_aware_query() {
    assert!(!SSH_ACCESS_SQL.contains(';'));
    assert!(SSH_ACCESS_SQL.contains("LIMIT 1"));
    for gate in [
        "ssh_key.participation_id = $2",
        "ssh_key.fingerprint = $4",
        "participation.status = $5",
        "game.deletion_pending = FALSE",
        "game.start_time_utc <= statement_timestamp()",
        "statement_timestamp() <= game.end_time_utc",
        "NOT team.deletion_pending",
        "account.id IS NULL OR account.role = $6",
        "challenge.deletion_pending = FALSE",
        "challenge.review_status = $8",
        "starter.challenge_id = challenge.id AND starter.zip_patch_enabled",
    ] {
        assert!(SSH_ACCESS_SQL.contains(gate), "SSH lease lost gate: {gate}");
    }
    assert_eq!(MAX_GLOBAL_SHELLS, 256);
    assert_eq!(MAX_GLOBAL_CONNECTIONS, 256);
    assert_eq!(MAX_CONNECTIONS_PER_SOURCE, 32);
    let source = include_str!("../ssh.rs");
    let production = source.split("#[cfg(test)]").next().unwrap();
    assert_eq!(production.matches("wait_for_ssh_revocation(").count(), 3);
    assert!(include_str!("worker.rs").contains("wait_for_ssh_revocation("));
    assert!(production.contains("try_acquire_ssh_distributed"));
    assert!(!production.contains("tokio::time::interval(Duration::from_secs(15))"));
    let accepted = production.find("listener.accept()").unwrap();
    let admitted = production[accepted..]
        .find("acquire_connection_slot(source_ip)")
        .unwrap()
        + accepted;
    let served = production[admitted..]
        .find("sessions.spawn(serve_connection")
        .unwrap()
        + admitted;
    assert!(accepted < admitted && admitted < served);

    let key = |fingerprint: &str| SshLeaseKey {
        key_id: 7,
        participation_id: 11,
        challenge_id: 13,
        fingerprint: fingerprint.to_owned(),
    };
    assert!(key("SHA256:old") != key("SHA256:rotated"));
}

#[test]
fn unauthenticated_connections_have_a_releasing_source_ceiling() {
    let source = "198.51.100.77".parse().unwrap();
    let slots = (0..MAX_CONNECTIONS_PER_SOURCE)
        .map(|_| acquire_connection_slot(source).expect("source slot"))
        .collect::<Vec<_>>();
    assert!(acquire_connection_slot(source).is_none());
    drop(slots);
    assert!(acquire_connection_slot(source).is_some());
}
