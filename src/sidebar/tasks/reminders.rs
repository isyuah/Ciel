use super::{Disposition, Status, layout};
use crate::State;
use chrono::{DateTime, Datelike, Local, NaiveDateTime, TimeDelta, TimeZone};
use rune::{Tx, WakeKey};

const REMINDER: WakeKey = WakeKey::new(u64::from_be_bytes(*b"cielTask"));

pub(in crate::sidebar) fn custom_time(value: &str, now: i64) -> Result<i64, &'static str> {
    let time = NaiveDateTime::parse_from_str(value.trim(), "%Y-%m-%d %H:%M")
        .map_err(|_| "请按 年-月-日 时:分 输入日期和时间")?;
    let due = Local
        .from_local_datetime(&time)
        .single()
        .ok_or("该时间在本地时区不存在或有歧义")?
        .timestamp();
    if due <= now {
        return Err("请选择未来的时间");
    }
    Ok(due)
}

pub(in crate::sidebar) fn presets(now: DateTime<Local>) -> Vec<(&'static str, i64)> {
    let mut times = vec![
        ("30 分钟后", now.timestamp() + 1800),
        ("1 小时后", now.timestamp() + 3600),
    ];
    let monday = 7 - now.weekday().num_days_from_monday() as i64;
    for (name, days, hour) in [
        ("今天晚上", 0, 20),
        ("明天上午", 1, 9),
        ("下周一", monday, 9),
    ] {
        let local = (now.date_naive() + TimeDelta::days(days))
            .and_hms_opt(hour, 0, 0)
            .unwrap();
        if let Some(time) = Local.from_local_datetime(&local).single()
            && time > now
            && times.iter().all(|(_, due)| *due != time.timestamp())
        {
            times.push((name, time.timestamp()));
        }
    }
    times.sort_by_key(|(_, time)| *time);
    times
}

pub(in crate::sidebar) fn due_label(due: Option<i64>) -> String {
    match due {
        None => "无限期".into(),
        Some(time) => DateTime::from_timestamp(time, 0)
            .map(|t| t.with_timezone(&Local).format("%m/%d %H:%M").to_string())
            .unwrap_or_else(|| "时间无效".into()),
    }
}

fn remind(s: &mut State, key: &str, tx: &mut Tx) {
    let group = key
        .strip_prefix("group:")
        .and_then(|value| value.parse::<u64>().ok());
    let entries = layout(s);
    let task = entries.tasks.get(key);
    let thread = task
        .and_then(|task| s.sessions[task.target].meta.thread.clone())
        .or_else(|| key.strip_prefix("thread:").map(str::to_owned))
        .or_else(|| {
            group.and_then(|group| {
                s.prefs
                    .tasks
                    .members
                    .iter()
                    .filter(|(_, target)| **target == group)
                    .filter_map(|(scope, _)| scope.strip_prefix("thread:"))
                    .min()
                    .map(str::to_owned)
            })
        });
    let title = group
        .and_then(|id| s.prefs.tasks.groups.get(&id))
        .cloned()
        .or_else(|| {
            thread
                .as_ref()
                .and_then(|id| s.sessions.threads.get(id))
                .map(|&id| s.sessions[id].title())
        })
        .unwrap_or_else(|| {
            if task.is_some_and(|entry| entry.has_local) {
                "待处理草稿".into()
            } else {
                "待处理事项".into()
            }
        });
    if let Some(thread) = thread {
        crate::desktop::task_reminder(s, "threadId", &thread, &title, tx);
    } else if let Some(order) = s.prefs.tasks.item(key).order
        && task.is_some()
    {
        crate::desktop::task_reminder(s, "draftReminder", &order.to_string(), &title, tx);
    }
    s.toast(format!("事项到期，{title}"));
}

// Only accept a local reminder that still belongs to a visible draft. Notification
// links carry the reminder's order token instead of a project path or message.
pub(crate) fn open_draft_reminder(s: &mut State, order: i64, tx: &mut Tx) {
    if let Some(task) = layout(s)
        .tasks
        .values()
        .find(|task| task.has_local && task.item.order == Some(order) && task.item.reminded)
    {
        s.sessions.open = None;
        s.sessions.open_restoring = false;
        s.viewer = None;
        s.select(task.target, tx);
    }
}

// Called after RPC dispatch, including while settings or the classic sidebar is open.
// Rebuild only on activity changes or deadlines, never on token-by-token redraws.
pub(crate) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    let changed = tick(s, tx, tx.unix_ms().div_euclid(1000));
    if let Some(completion) = &s.nav.tasks.completion {
        if tx.clock() >= completion.expires {
            s.nav.tasks.completion = None;
            return true;
        }
        tx.wake_at(completion.expires);
    }
    changed
}

pub(super) fn tick(s: &mut State, tx: &mut Tx, now: i64) -> bool {
    if !s.nav.tasks.dirty && s.nav.tasks.deadline.is_none_or(|due| due > now) {
        return false;
    }
    s.nav.tasks.dirty = false;
    if !s.prefs.tasks.enabled && !s.prefs.tasks.has_reminders() {
        if s.nav.tasks.deadline.take().is_some() {
            tx.cancel_wake(REMINDER);
        }
        return false;
    }
    let entries = layout(s);
    let mut changed = false;
    if let Some(group) = s.active_task()
        && !entries.tasks.contains_key(&super::group_key(group))
    {
        s.close_task();
        changed = true;
    }
    for (key, task) in &entries.tasks {
        let previous = s.nav.tasks.previous.get(key).copied();
        let alert = task.status >= Status::Error;
        let returned = previous
            .is_some_and(|status| matches!(status, Status::Running | Status::Compacting))
            && !matches!(task.status, Status::Running | Status::Compacting);
        let wake = match task.item.disposition {
            Disposition::Later(_) => alert,
            Disposition::Settled(at) => {
                task.status >= Status::Input
                    || task.busy
                    || returned && !s.prefs.tasks.items.contains_key(key)
                    || task.updated > at && task.status >= Status::Unread
            }
            Disposition::Open => {
                s.prefs.tasks.enabled
                    && (returned
                        || alert
                            && previous != Some(task.status)
                            && (previous.is_some() || task.item.order.is_none()))
            }
        };
        if wake {
            s.prefs.tasks.promote(key.clone(), task.item.reminded);
            changed = true;
        }
    }
    s.nav.tasks.previous.clear();
    s.nav.tasks.previous.extend(
        entries
            .tasks
            .iter()
            .filter(|(_, task)| task.status >= Status::Running)
            .map(|(key, task)| (key.clone(), task.status)),
    );
    s.nav
        .tasks
        .selection
        .retain(|key| entries.tasks.contains_key(key));
    let mut due = Vec::new();
    let mut next = None;
    for (key, item) in &s.prefs.tasks.items {
        if let Disposition::Later(Some(time)) = item.disposition {
            if time <= now {
                due.push(key.clone());
            } else {
                next = Some(next.map_or(time, |old: i64| old.min(time)));
            }
        }
    }
    for key in due {
        s.prefs.tasks.promote(key.clone(), true);
        remind(s, &key, tx);
        changed = true;
    }
    if s.nav.tasks.deadline != next {
        s.nav.tasks.deadline = next;
        match next {
            Some(time) => tx.wake_at_unix_key(REMINDER, time.saturating_mul(1000)),
            None => tx.cancel_wake(REMINDER),
        }
    }
    if changed {
        super::changed(s);
    }
    changed
}
