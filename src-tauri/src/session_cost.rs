//! Owner desktop session accounting. Never infer dollars from context occupancy or quotas.
use serde_json::Value;
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

pub(crate) fn usd(value: f64) -> Option<f64> {
    (value.is_finite() && value >= 0.0).then_some(value)
}

/// The session key is a provider-supplied path component. Accept only Freehand's generated IDs.
fn freehand_id(id: &str) -> bool {
    let b = id.as_bytes();
    b.len() == 22 && b[8] == b'-' && b[15] == b'-' && b[..8].iter().all(u8::is_ascii_digit)
        && b[9..15].iter().all(u8::is_ascii_digit) && b[16..].iter().all(u8::is_ascii_hexdigit)
}

/// The owner footer can display either measurement independently.
#[derive(Debug, PartialEq)]
pub(crate) struct SessionMeter {
    pub usd: Option<f64>,
    pub tokens: Option<u64>,
}

impl SessionMeter {
    pub fn new(usd: Option<f64>, tokens: Option<u64>) -> Option<Self> {
        (usd.is_some() || tokens.is_some()).then_some(Self { usd, tokens })
    }
}

pub(crate) fn freehand(root: &Path, id: &str) -> Option<SessionMeter> {
    if !freehand_id(id) { return None; }
    let root = root.canonicalize().ok()?;
    let expected = root.join(id).join(".state/meta.json");
    let path = expected.canonicalize().ok()?;
    if path != expected || !path.is_file() { return None; }
    let mut bytes = Vec::new();
    File::open(path).ok()?.take(16385).read_to_end(&mut bytes).ok()?;
    if bytes.len() > 16384 { return None; }
    let meta: Value = serde_json::from_slice(&bytes).ok()?;
    let cost = if meta["cost_known"] == true {
        meta["cost_usd"].as_f64().and_then(usd)
    } else { None };
    // Cached input and reasoning are already included in Freehand's input/output counts.
    let tokens = meta["input_tokens"].as_u64().zip(meta["output_tokens"].as_u64())
        .and_then(|(i,o)| i.checked_add(o));
    SessionMeter::new(cost, tokens)
}

/// Input is canonical (sample IDs already deduplicated), in capture order, for ONE task.
/// Empty final markers establish that a run happened, not that it was free.
pub(crate) fn recorded<'a>(samples: impl Iterator<Item=(&'a str,i64,bool,Option<f64>,bool)>, clear: Option<i64>) -> Option<f64> {
    let mut runs = BTreeMap::<&str, Option<f64>>::new();
    let mut previously_priced = false;
    let mut missing_step = false;
    for (run, started, delta, cost, step_has_no_cost) in samples {
        if clear.is_some_and(|t| started <= t) {
            previously_priced |= cost.and_then(usd).is_some();
            continue;
        }
        missing_step |= step_has_no_cost;
        let entry = runs.entry(run).or_default();
        if let Some(cost) = cost.and_then(usd) {
            *entry = Some(if delta { entry.unwrap_or(0.0) + cost } else { cost });
        }
    }
    if missing_step { return None; }
    if runs.is_empty() { return previously_priced.then_some(0.0); }
    runs.into_values().sum::<Option<f64>>().and_then(usd)
}

/// Sum distinct-step deltas or the latest cumulative amount for each run. Ignore
/// empty final markers; incomplete accounting is unavailable rather than a partial total.
pub(crate) fn recorded_tokens<'a>(samples: impl Iterator<Item=(&'a str, bool, Option<u64>, bool)>) -> Option<u64> {
    let mut runs = BTreeMap::<&str, Option<u64>>::new();
    for (run, delta, count, accounting) in samples {
        let entry = runs.entry(run).or_default();
        if let Some(count) = count {
            *entry = Some(if delta { entry.unwrap_or(0).checked_add(count)? } else { count });
        } else if accounting { return None; }
    }
    runs.into_values().try_fold(0u64, |sum, n| sum.checked_add(n?))
}

/// Claude's total_cost_usd is cumulative for one CLI process, which can serve many user turns.
/// Convert it to a turn amount before the resident process can accept the next prompt.
pub(crate) fn claude_result_cost(previous: &mut Option<f64>, result: &mut Value) {
    let current = result.get("total_cost_usd").and_then(Value::as_f64).and_then(usd);
    let delta = previous.zip(current).and_then(|(old,new)| usd(new-old));
    *previous = current;
    if let Some(obj) = result.as_object_mut() {
        obj.remove("total_cost_usd");
        if let Some(cost) = delta { obj.insert("total_cost_usd".into(), cost.into()); }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn reset_uses_start_not_arrival_and_does_not_limit_runs() {
        let names: Vec<_> = (0..100).map(|i|i.to_string()).collect();
        let mut rows: Vec<_> = names.iter().enumerate().map(|(i,id)|(id.as_str(),i as i64,false,Some(1.),false)).collect();
        rows.push(("late old", 50, true, Some(99.), false));
        assert_eq!(recorded(rows.iter().copied(),Some(50)),Some(49.));
        assert_eq!(recorded(rows.iter().copied(),Some(100)),Some(0.));
    }
    #[test] fn missing_is_not_free_and_snapshots_do_not_add() {
        let samples=[("a",1,false,Some(0.1),false),("a",1,false,Some(0.2),false),("b",2,true,Some(0.3),false),("b",2,false,None,false)];
        assert_eq!(recorded(samples.into_iter(),None),Some(0.5));
        assert_eq!(recorded(samples.into_iter().chain([("c",3,false,None,false)]),None),None);
        assert_eq!(recorded(samples.into_iter().chain([("b",2,true,None,true)]),None),None);
        assert_eq!(recorded([("a",1,false,Some(0.),false)].into_iter(),None),Some(0.));
        assert_eq!(recorded([].into_iter(),None),None);
    }
    #[test] fn resident_claude_counts_each_result_once() {
        let mut prev=Some(0.0);
        for (total,expected) in [(0.25,0.25),(0.5,0.25),(0.5,0.)] {
            let mut result=serde_json::json!({"total_cost_usd":total});
            claude_result_cost(&mut prev,&mut result);assert_eq!(result["total_cost_usd"],expected);
        }
    }
    #[test] fn token_totals_respect_snapshots_missing_steps_and_final_markers() {
        let rows=[("a",false,Some(10),true),("a",false,Some(12),true),
            ("b",true,Some(3),true),("b",true,Some(4),true),("b",false,None,false)];
        assert_eq!(recorded_tokens(rows.into_iter()),Some(19));
        assert_eq!(recorded_tokens(rows.into_iter().chain([("b",true,None,true)])),None);
        assert_eq!(recorded_tokens(rows.into_iter().chain([("c",false,None,false)])),None);
    }
    #[test] fn freehand_reads_only_known_session_summary() {
        let root=std::env::temp_dir().join(format!("monitter-cost-{}",std::process::id()));
        let id="20261210-174652-325f95";
        let dir=root.join(id).join(".state");std::fs::create_dir_all(&dir).unwrap();
        let meta=dir.join("meta.json");std::fs::write(&meta,r#"{"cost_known":true,"cost_usd":0.125,"input_tokens":150,"output_tokens":20,"cached_tokens":75,"reasoning_tokens":5}"#).unwrap();
        assert_eq!(freehand(&root,id),SessionMeter::new(Some(0.125), Some(170)));assert_eq!(freehand(&root,"../escape"),None);
        std::fs::write(&meta,r#"{"cost_known":false,"cost_usd":0}"#).unwrap();assert_eq!(freehand(&root,id),None);
        std::fs::write(&meta,r#"{"cost_known":false,"cost_usd":0,"input_tokens":150,"output_tokens":20}"#).unwrap();
        assert_eq!(freehand(&root,id), SessionMeter::new(None, Some(170)));
        std::fs::remove_dir_all(root).unwrap();
    }
}

/// Separate from the provider's costUsd: this is an API list-price estimate.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all="camelCase")]
pub struct CodexRequestCost { pub through: u64, pub count: u64, pub usd: Option<f64> }

pub(crate) fn codex_request(model: &str, fast: bool, usage: &Value) -> Option<CodexRequestCost> {
    let last = &usage["last"];
    let count = last["totalTokens"].as_u64()?;
    let through = usage["total"]["totalTokens"].as_u64()?;
    let amount = (|| {
        if fast { return None; }
        let input = last["inputTokens"].as_u64()?;
        let cached = last["cachedInputTokens"].as_u64()?;
        let written = if last["cacheWriteInputTokens"].is_null() { 0 } else { last["cacheWriteInputTokens"].as_u64()? };
        let output = last["outputTokens"].as_u64()?;
        if input.checked_add(output)? != count { return None; }
        // Standard USD / million tokens, Freehand's published OpenAI pricing snapshot
        // (2026-10-11). Exact model IDs only; unknown aliases and priority tiers are unpriced.
        let (i,r,w,o) = match model {
            "gpt-6.2-astra" => (8.,0.4,10.,40.),
            "gpt-6.2-sol"|"gpt-6.1-sol" => (2.,0.1,2.5,10.),
            "gpt-6.1-terra" => (1.,0.05,1.25,5.),
            "gpt-6-astra" => (10.,1.,12.5,50.), "gpt-6-sol" => (2.,0.2,2.5,10.),
            "gpt-6-luna" => (0.1,0.01,0.125,0.5), _ => return None,
        };
        let plain = input.checked_sub(cached)?.checked_sub(written)?;
        let long = input > 272_000;
        Some(((plain as f64*i + cached as f64*r + written as f64*w)*if long {2.} else {1.}
            + output as f64*o*if long {1.5} else {1.})/1e6)
    })();
    Some(CodexRequestCost { through, count, usd:amount })
}

/// Require continuous token coverage. A missing rate invalidates only the USD total.
pub(crate) fn codex_total<'a>(meters: impl Iterator<Item=&'a CodexRequestCost>) -> Option<SessionMeter> {
    let mut through = None;
    let mut total = Some(0.0);
    for meter in meters {
        if through == Some(meter.through) { continue; }
        if meter.through.checked_sub(through.unwrap_or(0))? != meter.count { return None; }
        total = total.zip(meter.usd).and_then(|(sum, cost)| usd(sum + usd(cost)?));
        through = Some(meter.through);
    }
    SessionMeter::new(total, Some(through?))
}

#[cfg(test)]
mod codex_tests {
    use super::*;
    #[test] fn prices_only_covered_calls_and_deduplicates_snapshots() {
        let u=serde_json::json!({"last":{"inputTokens":100,"cachedInputTokens":60,"outputTokens":10,"totalTokens":110},"total":{"totalTokens":110}});
        let a=codex_request("gpt-6.2-astra",false,&u).unwrap();
        assert_eq!(a.usd,Some((40.*8.+60.*0.4+10.*40.)/1e6));
        let b=CodexRequestCost {through:220,..a.clone()};
        assert_eq!(codex_total([&a,&a,&b].into_iter()),SessionMeter::new(a.usd.map(|v| 2.*v), Some(220)));
        assert_eq!(codex_total([&b].into_iter()),None);
        let unpriced = codex_request("unknown",false,&u).unwrap();
        assert_eq!(codex_total([&unpriced,&unpriced,&b].into_iter()), SessionMeter::new(None, Some(220)));
        let gap = CodexRequestCost {through:221,..b.clone()};
        assert!(codex_total([&unpriced,&gap].into_iter()).is_none());
        assert!(codex_total([&a,&b,&unpriced].into_iter()).is_none());
        assert!(codex_total(std::iter::empty()).is_none());
        assert!(codex_request("gpt-6.2-astra",true,&u).unwrap().usd.is_none());
    }
}
