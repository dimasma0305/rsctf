use super::*;

fn sample_board() -> ScoreboardModel {
    let time = Utc::now();
    let items = [
        (1, 105, SubmissionType::FirstBlood),
        (2, 103, SubmissionType::SecondBlood),
        (3, 101, SubmissionType::ThirdBlood),
        (4, 100, SubmissionType::Normal),
        (5, 50, SubmissionType::Partial),
        (6, 0, SubmissionType::Normal),
    ]
    .into_iter()
    .map(|(id, score, submission_type)| ScoreboardItem {
        id,
        name: format!("Team {id}"),
        bio: None,
        division_id: None,
        avatar: None,
        score: i64::from(score),
        rank: if id == 6 { 0 } else { id },
        division_rank: None,
        last_submission_time: time,
        solved_challenges: vec![ChallengeItem {
            flag_progress: None,
            id: 1,
            score,
            submission_type,
            user_name: None,
            time,
        }],
        solved_count: usize::from(submission_type != SubmissionType::Partial),
    })
    .collect();
    ScoreboardModel {
        update_time_utc: time,
        blood_bonus: (50 << 20) | (30 << 10) | 10,
        timelines: Vec::new(),
        items,
        divisions: Vec::new(),
        challenges: BTreeMap::from([(
            "Misc".to_owned(),
            vec![ChallengeInfo {
                id: 1,
                title: "Sample".into(),
                category: ChallengeCategory::Misc,
                challenge_type: ChallengeType::StaticAttachment,
                score: 100,
                solved: 5,
                deadline: None,
                bloods: Vec::new(),
                disable_blood_bonus: false,
            }],
        )]),
        challenge_count: 1,
        freeze: None,
        is_frozen_view: false,
    }
}

#[test]
fn preview_recomputes_attainable_points_and_ties_without_granting_ineligible_points(
) -> AppResult<()> {
    let board = sample_board();
    let counts = ModeChallengeCounts::from_board(&board);
    let changes = project_changes(board, |snapshot| {
        combine_scoreboards(None, None, snapshot, None, None, &HashMap::new(), counts)
    })?;
    let totals: Vec<_> = changes
        .iter()
        .map(|team| {
            (
                team.team_id,
                team.points,
                team.new_points,
                team.rank,
                team.new_rank,
            )
        })
        .collect();
    assert_eq!(
        totals,
        [
            (1, 105, 100, 1, 1),
            (2, 103, 100, 2, 1),
            (3, 101, 100, 3, 1),
            (4, 100, 100, 4, 1),
            (5, 50, 50, 5, 5),
            (6, 0, 0, 0, 0),
        ]
    );
    assert!(changes[..4]
        .iter()
        .all(|team| (team.new_overall - 100.0).abs() < 0.0001));
    assert!(changes[3].overall < changes[3].new_overall);
    assert!((changes[4].new_overall - 50.0).abs() < 0.0001);
    Ok(())
}

#[test]
fn zero_bonus_preserves_badges_and_is_idempotent() {
    let mut board = sample_board();
    let at = board.items[0].solved_challenges[0].time;
    remove_rewards(&mut board);
    remove_rewards(&mut board);
    assert_eq!(board.blood_bonus, 0);
    for (team, badge) in board.items.iter().zip([
        SubmissionType::FirstBlood,
        SubmissionType::SecondBlood,
        SubmissionType::ThirdBlood,
    ]) {
        let cell = &team.solved_challenges[0];
        assert_eq!((team.score, cell.score), (100, 100));
        assert_eq!((cell.submission_type, cell.time), (badge, at));
    }
}
