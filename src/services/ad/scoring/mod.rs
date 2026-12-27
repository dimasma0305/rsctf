//! Official epoch-settled scoring for Attack-Defense evidence.
//!
//! PostgreSQL qualifies and bounds the historical evidence; the formula and
//! cross-service aggregation remain pure Rust functions.

mod aggregate;
mod board;
mod evidence;
mod formula;
mod rollup;
mod service_rollup;
#[cfg(test)]
pub(crate) mod test_fixture;

pub use aggregate::{
    aggregate_team_epoch, average_equal_epochs, average_weighted_epochs, score_team_epoch,
    TeamEpochScore,
};
pub(crate) use board::{ad_scoreboard_revision, score_with_exclusion, AdScoreboardRevision};
pub use board::{
    build_ad_scoreboard, AdEpochScore, AdEvidenceStatus, AdScoreboard, AdScoreboardChallenge,
    AdServiceScore, AdTeamScore,
};
pub use formula::{
    score_epoch_service, EpochServiceEvidence, EpochServiceScore, ScoringError, BALANCE_WEIGHT,
    DEFENSE_WEIGHT, MAX_SERVICE_WEIGHT, MIN_SERVICE_WEIGHT, OFFENSE_WEIGHT, RARITY_COEFFICIENT,
};
pub(crate) use rollup::{
    ensure_epoch_rollups as refresh_epoch_rollups, invalidate_rollups_for_end_change,
    invalidate_rollups_from_round, lock_epoch_rollups,
};

pub(crate) fn apply_decisions(
    teams: &mut [AdTeamScore],
    challenges: &[AdScoreboardChallenge],
    policies: &crate::services::challenge_scoring::Policies,
) {
    if policies.is_empty() {
        return;
    }
    // The starting roster retains historical services even after a challenge
    // is disabled or converted. Match the field-best fold's eligibility.
    let active: std::collections::HashSet<_> = challenges.iter().map(|c| c.challenge_id).collect();
    for team in teams {
        let (mut settled, mut projected) = (0.0, 0.0);
        for cell in &mut team.services {
            if !active.contains(&cell.challenge_id) {
                continue;
            }
            if let Some(points) =
                crate::services::challenge_scoring::held(policies, cell.challenge_id, team.team_id)
            {
                cell.settled_points = points.settled;
                cell.projected_points = points.projected;
            }
            settled += cell.settled_points;
            projected += cell.projected_points;
        }
        team.settled_total = settled.clamp(0.0, 100.0);
        team.projected_total = projected.clamp(0.0, 100.0);
    }
}
