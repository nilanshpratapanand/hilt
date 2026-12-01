import type { Db } from './db.ts';
import { reporterWeight, assess, type ReporterProfile, type Report, type Outcome } from './score.ts';

export const DAY_MS = 86_400_000;
export const dayOf = (ms: number) => Math.floor(ms / DAY_MS);

interface InstallRow { id: string; created_day: number; agreed: number; disagreed: number; spam_flags: number }

/** Everything the server knows about one install, for the weight formula. */
export async function profileFor(db: Db, install: string, now: number, playHours = 0): Promise<ReporterProfile | null> {
  const row = await db.first<InstallRow>('SELECT * FROM installs WHERE id = ?', install);
  if (!row) return null;
  const ev = await db.first<{ c: number }>('SELECT COUNT(*) AS c FROM reports WHERE install = ? AND applied_ok = 1 AND ran_secs >= 300', install);
  const h = await db.first<{ c: number }>(
    'SELECT COUNT(DISTINCT v.voter) AS c FROM comment_votes v JOIN comments c ON c.id = v.comment_id WHERE c.install = ?', install);
  const r24 = await db.first<{ c: number }>('SELECT COUNT(*) AS c FROM reports WHERE install = ? AND ts > ?', install, now - DAY_MS);
  return {
    age_days: Math.max(0, dayOf(now) - row.created_day),
    play_hours: playHours,
    evidence_reports: ev?.c ?? 0,
    agreed: row.agreed,
    disagreed: row.disagreed,
    helpful_votes: h?.c ?? 0,
    spam_flags: row.spam_flags,
    reports_24h: r24?.c ?? 0,
  };
}

interface ReportRow {
  install: string; fix_id: string; build: string; outcome: Outcome; applied_ok: number;
  ran_secs: number; hw_group: string; play_hours: number; day: number;
}

/** All reports for a fix, each with its reporter's current weight. */
export async function reportsWithWeights(db: Db, fixId: string, now: number): Promise<Report[]> {
  const rows = await db.all<ReportRow>('SELECT * FROM reports WHERE fix_id = ?', fixId);
  if (rows.length === 0) return [];
  const ids = [...new Set(rows.map((r) => r.install))];
  const installs = new Map<string, InstallRow>();
  const evidence = new Map<string, number>();
  const helpful = new Map<string, number>();
  const last24 = new Map<string, number>();
  const sub = 'SELECT install FROM reports WHERE fix_id = ?';
  for (const r of await db.all<InstallRow>(`SELECT * FROM installs WHERE id IN (${sub})`, fixId)) installs.set(r.id, r);
  for (const r of await db.all<{ install: string; c: number }>(
    `SELECT install, COUNT(*) AS c FROM reports WHERE applied_ok = 1 AND ran_secs >= 300 AND install IN (${sub}) GROUP BY install`, fixId)) evidence.set(r.install, r.c);
  for (const r of await db.all<{ install: string; c: number }>(
    `SELECT c.install AS install, COUNT(DISTINCT v.voter) AS c FROM comment_votes v JOIN comments c ON c.id = v.comment_id WHERE c.install IN (${sub}) GROUP BY c.install`, fixId)) helpful.set(r.install, r.c);
  for (const r of await db.all<{ install: string; c: number }>(
    `SELECT install, COUNT(*) AS c FROM reports WHERE ts > ? AND install IN (${sub}) GROUP BY install`, now - DAY_MS, fixId)) last24.set(r.install, r.c);

  return rows.map((r) => {
    const inst = installs.get(r.install);
    const weight = inst
      ? reporterWeight({
          age_days: Math.max(0, dayOf(now) - inst.created_day),
          play_hours: r.play_hours,
          evidence_reports: evidence.get(r.install) ?? 0,
          agreed: inst.agreed,
          disagreed: inst.disagreed,
          helpful_votes: helpful.get(r.install) ?? 0,
          spam_flags: inst.spam_flags,
          reports_24h: last24.get(r.install) ?? 0,
        })
      : 0;
    return {
      reporter: r.install, fix_id: r.fix_id, build: r.build, outcome: r.outcome,
      applied_ok: r.applied_ok === 1, ran_secs: r.ran_secs, day: r.day, hw_group: r.hw_group, reporter_weight: weight,
    };
  });
}

/**
 * Re-counts, from scratch, how often each install's latest report on the current build agreed
 * with a settled verdict (Verified or Broken). Safe to run any number of times.
 */
export async function recomputeAccuracy(db: Db, now: number): Promise<void> {
  const today = dayOf(now);
  const fixes = await db.all<{ fix_id: string; build: string }>(
    'SELECT fix_id, build FROM reports GROUP BY fix_id, build');
  const agreed = new Map<string, number>();
  const disagreed = new Map<string, number>();
  const seenFix = new Set<string>();
  for (const { fix_id } of fixes) {
    if (seenFix.has(fix_id)) continue;
    seenFix.add(fix_id);
    const reports = await reportsWithWeights(db, fix_id, now);
    const builds = [...new Set(reports.map((r) => r.build))];
    for (const build of builds) {
      const s = assess(reports, fix_id, build, today);
      if (s.verdict !== 'verified' && s.verdict !== 'broken') continue;
      for (const r of reports.filter((x) => x.build === build)) {
        const success = r.outcome === 'worked';
        const match = s.verdict === 'verified' ? success : !success;
        const m = match ? agreed : disagreed;
        m.set(r.reporter, (m.get(r.reporter) ?? 0) + 1);
      }
    }
  }
  await db.run('UPDATE installs SET agreed = 0, disagreed = 0');
  for (const [id, c] of agreed) await db.run('UPDATE installs SET agreed = ? WHERE id = ?', c, id);
  for (const [id, c] of disagreed) await db.run('UPDATE installs SET disagreed = ? WHERE id = ?', c, id);
}
