// Two identical authenticated submissions per arrival, never following redirects.
import http from 'k6/http';
import execution from 'k6/execution';
import { Rate, Trend } from 'k6/metrics';
import { seconds, arrivals, operations, validOpen } from '../shared-open-model.js';

const fixture = JSON.parse(open(__ENV.SHARED_OPEN_FIXTURE));
if (!/^http:\/\/127\.0\.0\.1:\d+$/.test(__ENV.TARGET) || fixture.requests.length !== operations)
  throw new Error('A disposable loopback fixture is required');
const failed = new Rate('shared_open_failures');
const errors = new Rate('server_5xx');
const latency = new Trend('shared_open_ms', true);
const healthLatency = new Trend('shared_open_health_ms', true);
export const options = {
  scenarios: {
    reopens: { executor: 'constant-arrival-rate', rate: arrivals, timeUnit: '1s',
      duration: seconds + 's', preAllocatedVUs: 4, maxVUs: 16 },
  },
  summaryTrendStats: ['avg', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
  thresholds: {
    shared_open_failures: ['rate==0'], server_5xx: ['rate==0'],
    dropped_iterations: ['count==0'], shared_open_ms: ['p(95)<500'],
    shared_open_health_ms: ['p(95)<200'],
  },
};

export default function () {
  const request = fixture.requests[execution.scenario.iterationInTest];
  const url = __ENV.TARGET + '/api/game/' + fixture.game + '/container/' + fixture.challenge;
  const headers = { Authorization: 'Bearer ' + request.token, 'X-RSCTF-Operation-Id': request.operation };
  for (let attempt = 0; attempt < 2; attempt++) {
    const result = http.post(url, null, { headers, redirects: 0, timeout: '5s' });
    latency.add(result.timings.duration, { attempt: attempt ? 'replay' : 'initial' });
    errors.add(result.status >= 500);
    let valid = false;
    try {
      valid = result.status === 200 && validOpen(result.json(), fixture.expected);
    } catch { /* Invalid payloads count as failed opens. */ }
    failed.add(!valid);
  }
  const health = http.get(__ENV.TARGET + '/healthz', { timeout: '5s', redirects: 0 });
  healthLatency.add(health.timings.duration);
  errors.add(health.status >= 500);
  failed.add(health.status !== 200 || health.body !== 'ok');
}
