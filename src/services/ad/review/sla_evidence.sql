-- Inlined in both the paged history and the single-round review. Keep the
-- service and round predicates on the underlying indexed columns.
SELECT x.id AS check_id, x.round_id, x.team_service_id, s.game_id, s.participation_id,
       s.challenge_id, r.number, x.status, x.checked_at, x.sla_credit, x.flag_verified,
       x.xmin::text AS check_version, g.ad_sla_revision AS game_revision,
       d.delivered, d.attempts::integer AS attempts, attribution.player_change,
       COALESCE(last_decision.revision,0) AS revision,
       CASE WHEN last_decision.excluded THEN last_decision.reason END AS exclusion_reason,
       COALESCE(
           x.sla_credit IS NOT NULL AND x.status IN (1,2,3)
           AND NOT attribution.player_change
           AND NOT (x.status=3 AND d.delivered IS FALSE AND d.attempts=0)
           AND r.pipeline_completed_at IS NOT NULL
           AND r.number >= g.ad_scoring_start_round AND r.start_time_utc < g.end_time_utc
           AND x.checked_at < g.end_time_utc
           AND EXISTS (SELECT 1 FROM "AdRounds" first_round
                        JOIN "AdFlags" f ON f.round_id=first_round.id AND f.team_service_id=s.id
                       WHERE first_round.game_id=g.id AND first_round.number=g.ad_scoring_start_round),
           FALSE
       ) AS reviewable
  FROM "AdCheckResults" x
  JOIN "AdTeamServices" s ON s.id=x.team_service_id
  JOIN "AdRounds" r ON r.id=x.round_id AND r.game_id=s.game_id
  JOIN "Games" g ON g.id=s.game_id AND NOT g.deletion_pending
  LEFT JOIN "AdFlagDeliveryResults" d ON d.round_id=x.round_id AND d.team_service_id=s.id
  CROSS JOIN LATERAL (
       SELECT COALESCE(x.message IN ('service reset before checker completion',
                       'player service replacement in progress'),FALSE) AS player_change
  ) attribution
  LEFT JOIN LATERAL (
       SELECT decision.revision,decision.excluded,decision.reason
         FROM "AdSlaDecisions" decision
        WHERE decision.round_id=x.round_id AND decision.team_service_id=x.team_service_id
        ORDER BY decision.revision DESC LIMIT 1
  ) last_decision ON TRUE
