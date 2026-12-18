import http from 'k6/http';
import { Rate, Trend } from 'k6/metrics';

const invalid = new Rate('admin_network_invalid');
const server5xx = new Rate('server_5xx');
const latency = new Trend('admin_network_ms', true);
const healthLatency = new Trend('healthz_ms', true);
export const options = {
  scenarios: { inventory: { executor: 'constant-arrival-rate', rate: 1, timeUnit: '1s', duration: '30s', preAllocatedVUs: 2, maxVUs: 4 } },
  summaryTrendStats: ['avg', 'med', 'p(90)', 'p(95)', 'p(99)', 'max'],
  thresholds: { admin_network_invalid: ['rate==0'], server_5xx: ['rate==0'], dropped_iterations: ['count==0'], admin_network_ms: ['p(95)<200'], healthz_ms: ['p(95)<200'] },
};

export default function () {
  const paths = [
    ['/api/admin/config', body => body.networkIps?.length === 1 && body.networkIps[0] === '10.77.0.2'],
    ['/api/admin/workers', body => (Array.isArray(body) ? body : body.data)?.some(worker => worker.id === __ENV.WORKER_ID && worker.certificateSerial === 'load-fixture' && !worker.online && worker.platformOs === null)],
    ['/api/admin/repobindings', body => body.data?.some(binding => binding.id === Number(__ENV.BINDING) && binding.scanOutcome === 'LiveContent')],
  ];
  for (const [path, verify] of paths) {
    const response = http.get(__ENV.TARGET + path, { headers: { Authorization: `Bearer ${__ENV.ADMIN_TOKEN}` }, timeout: '5s' });
    server5xx.add(response.status >= 500);
    latency.add(response.timings.duration);
    let valid = false;
    try { valid = response.status === 200 && verify(response.json()); } catch { /* Count malformed bodies. */ }
    invalid.add(!valid);
  }
  const health = http.get(__ENV.TARGET + '/healthz', { timeout: '5s' });
  healthLatency.add(health.timings.duration);
  server5xx.add(health.status >= 500);
  invalid.add(health.status !== 200 || health.body !== 'ok');
}
