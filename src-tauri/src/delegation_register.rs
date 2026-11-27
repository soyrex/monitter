//! Coordinator-facing register of delegable harnesses and models, with a
//! deterministic recommendation per task category.
//!
//! The register is advisory and read-only. `delegate_task` keeps requiring an
//! explicit recipient and keeps its existing model behaviour. Capability comes
//! only from operator tier mappings, never from model names or descriptions.
//! Missing cost or allowance evidence is reported as unknown, never estimated.

use crate::{
    delegation_catalog::DelegationTarget,
    delegation_models::{tiers, validate_settings},
    model::{now, AllowanceBalance, AllowanceWindow, ModelCatalog, SubscriptionUsageSource},
    Service,
};
use serde::Serialize;
use serde_json::{json, Value};

const MAX_RECIPIENTS: usize = 12;
/// Bounds the table only; the recommendation considers every advertised model.
const MAX_LISTED_MODELS: usize = 32;
const MAX_TEXT_BYTES: usize = 240;
const LOW_USED_PERCENT: f64 = 90.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TaskCategory {
    Lookup,
    FocusedCheck,
    Writing,
    Implementation,
    Investigation,
    Review,
    Architecture,
}

impl TaskCategory {
    pub(crate) const ALL: [Self; 7] = [
        Self::Lookup,
        Self::FocusedCheck,
        Self::Writing,
        Self::Implementation,
        Self::Investigation,
        Self::Review,
        Self::Architecture,
    ];

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Lookup => "lookup",
            Self::FocusedCheck => "focused_check",
            Self::Writing => "writing",
            Self::Implementation => "implementation",
            Self::Investigation => "investigation",
            Self::Review => "review",
            Self::Architecture => "architecture",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|category| category.id() == value)
    }

    fn description(self) -> &'static str {
        match self {
            Self::Lookup => "Extraction and codebase or document lookups.",
            Self::FocusedCheck => "A narrow, well-specified verification.",
            Self::Writing => "Documentation, summaries and other prose.",
            Self::Implementation => "Writing and changing code.",
            Self::Investigation => "Debugging and open-ended technical research.",
            Self::Review => "Reviewing changes for defects and risk.",
            Self::Architecture => "Complex design and synthesis.",
        }
    }

    /// Built-in default: operator tiers suited to the category, best first.
    /// A model mapped only to tiers outside this list is not recommended.
    pub(crate) fn preferred_tiers(self) -> &'static [&'static str] {
        match self {
            Self::Lookup | Self::FocusedCheck => &["fast", "balanced", "strong", "frontier"],
            Self::Writing => &["balanced", "fast", "strong", "frontier"],
            Self::Implementation | Self::Investigation => &["balanced", "strong", "frontier"],
            Self::Review => &["strong", "frontier", "balanced"],
            Self::Architecture => &["frontier", "strong"],
        }
    }
}

/// Price evidence for one model. Amounts are comparable only within one unit.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "status",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ModelCost {
    Unknown {
        reason: String,
    },
    /// No harness catalogue supplies verified prices yet, so only tests build
    /// this variant today.
    #[cfg_attr(not(test), allow(dead_code))]
    Known {
        amount: f64,
        unit: String,
        source: String,
        as_of: i64,
    },
}

impl ModelCost {
    fn unverified() -> Self {
        Self::Unknown {
            reason: "No verified price is available for this model.".into(),
        }
    }

    fn comparable(&self) -> Option<(&str, f64)> {
        match self {
            Self::Known { amount, unit, .. } if amount.is_finite() && *amount >= 0.0 => {
                Some((unit, *amount))
            }
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum AllowanceStatus {
    Unknown,
    Stale,
    Available,
    Low,
    Exhausted,
}

/// Account-level allowance for a recipient. `usedPercent` is a percentage;
/// other values carry their source `unit`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Allowance {
    pub status: AllowanceStatus,
    pub reason: String,
    pub account_label: Option<String>,
    pub fetched_at: Option<i64>,
    pub windows: Vec<AllowanceWindow>,
    pub balances: Vec<AllowanceBalance>,
}

impl Allowance {
    fn unknown(reason: &str) -> Self {
        Self {
            status: AllowanceStatus::Unknown,
            reason: reason.into(),
            account_label: None,
            fetched_at: None,
            windows: vec![],
            balances: vec![],
        }
    }
}

/// Associates quota evidence with a recipient only through a stable account
/// identity: a local Codex recipient and a probed source for the same account
/// home. Other providers expose no account identity to match, so stay unknown.
fn recipient_allowance(
    provider: &str,
    host_is_local: bool,
    account_home: Option<&str>,
    sources: &[SubscriptionUsageSource],
    at: i64,
) -> Allowance {
    if provider != "codex" {
        return Allowance::unknown(
            "No stable account identity links this harness to a quota source.",
        );
    }
    if !host_is_local {
        return Allowance::unknown("Allowance is not probed on remote hosts.");
    }
    let Some(home) = account_home else {
        return Allowance::unknown("The Codex account home is unavailable.");
    };
    let Some(source) = sources
        .iter()
        .find(|source| source.provider == "codex" && source.codex_home.as_deref() == Some(home))
    else {
        return Allowance::unknown("No quota reading is cached for this Codex account.");
    };
    let (status, reason) = if source.state != "available" {
        (
            AllowanceStatus::Unknown,
            "The latest quota probe did not return usage.",
        )
    } else if source.stale_after.is_none_or(|stale| stale <= at) {
        (
            AllowanceStatus::Stale,
            "The cached quota reading is stale and does not affect ranking.",
        )
    } else {
        account_status(source, at)
    };
    Allowance {
        status,
        reason: reason.into(),
        account_label: source.account_label.clone(),
        fetched_at: source.fetched_at,
        windows: source.windows.clone(),
        balances: source.balances.clone(),
    }
}

fn account_status(source: &SubscriptionUsageSource, at: i64) -> (AllowanceStatus, &'static str) {
    // `additional-*` buckets are limited to a named model or feature. No
    // verified mapping to catalogue IDs exists, so they never affect ranking.
    let applicable: Vec<_> = source
        .windows
        .iter()
        .filter(|window| !window.key.starts_with("additional-"))
        .filter(|window| window.resets_at.is_none_or(|reset| reset > at))
        .collect();
    let incomplete = applicable
        .iter()
        .any(|window| window.used_percent.is_none_or(|used| !used.is_finite()));
    let highest = applicable
        .iter()
        .filter_map(|window| window.used_percent)
        .filter(|used| used.is_finite())
        .reduce(f64::max);
    match highest {
        None => (
            AllowanceStatus::Unknown,
            "The reading has no current account-wide usage window.",
        ),
        Some(used) if used >= 100.0 => {
            let overage = source.balances.iter().any(|balance| {
                balance.key == "credits"
                    && balance
                        .remaining
                        .is_some_and(|remaining| remaining.is_finite() && remaining > 0.0)
            });
            if overage {
                (
                    AllowanceStatus::Low,
                    "An account window is used up; the account reports credits.",
                )
            } else if source.balances.iter().any(|balance| {
                balance.key == "credits"
                    && balance
                        .remaining
                        .is_none_or(|value| !value.is_finite() || value < 0.0)
            }) {
                (
                    AllowanceStatus::Unknown,
                    "An account window is used up; the credit balance is unknown.",
                )
            } else {
                (AllowanceStatus::Exhausted, "An account window is used up.")
            }
        }
        Some(used) if used >= LOW_USED_PERCENT => (
            AllowanceStatus::Low,
            "An account window is at least 90% used.",
        ),
        Some(_) if incomplete => (
            AllowanceStatus::Unknown,
            "A current account-wide usage window has no finite usage reading.",
        ),
        Some(_) => (
            AllowanceStatus::Available,
            "Every current account window is under 90% used.",
        ),
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterModel {
    pub id: String,
    pub name: String,
    pub description: String,
    /// Operator-configured power tiers. Empty means task fit is unknown.
    pub tiers: Vec<String>,
    /// Categories matched by built-in defaults for those tiers.
    pub suited_for: Vec<TaskCategory>,
    /// False when the catalogue entry cannot be passed to `delegate_task`.
    pub selectable: bool,
    pub reasoning_effort: Option<String>,
    pub cost: ModelCost,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterRecipient {
    pub agent_id: String,
    pub agent_name: String,
    pub harness: String,
    pub host_id: String,
    pub host_name: String,
    pub default_model: Option<String>,
    pub catalog_source: Option<String>,
    pub catalog_warning: Option<String>,
    pub allowance: Allowance,
    pub models: Vec<RegisterModel>,
    pub models_truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recommendation {
    pub category: TaskCategory,
    pub to_agent_id: String,
    pub model: String,
    pub reasoning_effort: Option<String>,
    /// The matched operator tier, or null when task fit is unknown.
    pub matched_tier: Option<String>,
    pub allowance_status: AllowanceStatus,
    pub cost: ModelCost,
    pub reasons: Vec<String>,
}

fn register_models(catalog: &ModelCatalog, tiers: &[(&str, &str)]) -> Vec<RegisterModel> {
    catalog
        .models
        .iter()
        .map(|model| {
            let mapped: Vec<&str> = tiers
                .iter()
                .filter(|(_, id)| !id.is_empty() && *id == model.id)
                .map(|(tier, _)| *tier)
                .collect();
            let settings = validate_settings(catalog, &model.id, None).ok();
            RegisterModel {
                id: model.id.clone(),
                name: model.name.clone(),
                description: model.description.clone(),
                suited_for: TaskCategory::ALL
                    .into_iter()
                    .filter(|category| {
                        mapped
                            .iter()
                            .any(|tier| category.preferred_tiers().contains(tier))
                    })
                    .collect(),
                tiers: mapped.into_iter().map(str::to_owned).collect(),
                selectable: settings.is_some(),
                reasoning_effort: settings.and_then(|settings| settings.reasoning_effort),
                cost: ModelCost::unverified(),
            }
        })
        .collect()
}

struct Candidate<'a> {
    recipient: &'a RegisterRecipient,
    model: &'a RegisterModel,
    tier_rank: Option<usize>,
}

impl Candidate<'_> {
    /// Task fit and tier order precede quota; unknown allowance is neutral.
    fn primary_rank(&self) -> (bool, usize) {
        (self.tier_rank.is_none(), self.tier_rank.unwrap_or(0))
    }

    fn is_default(&self) -> bool {
        self.recipient.default_model.as_deref() == Some(self.model.id.as_str())
    }
}

/// Picks one recipient and model. The result does not depend on input order.
pub(crate) fn recommend(
    category: TaskCategory,
    recipients: &[RegisterRecipient],
) -> Result<Recommendation, String> {
    recommend_at(category, recipients, now())
}

fn recommend_at(
    category: TaskCategory,
    recipients: &[RegisterRecipient],
    at: i64,
) -> Result<Recommendation, String> {
    let preferred = category.preferred_tiers();
    let candidates: Vec<_> = recipients
        .iter()
        .filter(|recipient| recipient.allowance.status != AllowanceStatus::Exhausted)
        .flat_map(|recipient| {
            recipient.models.iter().filter_map(move |model| {
                let tier_rank = preferred
                    .iter()
                    .position(|tier| model.tiers.iter().any(|mapped| mapped == tier));
                let eligible = model.selectable && (model.tiers.is_empty() || tier_rank.is_some());
                eligible.then_some(Candidate {
                    recipient,
                    model,
                    tier_rank,
                })
            })
        })
        .collect();
    let Some(best_rank) = candidates.iter().map(Candidate::primary_rank).min() else {
        return Err("No accessible recipient offers an eligible model: check catalogue availability, tier mappings and exhausted allowance.".into());
    };
    let mut best: Vec<_> = candidates
        .iter()
        .filter(|candidate| candidate.primary_rank() == best_rank)
        .collect();
    if best.iter().any(|candidate| candidate.is_default()) {
        best.retain(|candidate| candidate.is_default());
    }
    if best
        .iter()
        .any(|candidate| candidate.recipient.allowance.status != AllowanceStatus::Low)
    {
        best.retain(|candidate| candidate.recipient.allowance.status != AllowanceStatus::Low);
    }
    // Cost decides only when every tied candidate has a price in the same unit.
    let prices: Option<Vec<_>> = best
        .iter()
        .map(|candidate| candidate.model.cost.comparable())
        .collect();
    let mut cost_compared = false;
    if let Some(prices) = prices {
        if best.len() > 1 && prices.iter().all(|(unit, _)| *unit == prices[0].0) {
            let lowest = prices
                .iter()
                .map(|(_, amount)| *amount)
                .fold(f64::INFINITY, f64::min);
            best.retain(|candidate| {
                candidate
                    .model
                    .cost
                    .comparable()
                    .is_some_and(|(_, amount)| amount == lowest)
            });
            cost_compared = true;
        }
    }
    // Defaults and comparable prices take precedence over expiring capacity.
    // Require complete usable evidence for every tied candidate. Never add
    // balances, compare raw units, or treat unknown telemetry as zero.
    let windows: Option<Vec<_>> = best
        .iter()
        .map(|candidate| {
            let allowance = &candidate.recipient.allowance;
            if allowance.status != AllowanceStatus::Available {
                return None;
            }
            allowance
                .windows
                .iter()
                .filter(|window| !window.key.starts_with("additional-"))
                .filter(|window| {
                    window
                        .used_percent
                        .is_some_and(|used| used.is_finite() && (0.0..90.0).contains(&used))
                })
                .filter_map(|window| {
                    window
                        .resets_at
                        .filter(|reset| *reset > at)
                        .map(|reset| (reset, window.key.clone(), window.label.clone()))
                })
                .min()
        })
        .collect();
    let mut quota_reset = None;
    if let Some(windows) = windows {
        if best.len() > 1 {
            let earliest = windows.iter().map(|(reset, _, _)| *reset).min().unwrap();
            if windows.iter().any(|(reset, _, _)| *reset != earliest) {
                best.retain(|candidate| {
                    candidate.recipient.allowance.windows.iter().any(|window| {
                        !window.key.starts_with("additional-")
                            && window.resets_at == Some(earliest)
                            && window
                                .used_percent
                                .is_some_and(|used| used.is_finite() && (0.0..90.0).contains(&used))
                    })
                });
                quota_reset = Some(earliest);
            }
        }
    }
    let chosen = best
        .into_iter()
        .min_by_key(|candidate| {
            (
                !candidate.is_default(),
                candidate.recipient.agent_id.as_str(),
                candidate.model.id.as_str(),
            )
        })
        .ok_or("No eligible model remained after ranking.")?;
    let matched_tier = chosen.tier_rank.map(|rank| preferred[rank].to_owned());
    let mut reasons = vec![match &matched_tier {
        Some(tier) => format!(
            "Operator maps this model to the {tier} tier, a built-in default for {}.",
            category.id()
        ),
        None => "No tier-mapped model is eligible, so task fit is unknown.".into(),
    }];
    reasons.push(format!("Allowance: {}", chosen.recipient.allowance.reason));
    if let Some(reset) = quota_reset {
        if let Some(window) = chosen
            .recipient
            .allowance
            .windows
            .iter()
            .filter(|window| {
                !window.key.starts_with("additional-")
                    && window.resets_at == Some(reset)
                    && window
                        .used_percent
                        .is_some_and(|used| used.is_finite() && (0.0..90.0).contains(&used))
            })
            .min_by(|a, b| a.key.cmp(&b.key))
        {
            reasons.push(format!(
                "Usable account window {} resets at {} (Unix ms); earlier reset broke a tie.",
                window.label, reset
            ));
        }
    }
    reasons.push(if cost_compared {
        "Lowest known price among equally ranked models.".into()
    } else {
        "Cost did not affect this choice.".into()
    });
    if chosen.is_default() {
        reasons.push("This is the recipient's default model.".into());
    }
    Ok(Recommendation {
        category,
        to_agent_id: chosen.recipient.agent_id.clone(),
        model: chosen.model.id.clone(),
        reasoning_effort: chosen.model.reasoning_effort.clone(),
        matched_tier,
        allowance_status: chosen.recipient.allowance.status,
        cost: chosen.model.cost.clone(),
        reasons,
    })
}

/// Keeps the default and tier-mapped models visible in a bounded table.
fn bound_for_listing(recipient: &mut RegisterRecipient) {
    let default = recipient.default_model.clone();
    recipient.models_truncated = recipient.models.len() > MAX_LISTED_MODELS;
    recipient.models.sort_by_key(|model| {
        model.tiers.is_empty() && default.as_deref() != Some(model.id.as_str())
    });
    recipient.models.truncate(MAX_LISTED_MODELS);
    for model in &mut recipient.models {
        model.description = crate::collaboration::truncate(&model.description, MAX_TEXT_BYTES);
    }
}

impl Service {
    pub(crate) fn delegation_register_protocol(
        &self,
        caller_task: &str,
        category: Option<&str>,
        refresh_allowance: bool,
    ) -> Result<Value, String> {
        let category = category
            .map(|value| {
                TaskCategory::parse(value).ok_or_else(|| "Unknown task category.".to_string())
            })
            .transpose()?;
        let (targets, truncated) = self.delegation_register_targets(caller_task)?;
        // Quota is optional evidence: a failed read leaves allowance unknown.
        let sources = self
            .usage_overview(Some(if refresh_allowance {
                "if-stale"
            } else {
                "cache-only"
            }))
            .map(|overview| overview.subscriptions)
            .unwrap_or_default();
        let catalogs: Vec<_> = std::thread::scope(|scope| {
            let probes: Vec<_> = targets
                .iter()
                .map(|target| scope.spawn(move || self.delegation_catalog(target, false)))
                .collect();
            probes
                .into_iter()
                .map(|probe| {
                    probe
                        .join()
                        .unwrap_or_else(|_| Err("Model discovery stopped unexpectedly.".into()))
                })
                .collect()
        });
        // Discovery ran without locks; authorize and compare configuration again.
        self.require_collaboration_caller(caller_task)?;
        let (current, _) = self.delegation_register_targets(caller_task)?;
        let at = now();
        let mut recipients = Vec::new();
        for (target, catalog) in targets.iter().zip(catalogs) {
            if !current.iter().any(|new| new.agent.id == target.agent.id) {
                continue;
            }
            let unchanged = {
                let data = self
                    .data
                    .lock()
                    .map_err(|_| "Monitter state lock failed.")?;
                target.unchanged(&data.snapshot, caller_task)
            };
            if !unchanged {
                continue;
            }
            let local = target.host.kind == "local";
            let home = (local && target.agent.provider == "codex")
                .then(|| {
                    crate::codex_accounts::effective_home(target.agent.codex_home.as_deref()).ok()
                })
                .flatten();
            let allowance =
                recipient_allowance(&target.agent.provider, local, home.as_deref(), &sources, at);
            recipients.push(register_recipient(target, catalog, allowance));
        }
        let (recommendation, no_recommendation_reason) = match category {
            None => (None, None),
            Some(category) => match self.delegation_depth_available(caller_task) {
                Err(reason) => (None, Some(reason)),
                Ok(()) => match recommend(category, &recipients) {
                    Ok(recommendation) => (Some(recommendation), None),
                    Err(reason) => (None, Some(reason)),
                },
            },
        };
        recipients.iter_mut().for_each(bound_for_listing);
        Ok(json!({
            "generatedAt": at,
            "categories": TaskCategory::ALL.map(|category| json!({
                "id": category.id(),
                "description": category.description(),
                "preferredTiers": category.preferred_tiers(),
                "source": "built-in",
            })),
            "recipients": recipients,
            "recipientsTruncated": truncated,
            "recommendation": recommendation,
            "noRecommendationReason": no_recommendation_reason,
        }))
    }

    /// Recipients this caller could delegate to now, in stable ID order.
    fn delegation_register_targets(
        &self,
        caller_task: &str,
    ) -> Result<(Vec<DelegationTarget>, bool), String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Monitter state lock failed.")?;
        let mut targets: Vec<_> = data
            .snapshot
            .agents
            .iter()
            .filter(|agent| {
                !crate::collaboration::is_agent_ancestor(&data.snapshot, caller_task, &agent.id)
            })
            .filter_map(|agent| {
                DelegationTarget::from_snapshot(&data.snapshot, caller_task, &agent.id).ok()
            })
            .collect();
        targets.sort_by(|a, b| a.agent.id.cmp(&b.agent.id));
        let truncated = targets.len() > MAX_RECIPIENTS;
        targets.truncate(MAX_RECIPIENTS);
        Ok((targets, truncated))
    }

    fn delegation_depth_available(&self, caller_task: &str) -> Result<(), String> {
        let data = self
            .data
            .lock()
            .map_err(|_| "Monitter state lock failed.")?;
        crate::collaboration::enforce_creation_depth(&data.snapshot, caller_task)
    }
}

fn register_recipient(
    target: &DelegationTarget,
    catalog: Result<ModelCatalog, String>,
    allowance: Allowance,
) -> RegisterRecipient {
    let (catalog, error) = match catalog {
        Ok(catalog) => (Some(catalog), None),
        // Probe errors can carry host or account detail; keep them out.
        Err(_) => (
            None,
            Some("Model discovery failed for this recipient.".to_string()),
        ),
    };
    let default_model = Some(target.agent.model.clone())
        .filter(|model| !model.is_empty())
        .or_else(|| {
            catalog
                .as_ref()
                .map(|catalog| catalog.current.model.clone())
                .filter(|model| !model.is_empty())
        });
    RegisterRecipient {
        agent_id: target.agent.id.clone(),
        agent_name: crate::collaboration::truncate(&target.agent.name, 120),
        harness: target.agent.provider.clone(),
        host_id: target.host.id.clone(),
        host_name: crate::collaboration::truncate(&target.host.name, 120),
        default_model,
        catalog_source: catalog.as_ref().map(|catalog| catalog.source.clone()),
        catalog_warning: error
            .or_else(|| catalog.as_ref().and_then(|catalog| catalog.warning.clone())),
        allowance,
        models: catalog
            .as_ref()
            .map(|catalog| register_models(catalog, &tiers(&target.agent)))
            .unwrap_or_default(),
        models_truncated: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{CatalogModel, ModelCatalogCurrent};

    const NOW: i64 = 1_000_000;

    fn model(id: &str, tiers: &[&str]) -> RegisterModel {
        RegisterModel {
            id: id.into(),
            name: id.into(),
            description: String::new(),
            tiers: tiers.iter().map(|tier| (*tier).into()).collect(),
            suited_for: vec![],
            selectable: true,
            reasoning_effort: None,
            cost: ModelCost::unverified(),
        }
    }
    fn recipient(id: &str, models: Vec<RegisterModel>) -> RegisterRecipient {
        RegisterRecipient {
            agent_id: id.into(),
            agent_name: id.into(),
            harness: "codex".into(),
            host_id: "host".into(),
            host_name: "Host".into(),
            default_model: None,
            catalog_source: None,
            catalog_warning: None,
            allowance: Allowance::unknown("fixture"),
            models,
            models_truncated: false,
        }
    }
    fn priced(mut model: RegisterModel, amount: f64, unit: &str) -> RegisterModel {
        model.cost = ModelCost::Known {
            amount,
            unit: unit.into(),
            source: "fixture".into(),
            as_of: NOW,
        };
        model
    }
    fn pick(category: TaskCategory, recipients: &[RegisterRecipient]) -> (String, String) {
        let forward = recommend(category, recipients).unwrap();
        let mut reversed = recipients.to_vec();
        reversed.reverse();
        reversed
            .iter_mut()
            .for_each(|recipient| recipient.models.reverse());
        assert_eq!(recommend(category, &reversed).unwrap(), forward);
        (forward.to_agent_id, forward.model)
    }
    fn both(agent: &str, model: &str) -> (String, String) {
        (agent.into(), model.into())
    }

    #[test]
    fn category_selects_recipient_and_model_from_operator_tiers() {
        let recipients = [
            recipient("a", vec![model("quick", &["fast"])]),
            recipient("b", vec![model("deep", &["frontier"])]),
            recipient("c", vec![model("middle", &["balanced"])]),
        ];
        for (category, expected) in [
            (TaskCategory::Lookup, both("a", "quick")),
            (TaskCategory::Implementation, both("c", "middle")),
            (TaskCategory::Architecture, both("b", "deep")),
        ] {
            assert_eq!(pick(category, &recipients), expected);
        }
        for category in TaskCategory::ALL {
            assert_eq!(TaskCategory::parse(category.id()), Some(category));
            assert_eq!(
                serde_json::to_value(category).unwrap(),
                json!(category.id())
            );
        }
    }

    #[test]
    fn unsuited_and_unselectable_models_are_not_recommended() {
        let mut duplicate = model("duplicate", &["frontier"]);
        duplicate.selectable = false;
        let recipients = [recipient("a", vec![model("quick", &["fast"]), duplicate])];
        assert!(recommend(TaskCategory::Architecture, &recipients).is_err());
        assert!(recommend(TaskCategory::Lookup, &[]).is_err());
    }

    #[test]
    fn unknown_fit_is_a_labelled_fallback_that_prefers_the_default() {
        let mut preferred = recipient("b", vec![model("z-default", &[]), model("a-other", &[])]);
        preferred.default_model = Some("z-default".into());
        let recipients = [recipient("c", vec![model("plain", &[])]), preferred];
        assert_eq!(
            pick(TaskCategory::Review, &recipients),
            both("b", "z-default")
        );
        assert_eq!(
            recommend(TaskCategory::Review, &recipients)
                .unwrap()
                .matched_tier,
            None
        );
        let mut mapped = recipients.to_vec();
        mapped.push(recipient("d", vec![model("rated", &["balanced"])]));
        assert_eq!(pick(TaskCategory::Review, &mapped), both("d", "rated"));
    }

    #[test]
    fn exhausted_is_excluded_low_is_demoted_and_unknown_is_neutral() {
        let mut recipients = vec![
            recipient("a", vec![model("best", &["balanced"])]),
            recipient("b", vec![model("next", &["strong"])]),
        ];
        recipients[0].allowance.status = AllowanceStatus::Low;
        assert_eq!(
            pick(TaskCategory::Implementation, &recipients),
            both("a", "best")
        );
        recipients[1].allowance.status = AllowanceStatus::Exhausted;
        assert_eq!(
            pick(TaskCategory::Implementation, &recipients),
            both("a", "best")
        );
        recipients[0].allowance.status = AllowanceStatus::Unknown;
        recipients[1].allowance.status = AllowanceStatus::Available;
        recipients[1].models[0].tiers = vec!["balanced".into()];
        assert_eq!(
            pick(TaskCategory::Implementation, &recipients),
            both("a", "best")
        );
    }

    #[test]
    fn cost_ranks_only_complete_same_unit_prices() {
        let unit = "USD per million output tokens";
        let mut recipients = vec![
            recipient("a", vec![priced(model("dear", &["fast"]), 9.0, unit)]),
            recipient("b", vec![priced(model("cheap", &["fast"]), 1.0, unit)]),
        ];
        assert_eq!(pick(TaskCategory::Lookup, &recipients), both("b", "cheap"));
        recipients[1].models[0] = priced(model("cheap", &["fast"]), 1.0, "credits per turn");
        assert_eq!(pick(TaskCategory::Lookup, &recipients), both("a", "dear"));
        recipients[1].models[0] = model("cheap", &["fast"]);
        assert_eq!(pick(TaskCategory::Lookup, &recipients), both("a", "dear"));
        assert_eq!(
            serde_json::to_value(ModelCost::unverified()).unwrap()["status"],
            "unknown"
        );
    }

    #[test]
    fn catalogue_entries_get_defaults_only_from_tier_mappings() {
        let entry = CatalogModel {
            id: "frontier-sounding-name".into(),
            name: "Frontier".into(),
            description: "Best at everything".into(),
            reasoning_efforts: vec![],
            default_effort: None,
            supports_fast: false,
            fast_description: None,
        };
        let catalog = ModelCatalog {
            models: vec![entry],
            current: ModelCatalogCurrent {
                model: String::new(),
                reasoning_effort: None,
                fast_mode: None,
            },
            source: "fixture".into(),
            warning: None,
        };
        let unmapped = register_models(&catalog, &[("frontier", "")]);
        assert!(unmapped[0].tiers.is_empty() && unmapped[0].suited_for.is_empty());
        assert!(matches!(unmapped[0].cost, ModelCost::Unknown { .. }));
        let mapped = register_models(&catalog, &[("fast", "frontier-sounding-name")]);
        assert!(mapped[0].suited_for.contains(&TaskCategory::Lookup));
        assert!(!mapped[0].suited_for.contains(&TaskCategory::Architecture));
    }

    fn window(key: &str, used: f64) -> AllowanceWindow {
        AllowanceWindow {
            key: key.into(),
            label: key.into(),
            metric: "combined".into(),
            used_percent: Some(used),
            used: None,
            limit: None,
            unit: "unknown".into(),
            resets_at: Some(NOW + 1),
        }
    }
    fn source(home: &str, windows: Vec<AllowanceWindow>) -> SubscriptionUsageSource {
        SubscriptionUsageSource {
            provider: "codex".into(),
            host_id: "host".into(),
            source: "fixture".into(),
            codex_home: Some(home.into()),
            account_label: Some("Work".into()),
            state: "available".into(),
            plan_type: None,
            fetched_at: Some(NOW),
            stale_after: Some(NOW + 60_000),
            last_attempt_at: NOW,
            windows,
            balances: vec![],
            error: None,
        }
    }

    #[test]
    fn quota_tie_break_respects_unknown_fit_and_default() {
        let mut a = recipient("a", vec![model("a", &["balanced"])]);
        let mut b = recipient("b", vec![model("b", &["balanced"])]);
        let mut wa = window("weekly", 10.0);
        let mut wb = window("five_hour", 10.0);
        wa.resets_at = Some(NOW + 20_000);
        wb.resets_at = Some(NOW + 10_000);
        a.allowance =
            recipient_allowance("codex", true, Some("/a"), &[source("/a", vec![wa])], NOW);
        b.allowance =
            recipient_allowance("codex", true, Some("/b"), &[source("/b", vec![wb])], NOW);
        let choose = |a: &RegisterRecipient, b: &RegisterRecipient| {
            recommend_at(TaskCategory::Implementation, &[a.clone(), b.clone()], NOW).unwrap()
        };
        let choice = choose(&a, &b);
        assert_eq!(choice.to_agent_id, "b");
        assert!(choice
            .reasons
            .iter()
            .any(|reason| reason.contains("five_hour")
                && reason.contains(&(NOW + 10_000).to_string())));
        for status in [AllowanceStatus::Stale, AllowanceStatus::Unknown] {
            b.allowance.status = status;
            assert_eq!(choose(&a, &b).to_agent_id, "a");
        }
        b.allowance.status = AllowanceStatus::Available;
        a.default_model = Some("a".into());
        assert_eq!(choose(&a, &b).to_agent_id, "a");
        a.default_model = None;
        b.models[0].tiers = vec!["strong".into()];
        assert_eq!(choose(&a, &b).to_agent_id, "a");
    }

    #[test]
    fn short_or_long_window_can_bind() {
        for (short, long) in [(95.0, 20.0), (20.0, 95.0)] {
            let allowance = recipient_allowance(
                "codex",
                true,
                Some("/a"),
                &[source(
                    "/a",
                    vec![window("five_hour", short), window("weekly", long)],
                )],
                NOW,
            );
            assert_eq!(allowance.status, AllowanceStatus::Low);
        }
    }

    #[test]
    fn allowance_requires_the_same_local_codex_account() {
        let sources = [source("/accounts/work", vec![window("weekly", 100.0)])];
        let status = |provider, local, home| {
            recipient_allowance(provider, local, home, &sources, NOW).status
        };
        let work = Some("/accounts/work");
        assert_eq!(status("codex", true, work), AllowanceStatus::Exhausted);
        for unrelated in [
            status("codex", true, Some("/accounts/personal")),
            status("codex", true, None),
            status("codex", false, work),
            status("claude", true, work),
            status("opencode", true, work),
        ] {
            assert_eq!(unrelated, AllowanceStatus::Unknown);
        }
    }

    #[test]
    fn incomplete_account_windows_preserve_binding_evidence() {
        let mut missing = window("weekly", 0.0);
        missing.used_percent = None;
        let status = |used| {
            recipient_allowance(
                "codex",
                true,
                Some("/a"),
                &[source(
                    "/a",
                    vec![window("five_hour", used), missing.clone()],
                )],
                NOW,
            )
            .status
        };
        assert_eq!(status(20.0), AllowanceStatus::Unknown);
        assert_eq!(status(90.0), AllowanceStatus::Low);
        assert_eq!(status(100.0), AllowanceStatus::Exhausted);
    }

    #[test]
    fn allowance_status_respects_freshness_scope_and_credits() {
        let status = |source: SubscriptionUsageSource, at| {
            recipient_allowance("codex", true, Some("/a"), &[source], at).status
        };
        let healthy = source(
            "/a",
            vec![window("weekly", 20.0), window("additional-1-weekly", 100.0)],
        );
        assert_eq!(status(healthy.clone(), NOW), AllowanceStatus::Available);
        assert_eq!(
            status(healthy.clone(), NOW + 60_000),
            AllowanceStatus::Stale
        );
        let mut failed = healthy;
        failed.state = "error".into();
        assert_eq!(status(failed, NOW), AllowanceStatus::Unknown);
        assert_eq!(
            status(source("/a", vec![window("five_hour", 90.0)]), NOW),
            AllowanceStatus::Low
        );
        // A window whose reset has passed says nothing about current usage.
        assert_eq!(
            status(source("/a", vec![window("five_hour", 100.0)]), NOW + 2),
            AllowanceStatus::Unknown
        );
        let mut credits = source("/a", vec![window("weekly", 100.0)]);
        credits.balances.push(AllowanceBalance {
            key: "credits".into(),
            label: "Credits".into(),
            unit: "credits".into(),
            remaining: Some(5.0),
            limit: None,
            resets_at: None,
        });
        assert_eq!(status(credits.clone(), NOW), AllowanceStatus::Low);
        credits.balances[0].remaining = Some(0.0);
        assert_eq!(status(credits.clone(), NOW), AllowanceStatus::Exhausted);
        credits.balances[0].remaining = None;
        assert_eq!(status(credits, NOW), AllowanceStatus::Unknown);
    }
}
