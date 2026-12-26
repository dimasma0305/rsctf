use super::*;

#[test]
fn normalization_is_absolute_and_scheme_independent() {
    assert_eq!(normalized_ratio_units(50, 100), 50 * SCORE_UNITS_PER_POINT);
    assert_eq!(
        normalized_ratio_units(500, 1_000),
        50 * SCORE_UNITS_PER_POINT
    );
    assert_eq!(normalized_ratio_units(75, 100), 75 * SCORE_UNITS_PER_POINT);
}

#[test]
fn normalization_is_bounded_and_rejects_invalid_denominators() {
    assert_eq!(normalized_ratio_units(150, 100), MAX_COMPONENT_UNITS);
    assert_eq!(normalized_ratio_units(-1, 100), 0);
    assert_eq!(normalized_ratio_units(10, 0), 0);
    assert_eq!(normalized_value_units(f64::NAN), 0);
    assert_eq!(normalized_value_units(-20.0), 0);
    assert_eq!(normalized_value_units(120.0), MAX_COMPONENT_UNITS);
}

#[test]
fn derived_cache_never_doubles_component_staleness() {
    let now = Utc::now();
    assert_eq!(combined_cache_ttl(now, now), COMBINED_SCOREBOARD_CACHE_TTL);
    assert_eq!(
        combined_cache_ttl(now - chrono::Duration::milliseconds(4_500), now),
        COMBINED_SCOREBOARD_MIN_CACHE_TTL
    );
    assert_eq!(
        combined_cache_ttl(now - chrono::Duration::seconds(30), now),
        COMBINED_SCOREBOARD_MIN_CACHE_TTL
    );
}

#[test]
fn challenge_budget_does_not_reuse_equal_weight_cache_entries() {
    assert_eq!(
        combined_cache_key(17, true),
        "_CombinedScoreBoardByChallenge_17"
    );
    assert_eq!(
        combined_cache_key(17, false),
        "_CombinedScoreBoardByChallengeFrozen_17"
    );
}

#[test]
fn format_weight_is_its_locked_share_of_challenges() {
    let counts = ModeChallengeCounts {
        jeopardy: 0,
        attack_defense: 1,
        koth: 2,
    };
    let uneven = CombinedModes::new(counts, counts.weights(None));
    assert!(!uneven.jeopardy.active);
    assert_eq!(uneven.jeopardy.challenge_count, 0);
    assert_eq!(uneven.jeopardy.weight, 0.0);
    assert_eq!(uneven.attack_defense.challenge_count, 1);
    assert!((uneven.attack_defense.weight - 1.0 / 3.0).abs() < f64::EPSILON);
    assert_eq!(uneven.koth.challenge_count, 2);
    assert!((uneven.koth.weight - 2.0 / 3.0).abs() < f64::EPSILON);
}

#[test]
fn overall_weights_keep_counts_and_apply_only_to_active_formats() {
    let counts = ModeChallengeCounts {
        jeopardy: 1,
        attack_defense: 3,
        koth: 0,
    };
    let custom = OverallWeights {
        jeopardy: 50,
        attack_defense: 50,
        koth: 0,
    };
    let scores = [100 * SCORE_UNITS_PER_POINT, 40 * SCORE_UNITS_PER_POINT, 0];
    let score = |weights: [i64; 3]| {
        score_from_units(challenge_weighted_mean_units(
            scores.into_iter().zip(weights),
            weights.iter().sum(),
        ))
    };
    assert_eq!(score(counts.weights(None)), 55.0);
    let weights = counts.weights(Some(custom));
    assert_eq!(score(weights), 70.0);
    let modes = CombinedModes::new(counts, weights);
    assert_eq!(modes.attack_defense.challenge_count, 3);
    assert_eq!(modes.attack_defense.weight, 0.5);
    assert!(!modes.koth.active);
    let three = OverallWeights {
        jeopardy: 20,
        attack_defense: 30,
        koth: 50,
    };
    assert_eq!(score(counts.weights(Some(three))), 64.0);
    assert_eq!(
        ModeChallengeCounts { koth: 1, ..counts }.weights(Some(three)),
        [20, 30, 50]
    );
    assert_eq!(
        ModeChallengeCounts {
            koth: 1,
            ..Default::default()
        }
        .weights(Some(custom)),
        [0, 0, 1]
    );
}

#[test]
fn one_ad_service_and_two_koth_hills_have_equal_challenge_budgets() {
    let score = challenge_weighted_mean_units(
        [
            (80 * SCORE_UNITS_PER_POINT, 1),
            (70 * SCORE_UNITS_PER_POINT, 2),
        ]
        .into_iter(),
        3,
    );
    assert!((score_from_units(score) - 73.3333).abs() < 0.0001);
    assert_eq!(
        challenge_weighted_mean_units([(73 * SCORE_UNITS_PER_POINT, 1)].into_iter(), 1),
        73 * SCORE_UNITS_PER_POINT
    );
}

#[test]
fn mode_counts_ignore_dynamic_jeopardy_values() {
    let challenge = |id, challenge_type, score| ChallengeInfo {
        id,
        title: id.to_string(),
        category: ChallengeCategory::Misc,
        challenge_type,
        score,
        solved: 0,
        deadline: None,
        bloods: Vec::new(),
        disable_blood_bonus: false,
    };
    let mut board = ScoreboardModel {
        update_time_utc: Utc::now(),
        blood_bonus: 0,
        timelines: Vec::new(),
        items: Vec::new(),
        divisions: Vec::new(),
        challenges: BTreeMap::from([(
            "Misc".to_owned(),
            vec![
                challenge(1, ChallengeType::StaticAttachment, 1_000),
                challenge(2, ChallengeType::AttackDefense, 0),
                challenge(3, ChallengeType::KingOfTheHill, 0),
                challenge(4, ChallengeType::KingOfTheHill, 0),
            ],
        )]),
        challenge_count: 4,
        freeze: None,
        is_frozen_view: false,
    };

    let before = ModeChallengeCounts::from_board(&board);
    board.challenges.get_mut("Misc").unwrap()[0].score = 250;
    let after = ModeChallengeCounts::from_board(&board);

    assert_eq!(before, after);
    assert_eq!(before.jeopardy, 1);
    assert_eq!(before.attack_defense, 1);
    assert_eq!(before.koth, 2);
}

#[test]
fn jeopardy_ceiling_honors_division_score_and_blood_permissions() {
    let bonus = (500_i64 << 20) | (250_i64 << 10) | 100_i64;
    let challenge = |id, score, disable_blood_bonus| ChallengeInfo {
        id,
        title: id.to_string(),
        category: ChallengeCategory::Misc,
        challenge_type: ChallengeType::StaticAttachment,
        score,
        solved: 0,
        deadline: None,
        bloods: Vec::new(),
        disable_blood_bonus,
    };
    let board = ScoreboardModel {
        update_time_utc: Utc::now(),
        blood_bonus: bonus,
        timelines: Vec::new(),
        items: Vec::new(),
        divisions: Vec::new(),
        challenges: BTreeMap::from([(
            "Misc".to_owned(),
            vec![challenge(1, 100, false), challenge(2, 50, true)],
        )]),
        challenge_count: 2,
        freeze: None,
        is_frozen_view: false,
    };
    let access = |defaults, overrides| DivisionAccess {
        name: String::new(),
        default_permissions: defaults,
        challenge_permissions: overrides,
    };
    let divisions = HashMap::from([
        (
            1,
            access(
                GamePermission::GET_SCORE | GamePermission::GET_BLOOD,
                HashMap::new(),
            ),
        ),
        (2, access(GamePermission::GET_SCORE, HashMap::new())),
        (
            3,
            access(
                GamePermission::GET_SCORE | GamePermission::GET_BLOOD,
                HashMap::from([(1, GamePermission::GET_SCORE)]),
            ),
        ),
    ]);
    let item = |division_id| ScoreboardItem {
        id: 1,
        name: String::new(),
        bio: None,
        division_id,
        avatar: None,
        score: 0,
        rank: 1,
        division_rank: division_id.map(|_| 1),
        last_submission_time: DateTime::<Utc>::MIN_UTC,
        solved_challenges: Vec::new(),
        solved_count: 0,
    };

    // Challenge 1 has a 50% first-blood ceiling; challenge 2 explicitly
    // disables blood, so its ceiling remains its 50-point base value.
    assert_eq!(
        jeopardy_attainable_points(&item(None), &board, &divisions),
        200
    );
    assert_eq!(
        jeopardy_attainable_points(&item(Some(1)), &board, &divisions),
        200
    );
    assert_eq!(
        jeopardy_attainable_points(&item(Some(2)), &board, &divisions),
        150
    );
    assert_eq!(
        jeopardy_attainable_points(&item(Some(3)), &board, &divisions),
        150
    );
    assert_eq!(
        jeopardy_attainable_points(&item(Some(404)), &board, &divisions),
        0
    );
}

fn rankable(id: i32, score: i64, projected: i64, division: Option<i32>) -> RankableItem {
    let inactive = || CombinedScoreComponent {
        active: false,
        score: 0.0,
        projected_score: 0.0,
        earned_points: None,
        attainable_points: None,
    };
    RankableItem {
        model: CombinedScoreboardItem {
            first_bloods: 0,
            id,
            name: id.to_string(),
            avatar: None,
            division_id: division,
            division: None,
            rank: 0,
            division_rank: None,
            score: score_from_units(score),
            projected_score: score_from_units(projected),
            components: CombinedScoreComponents {
                jeopardy: inactive(),
                attack_defense: inactive(),
                koth: inactive(),
            },
        },
        score_units: score,
        overall_eligible: true,
        division_eligible: division.is_some(),
    }
}

#[test]
fn ranking_uses_only_official_score_and_shares_exact_ties() {
    let mut rows = vec![
        rankable(8, 500, 700, Some(1)),
        rankable(2, 500, 700, Some(1)),
        rankable(4, 500, 800, Some(2)),
        rankable(9, 600, 600, Some(1)),
    ];
    rank_items(&mut rows);
    assert_eq!(
        rows.iter().map(|row| row.model.id).collect::<Vec<_>>(),
        [9, 2, 4, 8]
    );
    assert_eq!(
        rows.iter().map(|row| row.model.rank).collect::<Vec<_>>(),
        [1, 2, 2, 2]
    );
    assert_eq!(rows[0].model.division_rank, Some(1));
    assert_eq!(rows[1].model.division_rank, Some(2));
    assert_eq!(rows[3].model.division_rank, Some(2));
}

#[tokio::test]
async fn large_overall_board_uses_the_shared_precompressed_bundle() {
    use std::io::Read;

    let mut item = rankable(1, 500, 500, Some(1)).model;
    item.name = "A".repeat(8 * 1024);
    let model = CombinedScoreboardModel {
        individual_first_bloods: Vec::new(),
        generated_at: Utc::now(),
        freeze: None,
        is_frozen_view: false,
        fully_settled: true,
        overall_weights: None,
        modes: CombinedModes::new(
            ModeChallengeCounts {
                jeopardy: 1,
                attack_defense: 1,
                koth: 1,
            },
            [1, 1, 1],
        ),
        divisions: vec![CombinedDivision {
            id: 1,
            name: "Open".to_owned(),
        }],
        items: vec![item],
    };
    let raw = serde_json::to_vec(&model).unwrap();
    let bundle = encode_combined_scoreboard(&model).await.unwrap();
    assert!(bundle.cacheable);

    let mut headers = HeaderMap::new();
    headers.insert(header::ACCEPT_ENCODING, "gzip".parse().unwrap());
    let response = super::super::scoreboard_encoding::response(bundle.bytes, &headers).unwrap();
    assert_eq!(response.headers()[header::CONTENT_ENCODING], "gzip");
    assert_eq!(response.headers()[header::VARY], "Accept-Encoding");

    let encoded = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    assert!(encoded.len() < raw.len() / 10);
    let mut decoder = flate2::read::GzDecoder::new(encoded.as_ref());
    let mut decoded = Vec::new();
    decoder.read_to_end(&mut decoded).unwrap();
    assert_eq!(decoded, raw);
}
