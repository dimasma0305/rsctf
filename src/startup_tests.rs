use super::*;

#[test]
fn development_workers_require_opt_in_and_trusted_endpoints() -> anyhow::Result<()> {
    use startup_policy::development_workers;
    let dev = RuntimeRole::Development;
    let cidrs = Some("100.72.0.0/16,192.168.2.0/24");
    let origin = Some("http://192.168.2.42:8181");
    let bound = Some("192.168.2.42:12345");
    let enabled = Some("true");
    assert!(development_workers(
        dev, enabled, cidrs, origin, bound, bound
    )?);
    assert!(!development_workers(
        dev, None, cidrs, origin, bound, bound
    )?);
    assert!(!development_workers(
        RuntimeRole::Web,
        enabled,
        cidrs,
        origin,
        bound,
        bound
    )?);
    for bad in [None, Some("0.0.0.0:12345"), Some("192.168.2.42:0")] {
        assert!(development_workers(dev, enabled, cidrs, origin, bound, bad).is_err());
    }
    for bad in [
        "",
        "0.0.0.0/0",
        "192.168.2.0/15",
        "10.1.0.0/16",
        "192.168.2.0/24,8.0.0.0/8",
    ] {
        assert!(development_workers(dev, enabled, Some(bad), origin, bound, bound).is_err());
    }
    Ok(())
}

#[tokio::test]
async fn drain_deadline_joins_completed_tasks_once_and_cancels_remaining_work() {
    let completed = tokio::spawn(async {});
    let (started, ready) = tokio::sync::oneshot::channel();
    let (held, released) = tokio::sync::oneshot::channel::<()>();
    let pending = tokio::spawn(async {
        started.send(()).unwrap();
        std::future::pending::<()>().await;
        drop(held);
    });
    ready.await.unwrap();
    while !completed.is_finished() {
        tokio::task::yield_now().await;
    }
    tokio::time::timeout(
        Duration::from_secs(2),
        drain_tasks(vec![completed, pending], Duration::from_millis(20)),
    )
    .await
    .expect("deadline must cancel and join remaining work without a second poll panic");
    assert!(
        released.await.is_err(),
        "remaining worker must be dropped before drain returns"
    );
}

#[test]
fn installs_an_explicit_tls_crypto_provider() {
    install_tls_crypto_provider().unwrap();
    assert!(tokio_rustls::rustls::crypto::CryptoProvider::get_default().is_some());
}

#[test]
fn every_supported_control_topology_owns_suspicion_reconciliation() {
    assert!(owns_suspicion_reconciliation(RuntimeRole::All));
    assert!(owns_suspicion_reconciliation(RuntimeRole::Control));
    assert!(owns_suspicion_reconciliation(RuntimeRole::Engine));
    assert!(!owns_suspicion_reconciliation(RuntimeRole::Web));
    assert!(owns_suspicion_reconciliation(RuntimeRole::Development));
    assert!(!owns_suspicion_reconciliation(RuntimeRole::Network));
    assert!(!owns_suspicion_reconciliation(RuntimeRole::Migrate));
}

#[test]
fn feed_reconciliation_runs_only_on_durable_control_roles() {
    assert!(owns_feed_reconciliation(RuntimeRole::All));
    assert!(owns_feed_reconciliation(RuntimeRole::Control));
    assert!(owns_feed_reconciliation(RuntimeRole::Engine));
    assert!(owns_feed_reconciliation(RuntimeRole::Development));
    assert!(!owns_feed_reconciliation(RuntimeRole::Web));
    assert!(!owns_feed_reconciliation(RuntimeRole::Network));
    assert!(!owns_feed_reconciliation(RuntimeRole::Migrate));
}

#[test]
fn advanced_topology_owns_mail_and_repository_consumers() {
    use rsctf::runtime_workers::{for_role, DurableWorker};
    let engine = for_role(RuntimeRole::Engine);
    assert!(engine.contains(&DurableWorker::MailDelivery));
    assert!(engine.contains(&DurableWorker::ChallengeImport));
    assert!(engine.contains(&DurableWorker::RepositoryPush));
    assert!(engine.contains(&DurableWorker::RepositoryScan));
    assert!(for_role(RuntimeRole::Web).is_empty());
    assert!(for_role(RuntimeRole::Network).is_empty());
}

#[test]
fn combined_role_with_migrations_disabled_takes_schema_verification_path() {
    assert!(!should_run_migrations(RuntimeRole::All, true));
    assert!(should_run_migrations(RuntimeRole::All, false));
    assert!(should_run_migrations(RuntimeRole::Migrate, true));
    assert!(should_run_migrations(RuntimeRole::Development, true));
    assert!(!should_run_migrations(RuntimeRole::Web, false));
}
