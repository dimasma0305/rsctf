WITH evidence AS (
    SELECT f.participation_id, f.challenge_id, s.submit_time_utc, TRUE solved, NULL::integer required
      FROM "FirstSolves" f
      JOIN "Submissions" s ON s.id=f.submission_id AND s.participation_id=f.participation_id AND s.challenge_id=f.challenge_id
      JOIN "GameChallenges" c ON c.id=f.challenge_id AND c.game_id=s.game_id
     WHERE c.game_id=ANY($1) AND s.status=1
    UNION ALL
    SELECT p.participation_id, p.challenge_id, s.submit_time_utc, FALSE, p.required_count
      FROM "StaticFlagProgress" p
      JOIN "Submissions" s ON s.id=p.submission_id AND s.participation_id=p.participation_id AND s.challenge_id=p.challenge_id
      JOIN "GameChallenges" c ON c.id=p.challenge_id AND c.game_id=s.game_id
     WHERE c.game_id=ANY($1) AND s.status=4
), progress AS (
    SELECT e.participation_id, e.challenge_id,
           CASE WHEN BOOL_OR(e.solved) THEN 1::numeric
                ELSE COUNT(*)::numeric / MIN(e.required) END AS fraction
      FROM evidence e
      JOIN "GameChallenges" c ON c.id=e.challenge_id AND c.is_enabled AND c.review_status=$2
      JOIN "Games" g ON g.id=c.game_id
      JOIN "Participations" p ON p.id=e.participation_id AND p.game_id=g.id AND p.status=$3
      LEFT JOIN "Divisions" d ON d.id=p.division_id AND d.game_id=g.id
      LEFT JOIN "DivisionChallengeConfigs" permission ON permission.division_id=d.id AND permission.challenge_id=c.id
     WHERE e.submit_time_utc >= g.start_time_utc AND e.submit_time_utc < g.end_time_utc
       AND (c.deadline_utc IS NULL OR e.submit_time_utc <= c.deadline_utc)
       AND (NOT $5 OR g.freeze_time_utc IS NULL OR clock_timestamp() < g.freeze_time_utc
            OR clock_timestamp() >= g.end_time_utc OR e.submit_time_utc < g.freeze_time_utc)
       AND (p.division_id IS NULL OR (d.id IS NOT NULL AND (COALESCE(permission.permissions,d.default_permissions,0) & $4) = $4))
     GROUP BY e.participation_id,e.challenge_id
)
SELECT challenge_id, SUM(LEAST(1.0,fraction))::double precision,
       COUNT(*) FILTER (WHERE fraction >= 1)::bigint
  FROM progress GROUP BY challenge_id
