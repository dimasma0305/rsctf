
    SELECT proof.number + policy.lifetime AS expires_at_round
    FROM LATERAL (
        SELECT planted.number
          FROM "AdAttacks" accepted
          JOIN "AdTeamServices" victim ON victim.id = accepted.victim_team_service_id
          JOIN "AdFlags" flag ON flag.id = accepted.flag_id AND flag.team_service_id = victim.id
          JOIN "AdRounds" planted ON planted.id = flag.round_id AND planted.game_id = game.id
         WHERE accepted.attacker_participation_id = participation.id
           AND victim.challenge_id = challenge.id AND victim.game_id = game.id
           AND victim.participation_id <> participation.id
        UNION ALL
        SELECT planted.number
          FROM "AdTeamServices" own
          JOIN "AdSshOwnFlagProofs" receipt ON receipt.service_id = own.id
           AND receipt.participation_id = own.participation_id AND receipt.challenge_id = own.challenge_id
          JOIN "AdFlags" flag ON flag.id = receipt.flag_id AND flag.team_service_id = own.id
          JOIN "AdRounds" planted ON planted.id = flag.round_id AND planted.game_id = game.id
         WHERE challenge.ad_allow_own_flag_for_ssh_unlock AND NOT challenge.ad_self_hosted
           AND own.game_id = game.id AND own.challenge_id = challenge.id
           AND own.participation_id = participation.id
           AND planted.start_time_utc > challenge.ad_ssh_own_flag_since
           AND planted.number = receipt.planted_round
    ) proof
