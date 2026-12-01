import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { assess, reporterWeight } from '../src/score.ts';

const g = JSON.parse(readFileSync(new URL('./golden.json', import.meta.url), 'utf8'));

test('reporter weight matches the Rust implementation', () => {
  for (const c of g.weights) {
    const got = reporterWeight(c.profile);
    assert.ok(Math.abs(got - c.weight) < 1e-6, `${JSON.stringify(c.profile)}: rust ${c.weight}, ts ${got}`);
  }
});

test('verdicts and scores match the Rust implementation', () => {
  const seen = new Set<string>();
  for (const s of g.scenarios) {
    const got = assess(s.reports, 'f', 'b1', s.today);
    const want = s.summary;
    assert.equal(got.verdict, want.verdict, `scenario ${s.id}: rust ${want.verdict}, ts ${got.verdict}`);
    for (const k of ['score', 'weighted_reports'] as const) assert.ok(Math.abs(got[k] - want[k]) < 1e-6, `scenario ${s.id} ${k}: rust ${want[k]}, ts ${got[k]}`);
    for (const k of ['trusted_successes', 'days', 'hw_groups', 'recent_breaks', 'reports_used'] as const) assert.equal(got[k], want[k], `scenario ${s.id} ${k}`);
    seen.add(want.verdict);
  }
  for (const v of ['untested', 'reported', 'likely', 'verified', 'disputed', 'broken']) assert.ok(seen.has(v), `no golden scenario covers "${v}"`);
});
