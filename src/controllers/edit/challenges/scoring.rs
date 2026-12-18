use super::*;

pub(super) fn summary_score(
    challenge_type: ChallengeType,
    original_score: i32,
    min_score_rate: f64,
    difficulty: f64,
    score_curve: ScoreCurve,
    effective_solves: f64,
) -> i32 {
    if challenge_type.uses_ad_engine() {
        0
    } else {
        crate::controllers::game::calculate_fractional_challenge_score(
            original_score,
            min_score_rate,
            difficulty,
            effective_solves,
            score_curve,
        )
    }
}

pub(super) async fn eligible_dynamic_solve_counts(
    st: &SharedState,
    game_id: i32,
) -> AppResult<std::collections::HashMap<i32, f64>> {
    Ok(crate::services::static_flags::effective_counts(
        st.pg(),
        &[crate::services::static_flags::GameId(game_id)],
        false,
    )
    .await?
    .into_iter()
    .map(|(id, (count, _))| (id, count))
    .collect())
}

#[cfg(test)]
mod tests {
    use super::summary_score;
    use crate::utils::enums::{ChallengeType, ScoreCurve};
    #[test]
    fn admin_summary_uses_fractional_eligible_counts_only() {
        let score = |kind, count| summary_score(kind, 1000, 0.25, 5.0, ScoreCurve::Standard, count);
        assert_eq!(score(ChallengeType::StaticAttachment, 0.0), 1000);
        assert!(score(ChallengeType::StaticAttachment, 1.5) < 1000);
        assert!(
            score(ChallengeType::StaticAttachment, 1.5)
                > score(ChallengeType::StaticAttachment, 2.0)
        );
        assert_eq!(score(ChallengeType::KingOfTheHill, 2.0), 0);
    }
}
