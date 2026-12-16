-- A&D publishes its runtime directly on the service. An inspector for that
-- service is a different runtime with its own Containers row and lifetime.
WITH hosted AS (
    SELECT service.id, service.game_id, service.container_id, service.host, service.port,
           team.id AS team_id, team.name, team.avatar_hash,
           challenge.id AS challenge_id, challenge.title, challenge.category
      FROM "AdTeamServices" service
      JOIN "GameChallenges" challenge
        ON challenge.id = service.challenge_id AND challenge.game_id = service.game_id
      JOIN "Participations" participation
        ON participation.id = service.participation_id AND participation.game_id = service.game_id
      JOIN "Teams" team ON team.id = participation.team_id
     WHERE challenge."Type" = 4 AND NOT challenge.ad_self_hosted
       AND NULLIF(BTRIM(service.container_id), '') IS NOT NULL
       AND NULLIF(BTRIM(service.host), '') IS NOT NULL
       AND service.port BETWEEN 1 AND 65535
)
    SELECT COALESCE(game_team.id, service_team.id) AS team_id,
           COALESCE(game_team.name, service_team.name) AS team_name,
           COALESCE(game_team.avatar_hash, service_team.avatar_hash) AS team_avatar_hash,
           COALESCE(
               game_challenge.id,
               service_challenge.id,
               shared_challenge.id,
               test_challenge.id,
               exercise_challenge.id
           ) AS challenge_id,
           COALESCE(
               game_challenge.title,
               service_challenge.title,
               shared_challenge.title,
               test_challenge.title,
               exercise_challenge.title
           ) AS challenge_title,
           COALESCE(
               game_challenge.category,
               service_challenge.category,
               shared_challenge.category,
               test_challenge.category,
               exercise_challenge.category
           ) AS challenge_category,
           CASE
               WHEN game_team.id IS NOT NULL OR service_team.id IS NOT NULL THEN 'Team'
               WHEN shared_challenge.id IS NOT NULL THEN 'Shared'
               WHEN test_challenge.id IS NOT NULL THEN 'AdminTest'
               WHEN exercise_instance.id IS NOT NULL THEN 'Exercise'
               ELSE 'Unassigned'
           END AS owner_kind,
           CASE
               WHEN exercise_instance.id IS NOT NULL
               THEN COALESCE(exercise_user.user_name, NULLIF(exercise_user.real_name, ''))
               ELSE NULL
           END AS owner_name,
           container.image,
           container.id AS container_guid,
           container.container_id,
           container.started_at,
           container.expect_stop_at,
           COALESCE(container.public_ip, container.ip) AS ip,
           COALESCE(container.public_port, container.port) AS port,
           container.is_proxy,
           NULL::INTEGER AS ad_game_id,
           NULL::INTEGER AS ad_service_id
      FROM "Containers" container
 LEFT JOIN "GameInstances" game_instance
        ON game_instance.id = container.game_instance_id
 LEFT JOIN "GameChallenges" game_challenge
        ON game_challenge.id = game_instance.challenge_id
 LEFT JOIN "Participations" game_participation
        ON game_participation.id = game_instance.participation_id
 LEFT JOIN "Teams" game_team
        ON game_team.id = game_participation.team_id
 LEFT JOIN LATERAL (
               SELECT service.id,
                      service.participation_id,
                      service.challenge_id
                 FROM "AdTeamServices" service
                WHERE service.id = container.ad_team_service_id
                   OR (
                       container.ad_team_service_id IS NULL
                       AND service.container_id = container.container_id
                   )
                ORDER BY (service.id = container.ad_team_service_id) DESC, service.id
                LIMIT 1
           ) service ON TRUE
 LEFT JOIN "GameChallenges" service_challenge
        ON service_challenge.id = service.challenge_id
 LEFT JOIN "Participations" service_participation
        ON service_participation.id = service.participation_id
 LEFT JOIN "Teams" service_team
        ON service_team.id = service_participation.team_id
 LEFT JOIN LATERAL (
               SELECT challenge.id, challenge.title, challenge.category
                 FROM "GameChallenges" challenge
                WHERE challenge.shared_container_id = container.id
                ORDER BY challenge.id
                LIMIT 1
           ) shared_challenge ON TRUE
 LEFT JOIN LATERAL (
               SELECT challenge.id, challenge.title, challenge.category
                 FROM "GameChallenges" challenge
                WHERE challenge.test_container_id = container.id
                ORDER BY challenge.id
                LIMIT 1
           ) test_challenge ON TRUE
 LEFT JOIN LATERAL (
               SELECT instance.id, instance.exercise_id, instance.user_id
                 FROM "ExerciseInstances" instance
                WHERE instance.id = container.exercise_instance_id
                   OR (
                       container.exercise_instance_id IS NULL
                       AND instance.container_id = container.id
                   )
                ORDER BY (instance.id = container.exercise_instance_id) DESC, instance.id
                LIMIT 1
           ) exercise_instance ON TRUE
 LEFT JOIN "ExerciseChallenges" exercise_challenge
        ON exercise_challenge.id = exercise_instance.exercise_id
 LEFT JOIN "AspNetUsers" exercise_user
        ON exercise_user.id = exercise_instance.user_id
     WHERE NOT EXISTS (SELECT 1 FROM hosted WHERE hosted.container_id = container.container_id)
 UNION ALL
    SELECT team_id, name, avatar_hash, challenge_id, title, category,
           'Team', NULL::TEXT, NULL::TEXT, NULL::UUID, container_id,
           NULL::TIMESTAMPTZ, NULL::TIMESTAMPTZ, host, port, FALSE, game_id, id
      FROM hosted
