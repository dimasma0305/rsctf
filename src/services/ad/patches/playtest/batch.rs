//! Fixed, private QA dataset for the development finals. Never enqueue or publish it.
#![deny(clippy::unwrap_used, clippy::expect_used)]
use crate::services::ad::patches::{
    edit_policy, git_object, history, revisions::SourceTree, FileIdentity, PatchManifest,
};
use crate::services::live_roster::LiveParticipationIdentity;
use crate::utils::{
    enums::ParticipationStatus,
    error::{AppError, AppResult},
    single_flight::try_acquire_transaction_advisory_lock,
};
use sqlx::{Postgres, Transaction};

#[derive(Clone, Copy)]
pub(crate) struct Target {
    slot: u8,
    revision: u8,
}

impl Target {
    pub(crate) fn new(game: i32, challenge: i32, slot: u8, revision: u8) -> AppResult<Self> {
        if (game, challenge) != (1, 2) || !(1..=10).contains(&slot) || !(1..=10).contains(&revision)
        {
            return Err(AppError::Forbidden);
        }
        Ok(Self { slot, revision })
    }

    pub(crate) fn prepare(self, original: &[u8], candidate: bytes::Bytes) -> AppResult<SourceTree> {
        let mut required = PatchManifest::from_zip(original).map_err(AppError::bad_request)?;
        let marker = format!("ZIP QA {:02} revision {}\n", self.slot, self.revision);
        let existing = required.0.insert(
            "playtest-qa.txt".into(),
            FileIdentity {
                mode: 0o644,
                digest: git_object("blob", marker.as_bytes()),
            },
        );
        let tree = SourceTree::prepare(original, candidate, &[])
            .map_err(|_| AppError::bad_request("Invalid test archive"))?;
        if existing.is_some() || tree.oid != required.tree_id() {
            return Err(AppError::bad_request(
                "Only the expected QA marker may be added",
            ));
        }
        Ok(tree)
    }

    pub(crate) async fn save(
        self,
        db: &mut Transaction<'_, Postgres>,
        who: LiveParticipationIdentity<'_>,
        account: &str,
        starter: &str,
        tree: SourceTree,
    ) -> AppResult<()> {
        let team = format!("ZIP QA {:02}", self.slot);
        let service = sqlx::query_scalar::<_, i32>(
            r#"
            SELECT s.id FROM "AdTeamServices" s
            JOIN "Participations" p ON p.id=s.participation_id AND p.game_id=s.game_id
            JOIN "Teams" t ON t.id=p.team_id AND NOT t.deletion_pending
            JOIN "AspNetUsers" u ON u.id=t.captain_id
            JOIN "GameChallenges" c ON c.id=s.challenge_id AND c.game_id=s.game_id
            JOIN "Participations" viewer ON viewer.id=$5 AND viewer.game_id=s.game_id
            JOIN "Teams" host ON host.id=viewer.team_id
            JOIN "AspNetUsers" admin ON admin.id=host.captain_id
            WHERE s.game_id=1 AND s.challenge_id=2 AND c.title='Field Notes'
              AND t.id=$1 AND t.name=$2 AND lower(u.email)=$3 AND p.status=$4
              AND viewer.division_id IS NOT DISTINCT FROM p.division_id
              AND host.name='Playtest' AND admin.id=$6 AND admin.role IN ($7,$9) AND admin.user_name=$8
            FOR SHARE OF s,p,t,u,c,viewer,host,admin"#,
        )
        .bind(i32::from(self.slot) + 2)
        .bind(&team)
        .bind(format!("zipqa{:02}@rsctf.test", self.slot))
        .bind(ParticipationStatus::Accepted as i16)
        .bind(who.participation_id)
        .bind(who.user_id)
        .bind(crate::utils::enums::Role::Admin as i16)
        .bind(account)
        .bind(crate::utils::enums::Role::SuperAdmin as i16)
        .fetch_optional(&mut **db)
        .await?
        .ok_or(AppError::Forbidden)?;
        if !try_acquire_transaction_advisory_lock(db, &format!("ad-patch-history:{service}"))
            .await?
        {
            return Err(AppError::conflict("QA upload in progress"));
        }
        if !edit_policy::allows(db, 2, &tree.manifest).await? {
            return Err(AppError::bad_request(
                "QA marker does not satisfy the edit policy",
            ));
        }
        let previous = i32::from(self.revision) - 1;
        let count = sqlx::query_scalar::<_,i64>(
            r#"SELECT count(*) FROM "AdPatchRevisions" WHERE service_id=$1 AND actor_id=$2 AND revision<=$3"#,
        ).bind(service).bind(who.user_id).bind(previous).fetch_one(&mut **db).await?;
        if count != i64::from(previous) {
            return Err(AppError::conflict("QA revisions must be saved in order"));
        }
        let exists = sqlx::query_scalar::<_,bool>(
            r#"SELECT actor_id=$3 AND tree_id=$4 FROM "AdPatchRevisions" WHERE service_id=$1 AND revision=$2"#,
        ).bind(service).bind(previous+1).bind(who.user_id).bind(&tree.oid).fetch_optional(&mut **db).await?;
        match exists {
            Some(true) => return Ok(()),
            Some(false) => return Err(AppError::conflict("This revision is already in use")),
            None => {}
        }
        let saved = history::save_on(db, who, service, starter, previous, tree).await?;
        sqlx::query(
            r#"INSERT INTO "Logs"(time_utc,level,logger,message,user_name,status)
            VALUES(clock_timestamp(),'Information','DevQaZip',$1,$2,'Success')"#,
        )
        .bind(format!(
            "Dev QA upload by {} for game 1, Field Notes, {team}, service {service}, revision {}",
            who.user_id, saved.revision
        ))
        .bind(account)
        .execute(&mut **db)
        .await?;
        Ok(())
    }
}
