use super::*;
use crate::services::ad::reset_fixture::{docker, docker_state, LiveService};
use crate::services::ad::scoring::test_fixture::ad_scoring_fixture;
use crate::services::container::docker_installation_scope;
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Stdio;

pub(crate) async fn enroll(db: &sqlx::PgPool, participant: i32, key: &Path) {
    let output = std::process::Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(key)
        .output()
        .unwrap();
    assert!(output.status.success());
    let public = std::fs::read_to_string(key.with_extension("pub")).unwrap();
    let parsed = russh::keys::ssh_key::PublicKey::from_openssh(&public).unwrap();
    sqlx::query(r#"INSERT INTO "AdSshKeys"(participation_id,algorithm,public_key,fingerprint,platform_generated,created_at_utc)
        VALUES($1,'ssh-ed25519',$2,$3,false,now())"#).bind(participant).bind(public.trim())
        .bind(parsed.fingerprint(HashAlg::Sha256).to_string()).execute(db).await.unwrap();
}

pub(crate) struct LocalBastion {
    listener: TcpListener,
    config: Arc<russh::server::Config>,
    known_hosts: std::path::PathBuf,
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn ssh_proof_requires_a_current_accepted_capture_for_team_and_challenge() {
    let fixture = ad_scoring_fixture().await;
    let db = &fixture.pool;
    let st = crate::services::ad::reset_fixture::runtime_state(
        db,
        Arc::new(crate::services::container::NoopContainerManager),
    );
    sqlx::raw_sql(r#"
        UPDATE "Games" SET end_time_utc=now()+interval '1 hour', ad_flag_lifetime_ticks=2;
        UPDATE "GameChallenges" SET ad_ssh_requires_flag=true;
        INSERT INTO "GameChallenges"
        SELECT (jsonb_populate_record(NULL::"GameChallenges",to_jsonb(c) || '{"id":900032,"title":"Other"}')).*
          FROM "GameChallenges" c WHERE id=900031;
        INSERT INTO "AdSshKeys"(id,participation_id,algorithm,public_key,fingerprint,platform_generated,created_at_utc)
        VALUES (1,900021,'ssh-ed25519','one','one',false,now()),(2,900022,'ssh-ed25519','two','two',false,now());
    "#).execute(db).await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1"#)
        .bind(Role::User as i16)
        .execute(db)
        .await
        .unwrap();
    let first = || validate_ssh_access(&st, 1, 900021, 900031, "one");
    // The fixture already has an accepted capture from round one. Round eight is current.
    assert!(first().await.is_err());
    sqlx::query(r#"INSERT INTO "AdAttacks"(round_id,attacker_participation_id,victim_team_service_id,flag_id,submitted_at)
        VALUES(900108,900021,900042,901072,now())"#).execute(db).await.unwrap();
    assert!(first().await.is_ok());
    assert!(validate_ssh_access(&st, 2, 900022, 900031, "two")
        .await
        .is_err());
    assert!(validate_ssh_access(&st, 1, 900021, 900032, "one")
        .await
        .is_err());
    sqlx::query(r#"UPDATE "Games" SET ad_flag_lifetime_ticks=1"#)
        .execute(db)
        .await
        .unwrap();
    assert!(first().await.is_err());
    sqlx::query(r#"UPDATE "GameChallenges" SET ad_ssh_requires_flag=false WHERE id=900031"#)
        .execute(db)
        .await
        .unwrap();
    assert!(first().await.is_ok());
    drop(st);
    fixture.cleanup().await;
}
impl LocalBastion {
    pub(crate) async fn new(st: &SharedState, dir: &Path) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let host_key = load_host_key(st).await;
        let known_hosts = dir.join("known_hosts");
        std::fs::write(
            &known_hosts,
            format!(
                "[127.0.0.1]:{port} {}\n",
                host_key.public_key().to_openssh().unwrap()
            ),
        )
        .unwrap();
        let config = Arc::new(russh::server::Config {
            keys: vec![host_key],
            ..Default::default()
        });

        Self {
            listener,
            config,
            known_hosts,
        }
    }
    pub(crate) async fn session(
        &self,
        st: &SharedState,
        key: &Path,
        script: &str,
    ) -> std::process::Output {
        self.connect(st, key, Some(script), None).await
    }

    async fn connect(
        &self,
        st: &SharedState,
        key: &Path,
        script: Option<&str>,
        command: Option<&str>,
    ) -> std::process::Output {
        let (_shutdown, stop) = watch::channel(false);
        let listener = &self.listener;
        let port = listener.local_addr().unwrap().port();
        let config = &self.config;
        let known_hosts = &self.known_hosts;
        let mut client = tokio::process::Command::new("ssh");
        client
            .args([
                "-F",
                "/dev/null",
                if command.is_some() { "-T" } else { "-tt" },
                "-oBatchMode=yes",
                "-oIdentitiesOnly=yes",
                "-oStrictHostKeyChecking=yes",
                "-oConnectTimeout=5",
                "-oGlobalKnownHostsFile=/dev/null",
            ])
            .arg(format!("-oUserKnownHostsFile={}", known_hosts.display()))
            .arg("-p")
            .arg(port.to_string())
            .arg("-i")
            .arg(key)
            .arg("900031@127.0.0.1")
            .args(command)
            .stdin(if script.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut client = client.spawn().unwrap();
        let (socket, peer) = tokio::time::timeout(Duration::from_secs(8), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let handler = new_bastion_handler(
            st.clone(),
            peer.ip(),
            acquire_connection_slot(peer.ip()).unwrap(),
        );
        let session = tokio::spawn(serve_connection(config.clone(), socket, handler, stop));
        let mut input = client.stdin.take();
        if let (Some(input), Some(script)) = (&mut input, script) {
            input.write_all(script.as_bytes()).await.unwrap();
        }
        // Keep the stream open until the remote shell exits.
        let output = tokio::time::timeout(Duration::from_secs(15), client.wait_with_output())
            .await
            .unwrap()
            .unwrap();
        drop(input);
        tokio::time::timeout(Duration::from_secs(12), session)
            .await
            .unwrap()
            .unwrap();
        output
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires disposable PostgreSQL, Docker with RSCTF_TEST_CONTAINER_IMAGE and OpenSSH"]
async fn hosted_team_ssh_disconnect_records_only_its_registered_source() {
    let fixture = ad_scoring_fixture().await;
    let db = &fixture.pool;
    let st = docker_state(db);
    sqlx::raw_sql(r#"UPDATE "Games" SET end_time_utc=now()+interval '1 hour' WHERE id=900001;
        UPDATE "GameChallenges" SET ad_self_hosted=false WHERE id=900031;
        INSERT INTO "AdPatchStarters"(challenge_id,tree_id,archive,ssh_sources,zip_patch_enabled)
          VALUES(900031,repeat('a',64),'fixture','[{"sourcePath":"game.py","containerPath":"/tmp/game.py"}]',false)"#)
        .execute(db).await.unwrap();
    sqlx::query(r#"UPDATE "AspNetUsers" SET role=$1 WHERE id IN (SELECT captain_id FROM "Teams" WHERE id IN (900011,900012))"#)
        .bind(Role::User as i16).execute(db).await.unwrap();
    struct KeyDir(std::path::PathBuf);
    impl Drop for KeyDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let tmp = KeyDir(std::env::temp_dir().join(format!("rsctf-ssh-{}", uuid::Uuid::new_v4())));
    let mut directory = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut directory, 0o700);
    directory.create(&tmp.0).unwrap();
    let scope = docker_installation_scope();
    let image = std::env::var("RSCTF_TEST_CONTAINER_IMAGE").unwrap();
    let mut services = Vec::new();
    for i in 0..2 {
        let key = tmp.0.join(format!("team{i}"));
        enroll(db, 900021 + i, &key).await;
        let container = LiveService(docker(&[
            "run",
            "-d",
            "--rm",
            "--network=none",
            "--no-healthcheck",
            "--user=65534:65534",
            "--cap-drop=ALL",
            "--label",
            &format!("rsctf.managed={scope}"),
            "--label",
            &format!("rsctf.scope={scope}"),
            "--entrypoint",
            "/bin/sleep",
            &image,
            "300",
        ]));
        let service = 900041 + i;
        sqlx::query(r#"UPDATE "AdTeamServices" SET container_id=$1 WHERE id=$2"#)
            .bind(&container.0)
            .bind(service)
            .execute(db)
            .await
            .unwrap();
        services.push((service, key, container));
    }
    let bastion = LocalBastion::new(&st, &tmp.0).await;
    let exec = bastion
        .connect(&st, &services[0].1, None, Some("printf ssh-session-ok"))
        .await;
    assert!(!exec.status.success());
    assert!(String::from_utf8_lossy(&exec.stderr).contains("exec request failed"));
    for (team, value) in [(0, "first"), (1, "peer"), (0, "second")] {
        let (service, key, _) = &services[team];
        let output = bastion
            .session(
                &st,
                key,
                &format!("printf {value} > /tmp/game.py\nprintf skip > /tmp/unregistered\nexit\n"),
            )
            .await;
        let oid = hex::encode(Sha256::digest(format!("blob {}\0{value}", value.len())));
        // The observer may finish one bounded 12-second sample and then take
        // another on disconnect. Give both attempts time under CI load.
        tokio::time::timeout(Duration::from_secs(30),async {
            loop {
                let found=sqlx::query_scalar::<_,bool>(r#"SELECT EXISTS(SELECT 1 FROM "AdHostedSshSourceHistory"
                     WHERE service_id=$1 AND files::jsonb->'game.py'->>'blob'=$2 AND files::jsonb - 'game.py' = '{}'::jsonb)"#)
                    .bind(service).bind(&oid).fetch_one(db).await.unwrap();
                if found {break}
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
        }).await.unwrap_or_else(|_|panic!("team {team} history did not record the shell edit: {}",String::from_utf8_lossy(&output.stderr)));
    }
    let distinct=sqlx::query_scalar::<_,i64>(r#"SELECT COUNT(*) FROM "AdHostedSshSourceHistory" a JOIN "AdHostedSshSourceHistory" b
        ON a.service_id=900041 AND b.service_id=900042 AND a.files=b.files WHERE a.files::jsonb->'game.py'->>'blob' IS NOT NULL"#)
        .fetch_one(db).await.unwrap();
    assert_eq!(distinct, 0);

    let (key_id, fingerprint) = sqlx::query_as::<_, (i32, String)>(
        r#"SELECT id,fingerprint FROM "AdSshKeys" WHERE participation_id=900021"#,
    )
    .fetch_one(db)
    .await
    .unwrap();
    let lease = tokio::spawn(wait_for_ssh_revocation(
        st.clone(),
        key_id,
        900021,
        900031,
        fingerprint.clone(),
    ));
    assert!(
        validate_ssh_access(&st, key_id, 900021, 900031, &fingerprint)
            .await
            .is_ok()
    );
    assert!(!lease.is_finished());
    sqlx::query(r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=true,allow_starter_download=true WHERE challenge_id=900031"#)
        .execute(db).await.unwrap();
    let (_, key, _) = &services[0];
    let rejected = bastion.session(&st, key, "exit\n").await;
    assert_eq!(rejected.status.code(), Some(255));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("Permission denied"));
    tokio::time::timeout(Duration::from_secs(20), lease)
        .await
        .expect("switching to ZIP patches must revoke a live SSH lease")
        .unwrap();

    sqlx::query(
        r#"UPDATE "AdPatchStarters" SET zip_patch_enabled=false WHERE challenge_id=900031"#,
    )
    .execute(db)
    .await
    .unwrap();
    assert!(
        validate_ssh_access(&st, key_id, 900021, 900031, &fingerprint)
            .await
            .is_ok()
    );
    drop(services);
    fixture.cleanup().await;
}
