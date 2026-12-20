use std::collections::BTreeMap;

/// A pre-upgrade assignment may still have a bootstrap value. Preserve the
/// assignment identity while rendering only its file target for Docker.
pub(super) fn for_container(
    environment: &BTreeMap<String, String>,
    hosted_ad: bool,
    flag_path: Option<&str>,
) -> Vec<String> {
    let mut env = Vec::with_capacity(environment.len() + 1);
    for (key, value) in environment {
        if hosted_ad && matches!(key.as_str(), "RSCTF_FLAG" | "RSCTF_FLAG_FILE") {
            continue;
        }
        env.push(format!("{key}={value}"));
    }
    if let (true, Some(path)) = (hosted_ad, flag_path) {
        env.push(format!("RSCTF_FLAG_FILE={path}"));
    }
    env
}

#[test]
fn replay_uses_only_the_hosted_services_registered_flag_file() {
    let env = BTreeMap::from([
        ("RSCTF_TEAM_ID".into(), "7".into()),
        ("RSCTF_FLAG".into(), "fixture".into()),
        ("RSCTF_FLAG_FILE".into(), "/old".into()),
    ]);
    assert_eq!(
        for_container(&env, true, Some("/flag")),
        ["RSCTF_TEAM_ID=7", "RSCTF_FLAG_FILE=/flag"]
    );
    assert_eq!(for_container(&env, true, None), ["RSCTF_TEAM_ID=7"]);
    assert!(for_container(&env, false, Some("/flag"))
        .iter()
        .any(|entry| entry == "RSCTF_FLAG=fixture"));
}
