import http from "k6/http";
import { Rate } from "k6/metrics";

const target = __ENV.TARGET;
if (!/^http:\/\/(localhost|127\.0\.0\.1):\d+$/.test(target))
  throw new Error("loopback TARGET required");
const invalid = new Rate("inbox_violation");
const serverErrors = new Rate("server_5xx");
export const options = {
  scenarios: {
    reports: {
      executor: "constant-arrival-rate",
      rate: 2,
      timeUnit: "1s",
      duration: "30s",
      preAllocatedVUs: 2,
      maxVUs: 4,
      exec: "report",
    },
    health: {
      executor: "constant-arrival-rate",
      rate: 20,
      timeUnit: "1s",
      duration: "30s",
      preAllocatedVUs: 8,
      maxVUs: 12,
      exec: "health",
    },
  },
  summaryTrendStats: ["avg", "med", "p(90)", "p(95)", "p(99)", "max"],
  thresholds: {
    inbox_violation: ["rate==0"],
    server_5xx: ["rate==0"],
    dropped_iterations: ["count==0"],
    "http_reqs{endpoint:report}": ["count>=55"],
    "http_req_duration{endpoint:health}": ["p(95)<200"],
    "http_req_duration{endpoint:report}": ["p(95)<200"],
  },
};
export function report() {
  const session = `00000000-0000-4000-8000-${String(__VU * 100000 + __ITER).padStart(12, "0")}`;
  const result = http.post(
    `${target}/api/errors/report`,
    JSON.stringify({
      code: "UserReportedFailure",
      route: "Other",
      browser: "Other",
      os: "Other",
    }),
    {
      headers: {
        "Content-Type": "application/json",
        "x-rsctf-error-session": session,
      },
      tags: { endpoint: "report" },
      timeout: "3s",
    },
  );
  serverErrors.add(result.status >= 500);
  let valid = false;
  try {
    const body = result.json();
    valid =
      result.status === 202 &&
      body.accepted === true &&
      /^ERR-[0-9a-f-]{36}$/.test(body.reference);
  } catch {
    /* Count invalid replies. */
  }
  invalid.add(!valid);
}
export function health() {
  const result = http.get(`${target}/healthz`, {
    tags: { endpoint: "health" },
    timeout: "3s",
  });
  serverErrors.add(result.status >= 500);
  invalid.add(
    result.status !== 200 ||
      result.body !== "ok" ||
      !/^ERR-[0-9a-f-]{36}$/.test(result.headers["X-Rsctf-Request-Id"] || ""),
  );
}
