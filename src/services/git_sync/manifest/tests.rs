use super::*;
use crate::services::git_sync::{validate_repository, validation::validate_checkout_manifests};

#[test]
fn event_documents_reject_unknown_keys_and_wrong_types() {
    for invalid in [
        "title: Fixture\nhiddden: true",
        "title: Fixture\nad: {tickSecond: 10}",
        "title: Fixture\noverallWeights: {jeopardy: 100, kotH: 0}",
        "title: Fixture\nhidden: 'false'",
        "title: Fixture\nhidden: true\nhidden: false",
        "title: Fixture\nhidden: null",
        "title: 123",
        "[Fixture]",
        "title: First\n---\ntitle: Second",
    ] {
        assert!(
            serde_norway::from_str::<GzEventModel>(invalid).is_err(),
            "{invalid}"
        );
    }
    let event: GzEventModel = serde_norway::from_str(
        "title: '2026'\nhidden: false\nstart: 2026-01-01T00:00:00Z\nad: {tickSeconds: 60}",
    )
    .unwrap();
    assert_eq!(event.hidden, Some(false));
    assert_eq!(event.ad.unwrap().tick_seconds, Some(60));
}

#[test]
fn challenge_documents_reject_misspellings_and_ambiguous_values_at_every_level() {
    for invalid in [
        "originalscore: 500",
        "score: 100\noriginalScore: 200",
        "ad: {allowEgres: true}",
        "ad: {ssh: {serviceHostBy: platform}}",
        "ad: {zip: {shareDeployedZip: true}}",
        "ad: {zip: {patchPolicy: {editableDirectory: app, protectedFile: []}}}",
        "container: {exposePorts: 8080}",
        "container: {exposePort: 80, exposePort: 81}",
        "container: {cpuCount: '1'}",
        "container: [docker]",
        "container: {containerImage: 123}",
        "ad: {zip: null}",
        "flags: [true]",
        "flags: [123]",
        "hints: [false]",
        "description: !custom text",
        "difficulty: .inf",
        "minScoreRate: .nan",
        "ignore: true\nignoreMe: false",
    ] {
        assert!(
            serde_norway::from_str::<ChallengeYaml>(invalid).is_err(),
            "{invalid}"
        );
    }
    let valid: ChallengeYaml = serde_norway::from_str(
        "score: 300\nScoreCurve: null\nFlagSolveMode: Any\nflags: ['123', 'true']\ncontainer: {runtimeProfile: null}",
    ).unwrap();
    assert_eq!(valid.original_score, Some(300));
    assert_eq!(valid.score_curve, None);
    assert_eq!(valid.container.unwrap().runtime_profile, Some(None));
    assert_eq!(valid.flags.unwrap(), ["123", "true"]);
}

#[test]
fn aliased_values_share_the_expanded_document_budget() {
    let yaml = format!(
        "name: &line {}\nhints: [{}]",
        "x".repeat(64 * 1024),
        ["*line"; 34].join(", ")
    );
    assert!((yaml.len() as u64) < MAX_MANIFEST_BYTES);
    assert!(serde_norway::from_str::<ChallengeYaml>(&yaml).is_err());
}

#[tokio::test]
async fn cli_checkout_and_import_reject_the_same_bad_settings() {
    let root = std::env::temp_dir().join(format!("rsctf-yaml-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&root).unwrap();
    let event = root.join(".gzevent");
    let challenge = root.join("challenge.yml");
    std::fs::write(&event, "title: Strict fixture\n").unwrap();
    for bad in [
        "type: StaticAttachment\nproivde: file.txt",
        "type: StaticAttachment\ncategory: Misspelled",
        "type: StaticAttachment\ncontainer: {}",
        "type: StaticAttachment\nad: {}",
        "type: StaticAttachment\nprovide: ../file",
        "type: StaticAttachment\nprovide: .",
        "type: StaticAttachment\nprovide: '..\\file'",
        "type: StaticAttachment\nsubmissionLimit: -1",
        "type: StaticContainer\ncontainer: {containerImage: fixture, exposePort: 65536}",
        "type: DynamicContainer\ncontainer: {containerImage: fixture, enableSharedContainer: true}",
        "type: AttackDefense\ncontainer: {containerImage: fixture}\nflags: [private-example]",
        "type: AttackDefense\ncontainer: {containerImage: fixture}\nad: {starterZip: old.zip}",
        "type: AttackDefense\ncontainer: {containerImage: fixture}\nad: {zipPatch: false, starterDownloadAfterUnlock: true}",
    ] {
        std::fs::write(&challenge, format!("name: Strict\n{bad}\n")).unwrap();
        assert!(!validate_repository(&root).await.is_valid(), "{bad}");
        assert!(!validate_checkout_manifests(&root).await.is_valid(), "{bad}");
        assert!(read_challenge(&challenge).await.is_err(), "{bad}");
    }
    std::fs::write(
        &challenge,
        "name: Strict\ntype: StaticAttachment\nflags: ['123']\n",
    )
    .unwrap();
    assert!(read_challenge(&challenge).await.is_ok());
    assert!(validate_checkout_manifests(&root).await.is_valid());
    std::fs::write(
        root.join("challenge.yaml"),
        "name: Other\ntype: StaticAttachment",
    )
    .unwrap();
    assert!(!validate_checkout_manifests(&root).await.is_valid());
    assert!(!validate_repository(&root).await.is_valid());
    std::fs::write(&event, "title: Strict\nteamMemberCountLimit: 101\n").unwrap();
    assert!(parse_event_manifest(&event).await.is_err());
    std::fs::write(&event, "title: Strict\ninviteCode: [private-example]").unwrap();
    assert!(!parse_event_manifest(&event)
        .await
        .unwrap_err()
        .to_string()
        .contains("private-example"));
    std::fs::write(&event, vec![b'a'; MAX_MANIFEST_BYTES as usize + 1]).unwrap();
    assert!(parse_event_manifest(&event).await.is_err());
    std::fs::remove_dir_all(root).unwrap();
}
