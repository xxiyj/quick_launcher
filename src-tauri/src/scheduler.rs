//! Native scheduler with durable claims. Missed occurrences within 24 hours are
//! coalesced to one launch; a claimed occurrence is never retried automatically.
use crate::{storage, AppState, ItemKind, LaunchSchedule, ScheduleMode};
use jiff::ZonedDateTime;
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tauri::{Emitter, Manager};

#[derive(Clone, Serialize, Deserialize)]
struct Cursor {
    schedule: LaunchSchedule,
    checked: i64,
    next_interval: i64,
}

fn due(cursor: &mut Cursor, now: &ZonedDateTime) -> bool {
    let timestamp = now.timestamp().as_second();
    if timestamp < cursor.checked {
        return false;
    } // clock rollback: retain claims
    let result = match cursor.schedule.mode {
        ScheduleMode::Interval => {
            if timestamp >= cursor.next_interval {
                let step = i64::from(cursor.schedule.interval_minutes.max(1)) * 60;
                cursor.next_interval += ((timestamp - cursor.next_interval) / step + 1) * step;
                true
            } else {
                false
            }
        }
        ScheduleMode::Daily => {
            let since = cursor.checked.max(timestamp - 86400);
            [now.date().yesterday().ok(), Some(now.date())]
                .into_iter()
                .flatten()
                .any(|date| {
                    if !cursor
                        .schedule
                        .weekdays
                        .contains(&(date.weekday().to_monday_one_offset() as u8))
                    {
                        return false;
                    }
                    cursor.schedule.daily_times.iter().any(|value| {
                        let Some((hour, minute)) = value.split_once(':') else {
                            return false;
                        };
                        let (Ok(hour), Ok(minute)) = (hour.parse::<i8>(), minute.parse::<i8>())
                        else {
                            return false;
                        };
                        let Ok(time) = jiff::civil::Time::new(hour, minute, 0, 0) else {
                            return false;
                        };
                        let civil = date.to_datetime(time);
                        now.time_zone()
                            .to_ambiguous_zoned_datetime(civil)
                            .earlier()
                            .is_ok_and(|at| {
                                at.datetime() == civil
                                    && at.timestamp().as_second() > since
                                    && at.timestamp() <= now.timestamp()
                            })
                    })
                })
        }
    };
    cursor.checked = timestamp;
    result
}

pub fn start(app: tauri::AppHandle) -> Result<(), String> {
    let path = crate::state_path(&app).with_file_name("launcher-scheduler.json");
    let mut cursors: HashMap<String, Cursor> = match std::fs::read(&path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(value) => value,
            Err(error) => {
                return Err(format!("定时任务已停用，恢复记录不可读：{error}"));
            }
        },
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => HashMap::new(),
        Err(error) => {
            return Err(format!("定时任务已停用，无法读取恢复记录：{error}"));
        }
    };
    std::thread::Builder::new()
        .name("launcher-scheduler".into())
        .spawn(move || loop {
            let snapshot = app.state::<Mutex<AppState>>().lock().ok().and_then(|s| {
                if s.exit_authorized {
                    None
                } else {
                    s.data.clone()
                }
            });
            if let Some(data) = snapshot {
                let now = ZonedDateTime::now();
                let mut next = cursors.clone();
                let mut launches = Vec::new();
                let enabled: std::collections::HashSet<_> = data
                    .items
                    .iter()
                    .filter(|item| {
                        item.kind == ItemKind::Launcher
                            && item.schedule.as_ref().is_some_and(|s| s.enabled)
                    })
                    .map(|item| &item.id)
                    .collect();
                next.retain(|id, _| enabled.contains(id));
                for item in data
                    .items
                    .iter()
                    .filter(|item| item.kind == ItemKind::Launcher)
                {
                    let Some(schedule) = item.schedule.as_ref().filter(|s| s.enabled) else {
                        continue;
                    };
                    let entry = next.entry(item.id.clone()).or_insert_with(|| Cursor {
                        schedule: schedule.clone(),
                        checked: now.timestamp().as_second() - 1,
                        next_interval: now.timestamp().as_second()
                            + i64::from(schedule.interval_minutes.max(1)) * 60,
                    });
                    if entry.schedule != *schedule {
                        *entry = Cursor {
                            schedule: schedule.clone(),
                            checked: now.timestamp().as_second(),
                            next_interval: now.timestamp().as_second()
                                + i64::from(schedule.interval_minutes.max(1)) * 60,
                        };
                    }
                    if due(entry, &now) {
                        launches.push(item.id.clone());
                    }
                }
                let result = serde_json::to_vec(&next)
                    .map_err(|e| e.to_string())
                    .and_then(|bytes| storage::atomic_write(&path, &bytes, true));
                match result {
                    Ok(()) => {
                        cursors = next;
                        for id in launches {
                            if let Err(error) = crate::launch_item_by_id(&app, &id) {
                                let _ = app.emit("scheduler-error", format!("{id}: {error}"));
                            }
                        }
                    }
                    Err(error) => {
                        let _ = app.emit(
                            "scheduler-error",
                            format!("无法保存定时状态，已暂停本轮执行：{error}"),
                        );
                    }
                }
            }
            std::thread::sleep(Duration::from_secs(10));
        })
        .map_err(|error| format!("定时任务线程启动失败：{error}"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn daily_cursor(checked: &str, time: &str) -> Cursor {
        Cursor {
            schedule: LaunchSchedule {
                enabled: true,
                mode: ScheduleMode::Daily,
                interval_minutes: 30,
                weekdays: (1..=7).collect(),
                daily_times: vec![time.into()],
            },
            checked: checked
                .parse::<ZonedDateTime>()
                .unwrap()
                .timestamp()
                .as_second(),
            next_interval: 0,
        }
    }
    #[test]
    fn nonexistent_dst_time_is_skipped() {
        let mut cursor = daily_cursor("2026-03-08T01:59:00-05:00[America/New_York]", "02:30");
        let now = "2026-03-08T03:40:00-04:00[America/New_York]"
            .parse()
            .unwrap();
        assert!(!due(&mut cursor, &now));
    }
    #[test]
    fn repeated_dst_time_runs_only_at_first_occurrence() {
        let mut cursor = daily_cursor("2026-11-01T01:29:00-04:00[America/New_York]", "01:30");
        let first = "2026-11-01T01:30:00-04:00[America/New_York]"
            .parse()
            .unwrap();
        let repeated = "2026-11-01T01:30:00-05:00[America/New_York]"
            .parse()
            .unwrap();
        assert!(due(&mut cursor, &first));
        assert!(!due(&mut cursor, &repeated));
    }
    #[test]
    fn missed_intervals_coalesce_and_claims_survive_restart_and_clock_rollback() {
        let now = ZonedDateTime::now();
        let mut cursor = Cursor {
            schedule: LaunchSchedule {
                enabled: true,
                mode: ScheduleMode::Interval,
                interval_minutes: 1,
                weekdays: vec![],
                daily_times: vec![],
            },
            checked: now.timestamp().as_second() - 600,
            next_interval: now.timestamp().as_second() - 540,
        };
        assert!(due(&mut cursor, &now));
        let mut restored: Cursor =
            serde_json::from_slice(&serde_json::to_vec(&cursor).unwrap()).unwrap();
        assert!(!due(&mut restored, &now));
        assert!(!due(
            &mut restored,
            &now.checked_add(jiff::SignedDuration::from_secs(-300))
                .unwrap()
        ));
        assert!(due(
            &mut restored,
            &now.checked_add(jiff::SignedDuration::from_secs(60))
                .unwrap()
        ));
    }
    #[test]
    fn daily_task_runs_after_sleep_once() {
        let now: ZonedDateTime = "2026-12-08T08:02:10+08:00[Asia/Shanghai]".parse().unwrap();
        let mut cursor = Cursor {
            schedule: LaunchSchedule {
                enabled: true,
                mode: ScheduleMode::Daily,
                interval_minutes: 30,
                weekdays: (1..=7).collect(),
                daily_times: vec!["08:00".into()],
            },
            checked: now.timestamp().as_second() - 140,
            next_interval: 0,
        };
        assert!(due(&mut cursor, &now));
        assert!(!due(
            &mut cursor,
            &now.checked_add(jiff::SignedDuration::from_secs(10))
                .unwrap()
        ));
    }
}
