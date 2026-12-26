// SPDX-FileCopyrightText: 2026 KHWLGH
// SPDX-License-Identifier: GPL-3.0-only
// For original project contributions; see COPYRIGHT.
//! Preserve the original drift correction, sample-spread limit and three-pass veto.
use anyhow::{ensure, Context, Result};
use serde_json::Value;
use std::collections::BTreeMap;

const PASSES: usize = 3;
const MIN_BLOCK_MS: f64 = 0.2;
const SPREAD: f64 = 1.5;
const THRESHOLD: f64 = 1.15;

#[derive(Clone, Copy)]
struct Quantiles {
    p50: f64,
    p95: f64,
}

impl Quantiles {
    fn from_samples(values: &Value) -> Result<Self> {
        let mut samples = values
            .as_array()
            .context("missing raw samples")?
            .iter()
            .map(|s| s.as_f64().context("non-numeric sample"))
            .collect::<Result<Vec<_>>>()?;
        ensure!(samples.len() == 20, "expected 20 samples");
        samples.sort_unstable_by(f64::total_cmp);
        ensure!(samples[0] >= 0. && samples[9] > 0., "invalid timing");
        Ok(Self {
            p50: samples[9],
            p95: samples[18],
        })
    }

    fn stable(self) -> bool {
        self.p50 >= MIN_BLOCK_MS && self.p95 <= self.p50 * SPREAD
    }

    fn ratio(self, baseline: Self) -> Option<f64> {
        (self.stable() && baseline.stable()).then_some(self.p50 / baseline.p50)
    }
}

fn median(mut values: [f64; PASSES]) -> f64 {
    values.sort_unstable_by(f64::total_cmp);
    values[1]
}

struct Metric {
    passes: [Quantiles; PASSES],
    summary: Quantiles,
}

fn metrics(report: &Value) -> Result<BTreeMap<String, Metric>> {
    ensure!(
        report["verified"] == true
            && report["sourceStable"] == true
            && report["schema"] == "lapower-gpui-cpu-v1"
            && report["runs"] == 20
            && report["passes"] == PASSES
            && report["warmup"] == 5,
        "incompatible CPU benchmark"
    );
    let mut metrics = BTreeMap::new();
    for case in report["results"].as_array().context("missing cases")? {
        for entry in case["metrics"].as_array().context("missing metrics")? {
            let key = format!(
                "{}@{}",
                entry["name"].as_str().context("missing operation")?,
                case["n"]
            );
            let raw = entry["gpui"]["rawMs"]
                .as_array()
                .context("missing passes")?;
            ensure!(raw.len() == PASSES, "expected three passes for {key}");
            let passes = [
                Quantiles::from_samples(&raw[0])?,
                Quantiles::from_samples(&raw[1])?,
                Quantiles::from_samples(&raw[2])?,
            ];
            let summary = Quantiles {
                p50: median(passes.map(|s| s.p50)),
                p95: median(passes.map(|s| s.p95)),
            };
            ensure!(
                metrics.insert(key, Metric { passes, summary }).is_none(),
                "duplicate metric"
            );
        }
    }
    ensure!(metrics.len() == 15, "incomplete CPU report");
    Ok(metrics)
}

fn adjusted(ratios: BTreeMap<&str, f64>) -> Result<BTreeMap<&str, f64>> {
    ensure!(
        ratios.len() >= 4,
        "fewer than four stable measurements for drift estimation"
    );
    let drift = ratios.values().copied().fold(f64::INFINITY, f64::min);
    Ok(ratios
        .into_iter()
        .map(|(name, ratio)| (name, ratio / drift))
        .collect())
}

pub(super) fn check(reference: &Value, current: &Value) -> Result<()> {
    ensure!(
        reference["environment"] == current["environment"] && current["environment"].is_object(),
        "different benchmark hosts"
    );
    ensure!(
        reference["rust"] == current["rust"] && current["rust"].is_string(),
        "different benchmark toolchains"
    );
    ensure!(
        reference["referenceCommit"] == current["referenceCommit"]
            && current["referenceCommit"].is_string(),
        "different numerical references"
    );
    for (i, case) in current["results"]
        .as_array()
        .context("missing cases")?
        .iter()
        .enumerate()
    {
        for field in ["n", "inputSha256", "segmentsSha256"] {
            ensure!(
                reference["results"][i][field] == case[field],
                "different benchmark input {field}"
            );
        }
    }
    let base = metrics(reference)?;
    let now = metrics(current)?;
    ensure!(base.keys().eq(now.keys()), "different operation sets");
    let stable = adjusted(
        now.iter()
            .filter_map(|(k, m)| m.summary.ratio(base[k].summary).map(|r| (k.as_str(), r)))
            .collect(),
    )?;
    for key in now.keys().filter(|key| !stable.contains_key(key.as_str())) {
        println!("{key:42} report only (block < {MIN_BLOCK_MS} ms or p95/p50 > {SPREAD})");
    }
    let mut failures = BTreeMap::<&str, usize>::new();
    for pass in 0..PASSES {
        let ratios = adjusted(
            now.iter()
                .filter_map(|(k, m)| {
                    m.passes[pass]
                        .ratio(base[k].summary)
                        .map(|r| (k.as_str(), r))
                })
                .collect(),
        )?;
        for (key, ratio) in ratios {
            if stable.contains_key(key) && ratio > THRESHOLD {
                *failures.entry(key).or_default() += 1;
            }
        }
    }
    for (key, ratio) in stable {
        println!(
            "{key:42} adjusted x{ratio:.3}, breaches {}/3",
            failures.get(key).unwrap_or(&0)
        );
    }
    let confirmed = failures
        .into_iter()
        .filter(|(_, n)| *n == PASSES)
        .collect::<Vec<_>>();
    ensure!(confirmed.is_empty(), "confirmed regressions: {confirmed:?}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report() -> Value {
        let metrics: Vec<_> = (0..5)
            .map(|i| json!({"name":format!("metric-{i}"), "gpui":{"rawMs": vec![vec![1.; 20]; 3]}}))
            .collect();
        let cases: Vec<_> = [10_000, 100_000, 1_000_000]
            .into_iter()
            .map(|n| json!({"n":n, "inputSha256":"samples", "segmentsSha256":"segments", "metrics": metrics}))
            .collect();
        json!({
            "schema":"lapower-gpui-cpu-v1", "runs":20, "passes":3, "warmup":5,
            "verified":true, "sourceStable":true,"environment":{"cpu":"test"}, "rust":"test",
            "referenceCommit":"test", "results":cases
        })
    }

    #[test]
    fn ignores_timer_noise_and_requires_a_stable_cohort() {
        let base = Quantiles { p50: 1., p95: 1.5 };
        let short = Quantiles {
            p50: 0.19,
            p95: 0.2,
        };
        let noisy = Quantiles { p50: 1., p95: 1.51 };
        assert_eq!(base.ratio(base), Some(1.));
        assert_eq!(short.ratio(base), None);
        assert_eq!(base.ratio(short), None);
        assert_eq!(noisy.ratio(base), None);
        assert!(adjusted(BTreeMap::from([("a", 1.), ("b", 2.), ("c", 3.)])).is_err());
    }

    #[test]
    fn rejects_changed_inputs_and_confirms_only_three_relative_breaches() {
        let reference = report();
        let mut now = report();
        for case in now["results"].as_array_mut().unwrap() {
            for metric in case["metrics"].as_array_mut().unwrap() {
                metric["gpui"]["rawMs"] = json!(vec![vec![2.; 20]; 3]);
            }
        }
        for pass in 0..3 {
            now["results"][0]["metrics"][0]["gpui"]["rawMs"][pass] = json!(vec![2.4; 20]);
            assert_eq!(check(&reference, &now).is_err(), pass == 2);
        }
        let mut incompatible = report();
        incompatible["results"][1]["segmentsSha256"] = "other".into();
        assert!(check(&reference, &incompatible).is_err());
        incompatible = report();
        incompatible["sourceStable"] = false.into();
        assert!(check(&reference, &incompatible).is_err());
    }
}
