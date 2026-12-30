use super::{Account, decode};
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Usage {
    pub summary: Summary,
    pub daily_usage_buckets: Option<Vec<Day>>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Summary {
    pub lifetime_tokens: Option<u64>,
    pub peak_daily_tokens: Option<u64>,
    pub current_streak_days: Option<u64>,
    pub longest_running_turn_sec: Option<u64>,
    pub longest_streak_days: Option<u64>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Day {
    pub start_date: String,
    pub tokens: u64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Window {
    pub used_percent: f64,
    pub window_duration_mins: Option<i64>,
    pub resets_at: Option<f64>,
}
impl Window {
    pub fn remaining(&self) -> f64 {
        (100. - self.used_percent).clamp(0., 100.)
    }
    pub fn name(&self, fallback: &str) -> String {
        match self.window_duration_mins {
            Some(10080) => "每周".into(),
            Some(n) if n > 0 && n % 1440 == 0 => format!("{} 天", n / 1440),
            Some(n) if n > 0 && n % 60 == 0 => format!("{} 小时", n / 60),
            Some(n) if n > 0 => format!("{n} 分钟"),
            _ => fallback.into(),
        }
    }
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Credits {
    pub unlimited: bool,
    pub balance: Option<String>,
    pub has_credits: bool,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Spend {
    pub unit: Option<String>,
    pub limit: String,
    pub used: String,
    pub remaining_percent: f64,
    pub resets_at: f64,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Bucket {
    pub limit_id: Option<String>,
    pub limit_name: Option<String>,
    pub normal_model_slug: Option<String>,
    pub plan_type: Option<String>,
    pub primary: Option<Window>,
    pub secondary: Option<Window>,
    pub credits: Option<Credits>,
    pub individual_limit: Option<Spend>,
    pub spend_control_reached: Option<bool>,
    pub rate_limit_reached_type: Option<String>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Snapshot {
    rate_limits: Bucket,
    rate_limits_by_limit_id: Option<BTreeMap<String, Bucket>>,
    ordinary_usage_allowed: Option<bool>,
    account_id: Option<String>,
    rate_limit_reset_credits: Option<ResetCredits>,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResetCredits {
    available_count: u64,
}
pub(super) struct Quota {
    pub buckets: BTreeMap<String, Bucket>,
    pub default_id: String,
    pub allowed: Option<bool>,
    pub reset_credits: Option<u64>,
    owner: Option<String>,
}
impl Bucket {
    pub fn blocked(&self) -> Option<&'static str> {
        match self.rate_limit_reached_type.as_deref() {
            Some("workspace_owner_credits_depleted") => Some("工作区额度已用尽"),
            Some("workspace_member_credits_depleted") => Some("成员额度已用尽"),
            Some("workspace_owner_usage_limit_reached") => Some("工作区已达到使用上限"),
            Some("workspace_member_usage_limit_reached") => Some("成员已达到使用上限"),
            Some("rate_limit_reached") => Some("已达到速率上限"),
            _ if self.spend_control_reached == Some(true) => Some("已达到支出上限"),
            _ => None,
        }
    }
}
impl Quota {
    pub fn plan_type(&self) -> Option<&str> {
        self.buckets
            .get(&self.default_id)
            .and_then(|b| b.plan_type.as_deref())
            .or_else(|| {
                self.buckets
                    .values()
                    .find_map(|b| b.plan_type.as_deref())
            })
            .filter(|v| !v.is_empty())
    }
    pub fn next_reset(&self, after: i64) -> Option<i64> {
        self.buckets
            .values()
            .flat_map(|bucket| {
                bucket
                    .primary
                    .iter()
                    .chain(&bucket.secondary)
                    .filter_map(|w| w.resets_at)
                    .chain(bucket.individual_limit.iter().map(|cap| cap.resets_at))
            })
            .map(|time| time.ceil() as i64)
            .filter(|time| *time > after)
            .min()
    }
}
impl Account {
    pub(super) fn matches_quota(&self) -> bool {
        self.quota
            .as_ref()
            .and_then(|q| q.owner.as_deref())
            .zip(self.active_workspace())
            .is_none_or(|(account, selected)| account == selected)
    }
    pub(super) fn replace_quota(&mut self, r: &Value) -> Result<(), &'static str> {
        let snapshot: Snapshot = decode(r)?;
        let mut buckets = snapshot.rate_limits_by_limit_id.unwrap_or_default();
        let default_id = snapshot
            .rate_limits
            .limit_id
            .clone()
            .unwrap_or_else(|| "codex".into());
        buckets
            .entry(default_id.clone())
            .or_insert(snapshot.rate_limits);
        self.quota = Some(Quota {
            buckets,
            default_id,
            allowed: snapshot.ordinary_usage_allowed,
            owner: snapshot.account_id,
            reset_credits: snapshot.rate_limit_reset_credits.map(|c| c.available_count),
        });
        if !self.matches_quota() {
            self.quota = None;
            return Err("配额所属工作区已变化，请刷新账户");
        }
        Ok(())
    }
    pub(super) fn merge_limit(&mut self, r: &Value) -> Result<(), &'static str> {
        let quota = self.quota.as_mut().unwrap();
        let mut next: Bucket = decode(r)?;
        let id = next
            .limit_id
            .clone()
            .unwrap_or_else(|| quota.default_id.clone());
        if let Some(old) = quota.buckets.remove(&id) {
            next.limit_name = next.limit_name.or(old.limit_name);
            next.normal_model_slug = next.normal_model_slug.or(old.normal_model_slug);
            next.plan_type = next.plan_type.or(old.plan_type);
            next.primary = merge_window(next.primary, old.primary);
            next.secondary = merge_window(next.secondary, old.secondary);
            if let Some(credits) = &mut next.credits {
                if credits.balance.is_none() {
                    credits.balance = old.credits.and_then(|c| c.balance);
                }
            } else {
                next.credits = old.credits;
            }
            next.individual_limit = next.individual_limit.or(old.individual_limit);
            next.spend_control_reached = next.spend_control_reached.or(old.spend_control_reached);
            next.rate_limit_reached_type =
                next.rate_limit_reached_type.or(old.rate_limit_reached_type);
        }
        quota.buckets.insert(id, next);
        Ok(())
    }
}
fn merge_window(new: Option<Window>, old: Option<Window>) -> Option<Window> {
    let Some(mut window) = new else {
        return old;
    };
    if let Some(old) = old {
        window.window_duration_mins = window.window_duration_mins.or(old.window_duration_mins);
        window.resets_at = window.resets_at.or(old.resets_at);
    }
    Some(window)
}
