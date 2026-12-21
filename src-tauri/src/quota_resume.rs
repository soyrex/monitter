//! Quota pauses belong to an interrupted conversation, not to an open window.
//! Observe only the running -> terminal transition; never scan imported history
//! or interpret a user prompt, tool payload or streaming fragment as consent.
use crate::{
    model::{id, now, QuotaResume, QuotaResumePolicy, Snapshot, Task},
    Service,
};
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use regex::Regex;
use std::sync::{Arc, LazyLock};

const RESUME: &str = "Resume where we paused for quota";
const MAX_WAIT: i64 = 32 * 86_400_000;

// Keep this anchored: discussing a provider's error in an ordinary reply must
// not arm a future turn. In particular a generic HTTP 429 isn't a quota reset.
static NOTICE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
    r"(?i)^\s*(?:⚠\u{fe0f}?\s*)?(?:(?:api error|error|429)\s*[:·-]?\s*)?",
    r"(?:(?:individual |weekly |daily |monthly |usage |session |account |your )?(?:quota|usage limit|session limit|rate limit) (?:has been |is )?(?:reached|exceeded|exhausted)",
    r"|you(?:['’]ve| have) (?:hit|reached|exceeded|exhausted) (?:your |the )?(?:current |weekly |daily |monthly |session )?(?:usage limit|quota|limit|rate limit))\b"
)).unwrap()
});
static RESET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:resets?|try again|retry)\s+(?:(in|at|on)\s+)?(.+)").unwrap()
});
static PART: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^(\d{1,8}(?:\.\d{1,9})?)\s*(days?|d|hours?|hrs?|h|minutes?|mins?|m|seconds?|secs?|s)",
    )
    .unwrap()
});

fn duration_ms(mut input: &str) -> Option<i64> {
    let mut total = 0.0;
    let mut last = i64::MAX;
    while !input.is_empty() {
        let cap = PART.captures(input)?;
        let unit = match cap[2].as_bytes()[0].to_ascii_lowercase() {
            b'd' => 86_400_000,
            b'h' => 3_600_000,
            b'm' => 60_000,
            _ => 1_000,
        };
        if unit >= last {
            return None;
        }
        last = unit;
        total += cap[1].parse::<f64>().ok()? * unit as f64;
        input = input[cap[0].len()..].trim_start_matches([',', ' ']);
        input = input.strip_prefix("and ").unwrap_or(input);
    }
    (total > 0. && total <= MAX_WAIT as f64).then(|| total.ceil() as i64)
}

static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)^(?:(\w{3,9}) (\d{1,2})(?:,? (\d{4}))?,? (?:at )?)?",
        r"(\d{1,2})(?::(\d{2}))?\s*(am|pm)?(?:\s*\(([\w+/\-]+)\))?$"
    ))
    .unwrap()
});

fn clock_reset<T: TimeZone>(cap: &regex::Captures<'_>, at: i64, zone: T) -> Option<i64> {
    let base = DateTime::<Utc>::from_timestamp_millis(at)?.with_timezone(&zone);
    let mut hour: u32 = cap[4].parse().ok()?;
    if let Some(period) = cap.get(6) {
        if !(1..=12).contains(&hour) {
            return None;
        }
        hour = hour % 12
            + if period.as_str().eq_ignore_ascii_case("pm") {
                12
            } else {
                0
            };
    } else if cap.get(5).is_none() {
        return None;
    }
    let clock = NaiveTime::from_hms_opt(
        hour,
        cap.get(5).map_or("0", |v| v.as_str()).parse().ok()?,
        0,
    )?;
    let date = if let Some(month) = cap.get(1) {
        let year = cap
            .get(3)
            .map_or(Some(base.year()), |v| v.as_str().parse().ok())?;
        let month = month
            .as_str()
            .parse::<chrono::Month>()
            .ok()?
            .number_from_month();
        let day = cap[2].parse().ok()?;
        let date = NaiveDate::from_ymd_opt(year, month, day)?;
        if date < base.date_naive() && cap.get(3).is_none() {
            NaiveDate::from_ymd_opt(year + 1, month, day)?
        } else {
            date
        }
    } else if clock < base.time() {
        base.date_naive().succ_opt()?
    } else {
        base.date_naive()
    };
    // Do not guess through a nonexistent or ambiguous DST wall time.
    Some(
        zone.from_local_datetime(&date.and_time(clock))
            .single()?
            .timestamp_millis(),
    )
}

fn reset_at(notice: &str, at: i64) -> Option<i64> {
    let cap = RESET.captures(notice)?;
    let when = cap[2].trim_end_matches(['.', '!', ' ']);
    if cap
        .get(1)
        .is_some_and(|v| v.as_str().eq_ignore_ascii_case("in"))
    {
        return at.checked_add(duration_ms(when)?);
    }
    let instant = if let Ok(iso) = DateTime::parse_from_rfc3339(when) {
        iso.timestamp_millis()
    } else {
        let clock = CLOCK.captures(when)?;
        if let Some(zone) = clock.get(7) {
            clock_reset(&clock, at, zone.as_str().parse::<chrono_tz::Tz>().ok()?)?
        } else {
            clock_reset(&clock, at, Local)?
        }
    };
    (instant > at && instant <= at.saturating_add(MAX_WAIT)).then_some(instant)
}

fn notice(text: &str, at: i64) -> Option<Option<i64>> {
    if text.len() > 2048 || !NOTICE.is_match(text) {
        return None;
    }
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    Some(reset_at(&line, at))
}

fn interruption(state: &Snapshot, task: &Task, first_new_event: usize) -> Option<QuotaResume> {
    let policy = state
        .agents
        .iter()
        .find(|a| a.id == task.agent_id && !a.internal)?
        .auto_resume_after_quota_exhaustions
        .unwrap_or_default();
    if policy == QuotaResumePolicy::No || task.channel_id.is_some() || !eligible(task) {
        return None;
    }
    let indices = state.messages.scope_indices(&task.id);
    let mut turn = indices.iter().rev().filter_map(|&i| state.messages.get(i));
    let mut answer = None;
    let user = turn.find(|m| {
        if m.role == "assistant" && answer.is_none() {
            answer = Some(*m);
        }
        m.role == "user"
    })?;
    // External clients, delegates and service automation must never acquire
    // a new user turn implicitly via the operator's quota setting.
    if user.external_mcp_sender_name.is_some()
        || user.sender_agent_id.is_some()
        || user.collaboration_id.is_some()
        || user.phase.as_deref() == Some("orchestrator_cycle")
    {
        return None;
    }
    let resets_at = answer
        .filter(|a| {
            a.sender_agent_id.is_none()
                && a.collaboration_id.is_none()
                && matches!(a.stream_status.as_deref(), None | Some("complete"))
                && matches!(a.phase.as_deref(), None | Some("final_answer"))
        })
        .and_then(|a| notice(&a.text, a.created_at))
        .or_else(|| {
            if task.status != "error" {
                return None;
            }
            // Only a provider failure committed with this terminal transition
            // is authoritative. Tool errors earlier in the turn are not.
            let event = state
                .events
                .scope_indices(&task.id)
                .iter()
                .rev()
                .take_while(|&&i| i >= first_new_event)
                .filter_map(|&i| state.events.get(i))
                .find(|e| {
                    e.kind == "error"
                        && (e.title == "Resident transport turn failed"
                            || e.title.ends_with(" process failed"))
                })?;
            let detail = event
                .detail
                .strip_prefix("ACP prompt failed: ")
                .or_else(|| event.detail.strip_prefix("ACP idle failed: "))
                .unwrap_or(&event.detail);
            notice(detail, event.created_at)
        })?;
    Some(QuotaResume {
        id: id(),
        resets_at,
        scheduled: policy == QuotaResumePolicy::Always && resets_at.is_some(),
    })
}

fn eligible(task: &Task) -> bool {
    !task.archived
        && matches!(task.status.as_str(), "completed" | "error")
        && task
            .native_session_id
            .as_deref()
            .is_some_and(|id| !id.is_empty())
}

pub(super) fn observe(before: &Snapshot, after: &mut Snapshot, changed: Option<&str>) {
    // The writer serializes task and message commits. Detect only a fresh
    // completion and consume a previous choice on any intervening turn.
    let Some(key) = changed else {
        return;
    };
    let Some(index) = after.tasks.iter().position(|t| t.id == key) else {
        return;
    };
    let task = &after.tasks[index];
    if !eligible(task) {
        after.tasks[index].quota_resume = None;
        return;
    }
    let Some(old) = before
        .tasks
        .get(index)
        .filter(|t| t.id == key)
        .or_else(|| before.tasks.iter().find(|t| t.id == key))
    else {
        return;
    };
    if old.status == "running" {
        after.tasks[index].quota_resume =
            interruption(after, task, before.events.len()).map(Box::new);
    } else if old.native_session_id != task.native_session_id
        || old.agent_id != task.agent_id
        || old.sandbox != task.sandbox
        || old.model_settings != task.model_settings
        || old.provider != task.provider
    {
        after.tasks[index].quota_resume = None;
    }
}

pub(super) fn validate_delivery(
    snapshot: &Snapshot,
    task: &Task,
    pause_id: &str,
    at: i64,
) -> Result<(), String> {
    if !eligible(task)
        || !task.quota_resume.as_ref().is_some_and(|p| {
            p.id == pause_id && p.scheduled && p.resets_at.is_some_and(|time| time <= at)
        })
        || !snapshot.agents.iter().any(|a| {
            a.id == task.agent_id
                && !a.internal
                && a.auto_resume_after_quota_exhaustions != Some(QuotaResumePolicy::No)
        })
        || snapshot
            .queued_messages
            .iter()
            .any(|m| m.task_id == task.id && matches!(m.status.as_str(), "queued" | "sending"))
        || snapshot
            .approval_requests
            .iter()
            .any(|r| r.task_id == task.id && r.status == "pending")
    {
        return Err("This quota pause is no longer ready to resume.".into());
    }
    Ok(())
}

impl Service {
    pub(crate) fn set_quota_resume(
        &self,
        task_id: &str,
        pause_id: &str,
        enabled: bool,
    ) -> Result<(), String> {
        self.mutate(Some(task_id.into()), |state| {
            let task = state
                .tasks
                .iter_mut()
                .find(|t| t.id == task_id && eligible(t))
                .ok_or("This chat is no longer paused.")?;
            let pause = task
                .quota_resume
                .as_mut()
                .filter(|p| p.id == pause_id)
                .ok_or("This quota pause is no longer current.")?;
            if enabled {
                if pause.resets_at.is_none() {
                    return Err("No reliable quota reset time was reported.".into());
                }
                pause.scheduled = true;
            } else {
                task.quota_resume = None;
            }
            Ok(())
        })
    }

    pub(crate) fn quota_resume_tick(self: &Arc<Self>) {
        let Ok(data) = self.committed_data() else {
            return;
        };
        let at = now();
        for task in &data.snapshot.tasks {
            let Some(pause) = task
                .quota_resume
                .as_ref()
                .filter(|p| p.scheduled && p.resets_at.is_some_and(|t| t <= at))
            else {
                continue;
            };
            if self.stopping.load(std::sync::atomic::Ordering::Acquire) {
                break;
            }
            if let Ok((accepted, _, _)) = self.accept_guarded_send(
                task.id.clone(),
                RESUME.into(),
                vec![],
                None,
                None,
                None,
                None,
                None,
                Some(&pause.id),
            ) {
                self.launch_accepted(task.id.clone(), accepted);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CreateTaskInput, Message};
    use serde_json::json;
    const WARNING: &str = "\n⚠ Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 24m4s.\n";
    #[test]
    fn gemini_countdown_and_explicit_resets() {
        let at = DateTime::parse_from_rfc3339("2026-12-21T16:00:00Z")
            .unwrap()
            .timestamp_millis();
        assert_eq!(notice(WARNING, at), Some(Some(at + 1_444_000)));
        assert_eq!(
            notice(
                "Quota exhausted. Resets in 1 hour, 2 minutes and 3 seconds.",
                at
            ),
            Some(Some(at + 3_723_000))
        );
        assert_eq!(
            notice("You've hit your limit · resets 6pm (Europe/London)", at),
            Some(Some(at + 7_200_000))
        );
        assert_eq!(
            notice(
                "You've hit your usage limit. Try again at 2026-12-21T18:00:00Z",
                at
            ),
            Some(Some(at + 7_200_000))
        );
        assert_eq!(
            notice("You've hit your limit · resets Dec 22 at 1am (UTC)", at),
            Some(Some(at + 32_400_000))
        );
        assert_eq!(notice("Quota reached. Resets in 1ms.", at), Some(None));
        assert_eq!(
            notice("Quota reached. Resets in 1h later maybe", at),
            Some(None)
        );
        assert_eq!(notice("Quota reached. Resets in 0s", at), Some(None));
        assert_eq!(
            notice("Quota reached. Resets in 99999999 days", at),
            Some(None)
        );
        assert_eq!(
            notice(
                "I fixed the warning: Individual quota reached. Resets in 24m4s.",
                at
            ),
            None
        );
        assert_eq!(
            notice("429: Too many requests. Try again in 1 minute.", at),
            None
        );
    }

    fn interrupted(policy: QuotaResumePolicy) -> (std::path::PathBuf, Arc<Service>, String) {
        let root = std::env::temp_dir().join(format!("quota-resume-{}", id()));
        let service = Service::open(None, root.clone()).unwrap();
        let mut agent = service.snapshot().unwrap().agents[0].clone();
        agent.auto_resume_after_quota_exhaustions = Some(policy);
        service.save_agent(agent.clone()).unwrap();
        let task = service
            .create_task(CreateTaskInput {
                agent_id: agent.id,
                title: "Quota fixture".into(),
                native_session_id: Some("saved-session".into()),
                parent_task_id: None,
                channel_id: None,
                project_id: None,
                cwd: None,
                model_settings: None,
                sandbox: None,
            })
            .unwrap();
        let key = task.id;
        service.mutate(Some(key.clone()),|s| {
            s.tasks.iter_mut().find(|t|t.id==key).unwrap().status="running".into();
            for (role,text) in [("user","Start"),("assistant",WARNING)] {
                let m:Message=serde_json::from_value(json!({"taskId":key,"id":id(),"role":role,"text":text,"createdAt":now(),"streamStatus":"complete"})).unwrap();
                s.messages.push(m);
            }
            Ok(())
        }).unwrap();
        service.finish(&key, "completed", None);
        (root, service, key)
    }
    fn pause(service: &Service, key: &str) -> Option<Box<QuotaResume>> {
        service
            .snapshot()
            .unwrap()
            .tasks
            .into_iter()
            .find(|t| t.id == key)
            .unwrap()
            .quota_resume
    }
    #[test]
    fn saved_decision_survives_restart_and_manual_input_invalidates_timer() {
        let (root, s, key) = interrupted(QuotaResumePolicy::Ask);
        let p = pause(&s, &key).unwrap();
        assert!(!p.scheduled);
        assert!(s.set_quota_resume(&key, "stale", true).is_err());
        s.set_quota_resume(&key, &p.id, true).unwrap();
        s.cleanup();
        drop(s);
        let s = Service::open(None, root.clone()).unwrap();
        let saved = pause(&s, &key).unwrap();
        assert!(saved.scheduled);
        assert_eq!(saved.resets_at, p.resets_at);
        s.quota_resume_tick();
        assert!(pause(&s, &key).is_some());
        s.accept_send(key.clone(), "manual".into(), vec![]).unwrap();
        assert!(pause(&s, &key).is_none());
        assert!(s
            .accept_guarded_send(
                key.clone(),
                RESUME.into(),
                vec![],
                None,
                None,
                None,
                None,
                None,
                Some(&p.id)
            )
            .is_err());
        assert!(s.snapshot().unwrap().queued_messages.is_empty());
        s.cleanup();
        drop(s);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn policy_defaults_opt_out_and_single_pause_cancellation() {
        assert_eq!(QuotaResumePolicy::default(), QuotaResumePolicy::Ask);
        for policy in [QuotaResumePolicy::No, QuotaResumePolicy::Always] {
            let (root, s, key) = interrupted(policy);
            let mut agent = s.snapshot().unwrap().agents[0].clone();
            agent.auto_resume_after_quota_exhaustions = None;
            s.save_agent(agent).unwrap();
            assert_eq!(
                s.snapshot().unwrap().agents[0].auto_resume_after_quota_exhaustions,
                Some(policy)
            );
            if policy == QuotaResumePolicy::Always {
                let p = pause(&s, &key).unwrap();
                assert!(p.scheduled);
                s.set_quota_resume(&key, &p.id, false).unwrap();
                assert!(s.set_quota_resume(&key, &p.id, true).is_err());
            }
            assert!(pause(&s, &key).is_none());
            s.cleanup();
            drop(s);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn archive_or_disabled_policy_clears_an_armed_timer() {
        for archive in [true, false] {
            let (root, s, key) = interrupted(QuotaResumePolicy::Always);
            if archive {
                s.set_task_archived(&key, true).unwrap();
                s.set_task_archived(&key, false).unwrap();
            } else {
                let mut agent = s.snapshot().unwrap().agents[0].clone();
                agent.auto_resume_after_quota_exhaustions = Some(QuotaResumePolicy::No);
                s.save_agent(agent).unwrap();
            }
            assert!(pause(&s, &key).is_none());
            s.cleanup();
            drop(s);
            std::fs::remove_dir_all(root).unwrap();
        }
    }
    #[test]
    fn only_a_terminal_provider_error_can_arm_the_timer() {
        let (root, s, key) = interrupted(QuotaResumePolicy::Always);
        for (detail, expected) in [
            ("Connection lost", false),
            (
                "ACP prompt failed: Individual quota reached. Resets in 10m.",
                true,
            ),
        ] {
            s.mutate(Some(key.clone()), |state| {
                state.tasks.iter_mut().find(|t|t.id==key).unwrap().status = "running".into();
                let prompt: Message = serde_json::from_value(json!({
                    "taskId": key, "id": id(), "role": "user", "text": "Continue", "createdAt": now()
                })).unwrap();
                state.messages.push(prompt);
                Ok(())
            }).unwrap();
            s.record(&key, "error", "Tool failure", WARNING.into());
            s.finish(&key, "error", Some(detail.into()));
            assert_eq!(pause(&s, &key).is_some_and(|p| p.scheduled), expected);
        }
        s.cleanup();
        drop(s);
        std::fs::remove_dir_all(root).unwrap();
    }
}
