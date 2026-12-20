
    SELECT planted.number + policy.lifetime AS expires_at_round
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
      AND planted.number BETWEEN latest.number - policy.lifetime + 1
                             AND latest.number
    ORDER BY planted.number DESC
    LIMIT 1
