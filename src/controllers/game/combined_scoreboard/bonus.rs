//! Private Super Admin projection. Never store this board under a player cache key.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;

#[cfg(test)]
mod tests;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BonusImpact {
    team_id: i32,
    name: String,
    points: i64,
    new_points: i64,
    overall: f64,
    new_overall: f64,
    rank: i32,
    new_rank: i32,
}

fn remove_rewards(board: &mut ScoreboardModel, held: &HashSet<i32>) {
    // Only completed, scoring-eligible solves can have a blood tier. Preserve
    // partial progress, ineligible solves, timestamps, badges and rank eligibility.
    let base: HashMap<_, _> = board
        .challenges
        .values()
        .flatten()
        .filter(|challenge| !held.contains(&challenge.id))
        .map(|challenge| (challenge.id, challenge.score))
        .collect();
    for team in &mut board.items {
        for cell in &mut team.solved_challenges {
            if matches!(
                cell.submission_type,
                SubmissionType::FirstBlood
                    | SubmissionType::SecondBlood
                    | SubmissionType::ThirdBlood
            ) {
                if let Some(&score) = base.get(&cell.id) {
                    team.score += i64::from(score) - i64::from(cell.score);
                    cell.score = score;
                }
            }
        }
    }
    // Overall also normalizes against the maximum attainable Jeopardy points.
    board.blood_bonus = 0;
}

pub(crate) async fn preview_zero_bonus(
    st: &SharedState,
    game: &game::Model,
) -> AppResult<Vec<BonusImpact>> {
    let board = build_scoreboard(st, game, true).await?;
    if board.items.len() > 500 {
        return Err(AppError::bad_request(
            "This live preview supports up to 500 teams.",
        ));
    }
    let project = projector(st, game, true, &board).await?;
    let held = crate::services::challenge_scoring::read_policies(
        st.pg(),
        game.id,
        ChallengeType::StaticAttachment,
        None,
        None,
    )
    .await?
    .into_keys()
    .collect();
    project_changes(board, project, &held)
}

fn project_changes(
    mut board: ScoreboardModel,
    project: impl Fn(&ScoreboardModel) -> CombinedScoreboardModel,
    held: &HashSet<i32>,
) -> AppResult<Vec<BonusImpact>> {
    let before = project(&board);
    remove_rewards(&mut board, held);
    let after: HashMap<_, _> = project(&board)
        .items
        .into_iter()
        .map(|row| (row.id, row))
        .collect();
    before
        .items
        .into_iter()
        .map(|row| {
            let next = after
                .get(&row.id)
                .ok_or_else(|| AppError::conflict("Standings changed. Preview again."))?;
            Ok(BonusImpact {
                team_id: row.id,
                name: row.name,
                points: row.components.jeopardy.earned_points.unwrap_or_default(),
                new_points: next.components.jeopardy.earned_points.unwrap_or_default(),
                overall: row.score,
                new_overall: next.score,
                rank: row.rank,
                new_rank: next.rank,
            })
        })
        .collect()
}
