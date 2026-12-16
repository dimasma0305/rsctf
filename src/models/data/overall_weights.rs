//! Whole percentages shared by the event editor, repository manifests and exports.
use serde::{Deserialize, Serialize};

#[derive(
    Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize, sea_orm::FromJsonQueryResult,
)]
#[serde(rename_all = "camelCase", try_from = "Percentages")]
pub struct OverallWeights {
    pub jeopardy: u8,
    pub attack_defense: u8,
    pub koth: u8,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
struct Percentages {
    jeopardy: u8,
    attack_defense: u8,
    koth: u8,
}

impl TryFrom<Percentages> for OverallWeights {
    type Error = &'static str;

    fn try_from(value: Percentages) -> Result<Self, Self::Error> {
        let Percentages {
            jeopardy,
            attack_defense,
            koth,
        } = value;
        if u16::from(jeopardy) + u16::from(attack_defense) + u16::from(koth) != 100 {
            return Err("Overall weights must add up to 100 percent");
        }
        Ok(Self {
            jeopardy,
            attack_defense,
            koth,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::git_sync::GzEventModel;

    #[test]
    fn overall_weights_manifest_defaults_and_validation() {
        let parse = |yaml: &str| serde_norway::from_str::<GzEventModel>(yaml);
        assert_eq!(parse("title: Classic").unwrap().overall_weights, None);
        let mixed = parse("overallWeights: {jeopardy: 50, attackDefense: 50}").unwrap();
        assert_eq!(
            mixed.overall_weights,
            Some(OverallWeights {
                jeopardy: 50,
                attack_defense: 50,
                koth: 0
            })
        );
        for invalid in [
            "{jeopardy: 49, attackDefense: 50}",
            "{jeopardy: 80, koth: 21}",
            "{jeopardy: -1, koth: 101}",
            "{jeopardy: 100, typo: 0}",
            "{}",
        ] {
            assert!(parse(&format!("overallWeights: {invalid}")).is_err());
        }
    }
}
