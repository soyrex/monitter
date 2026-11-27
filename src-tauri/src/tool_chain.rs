use serde_json::{json, Map, Value};
use std::io::{self, Write};
use std::time::{Duration, Instant};

pub(crate) const TOOLS: &[&str] = &[
    "list_agents",
    "get_report_styles",
    "project_roster_list",
    "project_ideas_list",
    "project_ideas_read",
    "build_queue_list",
];
const MAX_BYTES: usize = 128 * 1024;
const MAX_RETAINED: usize = 256 * 1024;
const MAX_OUTPUT_BYTES: usize = 16 * 1024;
const MAX_STEPS: usize = 8;
const MAX_OUTPUTS: usize = 16;
const DEADLINE: Duration = Duration::from_secs(10);

pub(crate) fn schema() -> Value {
    let reference = json!({"type":"object","properties":{"step":{"type":"integer","minimum":0},"pointer":{"type":"string","maxLength":512}},"required":["step","pointer"],"additionalProperties":false});
    json!({"type":"object","properties":{
        "steps":{"type":"array","minItems":1,"maxItems":MAX_STEPS,"items":{"type":"object","properties":{
            "tool":{"type":"string","enum":TOOLS},"arguments":{"type":"object"},
            "bindings":{"type":"object","additionalProperties":reference.clone()}
        },"required":["tool","arguments"],"additionalProperties":false}},
        "output":{"type":"object","minProperties":1,"maxProperties":MAX_OUTPUTS,"additionalProperties":reference}
    },"required":["steps","output"],"additionalProperties":false})
}

struct Counter {
    used: usize,
    limit: usize,
}
impl Write for Counter {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.used = self
            .used
            .checked_add(bytes.len())
            .ok_or_else(|| io::Error::other("limit"))?;
        if self.used > self.limit {
            return Err(io::Error::other("limit"));
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
fn size<T: serde::Serialize>(value: &T, limit: usize) -> Option<usize> {
    let mut counter = Counter { used: 0, limit };
    serde_json::to_writer(&mut counter, value).ok()?;
    Some(counter.used)
}
fn fail<T>(run_id: &str, step: Option<usize>, category: &str) -> Result<T, String> {
    Err(match step {
        Some(i) => format!("Tool chain {run_id} step {i}: {category}"),
        None => format!("Tool chain {run_id}: {category}"),
    })
}

fn reference(value: &Value, before: usize) -> Option<(usize, &str)> {
    let obj = value.as_object()?;
    if obj.len() != 2 {
        return None;
    }
    let step = usize::try_from(obj.get("step")?.as_u64()?).ok()?;
    let pointer = obj.get("pointer")?.as_str()?;
    if step >= before || pointer.len() > 512 || (!pointer.is_empty() && !pointer.starts_with('/')) {
        return None;
    }
    // JSON Pointer escapes are limited to ~0 and ~1.
    let mut chars = pointer.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' && !matches!(chars.next(), Some('0' | '1')) {
            return None;
        }
    }
    Some((step, pointer))
}

pub(crate) fn run(
    args: Value,
    authorized: impl Fn(&str) -> bool,
    mut invoke: impl FnMut(&str, Value) -> Result<Value, String>,
) -> Result<Value, String> {
    let run_id = uuid::Uuid::new_v4().to_string();
    let started = Instant::now();
    if !authorized("run_tool_chain") || size(&args, MAX_BYTES).is_none() {
        return fail(&run_id, None, "invalid plan");
    }
    let Some(root) = args.as_object() else {
        return fail(&run_id, None, "invalid plan");
    };
    if root.len() != 2 {
        return fail(&run_id, None, "invalid plan");
    }
    let Some(steps) = root.get("steps").and_then(Value::as_array) else {
        return fail(&run_id, None, "invalid plan");
    };
    let Some(output) = root.get("output").and_then(Value::as_object) else {
        return fail(&run_id, None, "invalid plan");
    };
    if steps.is_empty()
        || steps.len() > MAX_STEPS
        || output.is_empty()
        || output.len() > MAX_OUTPUTS
    {
        return fail(&run_id, None, "invalid plan");
    }
    // Check the entire plan before invoking any tool, including authorization and
    // ordinary argument validation. Binding placeholders have the target's type.
    for (index, step) in steps.iter().enumerate() {
        let Some(obj) = step.as_object() else {
            return fail(&run_id, Some(index), "invalid plan");
        };
        if obj
            .keys()
            .any(|k| !matches!(k.as_str(), "tool" | "arguments" | "bindings"))
        {
            return fail(&run_id, Some(index), "invalid plan");
        }
        let Some(tool) = obj.get("tool").and_then(Value::as_str) else {
            return fail(&run_id, Some(index), "invalid plan");
        };
        if !TOOLS.contains(&tool) || !authorized(tool) {
            return fail(&run_id, Some(index), "invalid plan");
        }
        let Some(mut arguments) = obj.get("arguments").and_then(Value::as_object).cloned() else {
            return fail(&run_id, Some(index), "invalid plan");
        };
        if let Some(bindings) = obj.get("bindings") {
            let Some(bindings) = bindings.as_object() else {
                return fail(&run_id, Some(index), "invalid plan");
            };
            for (key, binding) in bindings {
                if arguments.contains_key(key) || reference(binding, index).is_none() {
                    return fail(&run_id, Some(index), "invalid plan");
                }
                let placeholder = match (tool, key.as_str()) {
                    ("list_agents", "query") | ("project_ideas_read", "idea_id") => {
                        json!("placeholder")
                    }
                    ("list_agents", "active_only") => json!(true),
                    ("project_roster_list", "resources") => json!([]),
                    _ => return fail(&run_id, Some(index), "invalid plan"),
                };
                arguments.insert(key.clone(), placeholder);
            }
        }
        if !super::valid(tool, &Value::Object(arguments)) {
            return fail(&run_id, Some(index), "invalid plan");
        }
    }
    if output.iter().any(|(alias, r)| {
        alias.is_empty() || alias.len() > 128 || reference(r, steps.len()).is_none()
    }) {
        return fail(&run_id, None, "invalid plan");
    }
    let mut results: Vec<Value> = Vec::with_capacity(steps.len());
    let mut retained = 0usize;
    for (step_index, step) in steps.iter().enumerate() {
        if started.elapsed() >= DEADLINE {
            return fail(&run_id, Some(step_index), "deadline exceeded");
        }
        let tool = step["tool"].as_str().unwrap();
        let mut arguments = step["arguments"].as_object().unwrap().clone();
        if let Some(bindings) = step.get("bindings").and_then(Value::as_object) {
            for (key, binding) in bindings {
                let (index, pointer) = reference(binding, results.len()).unwrap();
                let Some(value) = results[index].pointer(pointer) else {
                    return fail(&run_id, None, "invalid plan");
                };
                if size(value, MAX_BYTES).is_none() {
                    return fail(&run_id, Some(step_index), "argument limit exceeded");
                }
                arguments.insert(key.clone(), value.clone());
                if size(&arguments, MAX_BYTES).is_none() {
                    return fail(&run_id, Some(step_index), "argument limit exceeded");
                }
            }
        }
        let arguments = Value::Object(arguments);
        if size(&arguments, MAX_BYTES).is_none() || !super::valid(tool, &arguments) {
            return fail(&run_id, Some(step_index), "invalid arguments");
        }
        if !authorized("run_tool_chain") || !authorized(tool) {
            return fail(&run_id, Some(step_index), "not authorized");
        }
        let Ok(result) = invoke(tool, arguments) else {
            return fail(&run_id, Some(step_index), "invocation failed");
        };
        if started.elapsed() >= DEADLINE {
            return fail(&run_id, Some(step_index), "deadline exceeded");
        }
        let Some(bytes) = size(&result, MAX_BYTES.min(MAX_RETAINED - retained)) else {
            return fail(&run_id, Some(step_index), "result limit exceeded");
        };
        retained += bytes;
        results.push(result);
    }
    if started.elapsed() >= DEADLINE {
        return fail(&run_id, None, "deadline exceeded");
    }
    if !authorized("run_tool_chain")
        || steps
            .iter()
            .any(|step| !authorized(step["tool"].as_str().unwrap()))
    {
        return fail(&run_id, None, "not authorized");
    }
    let mut selected = Map::new();
    for (alias, r) in output {
        let (index, pointer) = reference(r, results.len()).unwrap();
        let Some(value) = results[index].pointer(pointer) else {
            return fail(&run_id, None, "invalid plan");
        };
        if size(value, MAX_OUTPUT_BYTES).is_none() {
            return fail(&run_id, None, "output limit exceeded");
        }
        selected.insert(alias.clone(), value.clone());
        if size(&selected, MAX_OUTPUT_BYTES).is_none() {
            return fail(&run_id, None, "output limit exceeded");
        }
    }
    let result = Value::Object(selected);
    if size(&result, MAX_OUTPUT_BYTES).is_none() {
        return fail(&run_id, None, "output limit exceeded");
    }
    if started.elapsed() >= DEADLINE {
        return fail(&run_id, None, "deadline exceeded");
    }
    if !authorized("run_tool_chain")
        || steps
            .iter()
            .any(|step| !authorized(step["tool"].as_str().unwrap()))
    {
        return fail(&run_id, None, "not authorized");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;
    #[test]
    fn binds_and_selects_only_requested_values() {
        let plan = json!({"steps":[{"tool":"project_ideas_list","arguments":{}},{"tool":"project_ideas_read","arguments":{},"bindings":{"idea_id":{"step":0,"pointer":"/ideas/0/id"}}}],"output":{"idea":{"step":1,"pointer":"/idea"}}});
        let result = run(
            plan,
            |_| true,
            |name, args| match name {
                "project_ideas_list" => {
                    Ok(json!({"ideas":[{"id":"a","title":"Idea"}],"secret":"hidden"}))
                }
                _ => {
                    assert_eq!(args, json!({"idea_id":"a"}));
                    Ok(json!({"idea":{"id":"a","title":"Idea"},"secret":"hidden"}))
                }
            },
        )
        .unwrap();
        assert_eq!(result, json!({"idea":{"id":"a","title":"Idea"}}));
    }
    #[test]
    fn preflight_rejects_invalid_or_unauthorized_later_steps() {
        let count = Cell::new(0);
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}},{"tool":"project_ideas_read","arguments":{"idea_id":"a","bad":"bad"}}],"output":{"x":{"step":0,"pointer":""}}});
        assert!(run(
            plan,
            |_| true,
            |_, _| {
                count.set(count.get() + 1);
                Ok(json!({}))
            }
        )
        .is_err());
        assert_eq!(count.get(), 0);
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}}],"output":{"x":{"step":0,"pointer":""}}});
        assert!(run(plan, |name| name != "list_agents", |_, _| panic!()).is_err());
    }
    #[test]
    fn hides_errors_and_rejects_bad_resolved_types() {
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}},{"tool":"project_ideas_read","arguments":{},"bindings":{"idea_id":{"step":0,"pointer":"/id"}}}],"output":{"x":{"step":1,"pointer":""}}});
        assert!(run(plan, |_| true, |_, _| Ok(json!({"id":42})))
            .unwrap_err()
            .ends_with("step 1: invalid arguments"));
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}}],"output":{"x":{"step":0,"pointer":""}}});
        let error = run(plan, |_| true, |_, _| Err("secret".into())).unwrap_err();
        assert!(error.ends_with("step 0: invocation failed"));
        assert!(!error.contains("secret"));
    }
    #[test]
    fn limits_pointers_allowlist_and_revocation() {
        assert!(reference(&json!({"step":0,"pointer":"/a~2b"}), 1).is_none());
        assert!(reference(&json!({"step":1,"pointer":""}), 1).is_none());
        assert!(!TOOLS.contains(&"delegate_task"));
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}}],"output":{"x":{"step":0,"pointer":""}}});
        let error = run(
            plan.clone(),
            |_| true,
            |_, _| Ok(json!("x".repeat(MAX_OUTPUT_BYTES))),
        )
        .unwrap_err();
        assert!(error.ends_with("output limit exceeded"));
        let error = run(
            plan.clone(),
            |_| true,
            |_, _| Ok(json!("x".repeat(MAX_BYTES))),
        )
        .unwrap_err();
        assert!(error.ends_with("step 0: result limit exceeded"));
        let calls = Cell::new(0);
        let error = run(
            plan,
            |name| {
                if name == "run_tool_chain" {
                    calls.set(calls.get() + 1);
                    calls.get() < 3
                } else {
                    true
                }
            },
            |_, _| Ok(json!({})),
        )
        .unwrap_err();
        assert!(error.ends_with("not authorized"));
    }
    #[test]
    fn rejects_cumulative_results_and_missing_pointers() {
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}},{"tool":"list_agents","arguments":{}},{"tool":"list_agents","arguments":{}}],"output":{"x":{"step":0,"pointer":""}}});
        let error = run(plan, |_| true, |_, _| Ok(json!("x".repeat(100_000)))).unwrap_err();
        assert!(error.ends_with("step 2: result limit exceeded"));
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}}],"output":{"x":{"step":0,"pointer":"/missing"}}});
        assert!(run(plan, |_| true, |_, _| Ok(json!({})))
            .unwrap_err()
            .ends_with("invalid plan"));
        let plan = json!({"steps":[{"tool":"list_agents","arguments":{}},{"tool":"project_ideas_read","arguments":{},"bindings":{"idea_id":{"step":0,"pointer":"/missing"}}}],"output":{"x":{"step":1,"pointer":""}}});
        assert!(run(plan, |_| true, |_, _| Ok(json!({}))).is_err());
    }
}
