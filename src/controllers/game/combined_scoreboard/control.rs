//! Uncached, admin-only projection. Compare both choices against one evidence set.
use super::*;
use crate::services::ad::scoring;
use crate::services::challenge_scoring::{Points, Policies, Snapshot};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Impact {
    team_id: i32,
    name: String,
    points: Points,
    next: Points,
    live: Points,
    overall: f64,
    new_overall: f64,
    rank: i32,
    new_rank: i32,
}

#[derive(Default, Serialize)]
pub(crate) struct ChallengeProjection {
    pub teams: Vec<Impact>,
    #[serde(skip)]
    pub before: Snapshot,
}

struct Standings<'a> {
    game: &'a game::Model,
    challenge: &'a game_challenge::Model,
    counts: ModeChallengeCounts,
    divisions: HashMap<i32, DivisionAccess>,
    jeopardy: ScoreboardModel,
    ad: Option<scoring::AdScoreboard>,
    koth: Option<koth::KothScoreboardModel>,
}

impl Standings<'_> {
    fn read(&self) -> Snapshot {
        let id = self.challenge.id;
        match self.challenge.challenge_type {
            ChallengeType::AttackDefense => self
                .ad
                .iter()
                .flat_map(|board| &board.teams)
                .filter_map(|team| {
                    let cell = team.services.iter().find(|cell| cell.challenge_id == id)?;
                    Some((
                        team.team_id,
                        Points {
                            settled: cell.settled_points,
                            projected: cell.projected_points,
                        },
                    ))
                })
                .collect(),
            ChallengeType::KingOfTheHill => self
                .koth
                .iter()
                .flat_map(|board| &board.teams)
                .filter_map(|team| {
                    let cell = team.hills.iter().find(|cell| cell.challenge_id == id)?;
                    Some((
                        team.team_id,
                        Points {
                            settled: cell.settled_normalized_points,
                            projected: cell.projected_normalized_points,
                        },
                    ))
                })
                .collect(),
            _ => self
                .jeopardy
                .items
                .iter()
                .filter_map(|team| {
                    let cell = team.solved_challenges.iter().find(|cell| cell.id == id)?;
                    let points = f64::from(cell.score);
                    Some((
                        team.id,
                        Points {
                            settled: points,
                            projected: points,
                        },
                    ))
                })
                .collect(),
        }
    }

    fn project(&mut self, values: &Snapshot) -> CombinedScoreboardModel {
        let id = self.challenge.id;
        let rules = Policies::from([(id, values.clone())]);
        match self.challenge.challenge_type {
            ChallengeType::AttackDefense => {
                if let Some(board) = &mut self.ad {
                    scoring::apply_decisions(&mut board.teams, &board.challenges, &rules);
                }
            }
            ChallengeType::KingOfTheHill => {
                if let Some(board) = &mut self.koth {
                    koth::apply_decisions(&mut board.teams, &board.hills, &rules);
                }
            }
            _ => {
                for team in &mut self.jeopardy.items {
                    let Some(cell) = team.solved_challenges.iter_mut().find(|cell| cell.id == id)
                    else {
                        continue;
                    };
                    if self
                        .challenge
                        .deadline_utc
                        .is_some_and(|deadline| cell.time > deadline)
                        || !permission_for(team.division_id, id, &self.divisions)
                            .contains(GamePermission::GET_SCORE)
                    {
                        continue;
                    }
                    let points = values.get(&team.id).map_or(0, |p| p.settled as i32);
                    team.score += i64::from(points) - i64::from(cell.score);
                    cell.score = points;
                }
            }
        }
        combine_scoreboards(
            self.game.overall_weights,
            self.game.freeze_time_utc,
            &self.jeopardy,
            self.ad.as_ref(),
            self.koth.as_ref(),
            &self.divisions,
            self.counts,
        )
    }
}

pub(crate) async fn project_challenge(
    st: &SharedState,
    game: &game::Model,
    challenge: &game_challenge::Model,
    current: Option<&Snapshot>,
    desired: Option<&Snapshot>,
) -> AppResult<ChallengeProjection> {
    let raw = Some(challenge.id);
    let jeopardy = scoreboard_board::score_with_exclusion(st, game, true, raw).await?;
    if jeopardy.items.len() > 500 {
        return Err(AppError::bad_request(
            "Scoring previews support up to 500 teams.",
        ));
    }
    let counts = ModeChallengeCounts::from_board(&jeopardy);
    let now = Utc::now();
    let ad = if counts.attack_defense > 0 {
        Some(scoring::score_with_exclusion(st.pg(), game.id, true, now, raw).await?)
    } else {
        None
    };
    let koth = if counts.koth > 0 {
        Some(koth::score_with_exclusion(st, game, true, now, raw).await?)
    } else {
        None
    };
    let mut board = Standings {
        game,
        challenge,
        counts,
        divisions: load_division_access(st, game.id).await?,
        jeopardy,
        ad,
        koth,
    };
    let live = board.read();
    let old = board.project(current.unwrap_or(&live));
    let before = board.read();
    let updated = board.project(desired.unwrap_or(&live));
    let next = board.read();
    let by_id: HashMap<_, _> = updated
        .items
        .into_iter()
        .map(|team| (team.id, team))
        .collect();
    let mut teams = Vec::with_capacity(old.items.len());
    for team in old.items {
        let new = by_id
            .get(&team.id)
            .ok_or_else(crate::services::challenge_scoring::stale)?;
        teams.push(Impact {
            team_id: team.id,
            name: team.name,
            points: before.get(&team.id).copied().unwrap_or_default(),
            next: next.get(&team.id).copied().unwrap_or_default(),
            live: live.get(&team.id).copied().unwrap_or_default(),
            overall: team.score,
            new_overall: new.score,
            rank: team.rank,
            new_rank: new.rank,
        });
    }
    Ok(ChallengeProjection { teams, before })
}
