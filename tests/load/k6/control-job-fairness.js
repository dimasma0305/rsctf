import http from 'k6/http'
import { Rate } from 'k6/metrics'
import { readMetrics } from '../metrics-contract.js'

const replicas = [__ENV.ENGINE_1, __ENV.ENGINE_2, __ENV.NETWORK]
const token = __ENV.RSCTF_METRICS_TOKEN
if (new Set(replicas).size !== 3 || !replicas.every(url => /^http:\/\/127\.0\.0\.1:\d+$/.test(url))
  || !token || token.length < 32) throw new Error('two disposable engines and one network owner required')

const errors = new Rate('server_5xx')
const failures = new Rate('contract_failure')
export const options = {
  scenarios: {
    health: { executor: 'constant-arrival-rate', rate: 5, timeUnit: '1s', duration: '34s',
      preAllocatedVUs: 4, maxVUs: 12, exec: 'health' },
    metrics: { executor: 'constant-arrival-rate', rate: 2, timeUnit: '1s', duration: '34s',
      preAllocatedVUs: 2, maxVUs: 8, exec: 'metrics' },
  },
  summaryTrendStats: ['avg', 'med', 'p(90)', 'p(95)', 'p(99)', 'max', 'count'],
  thresholds: {
    dropped_iterations: ['count==0'], http_req_failed: ['rate==0'],
    server_5xx: ['rate==0'], contract_failure: ['rate==0'],
    'http_req_duration{endpoint:health,replica:1}': ['p(95)<1000'],
    'http_req_duration{endpoint:health,replica:2}': ['p(95)<1000'],
    'http_req_duration{endpoint:health,replica:3}': ['p(95)<1000'],
    'http_req_duration{endpoint:metrics,replica:1}': ['p(95)<250'],
    'http_req_duration{endpoint:metrics,replica:2}': ['p(95)<250'],
    'http_req_duration{endpoint:metrics,replica:3}': ['p(95)<250'],
  },
}

function poll(endpoint, path, headers, valid) {
  const responses = http.batch(replicas.map((base, index) => ({
    method: 'GET', url: base + path, params: { timeout: '3s', redirects: 0, headers,
      tags: { endpoint, replica: String(index + 1) } },
  })))
  for (const response of responses) {
    errors.add(response.status >= 500)
    failures.add(response.status !== 200 || !valid(response))
  }
}

export function health() {
  poll('health', '/healthz', {}, response => response.body === 'ok')
}

export function metrics() {
  poll('metrics', '/metrics', { Authorization: 'Bearer ' + token },
    response => response.headers['Cache-Control'] === 'no-store' && readMetrics(response.body))
}
