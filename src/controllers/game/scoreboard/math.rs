//! Shared Jeopardy score curves and full-solve blood bonuses.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::utils::enums::{ScoreCurve, SubmissionType};

/// Port of RSCTF `GameChallenge.CalculateChallengeScore`: the current worth of a
/// challenge at `accepted_count` distinct eligible solves, decayed from
/// `original` down toward the `min_rate` floor along the chosen curve, then
/// floored. Computed in `f64` to mirror C# `double` byte-for-byte.
#[cfg(test)]
pub(crate) fn calculate_challenge_score(
    original: i32,
    min_rate: f64,
    difficulty: f64,
    accepted_count: i32,
    curve: ScoreCurve,
) -> i32 {
    calculate_fractional_challenge_score(
        original,
        min_rate,
        difficulty,
        f64::from(accepted_count),
        curve,
    )
}

/// Apply the established curve without rounding fractional effective solves.
pub(crate) fn calculate_fractional_challenge_score(
    original: i32,
    min_rate: f64,
    difficulty: f64,
    effective_solves: f64,
    curve: ScoreCurve,
) -> i32 {
    let accepted_count = if effective_solves.is_finite() {
        effective_solves.max(0.0)
    } else {
        0.0
    };
    // Persisted rows are constrained and every write boundary validates these
    // values, but retain a defensive boundary here for rolling upgrades and old
    // databases. Invalid metadata must never produce negative/NaN scoreboard
    // values.
    let original = original.max(0);
    let min_rate = if min_rate.is_finite() {
        min_rate.clamp(0.0, 1.0)
    } else {
        crate::utils::scoring::DEFAULT_JEOPARDY_MIN_SCORE_RATE
    };
    let difficulty = if difficulty.is_finite() && difficulty > 0.0 {
        difficulty
    } else {
        5.0
    };
    if accepted_count <= 1.0 {
        return original;
    }
    let factor = match curve {
        ScoreCurve::Linear => {
            min_rate.max(1.0 - (1.0 - min_rate) * ((accepted_count - 1.0) / difficulty))
        }
        ScoreCurve::Logarithmic => {
            min_rate + (1.0 - min_rate) / (1.0 + accepted_count.ln() / difficulty)
        }
        // Standard (default): the historical exponential decay.
        ScoreCurve::Standard => {
            min_rate + (1.0 - min_rate) * ((1.0 - accepted_count) / difficulty).exp()
        }
    };
    (original as f64 * factor).floor() as i32
}

/// Round half-to-even (banker's rounding), matching C# `Convert.ToInt32(double)`
/// — RSCTF applies this to `challenge.Score * bloodFactor`. (Scores are
/// non-negative, so only the positive half-case is exercised.)
fn banker_round(x: f64) -> i32 {
    let floor = x.floor();
    let diff = x - floor;
    let rounded = if diff > 0.5 {
        floor + 1.0
    } else if diff < 0.5 || (floor as i64) % 2 == 0 {
        floor
    } else {
        floor + 1.0
    };
    rounded as i32
}

fn blood_factor(bonus: i64, slot: usize) -> f32 {
    let bits = match slot {
        0 => (bonus >> 20) & 0x3ff,
        1 => (bonus >> 10) & 0x3ff,
        _ => bonus & 0x3ff,
    };
    bits as f32 / 1000.0 + 1.0
}

pub(crate) fn blood_adjusted_score(score: i32, bonus: i64, slot: usize) -> i32 {
    banker_round((score.max(0) as f32 * blood_factor(bonus, slot)) as f64)
}

/// Maximum contribution one scoring-eligible team can earn from a Jeopardy
/// challenge at its current dynamic worth. The combined board uses this fixed
/// attainable ceiling instead of normalizing against the current leader.
pub(crate) fn maximum_jeopardy_contribution(score: i32, bonus: i64, blood_eligible: bool) -> i32 {
    let score = score.max(0);
    if !blood_eligible {
        return score;
    }
    (0..3)
        .map(|slot| blood_adjusted_score(score, bonus, slot))
        .fold(score, i32::max)
}

pub(super) fn solve_contribution(
    score: i32,
    bonus: i64,
    submission_type: SubmissionType,
    blood_bonus_disabled: bool,
) -> i32 {
    if blood_bonus_disabled || bonus == 0 {
        return score;
    }
    match submission_type {
        SubmissionType::FirstBlood => blood_adjusted_score(score, bonus, 0),
        SubmissionType::SecondBlood => blood_adjusted_score(score, bonus, 1),
        SubmissionType::ThirdBlood => blood_adjusted_score(score, bonus, 2),
        _ => score,
    }
}
