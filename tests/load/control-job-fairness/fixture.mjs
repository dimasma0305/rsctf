// Schema, trigger and rows live only in the random database created by
// control-job-shutdown.mjs. No service binary hooks or lease manipulation.
import assert from 'node:assert/strict'
import { randomUUID } from 'node:crypto'
import { buildGame, builds, schedule } from './model.mjs'
import { requireStateless } from '../control-job-shutdown/cleanup.mjs'
import { adResetScope } from '../control-job-shutdown/lease.mjs'

export async function seed({ sql }) {
  const services = schedule.map(({ service, game }) => `(${service},${game})`)
  const archives = builds.map(id => `(${id},${buildGame(id)})`)
  await sql(`BEGIN;
    UPDATE "Games" SET hidden=true, title='Queue 1';
    INSERT INTO "Games" SELECT (jsonb_populate_record(NULL::"Games",
      to_jsonb(g)||'{"id":2,"title":"Queue 2"}')).* FROM "Games" g WHERE g.id=1;
    INSERT INTO "Participations" (id,status,token,game_id,team_id,suspicion_score)
      VALUES (2,1,'queue-two',2,1,0);
    INSERT INTO "UserParticipations" (user_id,game_id,team_id,participation_id)
      SELECT user_id,2,team_id,2 FROM "UserParticipations" WHERE game_id=1;
    INSERT INTO "GameChallenges" SELECT (jsonb_populate_record(NULL::"GameChallenges",
      to_jsonb(c)||jsonb_build_object('id',s.service,'game_id',s.game,'title','Service '||s.service))).*
      FROM "GameChallenges" c CROSS JOIN (VALUES ${services}) s(service,game) WHERE c.id=2;
    INSERT INTO "AdTeamServices" (id,game_id,participation_id,challenge_id,host,port,status)
      SELECT service,game,game,service,'',80,0 FROM (VALUES ${services}) s(service,game);
    UPDATE "GameChallenges" SET is_enabled=false WHERE id=2;
    INSERT INTO "GameChallenges" SELECT (jsonb_populate_record(NULL::"GameChallenges",
      to_jsonb(c)||jsonb_build_object('id',s.challenge,'game_id',s.game,'title','Build '||s.challenge))).*
      FROM "GameChallenges" c CROSS JOIN (VALUES ${archives}) s(challenge,game) WHERE c.id=1;
    CREATE TABLE queue_engines (name text PRIMARY KEY, replica integer UNIQUE);
    CREATE TABLE queue_measurements (id uuid PRIMARY KEY, claims integer DEFAULT 0, claimed timestamptz, replica integer);
    CREATE TABLE queue_window (released timestamptz NOT NULL);
    CREATE FUNCTION queue_claim() RETURNS trigger LANGUAGE plpgsql AS $$
    BEGIN
      UPDATE queue_measurements SET claims=claims+1, claimed=clock_timestamp(),
        replica=(SELECT replica FROM queue_engines WHERE name=current_setting('application_name'))
      WHERE id=NEW.id;
      RETURN NEW;
    END $$;
    CREATE TRIGGER queue_claim AFTER UPDATE ON "ControlPlaneJobs" FOR EACH ROW
      WHEN (NEW.status=1 AND OLD.lease_token IS DISTINCT FROM NEW.lease_token)
      EXECUTE FUNCTION queue_claim();
    COMMIT;`)
}

export async function identifyEngine(sql, number) {
  // The pool already uses a unique application_name per process. No process
  // identifier or backend session data needs to leave the database.
  assert.equal(await sql(`INSERT INTO queue_engines
    SELECT DISTINCT application_name,${number} FROM pg_stat_activity
     WHERE datname=current_database() AND application_name LIKE 'rsctf:engine:%'
       AND application_name NOT IN (SELECT name FROM queue_engines)
     RETURNING replica`), String(number), 'could not distinguish the two engines')
}

export function jobs({ sql, literal, resetOperations }) {
  const expected = new Map()
  const warmup = new Map()
  const replacements = new Map()
  function reset({ service, game }, previous = null) {
    const id = randomUUID()
    resetOperations.add('ad-reset:' + id)
    const map = previous ? replacements : warmup
    assert.ok(!map.has(service), 'duplicate scheduled reset')
    map.set(service, id)
    return { id, game, challenge: service, scope: adResetScope(service), kind: 'AdReset',
      input: { serviceId: service, participationId: game, expectedBackendId: previous, playerPolicy: false } }
  }
  function build(challenge, fixture) {
    return { id: randomUUID(), game: buildGame(challenge), challenge,
      kind: 'ChallengeBuild', scope: 'challenge-build:' + challenge, fingerprint: fixture.fingerprint,
      input: { challengeId: challenge, trigger: 'Manual', attempt: 1 } }
  }
  function maintenance(game) {
    const id = randomUUID()
    return { id, game, kind: 'VariantGeneration', scope: 'fixture:' + id, input: {} }
  }
  async function submit(batch, measured = true) {
    const statements = batch.map(({ id, game, challenge, kind, scope, input, fingerprint }) => {
      if (measured) expected.set(id, { game, kind })
      return `${measured ? "INSERT INTO queue_measurements(id) VALUES ('" + id + "');" : ''}
        INSERT INTO "ControlPlaneJobs" (id,kind,scope_key,game_id,challenge_id,operation_id,fingerprint,input)
          VALUES ('${id}',${literal(kind)},${literal(scope)},${game},${challenge ?? 'NULL'},'${id}',
            ${literal(fingerprint || 'a'.repeat(64))},${literal(JSON.stringify(input))});
        INSERT INTO "ControlPlaneJobOperations" (operation_id,job_id) VALUES ('${id}','${id}');`
    })
    await sql('BEGIN;' + statements.join('\n') + 'COMMIT;')
  }
  return { expected, warmup, replacements, reset, build, maintenance, submit }
}

export async function drain({ sql, until }, ids) {
  const list = [...ids].map(id => `'${id}'`)
  await until(async () => {
    const [failed, done] = (await sql(`SELECT count(*) FILTER (WHERE status IN (3,4)),
      count(*) FILTER (WHERE status=2) FROM "ControlPlaneJobs" WHERE id IN (${list})`)).split('|').map(Number)
    assert.equal(failed, 0, 'job failed or was cancelled')
    return done === list.length
  }, 'durable fixture receipts', 180_000)
}

export async function receipts(sql) {
  return JSON.parse(await sql(`SELECT json_agg(q) FROM (
    SELECT j.id, j.kind, j.game_id AS game, m.replica, m.claims,
      j.status=2 AND j.lease_token IS NULL AND j.operation_id=j.id
        AND (SELECT count(*) FROM "ControlPlaneJobOperations" a WHERE a.job_id=j.id AND a.operation_id=j.id)=1
        AND CASE j.kind
          WHEN 'AdReset' THEN j.result @> '{"reset":true,"alreadyReplaced":false}'::jsonb
          WHEN 'ChallengeBuild' THEN j.result->>'imageDigest' ~ '^sha256:[0-9a-f]{64}$'
            AND j.result->>'imageDigest'=(SELECT c.build_image_digest FROM "GameChallenges" c WHERE c.id=j.challenge_id)
            AND (SELECT count(*) FROM "BuildRecords" r WHERE r.challenge_id=j.challenge_id AND r.attempt=1)=1
          WHEN 'VariantGeneration' THEN j.result->>'generated'='0'
        END AS ok,
      j.finished_at_utc < w.released AS "underLoad",
      extract(epoch FROM m.claimed)*1000000 AS "startUs",
      extract(epoch FROM j.created_at_utc)*1000000 AS "createdUs",
      extract(epoch FROM j.finished_at_utc)*1000000 AS "endUs",
      extract(epoch FROM m.claimed-j.created_at_utc)*1000 AS "queuedMs",
      extract(epoch FROM j.finished_at_utc-m.claimed)*1000 AS "executionMs",
      extract(epoch FROM j.finished_at_utc-j.created_at_utc)*1000 AS "completionMs"
    FROM queue_measurements m JOIN "ControlPlaneJobs" j USING(id) CROSS JOIN queue_window w
  ) q`))
}

export async function endpoints(sql) {
  const rows = JSON.parse(await sql(`SELECT json_agg(s) FROM (
    SELECT id,host,port,container_id AS backend FROM "AdTeamServices" WHERE id>=100
  ) s`))
  assert.equal(rows.length, schedule.length)
  assert.equal(new Set(rows.map(row => row.backend)).size, schedule.length)
  assert.equal(new Set(rows.map(row => row.host)).size, schedule.length)
  for (const row of rows) {
    assert.match(row.backend, /^[0-9a-f]{64}$/)
    assert.ok(row.host && row.port > 0)
  }
  return new Map(rows.map(row => [row.id, row]))
}

export async function verifyRuntime({ sql, docker, resources }, queue, previous, archives) {
  const current = await endpoints(sql)
  for (const { service } of schedule) {
    const before = previous.get(service), after = current.get(service)
    assert.equal(after.host, before.host)
    assert.equal(after.port, before.port)
    assert.notEqual(after.backend, before.backend)
    assert.deepEqual(await resources('ad-reset:' + queue.warmup.get(service)), [], 'old runtime survived')
    assert.deepEqual(await resources('ad-reset:' + queue.replacements.get(service)), [after.backend])
    await requireStateless(docker, after.backend)
    assert.equal((await docker(['inspect', '-f', '{{.State.Running}}', after.backend])).stdout.trim(), 'true')
  }
  for (const [challenge, fixture] of archives) {
    const digest = (await docker(['image', 'inspect', '-f', '{{.Id}}', fixture.image])).stdout.trim()
    assert.match(digest, /^sha256:[0-9a-f]{64}$/)
    assert.equal(await sql(`SELECT build_image_digest FROM "GameChallenges" WHERE id=${challenge} AND build_status=1`), digest)
  }
}
