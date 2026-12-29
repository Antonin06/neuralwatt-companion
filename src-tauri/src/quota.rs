//! Reply of `GET /v1/quota` and usage pace.

use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};

const DAY: f64 = 86_400.0;
/// Gap, in days of quota, under which usage counts as on track.
const TOLERANCE_DAYS: f64 = 1.0;
/// Projecting the whole cycle is meaningless before this.
const MIN_DAYS_TO_PROJECT: f64 = 2.0;

#[derive(Deserialize)]
pub struct Quota {
    pub balance: Option<Balance>,
    pub subscription: Option<Subscription>,
    pub daily_free_energy: Option<FreeEnergy>,
    pub key: Option<KeyInfo>,
}

#[derive(Deserialize)]
pub struct KeyInfo {
    pub name: Option<String>,
}

#[derive(Deserialize)]
pub struct Balance {
    pub credits_remaining_usd: Option<f64>,
}

#[derive(Deserialize)]
pub struct Subscription {
    pub plan: String,
    pub status: String,
    pub billing_interval: Option<String>,
    pub current_period_start: Option<DateTime<Utc>>,
    pub current_period_end: Option<DateTime<Utc>>,
    pub kwh_included: Option<f64>,
    pub kwh_used: Option<f64>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct FreeEnergy {
    pub kwh_included: f64,
    pub kwh_used: f64,
    pub kwh_remaining: f64,
    pub reset_at: DateTime<Utc>,
    #[serde(default)]
    pub model_labels: Vec<String>,
}

#[derive(Clone, Serialize)]
pub struct Snapshot {
    pub fetched_at: DateTime<Utc>,
    /// Name given to the key on the Neuralwatt portal.
    pub key_name: Option<String>,
    pub plan: Option<String>,
    pub month: Option<Month>,
    pub free: Option<FreeEnergy>,
    pub credits_usd: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Pace {
    Ahead,
    OnTrack,
    Behind,
    Exhausted,
}

#[derive(Clone, Serialize)]
pub struct Month {
    pub included: f64,
    pub used: f64,
    pub remaining: f64,
    pub used_ratio: f64,
    pub used_percent: f64,
    pub elapsed_ratio: f64,
    pub cycle_days: f64,
    pub resets_at: DateTime<Utc>,
    pub pace: Pace,
    /// Positive: usage is ahead of the calendar. Negative: some is in reserve.
    pub days_ahead: f64,
    /// Daily usage that lasts until the reset.
    pub daily_budget: f64,
    pub projected: Option<f64>,
    /// Set only when the quota runs out before the reset.
    pub runs_out_at: Option<DateTime<Utc>>,
}

impl Snapshot {
    pub fn new(quota: Quota, now: DateTime<Utc>) -> Self {
        Self {
            fetched_at: now,
            key_name: quota.key.and_then(|k| k.name),
            month: quota.subscription.as_ref().and_then(|s| Month::new(s, now)),
            plan: quota.subscription.map(|s| s.plan),
            free: quota.daily_free_energy,
            credits_usd: quota.balance.and_then(|b| b.credits_remaining_usd),
        }
    }
}

impl Month {
    fn new(sub: &Subscription, now: DateTime<Utc>) -> Option<Self> {
        let included = sub.kwh_included.filter(|k| *k > 0.0)?;
        let used = sub.kwh_used?.max(0.0);
        let (start, end) = allowance_cycle(sub, now)?;

        let cycle = seconds(end - start);
        let elapsed = seconds(now - start).clamp(0.0, cycle);
        let remaining = (included - used).max(0.0);
        let used_ratio = used / included;
        let elapsed_ratio = elapsed / cycle;
        let cycle_days = cycle / DAY;
        let days_ahead = (used_ratio - elapsed_ratio) * cycle_days;

        let pace = if remaining <= 0.0 {
            Pace::Exhausted
        } else if days_ahead > TOLERANCE_DAYS {
            Pace::Ahead
        } else if days_ahead < -TOLERANCE_DAYS {
            Pace::Behind
        } else {
            Pace::OnTrack
        };

        let can_project = elapsed >= MIN_DAYS_TO_PROJECT * DAY;
        let projected = can_project.then_some(used / elapsed_ratio);
        let runs_out_at = projected
            .filter(|p| *p > included && remaining > 0.0)
            .map(|_| now + Duration::seconds((remaining / used * elapsed) as i64));

        Some(Self {
            included,
            used,
            remaining,
            used_ratio,
            used_percent: percent(used_ratio),
            elapsed_ratio,
            cycle_days,
            resets_at: end,
            pace,
            days_ahead,
            daily_budget: remaining / ((cycle - elapsed) / DAY).max(1.0),
            projected,
            runs_out_at,
        })
    }
}

/// On a monthly plan the allowance follows the billing period. On a yearly plan
/// and during a trial it resets every 30 days, while `current_period_end` is the
/// end of the whole term.
fn allowance_cycle(
    sub: &Subscription,
    now: DateTime<Utc>,
) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    let start = sub.current_period_start?;
    let end = sub.current_period_end?;
    if end <= start {
        return None;
    }
    let every_30_days = sub.billing_interval.as_deref() == Some("year") || sub.status == "trialing";
    if !every_30_days {
        return Some((start, end));
    }
    let past_cycles = ((now - start).num_days() / 30).max(0);
    let cycle_start = start + Duration::days(30 * past_cycles);
    Some((cycle_start, cycle_start + Duration::days(30)))
}

/// Rounds to nearest, but never says 100 while some quota is left.
fn percent(ratio: f64) -> f64 {
    let rounded = (ratio * 100.0).round();
    if ratio < 1.0 {
        rounded.min(99.0)
    } else {
        rounded
    }
}

fn seconds(d: Duration) -> f64 {
    d.num_seconds() as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Example from the Neuralwatt documentation.
    pub const DOC_EXAMPLE: &str = r#"{
      "snapshot_at": "2026-04-16T18:30:00Z",
      "balance": {"credits_remaining_usd": 32.6774, "accounting_method": "energy"},
      "subscription": {
        "plan": "standard", "status": "active", "billing_interval": "month",
        "current_period_start": "2026-04-11T05:05:25Z",
        "current_period_end": "2026-05-11T05:05:25Z",
        "auto_renew": true, "kwh_included": 20.0, "kwh_used": 13.9023,
        "kwh_remaining": 6.0977, "in_overage": false
      },
      "daily_free_energy": {
        "kwh_included": 0.15, "kwh_used": 0.0421, "kwh_remaining": 0.1079,
        "reset_at": "2026-04-17T00:00:00Z", "model_labels": ["DeepSeek-V4.1-Flash"]
      },
      "key": {"name": "k", "allowance": null}
    }"#;

    fn at(s: &str) -> DateTime<Utc> {
        s.parse().unwrap()
    }

    fn sub(used: f64) -> Subscription {
        Subscription {
            plan: "standard".into(),
            status: "active".into(),
            billing_interval: Some("month".into()),
            current_period_start: Some(at("2026-04-01T00:00:00Z")),
            current_period_end: Some(at("2026-05-01T00:00:00Z")),
            kwh_included: Some(30.0),
            kwh_used: Some(used),
        }
    }

    fn mid_month(used: f64) -> Month {
        Month::new(&sub(used), at("2026-04-16T00:00:00Z")).unwrap()
    }

    #[test]
    fn doc_example_is_ahead() {
        let quota: Quota = serde_json::from_str(DOC_EXAMPLE).unwrap();
        let snap = Snapshot::new(quota, at("2026-04-16T18:30:00Z"));
        assert_eq!(snap.key_name.as_deref(), Some("k"));
        let m = snap.month.unwrap();
        assert_eq!(m.pace, Pace::Ahead);
        assert!((m.days_ahead - 15.3).abs() < 0.05, "{}", m.days_ahead);
        assert!((m.projected.unwrap() - 75.0).abs() < 0.2);
        let out = m.runs_out_at.unwrap();
        assert!(out > at("2026-04-19T04:00:00Z") && out < at("2026-04-19T06:00:00Z"));
        assert_eq!(snap.free.unwrap().kwh_remaining, 0.1079);
    }

    #[test]
    fn pace_thresholds() {
        assert_eq!(mid_month(15.0).pace, Pace::OnTrack);
        assert_eq!(mid_month(17.0).pace, Pace::Ahead);
        let slow = mid_month(10.0);
        assert_eq!(slow.pace, Pace::Behind);
        assert!(slow.runs_out_at.is_none());
        assert!((slow.days_ahead + 5.0).abs() < 1e-9);
        assert!((slow.daily_budget - 20.0 / 15.0).abs() < 1e-9);
    }

    #[test]
    fn percent_rounds_to_nearest() {
        assert_eq!(percent(25.12 / 28.57), 88.0);
        assert_eq!(percent(0.874), 87.0);
        assert_eq!(percent(0.998), 99.0);
        assert_eq!(percent(1.0), 100.0);
        assert_eq!(percent(1.056), 106.0);
    }

    #[test]
    fn exhausted_and_unused() {
        let over = mid_month(33.0);
        assert_eq!(over.pace, Pace::Exhausted);
        assert_eq!(over.remaining, 0.0);
        assert!(over.runs_out_at.is_none());
        let unused = mid_month(0.0);
        assert_eq!(unused.pace, Pace::Behind);
        assert!(unused.runs_out_at.is_none());
    }

    #[test]
    fn no_projection_at_cycle_start() {
        let m = Month::new(&sub(4.0), at("2026-04-01T12:00:00Z")).unwrap();
        assert!(m.projected.is_none() && m.runs_out_at.is_none());
        let at_zero = Month::new(&sub(0.0), at("2026-04-01T00:00:00Z")).unwrap();
        assert_eq!(at_zero.pace, Pace::OnTrack);
    }

    #[test]
    fn yearly_and_trial_reset_every_30_days() {
        let mut yearly = sub(1.0);
        yearly.billing_interval = Some("year".into());
        yearly.current_period_end = Some(at("2027-04-01T00:00:00Z"));
        let m = Month::new(&yearly, at("2026-05-06T00:00:00Z")).unwrap();
        assert_eq!(m.resets_at, at("2026-05-31T00:00:00Z"));
        assert!((m.elapsed_ratio - 5.0 / 30.0).abs() < 1e-9);

        let mut trial = sub(1.0);
        trial.status = "trialing".into();
        trial.current_period_end = Some(at("2026-04-08T00:00:00Z"));
        let m = Month::new(&trial, at("2026-04-03T00:00:00Z")).unwrap();
        assert_eq!(m.resets_at, at("2026-05-01T00:00:00Z"));
    }

    #[test]
    fn account_without_plan_or_promo() {
        let quota: Quota = serde_json::from_str(
            r#"{"balance":{"credits_remaining_usd":12.5},"subscription":null,"daily_free_energy":null}"#,
        )
        .unwrap();
        let snap = Snapshot::new(quota, at("2026-04-16T00:00:00Z"));
        assert!(
            snap.key_name.is_none()
                && snap.month.is_none()
                && snap.free.is_none()
                && snap.plan.is_none()
        );
        assert_eq!(snap.credits_usd, Some(12.5));
    }
}
