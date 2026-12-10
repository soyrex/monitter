//! Presentation only: an outstanding reply can refer to the pane before a clear or task switch.
use serde_json::Value;

pub(super) fn label(meter: &Value, task: &Value, cleared_at: Option<i64>) -> Option<(String, String)> {
        if meter["taskId"] != task["id"] || meter["nativeSessionId"] != task["nativeSessionId"]
            || cleared_at.is_some_and(|t| meter["clearedAt"].as_i64() != Some(t)) {
            return None;
        }
        let usd = meter["usd"].as_f64().filter(|n| n.is_finite() && *n >= 0.0)?;
        let label = if usd > 0.0 && usd < 0.01 { "Session <$0.01".into() } else { format!("Session ≈${usd:.2}") };
        Some((label,format!("{}: ${usd:.6} since the last session clear.", meter["source"].as_str()?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn only_a_matching_session_may_publish_a_footer_amount() {
        let task = json!({"id":"a","nativeSessionId":"new"});
        let mut meter = json!({"taskId":"a","nativeSessionId":"new","clearedAt":42,"usd":0.125,"source":"API price"});
        assert!(label(&meter,&task,Some(42)).unwrap().0.starts_with("Session ≈$"));
        assert!(label(&meter,&json!({"id":"b","nativeSessionId":"new"}),None).is_none());
        assert!(label(&meter,&json!({"id":"a","nativeSessionId":"old"}),None).is_none());
        assert!(label(&meter,&task,Some(43)).is_none());
        meter["usd"]=json!(0.001); assert_eq!(label(&meter,&task,None).unwrap().0,"Session <$0.01");
        meter["usd"]=json!(0.0); assert_eq!(label(&meter,&task,None).unwrap().0,"Session ≈$0.00");
        meter["usd"]=Value::Null; assert!(label(&meter,&task,None).is_none());
    }
}
