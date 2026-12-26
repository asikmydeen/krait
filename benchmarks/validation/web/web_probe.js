import http from 'k6/http';
import { check } from 'k6';
import { Counter } from 'k6/metrics';

const mode = __ENV.STAGE || 'timed';
const clients = Number(__ENV.CLIENTS || 8);
const opened = new Counter('opened_connections');
const fixture = new Counter('fixture_responses');

export const options = {
    scenarios: {
        probe: mode === 'smoke' ?
            { executor: 'per-vu-iterations', vus: clients, iterations: 3, maxDuration: '20s', gracefulStop: '2s' } :
            { executor: 'constant-vus', vus: clients, duration: '3s', gracefulStop: '2s' },
    },
    noConnectionReuse: false,
    noVUConnectionReuse: false,
    maxRedirects: 0,
    summaryTrendStats: ['med', 'p(95)', 'p(99)', 'max'],
    thresholds: {
        checks: ['rate==1'],
        http_req_failed: ['rate==0'],
        opened_connections: ['count==' + clients],
    },
};
const pad = (n, digits) => String(n).padStart(digits, '0');
function expected(i) {
    const date = '2024-' + pad(1+i%12, 2) + '-' + pad(1+i%28, 2);
    const events = ['fulfilled', 'processing', 'new'].map((status, ix) => ({status, at: date + 'T1' + (2-ix) + ':00:00.000Z'}));
    const order = {
        id: 'SEED-' + pad(i, 6), customer: 'Studio ' + pad(i%100, 2),
        item: 'Sketchbook ' + pad(i%20, 2), date, region: ['EU', 'US', 'APAC'][i%3],
        quantity: 3, unit_price: '19.95', discount_pct: 10, status: 'fulfilled', net_cents: 5387,
        status_changed_at: events[0].at,
    };
    return {order, events};
}
function equalFields(actual, wanted) {
    return !!actual && Object.keys(actual).length === Object.keys(wanted).length &&
        Object.keys(wanted).every(key => actual[key] === wanted[key]);
}
export default function() {
    const i = ((__VU-1) + __ITER*clients) % 1000;
    const want = expected(i);
    const r = http.get('http://127.0.0.1:' + __ENV.PORT + '/api/orders/' + want.order.id, {
        headers: {Accept: 'application/json', 'Accept-Encoding': 'identity'},
        tags: {name: 'GET /api/orders/:id'},
        timeout: '5s',
    });
    let got;
    try { got = r.json(); } catch (_) { got = null; }
    const body = !!got && Object.keys(got).length === 2 && equalFields(got.order, want.order) &&
        Array.isArray(got.events) && got.events.length === want.events.length &&
        got.events.every((e, j) => equalFields(e, want.events[j]));
    const ok = check(r, {
        'status, media type and HTTP/1.1': x =>
            x.status === 200 && x.proto === 'HTTP/1.1' && /^application\/json(?:;|$)/i.test(x.headers['Content-Type']),
        'all order fields and history': () => body,
    });
    opened.add(r.timings.connecting > 0 ? 1 : 0);
    fixture.add(ok ? 1 : 0);
}
export function handleSummary(data) {
    return { [__ENV.RESULT]: JSON.stringify(data, null, 2) };
}
