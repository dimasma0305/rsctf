#![cfg(test)]

use super::repository_fixture::{repository_fixture, RepositoryFixture};
use crate::controllers::game::{build_scoreboard, submit, FlagSubmitModel};
use crate::middlewares::privilege_authentication::CurrentUser;
use crate::models::data::game;
use crate::services::static_flags::{ChallengeId, GameId, ParticipationId};
use crate::utils::enums::{AnswerResult, FlagSolveMode, Role, SubmissionType};
use axum::{
    extract::{ConnectInfo, Path, State},
    http::HeaderMap,
    Json,
};
use sea_orm::EntityTrait;
use uuid::Uuid;

async fn actor(f: &RepositoryFixture, name: &str) -> (CurrentUser, i32, i32) {
    let id = Uuid::new_v4();
    sqlx::query(r#"INSERT INTO "AspNetUsers"
        (id,user_name,normalized_user_name,email_confirmed,security_stamp,
         phone_number_confirmed,two_factor_enabled,lockout_enabled,access_failed_count,
         role,ip,last_signed_in_utc,last_visited_utc,register_time_utc,bio,real_name,std_number,exercise_visible)
        VALUES ($1,$2,UPPER($2),true,'fixture',false,false,false,0,1,'',now(),now(),now(),'','','',true)"#)
        .bind(id).bind(name).execute(f.state.pg()).await.unwrap();
    let team: i32 = sqlx::query_scalar(r#"INSERT INTO "Teams" (name,locked,invite_token,captain_id) VALUES ($1,false,$1,$2) RETURNING id"#)
        .bind(name).bind(id).fetch_one(f.state.pg()).await.unwrap();
    sqlx::query(r#"INSERT INTO "TeamMembers" (team_id,user_id) VALUES ($1,$2)"#)
        .bind(team)
        .bind(id)
        .execute(f.state.pg())
        .await
        .unwrap();
    let part: i32 = sqlx::query_scalar(r#"INSERT INTO "Participations" (game_id,team_id,status,token,suspicion_score) VALUES ($1,$2,1,$3,0) RETURNING id"#)
        .bind(f.game.id).bind(team).bind(name).fetch_one(f.state.pg()).await.unwrap();
    sqlx::query(r#"INSERT INTO "UserParticipations" (user_id,game_id,team_id,participation_id) VALUES ($1,$2,$3,$4)"#)
        .bind(id).bind(f.game.id).bind(team).bind(part).execute(f.state.pg()).await.unwrap();
    sqlx::query(r#"INSERT INTO "IdentityObservations"
        (user_id,game_id,team_id,participation_id,kind,value_hash,value_hint,source,observed_at_utc)
        VALUES ($1,$2,$3,$4,'Fingerprint',decode(repeat('a',64),'hex'),'fixture','GameJoin',now())"#)
        .bind(id).bind(f.game.id).bind(team).bind(part).execute(f.state.pg()).await.unwrap();
    (
        CurrentUser {
            id,
            name: name.into(),
            role: Role::User,
            security_stamp: "fixture".into(),
        },
        team,
        part,
    )
}

async fn challenge(f: &RepositoryFixture, name: &str, mode: FlagSolveMode, count: u32) -> i32 {
    let dir = f
        .root
        .join("repos")
        .join(f.binding.id.to_string())
        .join("event")
        .join(name);
    tokio::fs::create_dir_all(dir.join("dist")).await.unwrap();
    tokio::fs::write(dir.join("dist/README.txt"), "Synthetic scoring fixture")
        .await
        .unwrap();
    let flags: Vec<_> = (1..=count)
        .map(|n| format!("fixture{{{name}_{n}}}"))
        .collect();
    let source = format!(
        "name: {name}\ntype: StaticAttachment\nflagSolveMode: {mode:?}\nflags: {}\n",
        serde_json::to_string(&flags).unwrap()
    );
    let path = dir.join("challenge.yml");
    tokio::fs::write(&path, source).await.unwrap();
    let result = super::import_with_game_lock(&f.state, f.game.id, &path)
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET is_enabled=true WHERE id=$1"#)
        .bind(result.challenge_id)
        .execute(f.state.pg())
        .await
        .unwrap();
    result.challenge_id
}

async fn attempt(
    f: &RepositoryFixture,
    user: &CurrentUser,
    cid: i32,
    answer: &str,
) -> crate::utils::error::AppResult<i32> {
    submit(
        State(f.state.clone()),
        user.clone(),
        Path((f.game.id, cid)),
        HeaderMap::new(),
        ConnectInfo("127.0.0.1:2000".parse().unwrap()),
        Json(FlagSubmitModel {
            flag: answer.into(),
            attempt_id: Uuid::new_v4(),
            proof: None,
        }),
    )
    .await
    .map(|response| response.data)
}

async fn verdict(f: &RepositoryFixture, id: i32) -> i16 {
    sqlx::query_scalar(r#"SELECT status FROM "Submissions" WHERE id=$1"#)
        .bind(id)
        .fetch_one(f.state.pg())
        .await
        .unwrap()
}

async fn board(f: &RepositoryFixture, monitor: bool) -> crate::controllers::game::ScoreboardModel {
    let game = game::Entity::find_by_id(f.game.id)
        .one(&f.state.db)
        .await
        .unwrap()
        .unwrap();
    build_scoreboard(&f.state, &game, monitor).await.unwrap()
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn live_content_keeps_required_flags_partial_credit_and_completion() {
    use super::super::import_repository_snapshot_manifest;
    let f = repository_fixture().await;
    let cid = challenge(&f, "live_halves", FlagSolveMode::Required, 2).await;
    let (user, team, part) = actor(&f, "live_team").await;
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour' WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    let first = attempt(&f, &user, cid, "fixture{live_halves_1}")
        .await
        .unwrap();
    assert_eq!(verdict(&f, first).await, AnswerResult::Partial as i16);
    let package = f
        .root
        .join("repos")
        .join(f.binding.id.to_string())
        .join("event/live_halves");
    let manifest = package.join("challenge.yml");
    tokio::fs::write(&manifest,
        "name: Corrected title\ntype: StaticAttachment\nflagSolveMode: Any\nflags: [replacement]\noriginalScore: 1200\ndescription: Updated instructions\nhints: [new hint]\n")
        .await.unwrap();
    tokio::fs::write(package.join("dist/README.txt"), "Updated handout")
        .await
        .unwrap();
    let source = format!("binding/{}/event/live_halves/challenge.yml", f.binding.id);
    let result = import_repository_snapshot_manifest(
        &f.state,
        f.game.id,
        &manifest,
        f.scan_policy().await,
        f.binding.id,
        &source,
    )
    .await
    .unwrap();
    assert_eq!(result.challenge_id, cid);
    assert!(!result.grading_update_deferred && result.attachment_synced);
    let partial = board(&f, true).await;
    let item = partial.items.iter().find(|item| item.id == team).unwrap();
    assert_eq!((item.score, item.solved_count), (600, 0));
    assert_eq!(
        crate::services::static_flags::player_progress(
            f.state.pg(),
            ParticipationId(part),
            ChallengeId(cid)
        )
        .await
        .unwrap()
        .completed(),
        1
    );
    let obsolete = attempt(&f, &user, cid, "fixture{live_halves_2}")
        .await
        .unwrap();
    assert_eq!(
        verdict(&f, obsolete).await,
        AnswerResult::WrongAnswer as i16
    );
    sqlx::query(r#"UPDATE "Games" SET freeze_time_utc=clock_timestamp() WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    let full = attempt(&f, &user, cid, "replacement").await.unwrap();
    assert_eq!(verdict(&f, full).await, AnswerResult::Accepted as i16);
    let completed = board(&f, true).await;
    let item = completed.items.iter().find(|item| item.id == team).unwrap();
    assert_eq!((item.score, item.solved_count), (1200, 1));
    let frozen = board(&f, false).await;
    let item = frozen.items.iter().find(|item| item.id == team).unwrap();
    assert_eq!((item.score, item.solved_count), (600, 0));
    for (public, expected) in [(true, (0.5, 0)), (false, (1.0, 1))] {
        let counts = crate::services::static_flags::effective_counts(
            f.state.pg(),
            &[GameId(f.game.id)],
            public,
        )
        .await
        .unwrap();
        assert_eq!(counts[&cid], expected);
    }
    assert_eq!(verdict(&f, first).await, AnswerResult::Partial as i16);
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn binding_regrades_all_teams_and_preserves_earned_keys_and_first_solves() {
    use super::super::{import_repository_snapshot_manifest, ImportPolicy};
    use crate::utils::enums::ScoreCurve;
    let f = repository_fixture().await;
    let cid = challenge(&f, "regrade", FlagSolveMode::Any, 1).await;
    let (a, team_a, part_a) = actor(&f, "regrade_a").await;
    let (b, team_b, part_b) = actor(&f, "regrade_b").await;
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour' WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    let first = attempt(&f, &a, cid, "fixture{regrade_1}").await.unwrap();
    assert_eq!(verdict(&f, first).await, AnswerResult::Accepted as i16);
    let path = f
        .root
        .join("repos")
        .join(f.binding.id.to_string())
        .join("event/regrade/challenge.yml");
    let source = format!("binding/{}/event/regrade/challenge.yml", f.binding.id);
    let policy = f.scan_policy().await;
    let rescan = |input: &str, policy| {
        std::fs::write(
            &path,
            format!("name: Regraded\ntype: StaticAttachment\n{input}\n"),
        )
        .unwrap();
        import_repository_snapshot_manifest(
            &f.state,
            f.game.id,
            &path,
            policy,
            f.binding.id,
            &source,
        )
    };
    let update = "score: 800\nminScoreRate: 1\ndifficulty: 3\nscoreCurve: Linear\ndisableBloodBonus: false\nsubmissionLimit: 8\nflagSolveMode: Required\nflags: [alpha, bravo]";
    for _ in 0..2 {
        let result = rescan(update, policy).await.unwrap();
        assert!(!result.grading_update_deferred && !result.created && !result.build_queued);
        assert_eq!(result.challenge_id, cid);
    }
    let wrong = attempt(&f, &b, cid, "fixture{regrade_1}").await.unwrap();
    assert_eq!(verdict(&f, wrong).await, AnswerResult::WrongAnswer as i16);
    let partial = attempt(&f, &b, cid, "alpha").await.unwrap();
    assert_eq!(verdict(&f, partial).await, AnswerResult::Partial as i16);
    let standings = board(&f, true).await;
    assert_eq!(
        standings
            .items
            .iter()
            .find(|i| i.id == team_a)
            .unwrap()
            .score,
        800
    );
    assert_eq!(
        standings
            .items
            .iter()
            .find(|i| i.id == team_b)
            .unwrap()
            .score,
        400
    );
    let details = |part| {
        crate::services::static_flags::player_progress(
            f.state.pg(),
            ParticipationId(part),
            ChallengeId(cid),
        )
    };
    assert!(details(part_a).await.unwrap().is_complete());
    let ImportPolicy::BindingScan {
        owner,
        attempt: lease,
        ..
    } = policy
    else {
        unreachable!()
    };
    let manual = ImportPolicy::BindingScan {
        owner,
        attempt: lease,
        manual: true,
    };
    // Adding a new phase cannot dilute credit already earned. A repeated key
    // cannot count twice, even if the rest of the list changes.
    assert!(
        !rescan("originalScore: 600\nflags: [alpha, charlie, delta]", manual)
            .await
            .unwrap()
            .grading_update_deferred
    );
    let duplicate = attempt(&f, &b, cid, "alpha").await.unwrap();
    assert_eq!(verdict(&f, duplicate).await, AnswerResult::Partial as i16);
    assert_eq!(details(part_b).await.unwrap().fraction(), 0.5);
    for invalid in [
        "originalScore: -1\nflags: [bad]",
        "flags: []",
        "score: 10\noriginalScore: 20",
    ] {
        assert!(rescan(invalid, manual).await.is_err());
    }
    rescan("description: Just text", manual).await.unwrap();
    let settings: (i32, f64, f64, i16, bool, i32, i16) = sqlx::query_as(
        r#"SELECT original_score,min_score_rate,difficulty,score_curve,disable_blood_bonus,
                  submission_limit,flag_solve_mode FROM "GameChallenges" WHERE id=$1"#,
    )
    .bind(cid)
    .fetch_one(f.state.pg())
    .await
    .unwrap();
    assert_eq!(
        settings,
        (
            600,
            1.0,
            3.0,
            ScoreCurve::Linear as i16,
            false,
            8,
            FlagSolveMode::Required as i16
        )
    );
    let final_answer = attempt(&f, &b, cid, "charlie").await.unwrap();
    assert_eq!(
        verdict(&f, final_answer).await,
        AnswerResult::Accepted as i16
    );
    let replay = attempt(&f, &a, cid, "delta").await.unwrap();
    assert_eq!(verdict(&f, replay).await, AnswerResult::Accepted as i16);
    let standings = board(&f, true).await;
    for team in [team_a, team_b] {
        let item = standings.items.iter().find(|i| i.id == team).unwrap();
        assert_eq!((item.score, item.solved_count), (600, 1));
    }
    let renewed = f.scan_policy().await;
    assert!(rescan("score: 20\nflags: [obsolete]", manual)
        .await
        .is_err());
    rescan(
        "score: 1000\nminScoreRate: 0.5\ndifficulty: 2\nflagSolveMode: Any",
        renewed,
    )
    .await
    .unwrap();
    // Two full solves with Linear decay and a 50% floor are worth 750 each.
    let standings = board(&f, true).await;
    for team in [team_a, team_b] {
        let item = standings.items.iter().find(|i| i.id == team).unwrap();
        assert_eq!((item.score, item.solved_count), (750, 1));
    }
    let counts =
        crate::services::static_flags::effective_counts(f.state.pg(), &[GameId(f.game.id)], false)
            .await
            .unwrap();
    assert_eq!(counts[&cid], (2.0, 2));
    let solves: Vec<i32> = sqlx::query_scalar(
        r#"SELECT submission_id FROM "FirstSolves" WHERE challenge_id=$1 ORDER BY submission_id"#,
    )
    .bind(cid)
    .fetch_all(f.state.pg())
    .await
    .unwrap();
    assert_eq!(solves, vec![first, final_answer]);
    assert_eq!(verdict(&f, partial).await, AnswerResult::Partial as i16);
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn reducing_required_flags_keeps_credit_without_awarding_a_synthetic_solve() {
    let f = repository_fixture().await;
    let cid = challenge(&f, "smaller", FlagSolveMode::Required, 3).await;
    let (user, team, _) = actor(&f, "smaller_team").await;
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour' WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    let prior = attempt(&f, &user, cid, "fixture{smaller_1}").await.unwrap();
    let path = f
        .root
        .join("repos")
        .join(f.binding.id.to_string())
        .join("event/smaller/challenge.yml");
    tokio::fs::write(
        &path,
        "name: Shorter\ntype: StaticAttachment\nflags: [new_answer]\n",
    )
    .await
    .unwrap();
    let source = format!("binding/{}/event/smaller/challenge.yml", f.binding.id);
    super::super::import_repository_snapshot_manifest(
        &f.state,
        f.game.id,
        &path,
        f.scan_policy().await,
        f.binding.id,
        &source,
    )
    .await
    .unwrap();
    let before = board(&f, true).await;
    let item = before.items.iter().find(|item| item.id == team).unwrap();
    assert_eq!((item.score, item.solved_count), (333, 0));
    let new = attempt(&f, &user, cid, "new_answer").await.unwrap();
    assert_eq!(verdict(&f, prior).await, AnswerResult::Partial as i16);
    assert_eq!(verdict(&f, new).await, AnswerResult::Accepted as i16);
    let after = board(&f, true).await;
    let item = after.items.iter().find(|item| item.id == team).unwrap();
    assert_eq!((item.score, item.solved_count), (1000, 1));
    drop(f.state);
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn multi_flag_submissions_scores_duplicates_and_freeze() {
    let f = repository_fixture().await;
    // Reapplying the registered migration must preserve all existing rows.
    sqlx::raw_sql(crate::migrations::m0404_static_flag_progress::UP_SQL)
        .execute(f.state.pg())
        .await
        .unwrap();
    let halves = challenge(&f, "halves", FlagSolveMode::Required, 2).await;
    let thirds = challenge(&f, "thirds", FlagSolveMode::Required, 3).await;
    let any_two = challenge(&f, "any_two", FlagSolveMode::Any, 2).await;
    let any_three = challenge(&f, "any_three", FlagSolveMode::Any, 3).await;
    let deadline = challenge(&f, "deadline", FlagSolveMode::Required, 2).await;
    // Exercise StaticContainer's normal submit route without launching a runtime.
    sqlx::query(r#"UPDATE "GameChallenges" SET "Type"=1 WHERE id=$1"#)
        .bind(thirds)
        .execute(f.state.pg())
        .await
        .unwrap();
    let (a, team_a, part_a) = actor(&f, "alpha").await;
    let (b, team_b, _) = actor(&f, "bravo").await;
    let (c, _, _) = actor(&f, "charlie").await;
    assert!(
        attempt(&f, &a, halves, "fixture{halves_1}").await.is_err(),
        "pre-start submit denied"
    );
    sqlx::query(r#"UPDATE "Games" SET start_time_utc=now()-interval '1 hour' WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);

    let first = attempt(&f, &a, halves, "fixture{halves_1}").await.unwrap();
    assert_eq!(verdict(&f, first).await, AnswerResult::Partial as i16);
    let partial = board(&f, true).await;
    let item = partial.items.iter().find(|i| i.id == team_a).unwrap();
    assert_eq!((item.score, item.solved_count), (500, 0));
    assert_eq!(
        item.solved_challenges[0].submission_type,
        SubmissionType::Partial
    );
    assert!(partial
        .challenges
        .values()
        .flatten()
        .find(|c| c.id == halves)
        .unwrap()
        .bloods
        .is_empty());
    let (d1, d2) = tokio::join!(
        attempt(&f, &a, halves, "fixture{halves_1}"),
        attempt(&f, &a, halves, "fixture{halves_1}")
    );
    assert_eq!(verdict(&f, d1.unwrap()).await, AnswerResult::Partial as i16);
    assert_eq!(verdict(&f, d2.unwrap()).await, AnswerResult::Partial as i16);
    assert_eq!(
        crate::services::static_flags::player_progress(
            f.state.pg(),
            ParticipationId(part_a),
            ChallengeId(halves)
        )
        .await
        .unwrap()
        .completed(),
        1
    );

    // 1/2 + 2/2 + 1/2 = exactly 2 effective solves, one full solve.
    let (b1, b2) = tokio::join!(
        attempt(&f, &b, halves, "fixture{halves_1}"),
        attempt(&f, &b, halves, "fixture{halves_2}")
    );
    let statuses = [
        verdict(&f, b1.unwrap()).await,
        verdict(&f, b2.unwrap()).await,
    ];
    assert!(statuses.contains(&(AnswerResult::Partial as i16)));
    assert!(statuses.contains(&(AnswerResult::Accepted as i16)));
    attempt(&f, &c, halves, "fixture{halves_1}").await.unwrap();
    let counts =
        crate::services::static_flags::effective_counts(f.state.pg(), &[GameId(f.game.id)], false)
            .await
            .unwrap();
    assert_eq!(counts[&halves], (2.0, 1));
    let current = board(&f, true).await;
    let worth = current
        .challenges
        .values()
        .flatten()
        .find(|c| c.id == halves)
        .unwrap();
    assert_eq!(worth.score, 820);
    assert_eq!(worth.solved, 1);
    assert_eq!(
        current.items.iter().find(|i| i.id == team_a).unwrap().score,
        410
    );
    assert_eq!(
        current.items.iter().find(|i| i.id == team_b).unwrap().score,
        820
    );
    assert_eq!(worth.bloods[0].id, team_b);
    let timeline = current.timelines[0]["teams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == team_b)
        .unwrap();
    let steps = timeline["items"].as_array().unwrap();
    assert_eq!(steps.len(), 2);
    assert_eq!(steps[0]["score"], 410);
    assert_eq!(steps[1]["score"], 820);

    // Standalone uploads do not have the binding scan's lease or live-edit authority.
    let manifest = f
        .root
        .join("repos")
        .join(f.binding.id.to_string())
        .join("event/halves/challenge.yml");
    tokio::fs::write(&manifest,"name: halves\ntype: StaticAttachment\nflagSolveMode: Any\nflags: ['fixture{halves_1}', 'fixture{halves_2}']\n").await.unwrap();
    let synchronized = super::import_with_game_lock(&f.state, f.game.id, &manifest)
        .await
        .unwrap();
    assert!(synchronized.grading_update_deferred);
    let retained: i16 =
        sqlx::query_scalar(r#"SELECT flag_solve_mode FROM "GameChallenges" WHERE id=$1"#)
            .bind(halves)
            .fetch_one(f.state.pg())
            .await
            .unwrap();
    assert_eq!(retained, FlagSolveMode::Required as i16);

    // The freeze snapshot retains alpha's first half even after full completion.
    sqlx::query(r#"UPDATE "Games" SET freeze_time_utc=clock_timestamp() WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    attempt(&f, &a, halves, "fixture{halves_2}").await.unwrap();
    let frozen = board(&f, false).await;
    assert_eq!(
        frozen.items.iter().find(|i| i.id == team_a).unwrap().score,
        410
    );
    assert_eq!(
        frozen
            .items
            .iter()
            .find(|i| i.id == team_a)
            .unwrap()
            .solved_count,
        0
    );
    assert_eq!(
        board(&f, true)
            .await
            .items
            .iter()
            .find(|i| i.id == team_a)
            .unwrap()
            .solved_count,
        1
    );

    for (cid, name, count) in [
        (thirds, "thirds", 3),
        (any_two, "any_two", 2),
        (any_three, "any_three", 3),
    ] {
        for phase in 1..=count {
            let id = attempt(&f, &a, cid, &format!("fixture{{{name}_{phase}}}"))
                .await
                .unwrap();
            assert_eq!(
                verdict(&f, id).await,
                if cid == thirds && phase < count {
                    AnswerResult::Partial as i16
                } else {
                    AnswerResult::Accepted as i16
                }
            );
            let value = board(&f, true).await;
            let cell = value
                .items
                .iter()
                .find(|i| i.id == team_a)
                .unwrap()
                .solved_challenges
                .iter()
                .find(|i| i.id == cid)
                .unwrap();
            assert_eq!(
                cell.score,
                if cid == thirds {
                    1000 * phase / 3
                } else {
                    1000
                }
            );
        }
    }
    let wrong = attempt(&f, &a, thirds, "fixture{not_listed}")
        .await
        .unwrap();
    assert_eq!(verdict(&f, wrong).await, AnswerResult::WrongAnswer as i16);
    let completed: i64 =
        sqlx::query_scalar(r#"SELECT COUNT(*) FROM "FirstSolves" WHERE challenge_id=$1"#)
            .bind(thirds)
            .fetch_one(f.state.pg())
            .await
            .unwrap();
    assert_eq!(completed, 1);
    attempt(&f, &a, deadline, "fixture{deadline_1}")
        .await
        .unwrap();
    sqlx::query(r#"UPDATE "GameChallenges" SET deadline_utc=clock_timestamp() WHERE id=$1"#)
        .bind(deadline)
        .execute(f.state.pg())
        .await
        .unwrap();
    // Practice accepts the late second phase, but official credit retains only
    // the distinct answer received before the challenge deadline.
    attempt(&f, &a, deadline, "fixture{deadline_2}")
        .await
        .unwrap();
    let deadline_board = board(&f, true).await;
    let cell = deadline_board
        .items
        .iter()
        .find(|row| row.id == team_a)
        .unwrap()
        .solved_challenges
        .iter()
        .find(|cell| cell.id == deadline)
        .unwrap();
    assert_eq!(cell.score, 500);
    assert_eq!(cell.submission_type, SubmissionType::Partial);
    assert_eq!(cell.flag_progress.unwrap().completed(), 1);
    assert_permission_and_time_boundaries(&f, &a, team_a, part_a, halves, thirds).await;
    f.test_db.close().await;
    tokio::fs::remove_dir_all(f.root).await.unwrap();
}

async fn assert_permission_and_time_boundaries(
    f: &RepositoryFixture,
    user: &CurrentUser,
    team: i32,
    part: i32,
    halves: i32,
    thirds: i32,
) {
    use crate::utils::enums::GamePermission;
    let division: i32 = sqlx::query_scalar(r#"INSERT INTO "Divisions" (game_id,name,default_permissions) VALUES ($1,'scoring boundary',$2) RETURNING id"#)
        .bind(f.game.id).bind(GamePermission::ALL & !GamePermission::AFFECT_DYNAMIC_SCORE).fetch_one(f.state.pg()).await.unwrap();
    sqlx::query(r#"UPDATE "Participations" SET division_id=$2 WHERE id=$1"#)
        .bind(part)
        .bind(division)
        .execute(f.state.pg())
        .await
        .unwrap();
    let counts =
        crate::services::static_flags::effective_counts(f.state.pg(), &[GameId(f.game.id)], false)
            .await
            .unwrap();
    assert_eq!(
        counts[&halves],
        (1.5, 1),
        "GET_SCORE does not imply decay eligibility"
    );
    let scoring = board(f, true).await;
    assert!(
        scoring
            .items
            .iter()
            .find(|row| row.id == team)
            .unwrap()
            .score
            > 0
    );
    sqlx::query(r#"UPDATE "Divisions" SET default_permissions=$2 WHERE id=$1"#)
        .bind(division)
        .bind(GamePermission::ALL & !GamePermission::GET_SCORE)
        .execute(f.state.pg())
        .await
        .unwrap();
    let counts =
        crate::services::static_flags::effective_counts(f.state.pg(), &[GameId(f.game.id)], false)
            .await
            .unwrap();
    assert_eq!(
        counts[&halves],
        (2.5, 2),
        "decay eligibility does not imply GET_SCORE"
    );
    assert_eq!(
        board(f, true)
            .await
            .items
            .iter()
            .find(|row| row.id == team)
            .unwrap()
            .score,
        0
    );
    sqlx::query(r#"UPDATE "Divisions" SET default_permissions=0 WHERE id=$1"#)
        .bind(division)
        .execute(f.state.pg())
        .await
        .unwrap();
    assert!(
        attempt(f, user, thirds, "fixture{thirds_1}").await.is_err(),
        "wrong division denied"
    );
    sqlx::query(r#"UPDATE "Participations" SET division_id=NULL,status=0 WHERE id=$1"#)
        .bind(part)
        .execute(f.state.pg())
        .await
        .unwrap();
    assert!(
        attempt(f, user, thirds, "fixture{thirds_1}").await.is_err(),
        "pending participation denied"
    );
    sqlx::query(r#"UPDATE "Participations" SET status=2 WHERE id=$1"#)
        .bind(part)
        .execute(f.state.pg())
        .await
        .unwrap();
    assert!(
        attempt(f, user, thirds, "fixture{thirds_1}").await.is_err(),
        "rejected participation denied"
    );
    sqlx::query(r#"UPDATE "Participations" SET status=1 WHERE id=$1"#)
        .bind(part)
        .execute(f.state.pg())
        .await
        .unwrap();
    let outsider = CurrentUser {
        id: Uuid::new_v4(),
        ..user.clone()
    };
    assert!(
        attempt(f, &outsider, thirds, "fixture{thirds_1}")
            .await
            .is_err(),
        "nonmember denied"
    );
    sqlx::query(r#"UPDATE "Games" SET hidden=true WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    // Hiding removes discovery; it does not revoke an already accepted member.
    assert!(attempt(f, user, thirds, "fixture{thirds_1}").await.is_ok());
    sqlx::query(r#"UPDATE "Games" SET hidden=false,practice_mode=false WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    sqlx::query(
        r#"UPDATE "GameChallenges" SET deadline_utc=now()-interval '1 minute' WHERE id=$1"#,
    )
    .bind(thirds)
    .execute(f.state.pg())
    .await
    .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    assert!(
        attempt(f, user, thirds, "fixture{thirds_1}").await.is_err(),
        "expired deadline denied"
    );
    let counts =
        crate::services::static_flags::effective_counts(f.state.pg(), &[GameId(f.game.id)], false)
            .await
            .unwrap();
    assert!(
        !counts.contains_key(&thirds),
        "post-deadline evidence excluded"
    );
    assert!(!board(f, true)
        .await
        .items
        .iter()
        .find(|row| row.id == team)
        .unwrap()
        .solved_challenges
        .iter()
        .any(|cell| cell.id == thirds));
    sqlx::query(r#"UPDATE "Games" SET freeze_time_utc=NULL,end_time_utc=now()-interval '1 minute' WHERE id=$1"#)
        .bind(f.game.id)
        .execute(f.state.pg())
        .await
        .unwrap();
    crate::controllers::game::invalidate_game_row_cache(f.game.id);
    assert!(
        attempt(f, user, halves, "fixture{halves_1}").await.is_err(),
        "closed event denied"
    );
}
