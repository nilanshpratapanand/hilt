// Mirror of core/src/fixtrust.rs. Both must give the same answers: test/golden.json is made by
// the Rust tests and checked here. Change one, change the other.

export type Outcome = 'worked' | 'no_effect' | 'broke';
export type Verdict = 'untested' | 'reported' | 'likely' | 'verified' | 'disputed' | 'broken';

export interface Report {
  reporter: string;
  fix_id: string;
  build: string;
  outcome: Outcome;
  applied_ok: boolean;
  ran_secs: number;
  day: number;
  hw_group: string;
  reporter_weight: number;
}

export interface Summary {
  verdict: Verdict;
  score: number;
  weighted_reports: number;
  trusted_successes: number;
  days: number;
  hw_groups: number;
  recent_breaks: number;
  reports_used: number;
}

export const POLICY = {
  z: 1.96,
  halfLifeDays: 180,
  otherBuildFactor: 0.3,
  breakPenalty: 1.5,
  verifiedLower: 0.65,
  verifiedTrusted: 5,
  verifiedDays: 3,
  verifiedHw: 2,
  likelyLower: 0.45,
  likelyTrusted: 3,
  trustedWeight: 0.5,
  probationBelow: 0.3,
  minRunSecs: 300,
  disputeWindowDays: 30,
  brokenUpper: 0.35,
  brokenMinN: 5,
};

export function wilsonLower(pos: number, n: number, z = POLICY.z): number {
  if (n <= 0) return 0;
  const p = Math.min(Math.max(pos / n, 0), 1);
  const z2 = z * z;
  const centre = p + z2 / (2 * n);
  const margin = z * Math.sqrt((p * (1 - p) + z2 / (4 * n)) / n);
  return Math.min(Math.max((centre - margin) / (1 + z2 / n), 0), 1);
}

export function wilsonUpper(pos: number, n: number, z = POLICY.z): number {
  if (n <= 0) return 1;
  const p = Math.min(Math.max(pos / n, 0), 1);
  const z2 = z * z;
  const centre = p + z2 / (2 * n);
  const margin = z * Math.sqrt((p * (1 - p) + z2 / (4 * n)) / n);
  return Math.min(Math.max((centre + margin) / (1 + z2 / n), 0), 1);
}

// Nothing while on probation, rising to a full report at the trusted weight.
function reporterFactor(w: number): number {
  const x = Math.fround(Math.min(Math.max(w, 0), 1));
  return x < Math.fround(POLICY.probationBelow) ? 0 : Math.min(x / POLICY.trustedWeight, 1);
}

function evidenceWeight(r: Report): number {
  const ran = r.ran_secs >= POLICY.minRunSecs;
  if (r.applied_ok && ran) return 1.0;
  if (r.applied_ok) return 0.5;
  return 0.25;
}

export function assess(reports: Report[], fixId: string, build: string, today: number): Summary {
  const latest = new Map<string, Report>();
  for (const r of reports) {
    if (r.fix_id !== fixId || r.day > today) continue;
    const k = r.reporter + '\u0000' + r.build;
    const old = latest.get(k);
    if (!old || r.day >= old.day) latest.set(k, r);
  }
  let pos = 0;
  let n = 0;
  const trusted = new Set<string>();
  const days = new Set<number>();
  const hw = new Set<string>();
  const breakers = new Set<string>();
  const recent = new Set<string>();

  for (const r of latest.values()) {
    const age = today - r.day;
    // Rust stores the weight as f32; round the same way so both sides agree.
    const rw = Math.fround(Math.min(Math.max(r.reporter_weight, 0), 1));
    let w = evidenceWeight(r) * reporterFactor(rw) * Math.pow(0.5, age / POLICY.halfLifeDays);
    const current = r.build === build;
    if (!current) w *= POLICY.otherBuildFactor;
    if (r.outcome === 'worked') { pos += w; n += w; }
    else if (r.outcome === 'no_effect') n += w;
    else n += w * POLICY.breakPenalty;
    if (current) {
      const solid = rw >= POLICY.trustedWeight && r.applied_ok;
      if (solid && r.outcome === 'worked') {
        trusted.add(r.reporter);
        days.add(r.day);
        hw.add(r.hw_group);
      }
      if (age <= POLICY.disputeWindowDays && solid) {
        recent.add(r.reporter);
        if (r.outcome === 'broke') breakers.add(r.reporter);
      }
    }
  }

  const score = wilsonLower(pos, n);
  const upper = wilsonUpper(pos, n);
  const disputed = breakers.size >= 2 && breakers.size * 10 >= recent.size;
  let verdict: Verdict;
  if (latest.size === 0) verdict = 'untested';
  else if (n >= POLICY.brokenMinN && upper < POLICY.brokenUpper) verdict = 'broken';
  else if (disputed) verdict = 'disputed';
  else if (score >= POLICY.verifiedLower && trusted.size >= POLICY.verifiedTrusted && days.size >= POLICY.verifiedDays && hw.size >= POLICY.verifiedHw) verdict = 'verified';
  else if (score >= POLICY.likelyLower && trusted.size >= POLICY.likelyTrusted) verdict = 'likely';
  else verdict = 'reported';

  return {
    verdict, score, weighted_reports: n, trusted_successes: trusted.size,
    days: days.size, hw_groups: hw.size, recent_breaks: breakers.size, reports_used: latest.size,
  };
}

export interface ReporterProfile {
  age_days: number;
  play_hours: number;
  evidence_reports: number;
  agreed: number;
  disagreed: number;
  helpful_votes: number;
  spam_flags: number;
  reports_24h: number;
}

export const TRUSTED_FROM = 0.5;

export function reporterWeight(p: ReporterProfile): number {
  if (p.spam_flags >= 3) return 0.05;
  const f = Math.fround;
  const frac = (x: number, full: number) => f(Math.min(Math.max(f(x) / full, 0), 1));
  const accuracy = (p.agreed + 1) / (p.agreed + p.disagreed + 2);
  let w = f(0.05) + f(0.25) * frac(p.age_days, 60) + f(0.05) * frac(p.play_hours, 10)
    + f(0.35) * frac(p.evidence_reports, 8) + f(0.2) * f(accuracy) + f(0.1) * frac(p.helpful_votes, 5);
  w = f(w);
  if (p.age_days < 14 || p.evidence_reports < 3) w = Math.min(w, f(0.25));
  if (p.disagreed >= 3 && p.agreed === 0) w = f(w * 0.5);
  if (p.reports_24h > 20) w = Math.min(w, f(0.2));
  return Math.min(Math.max(w, f(0.05)), 1);
}
