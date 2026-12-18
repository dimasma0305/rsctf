// Read-only fixed-rate acceptance on an explicitly disposable native PostgreSQL stack.
import assert from 'node:assert/strict';
import { randomUUID } from 'node:crypto';
import { execFileSync, spawn } from 'node:child_process';
import { writeFileSync } from 'node:fs';
import { LOAD_DATABASE_URL, TARGET, mintJwt, sql } from './lib.mjs';

assert.equal(process.env.ADMIN_NETWORK_DISPOSABLE, '1');
assert.ok(['127.0.0.1', 'localhost'].includes(new URL(TARGET).hostname));
assert.match(new URL(LOAD_DATABASE_URL).pathname, /(?:test|acceptance|load)/i);
assert.equal(sql('SELECT count(*) FROM "AspNetUsers"'), '0', 'use a fresh database');
const serverPid = Number(process.env.ADMIN_NETWORK_SERVER_PID);
const pgPid = Number(process.env.ADMIN_NETWORK_POSTGRES_PID);
for (const pid of [serverPid, pgPid]) assert.ok(Number.isSafeInteger(pid) && pid > 0);
assert.match(execFileSync('ps', ['-p', String(serverPid), '-o', 'comm='], { encoding: 'utf8' }), /rsctf/);
assert.match(execFileSync('ps', ['-p', String(pgPid), '-o', 'comm='], { encoding: 'utf8' }), /postgres/);
const admin = randomUUID(), worker = randomUUID(), stamp = randomUUID();
sql(`BEGIN;
  SET LOCAL rsctf.identity_neutral_insert = '1';
  INSERT INTO "AspNetUsers"
  (id,user_name,normalized_user_name,email_confirmed,security_stamp,
   phone_number_confirmed,two_factor_enabled,lockout_enabled,access_failed_count,
   role,ip,last_signed_in_utc,last_visited_utc,register_time_utc,bio,real_name,std_number,exercise_visible)
  VALUES ('${admin}','network-load','NETWORK-LOAD',true,'${stamp}',false,false,false,0,3,'',now(),now(),now(),'','','',true);
  INSERT INTO "WorkerNodes" (id,name,certificate_fingerprint_sha256,certificate_serial,certificate_expires_at)
    VALUES ('${worker}','network-load',decode(repeat('a',64),'hex'),'load-fixture',now()+interval '1 day');
  INSERT INTO "Configs" (config_key,value) VALUES ('GlobalConfig:NetworkIps','10.77.0.2')
    ON CONFLICT(config_key) DO UPDATE SET value=excluded.value;
  COMMIT;`);
const binding = Number(sql(`INSERT INTO "RepoBindings" (repo_url,interval_seconds,status,created_at_utc,push_on_edit,scan_outcome)
  VALUES ('https://github.com/example/network-load',60,1,now(),false,'LiveContent') RETURNING id`));
assert.ok(Number.isSafeInteger(binding));
const snapshot = () => sql(`SELECT jsonb_build_array(
  (SELECT to_jsonb(w) FROM "WorkerNodes" w WHERE id='${worker}'),
  (SELECT to_jsonb(r) FROM "RepoBindings" r WHERE id=${binding}),
  (SELECT value FROM "Configs" WHERE config_key='GlobalConfig:NetworkIps'),
  (SELECT count(*) FROM "Games"), (SELECT count(*) FROM "Submissions"))`);
const before = snapshot();
const sample = () => ({ at: Date.now(), processes: execFileSync('ps', ['-p', `${serverPid},${pgPid}`, '-o', 'pid=,%cpu=,rss='], { encoding: 'utf8' }).trim() });
const samples = [sample()], samplingErrors = [];
const summary = process.env.SUMMARY_JSON || '/tmp/rsctf-admin-network.json';
const child = spawn('k6', ['run', '--summary-export', summary, new URL('./k6/admin-network.js', import.meta.url).pathname], {
  stdio: 'inherit', env: { ...process.env, ADMIN_TOKEN: mintJwt(admin, stamp), WORKER_ID: worker, BINDING: String(binding) },
});
const timer = setInterval(() => { try { samples.push(sample()); } catch (error) { samplingErrors.push(String(error)); } }, 5000);
let status;
try { status = await new Promise((resolve, reject) => { child.once('error', reject); child.once('close', resolve); }); }
finally { clearInterval(timer); if (child.exitCode === null && child.signalCode === null) child.kill('SIGTERM'); }
samples.push(sample());
const after = snapshot();
writeFileSync(summary + '.integrity.json', JSON.stringify({ unchanged: after === before, samples, samplingErrors }, null, 2));
assert.deepEqual(samplingErrors, []);
assert.equal(after, before, 'reads must preserve worker, repository and competition records');
assert.equal(status, 0);
