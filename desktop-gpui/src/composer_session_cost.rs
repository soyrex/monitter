//! Presentation only. Switching units never fetches usage or changes the session.
use serde_json::Value;

#[derive(Clone, Copy, Default)]
pub(super) enum Unit {
    #[default]
    Price,
    Tokens,
}

impl Unit {
    pub(super) fn toggle(&mut self) {
        *self = match self { Self::Price => Self::Tokens, Self::Tokens => Self::Price };
    }
}

fn price(usd: f64) -> String {
    if usd == 0.0 || usd >= 0.01 { return format!("~${usd:.2}"); }
    if usd < 0.000001 { return format!("~${usd:.1e}"); }
    format!("~${usd:.6}").trim_end_matches('0').to_owned()
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut result = String::new();
    for (i,c) in digits.chars().enumerate() {
        if i != 0 && (digits.len()-i)%3 == 0 { result.push(','); }
        result.push(c);
    }
    result
}

pub(super) fn label(meter: &Value, task: &Value, cleared_at: Option<i64>, unit: Unit) -> Option<(String, String)> {
    if meter["taskId"] != task["id"] || meter["nativeSessionId"] != task["nativeSessionId"]
        || cleared_at.is_some_and(|t| meter["clearedAt"].as_i64() != Some(t)) { return None; }
    let usd = meter["usd"].as_f64().filter(|n| n.is_finite() && *n >= 0.0)?;
    Some(match unit {
        Unit::Price => (price(usd), format!("{}: ${usd:.6} since the last clear. Click to show tokens.",meter["source"].as_str()?)),
        Unit::Tokens => match meter["totalTokens"].as_u64() {
            Some(n) => (format!("{} {}", grouped(n), if n==1 {"token"} else {"tokens"}), "Total tokens since the last clear. Click to show price.".into()),
            None if meter.get("totalTokens").is_none() => ("Restart for tokens".into(), "The running Monitter server predates token reporting. Choose ‘Restart Monitter when agents finish’ in the tray, not a window-only restart. Click to show price.".into()),
            None => ("Tokens unavailable".into(), "No complete token count for this session. Click to show price.".into()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test] fn toggle_is_local_and_reversible() {
        let task=json!({"id":"a","nativeSessionId":"new"});
        let meter=json!({"taskId":"a","nativeSessionId":"new","usd":0.42,"source":"API price","totalTokens":12345});
        let mut unit=Unit::default(); let display=|u|label(&meter,&task,None,u).unwrap().0;
        assert_eq!(display(unit),"~$0.42");unit.toggle();assert_eq!(display(unit),"12,345 tokens");
        assert_eq!(display(Unit::default()),"~$0.42");unit.toggle();assert_eq!(display(unit),"~$0.42");
    }
    #[test] fn respects_boundaries_and_never_renders_unknown_as_zero() {
        let task=json!({"id":"a","nativeSessionId":"new"});
        let mut m=json!({"taskId":"a","nativeSessionId":"new","clearedAt":42,"usd":0.001,"source":"API price"});
        for u in [Unit::Price,Unit::Tokens] {
            assert!(label(&m,&json!({"id":"b","nativeSessionId":"new"}),None,u).is_none());
            assert!(label(&m,&json!({"id":"a","nativeSessionId":"old"}),None,u).is_none());
            assert!(label(&m,&task,Some(43),u).is_none());
        }
        assert_eq!(label(&m,&task,None,Unit::Price).unwrap().0,"~$0.001");
        assert_eq!(label(&m,&task,None,Unit::Tokens).unwrap().0,"Restart for tokens");
        m["totalTokens"]=Value::Null;
        assert_eq!(label(&m,&task,None,Unit::Tokens).unwrap().0,"Tokens unavailable");
        m["usd"]=json!(0.0);m["totalTokens"]=json!(0);
        assert_eq!(label(&m,&task,None,Unit::Price).unwrap().0,"~$0.00");
        assert_eq!(label(&m,&task,None,Unit::Tokens).unwrap().0,"0 tokens");
        m["usd"]=Value::Null;assert!(label(&m,&task,None,Unit::Tokens).is_none());
    }
}
