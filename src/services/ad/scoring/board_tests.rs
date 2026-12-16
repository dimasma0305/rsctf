use super::*;

#[test]
fn event_end_caps_monitor_and_public_evidence() {
    let end = Utc::now();
    let freeze = end - chrono::Duration::minutes(30);
    assert_eq!(
        scoreboard_evidence_cutoff(Some(freeze), end, end, false),
        Some(end)
    );
    assert_eq!(
        scoreboard_evidence_cutoff(Some(freeze), end, end, true),
        Some(end)
    );
    assert_eq!(
        scoreboard_evidence_cutoff(Some(freeze), end, end - chrono::Duration::hours(1), true),
        None
    );
}

#[test]
fn negative_database_counts_saturate_at_zero() {
    assert_eq!(count(-1), 0);
    assert_eq!(count(7), 7);
}

#[test]
fn detail_limit_stays_small_and_nonzero() {
    assert!((1..=3).contains(&TEAM_DETAIL_EPOCH_LIMIT));
}

fn rank_row(
    participation_id: i32,
    settled_total: f64,
    projected_total: f64,
    offense_rate: f64,
    defense_rate: f64,
    sla_rate: f64,
) -> AdTeamScore {
    AdTeamScore {
        rank: 0,
        participation_id,
        team_id: participation_id,
        team_name: format!("team-{participation_id}"),
        division: None,
        settled_total,
        projected_total,
        offense_rate,
        defense_rate,
        sla_rate,
        services: Vec::new(),
        epochs: Vec::new(),
    }
}

#[test]
fn ordinal_rank_uses_settled_projection_rates_then_id() {
    let mut rows = vec![
        rank_row(2, 50.0, 60.0, 0.8, 0.8, 0.8),
        rank_row(4, 50.0, 60.0, 0.8, 0.9, 0.8),
        rank_row(6, 50.0, 61.0, 0.1, 0.1, 0.1),
        rank_row(1, 50.0, 60.0, 0.8, 0.8, 0.8),
        rank_row(7, 51.0, 0.0, 0.0, 0.0, 0.0),
        rank_row(3, 50.0, 60.0, 0.8, 0.8, 0.9),
        rank_row(5, 50.0, 60.0, 0.9, 0.1, 0.1),
    ];

    sort_and_rank_team_rows(&mut rows);

    assert_eq!(
        rows.iter()
            .map(|row| row.participation_id)
            .collect::<Vec<_>>(),
        [7, 6, 5, 4, 3, 1, 2]
    );
    assert_eq!(
        rows.iter().map(|row| row.rank).collect::<Vec<_>>(),
        [1, 2, 3, 4, 5, 6, 7]
    );
}

#[test]
fn projected_rates_fractionally_weight_a_short_tail() {
    let service = |offense_rate| ScoredService {
        challenge_id: 1,
        capture_count: 0,
        offense_rate,
        defense_rate: 0.0,
        sla_rate: 0.0,
        service_weight: 1.0,
        local_points: 0.0,
    };
    let epochs = vec![
        ScoredEpoch {
            summary: AdEpochScore {
                epoch: 1,
                points: 0.0,
                epoch_weight: 1.0,
                finalized: true,
            },
            services: vec![service(0.0)],
        },
        ScoredEpoch {
            summary: AdEpochScore {
                epoch: 2,
                points: 0.0,
                epoch_weight: 0.25,
                finalized: false,
            },
            services: vec![service(1.0)],
        },
    ];
    assert!((projected_rate(&epochs, |row| row.offense_rate) - 0.2).abs() < 1e-9);
}

#[test]
fn challenge_contributions_reconcile_with_unequal_weights_and_partial_tail() {
    let epoch = ScoredEpoch {
        summary: AdEpochScore {
            epoch: 2,
            points: 52.0,
            epoch_weight: 0.25,
            finalized: false,
        },
        services: vec![
            ScoredService {
                challenge_id: 1,
                capture_count: 2,
                offense_rate: 0.4,
                defense_rate: 0.8,
                sla_rate: 1.0,
                service_weight: 0.8,
                local_points: 40.0,
            },
            ScoredService {
                challenge_id: 2,
                capture_count: 3,
                offense_rate: 0.9,
                defense_rate: 0.7,
                sla_rate: 1.0,
                service_weight: 1.2,
                local_points: 60.0,
            },
        ],
    };
    let historical = |challenge_id, contribution| ServiceRollupRow {
        participation_id: 1,
        challenge_id,
        cumulative_points_numerator: contribution,
        cumulative_epoch_weight: 1.0,
        cumulative_offense_numerator: 0.5,
        cumulative_defense_numerator: 0.5,
        cumulative_sla_numerator: 1.0,
        cumulative_capture_count: 4,
    };
    let left = merge_service_detail(
        1,
        Some(&historical(1, 20.0)),
        std::slice::from_ref(&epoch),
        None,
    );
    let right = merge_service_detail(2, Some(&historical(2, 30.0)), &[epoch], None);

    assert!((left.settled_points + right.settled_points - 50.0).abs() < 1e-12);
    let expected_projected = (50.0 + 52.0 * 0.25) / 1.25;
    assert!((left.projected_points + right.projected_points - expected_projected).abs() < 1e-12);
    assert_eq!(left.capture_count + right.capture_count, 13);
}

#[test]
fn five_hundred_team_ten_service_payload_stays_bounded() {
    const SERVICE_COUNT: i32 = 10;
    let teams = (1..=500)
        .map(|id| AdTeamScore {
            rank: id,
            participation_id: id,
            team_id: id,
            team_name: format!("Team {id:03}"),
            division: Some(format!("Division {}", id % 4)),
            settled_total: 50.0,
            projected_total: 55.0,
            offense_rate: 0.5,
            defense_rate: 0.6,
            sla_rate: 0.9,
            services: (1..=SERVICE_COUNT)
                .map(|challenge_id| AdServiceScore {
                    challenge_id,
                    settled_points: 50.0 / f64::from(SERVICE_COUNT),
                    projected_points: 55.0 / f64::from(SERVICE_COUNT),
                    settled_local_points: 50.0,
                    projected_local_points: 55.0,
                    offense_rate: 0.5,
                    defense_rate: 0.6,
                    sla_rate: 0.9,
                    capture_count: 10,
                    last_check_status: Some("Ok".to_string()),
                })
                .collect(),
            epochs: (1..=TEAM_DETAIL_EPOCH_LIMIT)
                .map(|epoch| AdEpochScore {
                    epoch: epoch as i32,
                    points: 55.0,
                    epoch_weight: 1.0,
                    finalized: true,
                })
                .collect(),
        })
        .collect();
    let board = AdScoreboard {
        epoch_ticks: 8,
        start_round: Some(1),
        started: true,
        fully_settled: false,
        current_epoch: 3,
        latest_round: 24,
        current_round_ends_at: None,
        scoring_paused: false,
        scoring_paused_at: None,
        tick_seconds: 60,
        is_frozen_view: false,
        freeze: None,
        challenges: (1..=SERVICE_COUNT)
            .map(|challenge_id| AdScoreboardChallenge {
                challenge_id,
                title: format!("Service {challenge_id}"),
                category: ChallengeCategory::Web,
                service_weight: 1.0,
                settled_field_best: 50.0,
                projected_field_best: 55.0,
                settled_multiplier: 2.0,
                projected_multiplier: 100.0 / 55.0,
            })
            .collect(),
        detail_epoch_limit: TEAM_DETAIL_EPOCH_LIMIT,
        max_field_best_multiplier: crate::utils::scoring::MAX_FIELD_BEST_MULTIPLIER,
        evidence: AdEvidenceStatus::default(),
        teams,
        generated_at: Utc::now(),
    };
    let bytes = serde_json::to_vec(&board).expect("serialize board");
    assert!(
        bytes.len() < 2 * 1024 * 1024,
        "500-team, {SERVICE_COUNT}-service board is {} bytes",
        bytes.len()
    );
}

#[tokio::test]
#[ignore = "requires disposable PostgreSQL"]
async fn board_pause_clock_is_public_only_while_live_and_unfrozen() {
    let fixture = super::super::test_fixture::ad_scoring_fixture().await;
    let now = Utc::now();
    sqlx::query(
        r#"UPDATE "Games" SET ad_scoring_paused = TRUE, ad_scoring_paused_at = $2,
                 end_time_utc = $2 + interval '1 hour', freeze_time_utc = $2 + interval '1 minute'
           WHERE id = $1"#,
    )
    .bind(fixture.game_id)
    .bind(now)
    .execute(&fixture.pool)
    .await
    .expect("pause the fixture event");

    for (minutes, paused) in [(0, true), (2, false), (61, false)] {
        let board = build_ad_scoreboard(
            &fixture.pool,
            fixture.game_id,
            false,
            now + chrono::Duration::minutes(minutes),
        )
        .await
        .expect("read public standings");
        let wire = serde_json::to_value(board).expect("serialize pause clock");
        assert_eq!(wire["scoringPaused"], paused);
        assert_eq!(
            wire["scoringPausedAt"].as_i64(),
            paused.then_some(now.timestamp_millis())
        );
    }
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires a migrated Postgres with an A&D game"]
async fn database_board_is_finite_bounded_and_serializable() {
    let fixture = super::super::test_fixture::ad_scoring_fixture().await;
    let board = build_ad_scoreboard(&fixture.pool, fixture.game_id, false, Utc::now())
        .await
        .expect("build official board");

    assert!(board.teams.iter().all(|team| {
        let settled_services = team
            .services
            .iter()
            .map(|service| service.settled_points)
            .sum::<f64>();
        let projected_services = team
            .services
            .iter()
            .map(|service| service.projected_points)
            .sum::<f64>();
        team.epochs.len() <= TEAM_DETAIL_EPOCH_LIMIT
            && team.settled_total.is_finite()
            && (0.0..=100.0).contains(&team.settled_total)
            && team.projected_total.is_finite()
            && (0.0..=100.0).contains(&team.projected_total)
            && [team.offense_rate, team.defense_rate, team.sla_rate]
                .into_iter()
                .all(|rate| rate.is_finite() && (0.0..=1.0).contains(&rate))
            && team.services.iter().all(|service| {
                service.settled_points.is_finite()
                    && service.projected_points.is_finite()
                    && service.capture_count < u64::MAX
                    && [service.offense_rate, service.defense_rate, service.sla_rate]
                        .into_iter()
                        .all(|rate| rate.is_finite() && (0.0..=1.0).contains(&rate))
            })
            && (settled_services - team.settled_total).abs() <= 1e-8
            && (projected_services - team.projected_total).abs() <= 1e-8
            && team.epochs.iter().all(|epoch| {
                epoch.points.is_finite()
                    && (0.0..=100.0).contains(&epoch.points)
                    && epoch.epoch_weight.is_finite()
                    && (0.0..=1.0).contains(&epoch.epoch_weight)
            })
    }));
    let bytes = serde_json::to_vec(&board).expect("serialize official board");
    let service_count = board
        .teams
        .iter()
        .map(|team| team.services.len())
        .sum::<usize>();
    let payload_budget = 64 * 1024 + board.teams.len() * 512 + service_count * 192;
    assert!(
        bytes.len() <= payload_budget,
        "official board is {} bytes for {} teams and {} services (budget {})",
        bytes.len(),
        board.teams.len(),
        service_count,
        payload_budget
    );

    sqlx::query(r#"UPDATE "Games" SET hidden = TRUE WHERE id = $1"#)
        .bind(fixture.game_id)
        .execute(&fixture.pool)
        .await
        .expect("make A&D fixture unlisted");
    assert!(
        ad_scoreboard_revision(&fixture.pool, fixture.game_id, false)
            .await
            .expect("read public revision")
            .is_some(),
        "unlisted events must retain their public standings by direct link"
    );
    assert!(
        ad_scoreboard_revision(&fixture.pool, fixture.game_id, true)
            .await
            .expect("read monitor revision")
            .is_some(),
        "a monitor could not fence a private A&D board build"
    );
    build_ad_scoreboard(&fixture.pool, fixture.game_id, false, Utc::now())
        .await
        .expect("spectator builds an unlisted A&D board");
    build_ad_scoreboard(&fixture.pool, fixture.game_id, true, Utc::now())
        .await
        .expect("monitor builds a private A&D board");
    sqlx::query(r#"UPDATE "Games" SET deletion_pending = TRUE WHERE id = $1"#)
        .bind(fixture.game_id)
        .execute(&fixture.pool)
        .await
        .unwrap();
    assert!(
        ad_scoreboard_revision(&fixture.pool, fixture.game_id, false)
            .await
            .unwrap()
            .is_none()
    );
    assert!(matches!(
        build_ad_scoreboard(&fixture.pool, fixture.game_id, false, Utc::now()).await,
        Err(AppError::NotFound(_))
    ));
    fixture.cleanup().await;
}

#[tokio::test]
#[ignore = "requires PostgreSQL via RSCTF_TEST_DATABASE_URL"]
async fn pending_epoch_opener_advances_clock_without_moving_scores() {
    let fixture = super::super::test_fixture::ad_scoring_fixture().await;
    let now = Utc::now() - chrono::Duration::minutes(2);
    let before = build_ad_scoreboard(&fixture.pool, fixture.game_id, false, now)
        .await
        .unwrap();
    assert_eq!(before.latest_round, 8);
    assert_eq!(before.teams.len(), 2);
    sqlx::raw_sql(
        r#"INSERT INTO "AdRounds" (id, game_id, number, start_time_utc, end_time_utc, finalized)
           VALUES (900109, 900001, 9, now() - interval '3 minutes', now() - interval '1 minute', FALSE);
           INSERT INTO "AdFlags"
             (id, round_id, team_service_id, flag, planted_at, checker_qualified, service_weight)
           SELECT 901090 + ordinal, 900109, 900040 + ordinal,
                  'flag{' || LPAD((90 + ordinal)::text, 32, '0') || '}',
                  now() - interval '3 minutes', ordinal = 1, 1.0
             FROM generate_series(1, 2) AS ordinal;
           INSERT INTO "AdCheckResults"
             (id, round_id, team_service_id, status, checked_at, sla_credit, flag_verified)
           VALUES (902091, 900109, 900041, 0, now() - interval '150 seconds', 1.0, TRUE),
                  (902092, 900109, 900042, 3, now() - interval '3 minutes', NULL, FALSE)"#,
    )
    .execute(&fixture.pool)
    .await
    .unwrap();
    let live = build_ad_scoreboard(&fixture.pool, fixture.game_id, false, now)
        .await
        .unwrap();
    assert_eq!(live.latest_round, 9);
    assert_eq!(live.current_epoch, 2);
    assert_eq!(live.teams.len(), 2);
    for (old, new) in before.teams.iter().zip(&live.teams) {
        assert_eq!((old.team_id, old.rank), (new.team_id, new.rank));
        close(new.sla_rate, 1.0);
        close(new.services[0].sla_rate, 1.0);
        close(old.projected_total, new.projected_total);
        close(old.settled_total, new.settled_total);
    }
    fixture.cleanup().await;
}

fn normalized_service(
    challenge_id: i32,
    settled_local: f64,
    projected_local: f64,
    weight: f64,
) -> AdServiceScore {
    AdServiceScore {
        challenge_id,
        // Contributions as the rollups store them: local × w / Σw with Σw = 2.
        settled_points: settled_local * weight / 2.0,
        projected_points: projected_local * weight / 2.0,
        settled_local_points: 0.0,
        projected_local_points: 0.0,
        offense_rate: 0.5,
        defense_rate: 0.5,
        sla_rate: 1.0,
        capture_count: 1,
        last_check_status: None,
    }
}

fn board_challenge(challenge_id: i32, weight: f64) -> AdScoreboardChallenge {
    AdScoreboardChallenge {
        challenge_id,
        title: format!("Service {challenge_id}"),
        category: ChallengeCategory::Web,
        service_weight: weight,
        settled_field_best: 0.0,
        projected_field_best: 0.0,
        settled_multiplier: 1.0,
        projected_multiplier: 1.0,
    }
}

fn close(left: f64, right: f64) {
    assert!(
        (left - right).abs() < 1e-9,
        "expected {left} to equal {right}"
    );
}

#[test]
fn field_best_normalization_rescales_contributions_and_totals() {
    let mut teams = vec![
        AdTeamScore {
            services: vec![
                normalized_service(1, 80.0, 80.0, 1.2),
                normalized_service(2, 10.0, 20.0, 0.8),
            ],
            ..rank_row(1, 0.0, 0.0, 0.5, 0.5, 1.0)
        },
        AdTeamScore {
            services: vec![
                normalized_service(1, 40.0, 40.0, 1.2),
                normalized_service(2, 5.0, 5.0, 0.8),
            ],
            ..rank_row(2, 0.0, 0.0, 0.5, 0.5, 1.0)
        },
    ];
    let mut challenges = vec![board_challenge(1, 1.2), board_challenge(2, 0.8)];

    apply_field_best_normalization(&mut teams, &mut challenges);

    // Service 1: field best 80 -> x1.25. Service 2: settled best 10 and
    // projected best 20 are both held at the 4x cap.
    close(challenges[0].settled_field_best, 80.0);
    close(challenges[0].settled_multiplier, 1.25);
    close(challenges[1].settled_field_best, 10.0);
    close(challenges[1].settled_multiplier, 4.0);
    close(challenges[1].projected_field_best, 20.0);
    close(challenges[1].projected_multiplier, 4.0);

    let leader = &teams[0];
    close(leader.services[0].settled_local_points, 80.0);
    close(leader.services[0].settled_points, 100.0 * 1.2 / 2.0);
    close(leader.services[1].settled_local_points, 10.0);
    close(leader.services[1].settled_points, 40.0 * 0.8 / 2.0);
    close(leader.settled_total, 60.0 + 16.0);
    close(leader.projected_total, 60.0 + 80.0 * 0.8 / 2.0);

    let runner_up = &teams[1];
    close(runner_up.services[0].settled_points, 50.0 * 1.2 / 2.0);
    close(runner_up.services[1].settled_points, 20.0 * 0.8 / 2.0);
    close(runner_up.settled_total, 30.0 + 8.0);
    let contribution_sum: f64 = runner_up
        .services
        .iter()
        .map(|service| service.settled_points)
        .sum();
    close(contribution_sum, runner_up.settled_total);
}

#[test]
fn field_best_normalization_leaves_an_empty_field_untouched() {
    let mut teams = vec![AdTeamScore {
        services: vec![normalized_service(1, 0.0, 0.0, 1.0)],
        ..rank_row(1, 0.0, 0.0, 0.0, 0.0, 0.0)
    }];
    let mut challenges = vec![board_challenge(1, 1.0), board_challenge(2, 1.0)];

    apply_field_best_normalization(&mut teams, &mut challenges);

    close(challenges[0].settled_multiplier, 1.0);
    close(challenges[1].settled_multiplier, 1.0);
    close(teams[0].settled_total, 0.0);
    close(teams[0].projected_total, 0.0);
}
