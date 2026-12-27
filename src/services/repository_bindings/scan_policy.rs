use super::*;

/// Only an oversized immutable download is terminal for this exact head.
/// A historical partial scan still has definitions and builds to reconcile.
pub(super) fn unchanged_block(
    binding: &repo_binding::Model,
    advertised: Option<&str>,
) -> Option<RepoBindingScanExecution> {
    let blocked_sha = binding.blocked_commit_sha.as_deref()?;
    if binding.scan_outcome != "PermanentFailure" || advertised != Some(blocked_sha) {
        return None;
    }
    let message = binding.last_scan_message.clone().unwrap_or_default();
    Some(RepoBindingScanExecution {
        result: RepoBindingScanResultModel {
            outcome: RepoScanOutcome::PermanentFailure,
            games_created: 0,
            games_updated: 0,
            challenges_imported: 0,
            challenges_updated: 0,
            failures: 0,
            messages: vec![message.clone()],
        },
        ran_at: Utc::now(),
        commit_sha: Some(blocked_sha.to_owned()),
        message,
        blocked_games: binding.scan_blocked_game_ids.clone(),
        unchanged_block: true,
    })
}
