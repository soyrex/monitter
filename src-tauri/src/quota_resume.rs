//! Quota pauses belong to an interrupted conversation, not to an open window.
//! Observe only the running -> terminal transition; never scan imported history
//! or interpret a user prompt, tool payload or streaming fragment as consent.
use crate::{
    model::{id, now, Host, QuotaResume, QuotaResumePolicy, Snapshot, Task},
    Service, ServiceData,
};
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveTime, TimeZone, Utc};
use regex::Regex;
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc, LazyLock},
    time::{Duration, Instant},
};

pub(crate) const CODEX_LIMIT_TITLE: &str = "Codex usage limit reached";
const RECHECK: Duration = Duration::from_secs(60);
const MAX_PROOF_AGE: Duration = Duration::from_secs(20);

#[derive(Default)]
pub(super) struct RecoveryProbes {
    active: bool,
    attempted: HashMap<(String, String, String), Instant>,
}

/// Use the chat's pinned host/launcher and account, never the active sidebar
/// account or the process default CODEX_HOME.
#[derive(Clone, PartialEq, Eq)]
struct Account {
    host: Host,
    home: String,
}

impl Account {
    fn for_task(data: &ServiceData, task: &Task) -> Option<Self> {
        let host = data.task_hosts.get(&task.id)?;
        let home = task.codex_home.as_deref()?;
        (task.provider == "codex"
            && host.kind == "local"
            && host.id == task.host_id
            && std::path::Path::new(home).is_absolute())
        .then(|| Self {
            host: host.clone(),
            home: home.into(),
        })
    }

    fn key(&self) -> (String, String, String) {
        (
            self.host.id.clone(),
            self.host.codex_path.clone(),
            self.home.clone(),
        )
    }
}

/// Permission is private to this server dispatch and the exact reading.
/// A normal user send cannot fabricate or reuse it.
pub(super) struct Delivery<'a> {
    pause_id: &'a str,
    proof: Option<(&'a Account, Instant)>,
}

impl<'a> Delivery<'a> {
    fn timer(pause_id: &'a str) -> Self {
        Self {
            pause_id,
            proof: None,
        }
    }
}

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

fn interruption(data: &ServiceData, task: &Task, first_new_event: usize) -> Option<QuotaResume> {
    let state = &data.snapshot;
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
    // A native Codex usageLimitExceeded report is distinct from a generic
    // 429, spend cap, or an assistant message describing a limit.
    let terminal_error = (task.status == "error")
        .then(|| {
            state
                .events
                .scope_indices(&task.id)
                .iter()
                .rev()
                .take_while(|&&i| i >= first_new_event)
                .filter_map(|&i| state.events.get(i))
                .find(|e| {
                    e.kind == "error"
                        && (e.title == CODEX_LIMIT_TITLE
                            || e.title == "Resident transport turn failed"
                            || e.title.ends_with(" process failed"))
                })
        })
        .flatten();
    let native_codex_limit = terminal_error.is_some_and(|e| e.title == CODEX_LIMIT_TITLE);
    let verify_quota = native_codex_limit && Account::for_task(data, task).is_some();
    let terminal_notice = terminal_error.and_then(|event| {
        let detail = event
            .detail
            .strip_prefix("ACP prompt failed: ")
            .or_else(|| event.detail.strip_prefix("ACP idle failed: "))
            .unwrap_or(&event.detail);
        if native_codex_limit {
            Some(notice(detail, event.created_at).flatten())
        } else {
            notice(detail, event.created_at)
        }
    });
    let resets_at = terminal_notice.or_else(|| {
        answer
            .filter(|a| {
                a.sender_agent_id.is_none()
                    && a.collaboration_id.is_none()
                    && matches!(a.stream_status.as_deref(), None | Some("complete"))
                    && matches!(a.phase.as_deref(), None | Some("final_answer"))
            })
            .and_then(|a| notice(&a.text, a.created_at))
    })?;
    Some(QuotaResume {
        id: id(),
        resets_at,
        scheduled: policy == QuotaResumePolicy::Always && (verify_quota || resets_at.is_some()),
        verify_quota,
        quota_was_blocked: false,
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

pub(super) fn observe(before: &Snapshot, after: &mut ServiceData, changed: Option<&str>) {
    // The writer serializes task and message commits. Detect only a fresh
    // completion and consume a previous choice on any intervening turn.
    let Some(key) = changed else {
        return;
    };
    let Some(index) = after.snapshot.tasks.iter().position(|t| t.id == key) else {
        return;
    };
    let task = &after.snapshot.tasks[index];
    if !eligible(task) {
        after.snapshot.tasks[index].quota_resume = None;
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
        let pause = interruption(after, task, before.events.len());
        after.snapshot.tasks[index].quota_resume = pause.map(Box::new);
    } else if old.native_session_id != task.native_session_id
        || old.agent_id != task.agent_id
        || old.sandbox != task.sandbox
        || old.model_settings != task.model_settings
        || old.provider != task.provider
        || old.codex_home != task.codex_home
        || old.host_id != task.host_id
        || old.model != task.model
    {
        after.snapshot.tasks[index].quota_resume = None;
    }
}

fn matches_scheduled_pause(data: &ServiceData, task: &Task, pause_id: &str) -> bool {
    eligible(task)
        && task.channel_id.is_none()
        && task
            .quota_resume
            .as_ref()
            .is_some_and(|pause| pause.id == pause_id && pause.scheduled)
        && data.snapshot.agents.iter().any(|a| {
            a.id == task.agent_id
                && !a.internal
                && a.auto_resume_after_quota_exhaustions != Some(QuotaResumePolicy::No)
        })
        && !data
            .snapshot
            .queued_messages
            .iter()
            .any(|m| m.task_id == task.id && matches!(m.status.as_str(), "queued" | "sending"))
        && !data
            .snapshot
            .approval_requests
            .iter()
            .any(|r| r.task_id == task.id && r.status == "pending")
}

pub(super) fn validate_delivery(
    data: &ServiceData,
    task: &Task,
    delivery: Delivery<'_>,
    at: i64,
) -> Result<(), String> {
    let valid = matches_scheduled_pause(data, task, delivery.pause_id)
        && task.quota_resume.as_ref().is_some_and(|pause| {
            let due = pause.resets_at.is_some_and(|time| time <= at);
            if pause.verify_quota {
                // A stored timestamp only gates ALLOWED evidence if no
                // blocked reading was observed; it is never sufficient.
                (pause.quota_was_blocked || due)
                    && delivery.proof.is_some_and(|(account, observed)| {
                        observed.elapsed() <= MAX_PROOF_AGE
                            && Account::for_task(data, task).as_ref() == Some(account)
                    })
            } else {
                due && delivery.proof.is_none()
            }
        });
    if !valid {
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
                if pause.resets_at.is_none() && !pause.verify_quota {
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
                .filter(|p| !p.verify_quota && p.scheduled && p.resets_at.is_some_and(|t| t <= at))
            else {
                continue;
            };
            self.deliver_quota_resume(&task.id, Delivery::timer(&pause.id));
        }
        if !data.snapshot.tasks.iter().any(|t| {
            t.quota_resume
                .as_ref()
                .is_some_and(|p| p.verify_quota && p.scheduled)
        }) {
            return;
        }
        let Ok(mut probes) = self.quota_recovery_probes.lock() else {
            return;
        };
        if probes.active || self.stopping.load(Ordering::Acquire) {
            return;
        }
        probes.active = true;
        drop(probes);
        let service = Arc::clone(self);
        // Bounded I/O must not delay ordinary scheduler ticks or block a
        // mutation. Share the quota refresh guard with the meter's reader.
        if std::thread::Builder::new()
            .name("monitter-quota-recovery".into())
            .spawn(move || {
                struct ClearActive<'a>(&'a Service);
                impl Drop for ClearActive<'_> {
                    fn drop(&mut self) {
                        if let Ok(mut probes) = self.0.quota_recovery_probes.lock() {
                            probes.active = false;
                        }
                    }
                }
                let _clear = ClearActive(&service);
                service.check_quota_recovery(crate::usage_quota::read_codex_quota_recovery);
            })
            .is_err()
        {
            if let Ok(mut probes) = self.quota_recovery_probes.lock() {
                probes.active = false;
            }
        }
    }

    fn deliver_quota_resume(self: &Arc<Self>, task_id: &str, delivery: Delivery<'_>) {
        if self.stopping.load(Ordering::Acquire) {
            return;
        }
        if let Ok((accepted, _, _)) = self.accept_guarded_send(
            task_id.into(),
            RESUME.into(),
            vec![],
            None,
            None,
            None,
            None,
            None,
            Some(delivery),
        ) {
            self.launch_accepted(task_id.into(), accepted);
        }
    }

    fn check_quota_recovery(self: &Arc<Self>, read: impl Fn(&Host, &str) -> Option<bool>) {
        let Ok(data) = self.committed_data() else {
            return;
        };
        let mut accounts = std::collections::BTreeMap::new();
        for task in &data.snapshot.tasks {
            let Some(pause) = task
                .quota_resume
                .as_ref()
                .filter(|p| p.verify_quota && p.scheduled)
            else {
                continue;
            };
            if !matches_scheduled_pause(&data, task, &pause.id) {
                continue;
            }
            let Some(account) = Account::for_task(&data, task) else {
                continue;
            };
            let (_, chats) = accounts
                .entry(account.key())
                .or_insert_with(|| (account, Vec::new()));
            chats.push((task.id.clone(), pause.id.clone(), pause.quota_was_blocked));
        }
        drop(data);
        if let Ok(mut probes) = self.quota_recovery_probes.lock() {
            probes
                .attempted
                .retain(|key, last| accounts.contains_key(key) && last.elapsed() < RECHECK);
            accounts.retain(|key, _| !probes.attempted.contains_key(key));
        } else {
            return;
        }
        // Give the other accounts a turn on later ticks. Throttling is shared
        // across chats that were interrupted on the same account.
        for (key, (account, chats)) in accounts.into_iter().take(2) {
            if self.stopping.load(Ordering::Acquire) {
                return;
            }
            let Ok(refresh) = self.quota_refresh_lock.try_lock() else {
                return;
            };
            if let Ok(mut probes) = self.quota_recovery_probes.lock() {
                probes.attempted.insert(key, Instant::now());
            }
            let observed = Instant::now();
            let allowed = read(&account.host, &account.home);
            drop(refresh);
            match allowed {
                Some(true) => {
                    for (task, pause, _) in chats {
                        self.deliver_quota_resume(
                            &task,
                            Delivery {
                                pause_id: &pause,
                                proof: Some((&account, observed)),
                            },
                        );
                    }
                }
                Some(false) => {
                    for (task, pause, was_blocked) in chats {
                        if was_blocked {
                            continue;
                        }
                        let _ = self.mutate_data(Some(task.clone()), |data| {
                            let Some(t) = data.snapshot.tasks.iter().find(|t| t.id == task) else {
                                return Ok(());
                            };
                            if !matches_scheduled_pause(data, t, &pause)
                                || Account::for_task(data, t).as_ref() != Some(&account)
                            {
                                return Ok(());
                            }
                            if let Some(p) = data
                                .snapshot
                                .tasks
                                .iter_mut()
                                .find(|t| t.id == task)
                                .and_then(|t| t.quota_resume.as_mut())
                            {
                                p.quota_was_blocked = true;
                            }
                            Ok(())
                        });
                    }
                }
                None => {}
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
                Some(Delivery::timer(&p.id))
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
    fn verified_pause(
        policy: QuotaResumePolicy,
    ) -> (std::path::PathBuf, Arc<Service>, String, String) {
        let (root, s, key) = interrupted(policy);
        let home = root.join("codex-home");
        std::fs::create_dir(&home).unwrap();
        let home = home.canonicalize().unwrap().to_string_lossy().into_owned();
        s.mutate_data(Some(key.clone()), |data| {
            let t = data
                .snapshot
                .tasks
                .iter_mut()
                .find(|t| t.id == key)
                .unwrap();
            t.status = "running".into();
            t.codex_home = Some(home.clone());
            // Any accidental launch can only reach this harmless test executable.
            let host = data.task_hosts.get_mut(&key).unwrap();
            host.codex_path = "/bin/false".into();
            data.snapshot.messages.push(serde_json::from_value(json!({
                "taskId": key, "id": id(), "role": "user", "text": "Continue", "createdAt": now()
            })).unwrap());
            Ok(())
        })
        .unwrap();
        s.mutate(Some(key.clone()), |state| {
            state.tasks.iter_mut().find(|t| t.id == key).unwrap().status = "error".into();
            state.events.push(Arc::new(crate::model::RunEvent {
                id: id(),
                task_id: key.clone(),
                kind: "error".into(),
                title: CODEX_LIMIT_TITLE.into(),
                detail: "No reset timestamp".into(),
                created_at: now(),
            }));
            Ok(())
        })
        .unwrap();
        (root, s, key, home)
    }

    #[test]
    fn verified_quota_resume_waits_for_matching_recovery_and_sends_once_without_an_eta() {
        let (root, s, key, home) = verified_pause(QuotaResumePolicy::Ask);
        let p = pause(&s, &key).unwrap();
        assert!(p.verify_quota && !p.scheduled && p.resets_at.is_none());
        s.check_quota_recovery(|_, _| panic!("Not yet approved"));
        s.set_quota_resume(&key, &p.id, true).unwrap();
        let poll = |answer| {
            s.quota_recovery_probes.lock().unwrap().attempted.clear();
            s.check_quota_recovery(|host, configured| {
                assert_eq!(host.codex_path, "/bin/false");
                assert_eq!(configured, home);
                answer
            });
        };
        poll(Some(true)); // An already-allowed account does not explain the pause.
        assert!(!pause(&s, &key).unwrap().quota_was_blocked);
        poll(Some(false));
        s.check_quota_recovery(|_, _| panic!("Throttled for the same account"));
        assert!(pause(&s, &key).unwrap().quota_was_blocked);
        poll(None);
        assert!(pause(&s, &key).is_some());
        let d = s.committed_data().unwrap();
        let t = d.snapshot.tasks.iter().find(|t| t.id == key).unwrap();
        let mut unrelated = Account::for_task(&d, t).unwrap();
        unrelated.home.push_str("-other");
        assert!(validate_delivery(
            &d,
            t,
            Delivery {
                pause_id: &p.id,
                proof: Some((&unrelated, Instant::now()))
            },
            now()
        )
        .is_err());
        let account = Account::for_task(&d, t).unwrap();
        assert!(validate_delivery(
            &d,
            t,
            Delivery {
                pause_id: &p.id,
                proof: Some((&account, Instant::now() - RECHECK))
            },
            now()
        )
        .is_err());
        assert!(validate_delivery(&d, t, Delivery::timer(&p.id), now()).is_err());
        poll(Some(true));
        poll(Some(true));
        assert!(pause(&s, &key).is_none());
        assert_eq!(
            s.snapshot()
                .unwrap()
                .messages
                .iter()
                .filter(|m| m.task_id == key && m.text == RESUME)
                .count(),
            1
        );
        s.cleanup();
        drop(s);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn verified_quota_resume_never_treats_an_elapsed_reset_as_recovery_and_cancels_mid_read() {
        let (root, s, key, _) = verified_pause(QuotaResumePolicy::Always);
        let p = pause(&s, &key).unwrap();
        assert!(p.verify_quota && p.scheduled);
        s.mutate(Some(key.clone()), |state| {
            state
                .tasks
                .iter_mut()
                .find(|t| t.id == key)
                .unwrap()
                .quota_resume
                .as_mut()
                .unwrap()
                .resets_at = Some(now() - 1);
            Ok(())
        })
        .unwrap();
        for allowed in [Some(false), None, Some(true)] {
            s.quota_recovery_probes.lock().unwrap().attempted.clear();
            s.check_quota_recovery(|_, _| {
                if allowed == Some(true) {
                    s.set_quota_resume(&key, &p.id, false).unwrap();
                }
                allowed
            });
            assert!(!s
                .snapshot()
                .unwrap()
                .messages
                .iter()
                .any(|m| m.task_id == key && m.text == RESUME));
        }
        assert!(pause(&s, &key).is_none());
        s.cleanup();
        drop(s);
        std::fs::remove_dir_all(root).unwrap();
    }
}
