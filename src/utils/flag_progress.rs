//! Static Jeopardy progress and deterministic point allocation.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::enums::FlagSolveMode;

pub fn validate_mode(
    mode: FlagSolveMode,
    kind: super::enums::ChallengeType,
    variant: super::enums::ChallengeVariantMode,
) -> super::error::AppResult<()> {
    use super::enums::{ChallengeType, ChallengeVariantMode};
    if mode == FlagSolveMode::Required
        && (!matches!(
            kind,
            ChallengeType::StaticAttachment | ChallengeType::StaticContainer
        ) || variant != ChallengeVariantMode::Disabled)
    {
        return Err(super::error::AppError::bad_request("Required flags are supported only for static Jeopardy challenges without per-team variants"));
    }
    Ok(())
}

/// Counts must come from distinct canonical flag identities, never attempts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FlagProgress {
    completed: u32,
    required: u32,
}

impl FlagProgress {
    /// Empty flag sets cannot be solved. Any mode retains all-or-nothing credit.
    pub fn new(mode: FlagSolveMode, distinct_completed: u32, listed: u32) -> Self {
        match mode {
            FlagSolveMode::Any => Self {
                completed: u32::from(distinct_completed > 0 && listed > 0),
                required: u32::from(listed > 0),
            },
            FlagSolveMode::Required => Self {
                completed: distinct_completed.min(listed),
                required: listed,
            },
        }
    }

    pub fn completed(self) -> u32 {
        self.completed
    }

    pub fn required(self) -> u32 {
        self.required
    }

    pub fn is_complete(self) -> bool {
        self.required > 0 && self.completed == self.required
    }

    pub fn fraction(self) -> f64 {
        if self.required == 0 {
            0.0
        } else {
            f64::from(self.completed) / f64::from(self.required)
        }
    }

    /// Floor the team's total proportional value, not each flag separately.
    /// Integer arithmetic avoids floating point rounding at one-third boundaries.
    /// The maximum i32 score times the maximum u32 count fits in u64.
    pub fn points(self, current_value: i32) -> i32 {
        if self.required == 0 {
            return 0;
        }
        ((current_value.max(0) as u64 * u64::from(self.completed)) / u64::from(self.required))
            as i32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn required_only_applies_to_static_nonvariant_challenges() {
        use super::super::enums::{ChallengeType, ChallengeVariantMode};
        for kind in [
            ChallengeType::StaticAttachment,
            ChallengeType::StaticContainer,
        ] {
            assert!(validate_mode(
                FlagSolveMode::Required,
                kind,
                ChallengeVariantMode::Disabled
            )
            .is_ok());
            assert!(validate_mode(
                FlagSolveMode::Required,
                kind,
                ChallengeVariantMode::PerParticipation
            )
            .is_err());
        }
        for kind in [
            ChallengeType::DynamicAttachment,
            ChallengeType::DynamicContainer,
            ChallengeType::AttackDefense,
            ChallengeType::KingOfTheHill,
        ] {
            assert!(validate_mode(
                FlagSolveMode::Required,
                kind,
                ChallengeVariantMode::Disabled
            )
            .is_err());
            assert!(
                validate_mode(FlagSolveMode::Any, kind, ChallengeVariantMode::Disabled).is_ok()
            );
        }
    }

    #[test]
    fn any_keeps_full_credit_for_two_and_three_flags() {
        for total in [2, 3] {
            assert_eq!(
                FlagProgress::new(FlagSolveMode::Any, 0, total).points(999),
                0
            );
            for completed in 1..=total {
                let progress = FlagProgress::new(FlagSolveMode::Any, completed, total);
                assert_eq!(progress.points(999), 999);
                assert!(progress.is_complete());
                assert_eq!(progress.fraction(), 1.0);
            }
        }
    }

    #[test]
    fn required_recalculates_total_fraction_instead_of_rounding_each_flag() {
        for (completed, expected) in [(0, 0), (1, 333), (2, 666), (3, 1000)] {
            let progress = FlagProgress::new(FlagSolveMode::Required, completed, 3);
            assert_eq!(progress.points(1000), expected);
            assert_eq!(progress.is_complete(), completed == 3);
        }
        let half = FlagProgress::new(FlagSolveMode::Required, 1, 2);
        assert_eq!(half.points(999), 499);
        assert_eq!(half.points(501), 250);
        assert!(!half.is_complete());
    }

    #[test]
    fn effective_solves_include_partial_teams_without_integer_rounding() {
        let effective: f64 = [1, 2, 1]
            .into_iter()
            .map(|k| FlagProgress::new(FlagSolveMode::Required, k, 2).fraction())
            .sum();
        assert_eq!(effective, 2.0);
        assert_eq!(
            FlagProgress::new(FlagSolveMode::Required, 1, 3).fraction(),
            1.0 / 3.0
        );
    }

    #[test]
    fn empty_and_extreme_counts_are_bounded() {
        for mode in [FlagSolveMode::Any, FlagSolveMode::Required] {
            let empty = FlagProgress::new(mode, 1, 0);
            assert_eq!(empty.points(1000), 0);
            assert!(!empty.is_complete());
            let complete = FlagProgress::new(mode, u32::MAX, u32::MAX);
            assert_eq!(complete.points(i32::MAX), i32::MAX);
            assert_eq!(complete.points(-1), 0);
        }
    }
}
