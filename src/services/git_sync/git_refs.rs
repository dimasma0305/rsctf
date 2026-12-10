//! Restore branch identity when moving between immutable scans and push-on-edit.
use super::*;

pub(super) struct Target {
    pub commit: String,
    pub branch: Option<String>,
    pub clone_ref: Option<String>,
}

pub(super) async fn resolve_target(
    url: &str,
    transport: &GitTransportPolicy,
    reference: Option<&str>,
) -> AppResult<Target> {
    let reference = reference.unwrap_or("HEAD");
    if reference.len() == 40 && reference.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(Target {
            commit: reference.to_ascii_lowercase(),
            branch: None,
            clone_ref: None,
        });
    }
    let branch_ref = if reference == "HEAD" || reference.starts_with("refs/") {
        reference.to_owned()
    } else {
        format!("refs/heads/{reference}")
    };
    let tag_ref = if reference.starts_with("refs/tags/") {
        reference.to_owned()
    } else {
        format!("refs/tags/{reference}")
    };
    let peeled = format!("{tag_ref}^{{}}");
    let output = run_git_with_transport(
        None,
        transport,
        &[
            "ls-remote",
            "--symref",
            "--",
            url,
            &branch_ref,
            &tag_ref,
            &peeled,
        ],
    )
    .await?;
    let entries = output
        .lines()
        .filter_map(|line| line.split_once('\t'))
        .collect::<Vec<_>>();
    let hash = |name: &str| {
        entries
            .iter()
            .filter(|(_, key)| *key == name)
            .map(|(value, _)| *value)
            .find(|value| value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
    };
    if let Some(commit) = hash(&branch_ref).filter(|_| !reference.starts_with("refs/tags/")) {
        let branch = if reference == "HEAD" {
            entries
                .iter()
                .find(|(value, key)| *key == "HEAD" && value.starts_with("ref: refs/heads/"))
                .map(|(value, _)| value.trim_start_matches("ref: refs/heads/").to_owned())
        } else {
            branch_ref.strip_prefix("refs/heads/").map(str::to_owned)
        };
        return Ok(Target {
            commit: commit.to_ascii_lowercase(),
            clone_ref: branch.clone(),
            branch,
        });
    }
    hash(&peeled)
        .or_else(|| hash(&tag_ref))
        .map(|commit| Target {
            commit: commit.to_ascii_lowercase(),
            branch: None,
            clone_ref: tag_ref.strip_prefix("refs/tags/").map(str::to_owned),
        })
        .ok_or_else(|| {
            AppError::bad_request("requested repository ref is not advertised by the remote")
        })
}
