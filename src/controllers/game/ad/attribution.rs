//! Store verdicts in the roster transaction. This interface deliberately
//! accepts no submitted text, bearer, address or presentation fields.
#![deny(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use uuid::Uuid;

#[cfg(test)]
#[path = "attribution_tests.rs"]
mod tests;

pub(super) struct Batch {
    pub game_id: i32,
    pub participation_id: i32,
    pub team_id: i32,
    pub user_id: Option<Uuid>,
}

pub(super) struct Item {
    pub challenge_id: Option<i32>,
    pub attack_id: Option<i32>,
    pub verdict: &'static str,
}

// Claim in challenge order after all attack inserts. Two teams may submit the
// same challenges in opposite order. Holding a winner key during the item
// loop would let those transactions deadlock. Only returned IDs may announce.
const RECORD: &str = r#"
WITH evidence AS (
    INSERT INTO "AdSubmissionEvidence"
       (game_id,batch_id,item_index,participation_id,team_id,user_id,
        challenge_id,submitted_at,verdict,attack_id)
    SELECT $1,$2,(item.ordinal - 1)::smallint,$3,$4,$5,
           item.challenge_id,COALESCE(a.submitted_at,statement_timestamp()),item.verdict,item.attack_id
      FROM unnest($6::integer[], $7::integer[], $8::text[]) WITH ORDINALITY
        AS item(challenge_id,attack_id,verdict,ordinal)
      LEFT JOIN "AdAttacks" a ON a.id = item.attack_id AND a.attacker_participation_id = $3
    RETURNING *
)
INSERT INTO "ChallengeFirstBloods"
    (game_id,challenge_id,participation_id,team_id,user_id,submitted_at,attack_id)
SELECT DISTINCT ON (e.challenge_id)
       e.game_id,e.challenge_id,e.participation_id,e.team_id,e.user_id,e.submitted_at,e.attack_id
  FROM evidence e
  JOIN "Participations" p ON p.id=e.participation_id AND p.game_id=e.game_id AND p.team_id=e.team_id
  JOIN "GameChallenges" c ON c.id=e.challenge_id AND c.game_id=e.game_id
  LEFT JOIN "Divisions" d ON d.id=p.division_id AND d.game_id=e.game_id
  LEFT JOIN "DivisionChallengeConfigs" cfg ON cfg.division_id=d.id AND cfg.challenge_id=c.id
 WHERE e.attack_id IS NOT NULL AND e.verdict='accepted'
   AND (c.deadline_utc IS NULL OR e.submitted_at <= c.deadline_utc)
   AND (p.division_id IS NULL OR (d.id IS NOT NULL AND
        (COALESCE(cfg.permissions,d.default_permissions,0) & $9) = $9))
 ORDER BY e.challenge_id,e.item_index
ON CONFLICT (game_id,challenge_id) DO NOTHING
RETURNING attack_id
"#;

impl Batch {
    pub async fn record(
        &self,
        connection: &mut sqlx::PgConnection,
        items: &[Item],
    ) -> AppResult<Vec<i32>> {
        use crate::utils::enums::GamePermission;
        let mut challenges = Vec::with_capacity(items.len());
        let mut attacks = Vec::with_capacity(items.len());
        let mut verdicts = Vec::with_capacity(items.len());
        for item in items {
            challenges.push(item.challenge_id);
            attacks.push(item.attack_id);
            verdicts.push(item.verdict);
        }
        sqlx::query_scalar(RECORD)
            .bind(self.game_id)
            .bind(Uuid::new_v4())
            .bind(self.participation_id)
            .bind(self.team_id)
            .bind(self.user_id)
            .bind(challenges)
            .bind(attacks)
            .bind(verdicts)
            .bind(GamePermission::GET_SCORE | GamePermission::GET_BLOOD)
            .fetch_all(connection)
            .await
            .map_err(|err| AppError::internal(err.to_string()))
    }

    pub async fn closed(
        &self,
        connection: &mut sqlx::PgConnection,
        count: usize,
        verdict: &'static str,
    ) -> AppResult<()> {
        let items = (0..count)
            .map(|_| Item {
                challenge_id: None,
                attack_id: None,
                verdict,
            })
            .collect::<Vec<_>>();
        self.record(connection, &items).await?;
        Ok(())
    }
}
