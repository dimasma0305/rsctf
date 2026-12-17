//! Opt-in QA grants for an administrator captaining the dev Playtest team.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use crate::middlewares::privilege_authentication::CurrentUser;
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::enums::Role;
use crate::utils::error::{AppError, AppResult};
use sqlx::{PgConnection, PgPool};
pub(crate) mod batch;

#[derive(Clone)]
pub(crate) struct Scope {
    database: String,
    game: i32,
    team: i32,
    account: String,
    challenges: Vec<i32>,
}

impl Scope {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        let mut parts = value.split(':');
        let positive = |id: &str| id.parse::<i32>().ok().filter(|n| *n > 0);
        let game = positive(parts.next()?)?;
        let team = positive(parts.next()?)?;
        let account = parts.next()?.to_owned();
        let challenges = parts
            .next()?
            .split(',')
            .map(positive)
            .collect::<Option<Vec<_>>>()?;
        if parts.next().is_some() || account.trim().is_empty() || challenges.len() > 3 {
            return None;
        }
        Some(Self {
            database: "rsctf_dev".into(),
            game,
            team,
            account,
            challenges,
        })
    }

    #[cfg(test)]
    pub(crate) fn on_fixture(mut self, database: &str) -> Self {
        self.database = database.to_owned();
        self
    }

    pub(crate) fn permits(
        &self,
        pool: &PgPool,
        user: &CurrentUser,
        who: LiveParticipationIdentity<'_>,
        challenge: i32,
    ) -> bool {
        pool.connect_options().get_database() == Some(self.database.as_str())
            && user.role.is_admin()
            && user.id == who.user_id
            && user.name == self.account
            && who.game_id == self.game
            && who.team_id == self.team
            && self.challenges.contains(&challenge)
    }
}

/// The caller holds the verified live roster and visible hosted service locks.
/// The grant and its audit receipt must succeed or fail as a single statement.
pub(crate) async fn grant(
    db: &mut PgConnection,
    who: LiveParticipationIdentity<'_>,
    challenge: i32,
    service: i32,
    account: &str,
) -> AppResult<()> {
    let message = format!(
        "Dev debugging: Playtest ZIP unlock by admin {} for game {}, team {}, challenge {}, service {}",
        who.user_id, who.game_id, who.team_id, challenge, service
    );
    let result = sqlx::query(
        r#"WITH eligible AS (
            SELECT s.id FROM "AdTeamServices" s
            JOIN "Participations" p ON p.id=s.participation_id AND p.game_id=s.game_id
            JOIN "Teams" t ON t.id=p.team_id
            JOIN "AspNetUsers" u ON u.id=t.captain_id
            JOIN "AdPatchStarters" a ON a.challenge_id=s.challenge_id
            WHERE s.id=$1 AND s.game_id=$2 AND s.challenge_id=$3 AND p.id=$4
              AND t.id=$5 AND t.name='Playtest' AND u.id=$6 AND u.role IN ($7,$10)
              AND u.user_name=$8 AND a.zip_patch_enabled
            FOR SHARE OF u,t,a
        ), granted AS (
            INSERT INTO "AdPatchUnlocks" (service_id) SELECT id FROM eligible
            ON CONFLICT (service_id) DO NOTHING RETURNING service_id
        )
        INSERT INTO "Logs" (time_utc,level,logger,message,user_name,status)
        SELECT clock_timestamp(),'Information','DevPlaytestUnlock',
               $9::text || CASE WHEN EXISTS (SELECT 1 FROM granted)
                                THEN ' granted' ELSE ' already unlocked' END,
               $8,'Success' FROM eligible"#,
    )
    .bind(service)
    .bind(who.game_id)
    .bind(challenge)
    .bind(who.participation_id)
    .bind(who.team_id)
    .bind(who.user_id)
    .bind(Role::Admin as i16)
    .bind(account)
    .bind(message)
    .bind(Role::SuperAdmin as i16)
    .execute(db)
    .await
    .map_err(|error| AppError::internal(error.to_string()))?;
    if result.rows_affected() != 1 {
        return Err(AppError::Forbidden);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scope_never_defaults_to_all_games_or_teams() {
        for bad in [
            "",
            "1:2::10",
            "0:2:qa:10",
            "1:0:qa:10",
            "1:2:qa:*",
            "1:2:qa:1,2,3,4",
            "1:2:qa:10:",
        ] {
            assert!(Scope::parse(bad).is_none());
        }
        assert!(Scope::parse("1:2:qa:1,2,3").is_some());
    }
}
