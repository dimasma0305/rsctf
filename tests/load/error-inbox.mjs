// Only a fresh, explicitly named disposable database may be used by this harness.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { readFileSync, writeFileSync } from "node:fs";
import { setTimeout as pause } from "node:timers/promises";
import { randomUUID } from "node:crypto";
import { PG, PG_DATABASE, TARGET, RSCTF, sql } from "./lib.mjs";

assert.equal(PG_DATABASE, "rsctf_error_inbox_load");
assert.ok(["localhost", "127.0.0.1"].includes(new URL(TARGET).hostname));
assert.equal(process.env.RSCTF_ERROR_INBOX_LOAD_ACK, "disposable");
assert.ok(process.env.RSCTF_METRICS_TOKEN?.length >= 32);
const health = await fetch(`${TARGET}/healthz`, {
  signal: AbortSignal.timeout(3000),
});
assert.equal(health.status, 200);
assert.equal(await health.text(), "ok");
const serverPid = process.env.RSCTF_ERROR_INBOX_PID;
if (serverPid) {
  assert.match(serverPid, /^[1-9][0-9]*$/);
  assert.match(
    execFileSync("ps", ["-p", serverPid, "-o", "comm="], { encoding: "utf8" }),
    /rsctf/,
  );
}
assert.equal(sql('SELECT count(*) FROM "Games"'), "0");
assert.equal(
  sql('SELECT count(*) FROM "ErrorOccurrences"'),
  "0",
  "use a fresh fixture",
);
const output = process.env.SUMMARY_JSON || "/tmp/rsctf-error-inbox-load.json";
const samples = [];
const sample = () =>
  samples.push({
    at: Date.now(),
    resources: execFileSync(
      "docker",
      [
        "stats",
        "--no-stream",
        "--format",
        "{{json .}}",
        ...(serverPid ? [] : [RSCTF]),
        PG,
      ],
      { encoding: "utf8" },
    ).trim(),
    serverProcess: serverPid
      ? execFileSync("ps", ["-p", serverPid, "-o", "%cpu=,rss="], {
          encoding: "utf8",
        }).trim()
      : undefined,
  });
function run(args) {
  const child = spawn(args[0], args.slice(1), {
    stdio: "inherit",
    env: process.env,
  });
  const samplingErrors = [];
  const timer = setInterval(() => {
    try {
      sample();
    } catch (error) {
      samplingErrors.push(String(error));
    }
  }, 5000);
  return new Promise((resolve, reject) => {
    child.once("error", reject);
    child.once("close", (code) =>
      code === 0 ? resolve() : reject(new Error(`load process exited ${code}`)),
    );
  }).finally(() => {
    clearInterval(timer);
    assert.deepEqual(samplingErrors, []);
  });
}
async function dropped() {
  const response = await fetch(`${TARGET}/metrics`, {
    headers: { Authorization: `Bearer ${process.env.RSCTF_METRICS_TOKEN}` },
    signal: AbortSignal.timeout(3000),
  });
  assert.equal(response.status, 200);
  const count = (await response.text()).match(
    /^rsctf_telemetry_dropped_total (\d+)$/m,
  );
  assert.ok(count);
  return Number(count[1]);
}
const script = new URL("./k6/error-inbox.js", import.meta.url).pathname;
const evidence = {};
sample();
await run(["k6", "run", "--summary-export", `${output}.healthy.json`, script]);
await pause(2500);
sample();
evidence.healthy = JSON.parse(
  sql(
    `SELECT json_build_object('issues',(SELECT count(*) FROM "ErrorIssues"),'occurrences',(SELECT count(*) FROM "ErrorOccurrences"),'sum',(SELECT sum(occurrences) FROM "ErrorIssues"))`,
  ),
);
assert.equal(evidence.healthy.issues, 1);
const healthyRun = JSON.parse(readFileSync(`${output}.healthy.json`, "utf8"));
assert.equal(
  evidence.healthy.occurrences,
  healthyRun.metrics["http_reqs{endpoint:report}"].count,
);
assert.equal(evidence.healthy.sum, evidence.healthy.occurrences);
evidence.droppedBefore = await dropped();
// Hold only the diagnostic writer lock. Request handlers must keep responding.
const lock = spawn(
  "docker",
  [
    "exec",
    "-i",
    PG,
    "psql",
    "-U",
    "postgres",
    "-d",
    PG_DATABASE,
    "-X",
    "-v",
    "ON_ERROR_STOP=1",
    "-At",
  ],
  { stdio: ["pipe", "pipe", "pipe"] },
);
const closed = new Promise((resolve) => lock.once("close", resolve));
try {
  await new Promise((resolve, reject) => {
    let data = "";
    const timer = setTimeout(
      () => reject(new Error("diagnostic lock acquisition timed out")),
      10000,
    );
    lock.once("error", reject);
    lock.stdout.on("data", (chunk) => {
      data += chunk;
      if (data.includes("INBOX_LOCK_HELD")) {
        clearTimeout(timer);
        resolve();
      }
    });
    lock.once("close", () =>
      reject(new Error("diagnostic lock process stopped early")),
    );
    lock.stdin.write(
      "SELECT pg_advisory_lock(4995145411506360152);\nSELECT 'INBOX_LOCK_HELD';\n",
    );
  });
  await run([
    "k6",
    "run",
    "--summary-export",
    `${output}.blocked.json`,
    script,
  ]);
  await pause(2500);
  sample();
  evidence.blockedOccurrences = Number(
    sql('SELECT count(*) FROM "ErrorOccurrences"'),
  );
  assert.equal(evidence.blockedOccurrences, evidence.healthy.occurrences);
  evidence.droppedAfter = await dropped();
  assert.ok(evidence.droppedAfter - evidence.droppedBefore >= 55);
} finally {
  lock.stdin.end("\\q\n");
  await closed;
}
// After storage recovers, exercise real anonymous feedback through the complete
// server router, and prove expected authorization/validation errors stay quiet.
const headers = {
  "Content-Type": "application/json",
  "x-rsctf-error-session": randomUUID(),
};
const report = await fetch(`${TARGET}/api/errors/report`, {
  method: "POST",
  headers,
  body: JSON.stringify({
    code: "UserReportedFailure",
    route: "Other",
    browser: "Other",
    os: "Other",
  }),
  signal: AbortSignal.timeout(3000),
});
assert.equal(report.status, 202);
const receipt = await report.json();
assert.equal(receipt.accepted, true);
await pause(1000);
const feedback = await fetch(`${TARGET}/api/errors/feedback`, {
  method: "POST",
  headers,
  body: JSON.stringify({
    reference: receipt.reference.slice(4),
    trying: "I opened the inbox.",
    expected: "The page to load.",
    contact: false,
  }),
  signal: AbortSignal.timeout(3000),
});
assert.equal(feedback.status, 204);
assert.equal(sql('SELECT count(*) FROM "ErrorFeedback"'), "1");
const beforeDenied = sql('SELECT count(*) FROM "ErrorOccurrences"');
assert.equal(
  (
    await fetch(`${TARGET}/api/admin/errors`, {
      signal: AbortSignal.timeout(3000),
    })
  ).status,
  401,
);
assert.equal(
  (
    await fetch(`${TARGET}/api/errors/report`, {
      method: "POST",
      headers,
      body: JSON.stringify({ message: "rejected fixture" }),
      signal: AbortSignal.timeout(3000),
    })
  ).status,
  422,
);
await pause(250);
assert.equal(sql('SELECT count(*) FROM "ErrorOccurrences"'), beforeDenied);
evidence.feedback = "passed";
evidence.expectedErrorsDoNotCreateIncidents = true;
assert.equal(sql('SELECT count(*) FROM "Games"'), "0");
writeFileSync(output, JSON.stringify({ evidence, samples }, null, 2));
