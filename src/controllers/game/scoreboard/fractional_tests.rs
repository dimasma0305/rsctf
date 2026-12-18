use super::{calculate_challenge_score, calculate_fractional_challenge_score, ScoreCurve};

#[test]
fn fractional_counts_are_not_rounded_before_decay() {
    for curve in [
        ScoreCurve::Standard,
        ScoreCurve::Linear,
        ScoreCurve::Logarithmic,
    ] {
        let partial = calculate_fractional_challenge_score(1000, 0.01, 5.0, 1.5, curve);
        assert!(partial < calculate_challenge_score(1000, 0.01, 5.0, 1, curve));
        assert!(partial > calculate_challenge_score(1000, 0.01, 5.0, 2, curve));
    }
}

#[test]
fn integer_counts_preserve_the_historical_formulas() {
    for count in 0..100 {
        for curve in [
            ScoreCurve::Standard,
            ScoreCurve::Linear,
            ScoreCurve::Logarithmic,
        ] {
            let factor = match curve {
                ScoreCurve::Linear => 0.01_f64.max(1.0 - 0.99 * ((count - 1) as f64 / 5.0)),
                ScoreCurve::Logarithmic => 0.01 + 0.99 / (1.0 + (count as f64).ln() / 5.0),
                ScoreCurve::Standard => 0.01 + 0.99 * ((1 - count) as f64 / 5.0).exp(),
            };
            let expected = if count <= 1 {
                1000
            } else {
                (1000.0 * factor).floor() as i32
            };
            assert_eq!(
                calculate_challenge_score(1000, 0.01, 5.0, count, curve),
                expected
            );
        }
    }
}
