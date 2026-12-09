//! Does a fix really work? Decides from players' reports, and is built so a pile of fake or
//! lazy reports cannot make a fix look verified.
//!
//! Ideas, in plain words:
//! - Every report is one player's result for one fix on one game build. A newer report from the
//!   same player replaces their older one, so repeating yourself never counts twice.
//! - A report is worth more when Hilt itself saw the fix applied and the game stay open
//!   (evidence), and less when it is only a click on "works".
//! - Reporters earn weight: brand-new installs count for nothing until they have a track record.
//!   The server decides that weight; this code only uses it.
//! - The score is the *lower bound* of the Wilson interval (Evan Miller's "How Not To Sort By
//!   Average Rating"), so 2 of 2 never beats 90 of 100.
//! - "Verified" needs several trusted players, on different days and different hardware, on the
//!   same build. Two recent evidence-backed breakages on the current build mark it "Disputed",
//!   which beats any earlier good record (a game update can break a fix overnight).
//! - Old reports fade (half-life), reports from another build count for much less.
//!
//! No formula is fool-proof against a determined attacker with many trusted accounts; this one
//! makes it expensive and bounds how far cheap fakes can move the result (see tests).

use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// The problem is gone.
    Worked,
    /// Applied fine, nothing improved.
    NoEffect,
    /// Made things worse: crash, black screen, won't start.
    Broke,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// Anonymous per-install id (a hash, never a name).
    pub reporter: String,
    pub fix_id: String,
    /// Game build fingerprint (exe version or timestamp, hashed).
    pub build: String,
    pub outcome: Outcome,
    /// Hilt re-read the file after applying and found the change in place.
    pub applied_ok: bool,
    /// Seconds the game stayed open after the fix was applied (Hilt's own watcher).
    pub ran_secs: u32,
    /// Days since 1970-01-01.
    pub day: u32,
    /// Coarse hardware group, e.g. "nvidia-win11". No serials, no model names.
    pub hw_group: String,
    /// 0..=1, assigned by the server from the reporter's track record.
    pub reporter_weight: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// No reports for this build or any other.
    Untested,
    /// Some reports, not enough to say.
    Reported,
    /// Looks good, not yet proven.
    Likely,
    Verified,
    /// Recent evidence-backed breakage on the current build.
    Disputed,
    /// Consistently fails.
    Broken,
}

/// What the badges mean, in plain words:
/// - Verified: 95% sure at least 65% of players succeed, from 5+ trusted players on 3+ days and 2+
///   hardware groups, same game build.
/// - Likely: 95% sure at least 45% succeed, from 3+ trusted players.
/// - Broken: 95% sure fewer than 35% succeed.
#[derive(Debug, Clone)]
pub struct Policy {
    pub z: f64,
    pub half_life_days: f64,
    pub other_build_factor: f64,
    pub break_penalty: f64,
    pub verified_lower: f64,
    pub verified_trusted: usize,
    pub verified_days: usize,
    pub verified_hw: usize,
    pub likely_lower: f64,
    pub likely_trusted: usize,
    pub trusted_weight: f32,
    /// Installs weighing less than this count for nothing in the score (new or flagged).
    pub probation_below: f32,
    pub min_run_secs: u32,
    pub dispute_window_days: u32,
    pub broken_upper: f64,
    pub broken_min_n: f64,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            z: 1.96,
            half_life_days: 180.0,
            other_build_factor: 0.3,
            break_penalty: 1.5,
            verified_lower: 0.65,
            verified_trusted: 5,
            verified_days: 3,
            verified_hw: 2,
            likely_lower: 0.45,
            likely_trusted: 3,
            trusted_weight: 0.5,
            probation_below: 0.3,
            min_run_secs: 300,
            dispute_window_days: 30,
            broken_upper: 0.35,
            broken_min_n: 5.0,
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Summary {
    pub verdict: Verdict,
    /// Wilson lower bound of the success rate, 0..=1.
    pub score: f64,
    pub weighted_reports: f64,
    pub trusted_successes: usize,
    pub days: usize,
    pub hw_groups: usize,
    pub recent_breaks: usize,
    pub reports_used: usize,
}

pub fn wilson_lower(pos: f64, n: f64, z: f64) -> f64 {
    if n <= 0.0 {
        return 0.0;
    }
    let p = (pos / n).clamp(0.0, 1.0);
    let z2 = z * z;
    let centre = p + z2 / (2.0 * n);
    let margin = z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt();
    ((centre - margin) / (1.0 + z2 / n)).clamp(0.0, 1.0)
}

pub fn wilson_upper(pos: f64, n: f64, z: f64) -> f64 {
    if n <= 0.0 {
        return 1.0;
    }
    let p = (pos / n).clamp(0.0, 1.0);
    let z2 = z * z;
    let centre = p + z2 / (2.0 * n);
    let margin = z * ((p * (1.0 - p) + z2 / (4.0 * n)) / n).sqrt();
    ((centre + margin) / (1.0 + z2 / n)).clamp(0.0, 1.0)
}

/// How much of a full report an install's report is worth: nothing while on probation, rising
/// to a full report at the trusted weight.
fn reporter_factor(w: f32, p: &Policy) -> f64 {
    let w = w.clamp(0.0, 1.0);
    if w < p.probation_below {
        0.0
    } else {
        f64::from((w / p.trusted_weight).min(1.0))
    }
}

fn evidence_weight(r: &Report, p: &Policy) -> f64 {
    match (r.applied_ok, r.ran_secs >= p.min_run_secs) {
        (true, true) => 1.0,
        (true, false) => 0.5,
        _ => 0.25,
    }
}

/// Decides for one fix on one game build. `today` is days since 1970-01-01.
pub fn assess(reports: &[Report], fix_id: &str, build: &str, today: u32, p: &Policy) -> Summary {
    // The newest report per (reporter, build) is the only one that counts.
    let mut latest: BTreeMap<(&str, &str), &Report> = BTreeMap::new();
    for r in reports.iter().filter(|r| r.fix_id == fix_id && r.day <= today) {
        let k = (r.reporter.as_str(), r.build.as_str());
        if latest.get(&k).is_none_or(|old| r.day >= old.day) {
            latest.insert(k, r);
        }
    }
    let used = latest.len();
    let (mut pos, mut n) = (0.0f64, 0.0f64);
    let mut trusted: BTreeSet<&str> = BTreeSet::new();
    let (mut days, mut hw) = (BTreeSet::new(), BTreeSet::new());
    let mut breakers: BTreeSet<&str> = BTreeSet::new();
    let mut recent_reporters: BTreeSet<&str> = BTreeSet::new();

    for r in latest.values() {
        let age = f64::from(today - r.day);
        let mut w = evidence_weight(r, p) * reporter_factor(r.reporter_weight, p) * 0.5f64.powf(age / p.half_life_days);
        let current = r.build == build;
        if !current {
            w *= p.other_build_factor;
        }
        match r.outcome {
            Outcome::Worked => {
                pos += w;
                n += w;
            }
            Outcome::NoEffect => n += w,
            Outcome::Broke => n += w * p.break_penalty,
        }
        if current {
            let solid = r.reporter_weight >= p.trusted_weight && r.applied_ok;
            if solid && r.outcome == Outcome::Worked {
                trusted.insert(r.reporter.as_str());
                days.insert(r.day);
                hw.insert(r.hw_group.as_str());
            }
            if today - r.day <= p.dispute_window_days && solid {
                recent_reporters.insert(r.reporter.as_str());
                if r.outcome == Outcome::Broke {
                    breakers.insert(r.reporter.as_str());
                }
            }
        }
    }

    let score = wilson_lower(pos, n, p.z);
    let upper = wilson_upper(pos, n, p.z);
    let disputed = breakers.len() >= 2 && breakers.len() * 10 >= recent_reporters.len();
    let verdict = if used == 0 {
        Verdict::Untested
    } else if n >= p.broken_min_n && upper < p.broken_upper {
        Verdict::Broken
    } else if disputed {
        Verdict::Disputed
    } else if score >= p.verified_lower && trusted.len() >= p.verified_trusted && days.len() >= p.verified_days && hw.len() >= p.verified_hw {
        Verdict::Verified
    } else if score >= p.likely_lower && trusted.len() >= p.likely_trusted {
        Verdict::Likely
    } else {
        Verdict::Reported
    };
    Summary {
        verdict,
        score,
        weighted_reports: n,
        trusted_successes: trusted.len(),
        days: days.len(),
        hw_groups: hw.len(),
        recent_breaks: breakers.len(),
        reports_used: used,
    }
}

/// What the server knows about one install, used to decide how much its reports count.
///
/// Every signal is capped, and two hard caps stop any mix of cheap signals from reaching trusted
/// weight: an install needs both 14+ days of age and 3+ evidence-backed reports. Play time is
/// self-reported and worth almost nothing; comments add little. Farming them gets nowhere.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReporterProfile {
    /// Days since the install first contacted the server.
    pub age_days: u32,
    /// Hours Hilt itself measured this install playing the game the report is about.
    pub play_hours: f32,
    /// Past reports where Hilt saw the fix applied and the game stay open.
    pub evidence_reports: u32,
    /// Past reports that matched the later Verified/Broken verdict, and ones that did not.
    pub agreed: u32,
    pub disagreed: u32,
    /// Distinct trusted installs that marked this install's comments helpful.
    pub helpful_votes: u32,
    /// Comments flagged as spam (links, copies, nonsense).
    pub spam_flags: u32,
    /// Reports sent in the last 24 hours.
    pub reports_24h: u32,
}

pub const TRUSTED_FROM: f32 = 0.5;

pub fn reporter_weight(p: &ReporterProfile) -> f32 {
    if p.spam_flags >= 3 {
        return 0.05;
    }
    let frac = |x: f32, full: f32| (x / full).clamp(0.0, 1.0);
    let accuracy = (p.agreed as f32 + 1.0) / ((p.agreed + p.disagreed) as f32 + 2.0);
    let mut w = 0.05
        + 0.25 * frac(p.age_days as f32, 60.0)
        + 0.05 * frac(p.play_hours, 10.0)
        + 0.35 * frac(p.evidence_reports as f32, 8.0)
        + 0.20 * accuracy
        + 0.10 * frac(p.helpful_votes as f32, 5.0);
    // Cheap signals alone never matter: below this age or evidence history an install stays on
    // probation (its reports count for nothing in the score).
    if p.age_days < 14 || p.evidence_reports < 3 {
        w = w.min(0.25);
    }
    if p.disagreed >= 3 && p.agreed == 0 {
        w *= 0.5;
    }
    if p.reports_24h > 20 {
        w = w.min(0.2);
    }
    w.clamp(0.05, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const Z: f64 = 1.96;

    fn rep(who: &str, outcome: Outcome, day: u32, hw: &str) -> Report {
        Report {
            reporter: who.into(),
            fix_id: "f".into(),
            build: "b1".into(),
            outcome,
            applied_ok: true,
            ran_secs: 900,
            day,
            hw_group: hw.into(),
            reporter_weight: 1.0,
        }
    }

    fn good(n: usize) -> Vec<Report> {
        (0..n).map(|i| rep(&format!("u{i}"), Outcome::Worked, 1000 + i as u32, if i % 2 == 0 { "nvidia-win11" } else { "amd-win10" })).collect()
    }

    #[test]
    fn wilson_matches_known_values() {
        assert_eq!(wilson_lower(0.0, 0.0, Z), 0.0);
        assert!((wilson_lower(1.0, 1.0, Z) - 0.2065).abs() < 5e-4);
        assert!((wilson_lower(10.0, 10.0, Z) - 0.7225).abs() < 5e-4);
        // Plain Wilson. (The 0.6308 some libraries print for 100/140 includes a continuity correction.)
        assert!((wilson_lower(100.0, 140.0, Z) - 0.6345).abs() < 5e-4);
        // few perfect ratings never beat many good ones
        assert!(wilson_lower(2.0, 2.0, Z) < wilson_lower(90.0, 100.0, Z));
    }

    #[test]
    fn five_trusted_players_on_different_days_and_hardware_verify() {
        let s = assess(&good(8), "f", "b1", 1010, &Policy::default());
        assert_eq!(s.verdict, Verdict::Verified, "{s:?}");
        assert!(s.score >= 0.65);
        // the same data with only one hardware group is not enough
        let one_hw: Vec<_> = good(8).into_iter().map(|r| Report { hw_group: "same".into(), ..r }).collect();
        assert_ne!(assess(&one_hw, "f", "b1", 1010, &Policy::default()).verdict, Verdict::Verified);
        // ... nor all on one day
        let one_day: Vec<_> = good(8).into_iter().map(|r| Report { day: 1005, ..r }).collect();
        assert_ne!(assess(&one_day, "f", "b1", 1010, &Policy::default()).verdict, Verdict::Verified);
    }

    #[test]
    fn too_few_reports_stay_short_of_verified() {
        assert_eq!(assess(&[], "f", "b1", 1010, &Policy::default()).verdict, Verdict::Untested);
        assert_eq!(assess(&good(1), "f", "b1", 1010, &Policy::default()).verdict, Verdict::Reported);
        assert_eq!(assess(&good(3), "f", "b1", 1010, &Policy::default()).verdict, Verdict::Reported);
        assert_eq!(assess(&good(4), "f", "b1", 1010, &Policy::default()).verdict, Verdict::Likely);
        assert_eq!(assess(&good(6), "f", "b1", 1010, &Policy::default()).verdict, Verdict::Likely);
        assert_eq!(assess(&good(8), "f", "b1", 1010, &Policy::default()).verdict, Verdict::Verified);
    }

    #[test]
    fn one_player_repeating_counts_once() {
        let spam: Vec<_> = (0..200).map(|d| rep("same", Outcome::Worked, 800 + d, "nvidia-win11")).collect();
        let s = assess(&spam, "f", "b1", 1010, &Policy::default());
        assert_eq!(s.reports_used, 1);
        assert_ne!(s.verdict, Verdict::Verified);
        // a later honest change of mind replaces the earlier report
        let mut v = vec![rep("a", Outcome::Worked, 1000, "x"), rep("a", Outcome::NoEffect, 1005, "x")];
        v.extend(good(0));
        assert_eq!(assess(&v, "f", "b1", 1010, &Policy::default()).trusted_successes, 0);
    }

    #[test]
    fn hundreds_of_new_unevidenced_accounts_cannot_verify() {
        let fakes: Vec<_> = (0..500)
            .map(|i| Report { applied_ok: false, ran_secs: 0, reporter_weight: 0.2, ..rep(&format!("bot{i}"), Outcome::Worked, 1000 + (i % 9) as u32, if i % 2 == 0 { "a" } else { "b" }) })
            .collect();
        let s = assess(&fakes, "f", "b1", 1010, &Policy::default());
        assert_eq!(s.trusted_successes, 0);
        assert!(s.verdict != Verdict::Verified && s.verdict != Verdict::Likely, "{s:?}");
    }

    #[test]
    fn fakes_cannot_drown_out_trusted_players_either() {
        let mut v = good(6);
        v.extend((0..300).map(|i| Report { applied_ok: false, ran_secs: 0, reporter_weight: 0.2, ..rep(&format!("bot{i}"), Outcome::Broke, 1005, "a") }));
        let s = assess(&v, "f", "b1", 1010, &Policy::default());
        assert_eq!(s.recent_breaks, 0, "unevidenced new accounts cannot dispute");
        assert_ne!(s.verdict, Verdict::Disputed);
    }

    #[test]
    fn two_evidence_backed_breaks_on_current_build_dispute_a_verified_fix() {
        let mut v = good(8);
        v.push(rep("x1", Outcome::Broke, 1008, "nvidia-win11"));
        v.push(rep("x2", Outcome::Broke, 1009, "amd-win10"));
        let s = assess(&v, "f", "b1", 1010, &Policy::default());
        assert_eq!(s.verdict, Verdict::Disputed, "{s:?}");
        // one break among many is noise, not a dispute
        let mut v = good(8);
        v.push(rep("x1", Outcome::Broke, 1008, "nvidia-win11"));
        assert_ne!(assess(&v, "f", "b1", 1010, &Policy::default()).verdict, Verdict::Disputed);
    }

    #[test]
    fn a_new_game_build_starts_over() {
        let s = assess(&good(8), "f", "b2", 1010, &Policy::default());
        assert_ne!(s.verdict, Verdict::Verified, "good on b1 is not proof for b2");
        assert_eq!(s.trusted_successes, 0);
    }

    #[test]
    fn old_reports_fade() {
        let old: Vec<_> = (0..6).map(|i| rep(&format!("u{i}"), Outcome::Worked, 100 + i as u32, if i % 2 == 0 { "a" } else { "b" })).collect();
        let fresh = assess(&old, "f", "b1", 110, &Policy::default());
        let stale = assess(&old, "f", "b1", 110 + 720, &Policy::default());
        assert!(stale.weighted_reports < fresh.weighted_reports / 8.0);
    }

    #[test]
    fn consistent_failures_mark_it_broken() {
        let v: Vec<_> = (0..8).map(|i| rep(&format!("u{i}"), Outcome::NoEffect, 1000 + i, "a")).collect();
        assert_eq!(assess(&v, "f", "b1", 1010, &Policy::default()).verdict, Verdict::Broken);
    }

    #[test]
    fn evidence_matters() {
        let strong = rep("a", Outcome::Worked, 1000, "x");
        let weak = Report { applied_ok: false, ran_secs: 0, ..rep("b", Outcome::Worked, 1000, "x") };
        let p = Policy::default();
        assert!(evidence_weight(&strong, &p) > evidence_weight(&weak, &p));
    }

    #[test]
    fn reporter_weight_needs_age_and_evidence_history() {
        let fresh = ReporterProfile::default();
        assert!(reporter_weight(&fresh) < 0.3);
        // everything cheap maxed out, but no evidence history: stays untrusted
        let farmer = ReporterProfile { age_days: 400, play_hours: 500.0, helpful_votes: 50, evidence_reports: 2, ..Default::default() };
        assert!(reporter_weight(&farmer) <= 0.25, "{}", reporter_weight(&farmer));
        // a real regular: older, evidence-backed, accurate
        let regular = ReporterProfile { age_days: 40, play_hours: 12.0, evidence_reports: 6, agreed: 4, disagreed: 0, ..Default::default() };
        assert!(reporter_weight(&regular) >= TRUSTED_FROM);
        // a week-old install with a few good reports is still capped
        let young = ReporterProfile { age_days: 10, evidence_reports: 10, agreed: 8, ..Default::default() };
        assert!(reporter_weight(&young) <= 0.25);
    }

    #[test]
    fn reporter_weight_drops_for_spam_bursts_and_bad_record() {
        let good = ReporterProfile { age_days: 60, play_hours: 20.0, evidence_reports: 8, agreed: 6, ..Default::default() };
        let w = reporter_weight(&good);
        assert!(w >= 0.8);
        assert!(reporter_weight(&ReporterProfile { spam_flags: 3, ..good.clone() }) <= 0.05);
        assert!(reporter_weight(&ReporterProfile { reports_24h: 50, ..good.clone() }) <= 0.2);
        assert!(reporter_weight(&ReporterProfile { agreed: 0, disagreed: 5, ..good.clone() }) < w / 2.0 + 0.01);
        // comments alone cannot lift a weak install to trusted
        let commenter = ReporterProfile { age_days: 3, helpful_votes: 100, ..Default::default() };
        assert!(reporter_weight(&commenter) < TRUSTED_FROM);
    }

    #[test]
    fn probation_installs_cannot_sway_the_score_either_way() {
        let p = Policy::default();
        // 8 trusted players say it does nothing; 300 fresh fakes say it works.
        let mut v: Vec<Report> = (0..8u32).map(|i| rep(&format!("u{i}"), Outcome::NoEffect, 1000 + i, "a")).collect();
        v.extend((0..300u32).map(|i| Report { reporter_weight: 0.2, ..rep(&format!("bot{i}"), Outcome::Worked, 1005, "b") }));
        assert_eq!(assess(&v, "f", "b1", 1010, &p).verdict, Verdict::Broken, "fakes must not rescue a broken fix");
        // and the same fakes cannot sink a good one
        let mut v = good(8);
        v.extend((0..300u32).map(|i| Report { reporter_weight: 0.2, outcome: Outcome::NoEffect, ..rep(&format!("bot{i}"), Outcome::Worked, 1005, "b") }));
        assert_eq!(assess(&v, "f", "b1", 1010, &p).verdict, Verdict::Verified);
    }

    #[test]
    fn established_but_not_perfect_weights_still_count_as_a_full_report() {
        let v: Vec<Report> = (0..8u32).map(|i| Report { reporter_weight: 0.83, ..rep(&format!("u{i}"), Outcome::Worked, 1000 + i, if i % 2 == 0 { "n" } else { "a" }) }).collect();
        assert_eq!(assess(&v, "f", "b1", 1010, &Policy::default()).verdict, Verdict::Verified);
    }
}
