
AND (NOT challenge.ad_ssh_requires_flag OR EXISTS (
    SELECT 1
    FROM "AdAttacks" accepted
    JOIN "AdTeamServices" victim ON victim.id = accepted.victim_team_service_id
    JOIN "AdFlags" flag ON flag.id = accepted.flag_id AND flag.team_service_id = victim.id
    JOIN "AdRounds" planted ON planted.id = flag.round_id AND planted.game_id = game.id
    CROSS JOIN LATERAL (
        SELECT number FROM "AdRounds" WHERE game_id = game.id ORDER BY number DESC LIMIT 1
    ) latest
    WHERE accepted.attacker_participation_id = participation.id
      AND victim.challenge_id = challenge.id AND victim.game_id = game.id
      AND victim.participation_id <> participation.id
      AND planted.number BETWEEN latest.number - LEAST(50, GREATEST(COALESCE(game.ad_flag_lifetime_ticks, $9), 1)) + 1
                             AND latest.number
))
