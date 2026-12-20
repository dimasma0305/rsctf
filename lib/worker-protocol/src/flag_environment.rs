//! Post-admission checks shared by hosted service runtimes. These helpers do
//! not change assignment identity, serialization or the worker protocol.
#![deny(clippy::unwrap_used, clippy::expect_used)]

/// An inspected environment may contain unrelated image defaults. Never
/// accept a startup flag, an indirect flag path or competing file targets.
/// A legacy definition without a path may use the managed /flag default.
pub fn hosted_flag_environment_matches<'a>(
    entries: impl IntoIterator<Item = (&'a str, Option<&'a str>)>,
    target: Option<&str>,
) -> bool {
    let mut found = false;
    for (key, value) in entries {
        match key {
            "RSCTF_FLAG" => return false,
            "RSCTF_FLAG_FILE" => {
                if found || value != Some(target.unwrap_or("/flag")) {
                    return false;
                }
                found = true;
            }
            _ => {}
        }
    }
    found || target.is_none()
}

/// Keep bare keys distinguishable from assignments to an empty value.
pub fn hosted_docker_environment_matches(entries: &[String], target: Option<&str>) -> bool {
    hosted_flag_environment_matches(
        entries.iter().map(|entry| match entry.split_once('=') {
            Some((key, value)) => (key, Some(value)),
            None => (entry.as_str(), None),
        }),
        target,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inspected_environment_requires_the_declared_path_once_and_no_startup_flag() {
        let valid = [
            "OTHER=RSCTF_FLAG".into(),
            "RSCTF_FLAG_FILE=/tmp/round=1".into(),
        ];
        let target = Some("/tmp/round=1");
        assert!(hosted_docker_environment_matches(&valid, target));
        assert!(!hosted_docker_environment_matches(&[], target));
        assert!(!hosted_docker_environment_matches(&valid, Some("/flag")));
        for key in [
            "RSCTF_FLAG",
            "RSCTF_FLAG=",
            "RSCTF_FLAG=test",
            "RSCTF_FLAG_FILE",
            "RSCTF_FLAG_FILE=/tmp/round=1",
        ] {
            let mut env = valid.to_vec();
            env.push(key.to_owned());
            assert!(!hosted_docker_environment_matches(&env, target));
        }
        assert!(hosted_docker_environment_matches(&[], None));
        assert!(hosted_docker_environment_matches(
            &["RSCTF_FLAG_FILE=/flag".into()],
            None
        ));
        assert!(!hosted_docker_environment_matches(
            &["RSCTF_FLAG=test".into()],
            None
        ));
    }
}
