//! Project both tallies from the same visible credits. The public response
//! uses scoreboard display names and never includes private account IDs.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use super::*;
use crate::services::first_blood::Credit;
use std::collections::HashSet;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Player {
    pub name: String,
    pub first_bloods: usize,
    pub rank: usize,
}

pub(super) fn apply(
    board: &mut CombinedScoreboardModel,
    source: &ScoreboardModel,
    credits: Vec<Credit>,
) {
    let challenges: HashSet<_> = source
        .challenges
        .values()
        .flatten()
        .filter(|c| c.challenge_type == ChallengeType::AttackDefense)
        .map(|c| c.id)
        .collect();
    let solves: HashSet<_> = source
        .items
        .iter()
        .flat_map(|team| {
            team.solved_challenges
                .iter()
                .filter(|s| s.submission_type == SubmissionType::FirstBlood)
                .map(move |solve| (team.id, solve.id))
        })
        .collect();
    let mut teams: HashMap<_, _> = board.items.iter_mut().map(|row| (row.id, row)).collect();
    let mut players = HashMap::new();
    for credit in credits {
        let visible = if credit.capture {
            challenges.contains(&credit.challenge_id)
        } else {
            solves.contains(&(credit.team_id, credit.challenge_id))
        };
        if !visible {
            continue;
        }
        let Some(team) = teams.get_mut(&credit.team_id) else {
            continue;
        };
        team.first_bloods += 1;
        if let (Some(user), Some(name)) = (credit.user_id, credit.user_name) {
            players
                .entry(user)
                .or_insert(Player {
                    name,
                    first_bloods: 0,
                    rank: 0,
                })
                .first_bloods += 1;
        }
    }
    let mut players: Vec<_> = players.into_values().collect();
    players.sort_by(|a, b| {
        b.first_bloods
            .cmp(&a.first_bloods)
            .then_with(|| a.name.cmp(&b.name))
    });
    let mut rank = 0;
    let mut last = 0;
    for (index, player) in players.iter_mut().enumerate() {
        if player.first_bloods != last {
            rank = index + 1;
            last = player.first_bloods;
        }
        player.rank = rank;
    }
    board.individual_first_bloods = players;
}
