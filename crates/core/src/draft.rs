use crate::t;
use std::collections::{BTreeMap, BTreeSet};

use chrono::NaiveDate;

use crate::calendar::{get_range_for_year, YearOption};
use crate::models::{
    AuthMode, CommitEntryInput, ContributionsResponse, GitHubAccountStatus, PreviewResponse,
    RepoStatus,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContributionLock<'a> {
    pub matched_sync: Option<&'a ContributionsResponse>,
    pub lock_unverified: bool,
    pub locked_dates: BTreeSet<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BootFetchParams {
    pub target_username: String,
    pub target_year: YearOption,
    pub target_auth_mode: AuthMode,
    pub persist_username: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartupIdentity {
    pub auth_mode: Option<AuthMode>,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedSchedule {
    pub start_hour: u8,
    pub end_hour: u8,
    pub message_templates: Vec<String>,
}

pub fn sync_matches(sync: Option<&ContributionsResponse>, username: &str, year: &str) -> bool {
    let trimmed = username.trim().to_lowercase();
    sync.is_some_and(|s| s.year == year && s.username.to_lowercase() == trimmed)
}

pub fn contribution_lock_from<'a>(
    sync: Option<&'a ContributionsResponse>,
    username: &str,
    year: &str,
    only_empty_cells: bool,
) -> ContributionLock<'a> {
    let matched_sync = sync.filter(|s| sync_matches(Some(s), username, year));
    let lock_unverified = only_empty_cells && matched_sync.is_none();
    let locked_dates = if only_empty_cells {
        matched_sync
            .map(|s| {
                s.days
                    .values()
                    .filter(|day| day.count > 0)
                    .map(|day| day.date.clone())
                    .collect()
            })
            .unwrap_or_default()
    } else {
        BTreeSet::new()
    };

    ContributionLock {
        matched_sync,
        lock_unverified,
        locked_dates,
    }
}

pub fn planned_entries_from(
    draft: &BTreeMap<String, u32>,
    locked_dates: &BTreeSet<String>,
) -> Vec<CommitEntryInput> {
    draft
        .iter()
        .filter(|(date, &count)| count > 0 && !locked_dates.contains(*date))
        .map(|(date, &count)| CommitEntryInput {
            date: date.clone(),
            count: i64::from(count),
        })
        .collect()
}

pub fn visible_plan_from(
    draft: &BTreeMap<String, u32>,
    locked_dates: &BTreeSet<String>,
    year: YearOption,
    today: NaiveDate,
) -> Vec<CommitEntryInput> {
    let (range_start, range_end) = get_range_for_year(year, today);
    // A calendar year runs on past today, and nothing is committed for a day that has not come.
    let range_end = range_end.min(today.format("%Y-%m-%d").to_string());
    planned_entries_from(draft, locked_dates)
        .into_iter()
        .filter(|entry| {
            entry.date.as_str() >= range_start.as_str()
                && entry.date.as_str() <= range_end.as_str()
        })
        .collect()
}

pub fn apply_brush(draft: &mut BTreeMap<String, u32>, date: &str, brush_count: u32) -> bool {
    let current = draft.get(date).copied().unwrap_or(0);
    if current == brush_count {
        return false;
    }
    if brush_count == 0 {
        draft.remove(date);
    } else {
        draft.insert(date.to_string(), brush_count);
    }
    true
}

/// Largest planned commit count a single cell can hold.
pub const MAX_PLANNED_COUNT: u32 = 50;

/// Adds `delta` to a cell's planned count, clamped to 0..=MAX_PLANNED_COUNT; 0 removes the entry.
pub fn adjust_cell(draft: &mut BTreeMap<String, u32>, date: &str, delta: i32) -> bool {
    let current = draft.get(date).copied().unwrap_or(0);
    let next = (i64::from(current) + i64::from(delta))
        .clamp(0, i64::from(MAX_PLANNED_COUNT)) as u32;
    apply_brush(draft, date, next)
}

pub fn paint_cell(
    draft: &mut BTreeMap<String, u32>,
    date: &str,
    brush_count: u32,
    busy: bool,
) -> bool {
    if busy {
        false
    } else {
        apply_brush(draft, date, brush_count)
    }
}

pub fn auto_fill_changed_nothing(
    current: &BTreeMap<String, u32>,
    next: &BTreeMap<String, u32>,
    locked_dates: &BTreeSet<String>,
    year: YearOption,
    today: NaiveDate,
) -> bool {
    visible_plan_from(current, locked_dates, year, today)
        == visible_plan_from(next, locked_dates, year, today)
}

pub fn preview_input_key(
    entries: &[CommitEntryInput],
    start_hour: u8,
    end_hour: u8,
    message_templates: &[String],
    repo_path: &str,
    lock_unverified: bool,
) -> String {
    serde_json::to_string(&(
        entries,
        start_hour,
        end_hour,
        message_templates,
        repo_path,
        lock_unverified,
    ))
    .unwrap_or_default()
}

pub fn keep_for_repo<T>(
    value: Option<T>,
    get_repo_path: impl FnOnce(&T) -> &str,
    bound_repo_path: &str,
) -> Option<T> {
    value.filter(|v| get_repo_path(v) == bound_repo_path)
}

pub fn is_large_batch_confirmed(
    confirmed_total: Option<usize>,
    confirmed_key: Option<&str>,
    preview: Option<&PreviewResponse>,
    current_key: &str,
) -> bool {
    preview.is_some_and(|p| {
        confirmed_total == Some(p.total_commits) && confirmed_key == Some(current_key)
    })
}

fn login_of(account: Option<&GitHubAccountStatus>) -> Option<&str> {
    account
        .filter(|a| a.authenticated)
        .and_then(|a| a.login.as_deref())
        .filter(|login| !login.is_empty())
}

pub fn boot_fetch_request(
    account: Option<&GitHubAccountStatus>,
    user_interacted: bool,
    current_year: i32,
) -> Option<BootFetchParams> {
    if user_interacted {
        return None;
    }
    let login = login_of(account)?;
    Some(BootFetchParams {
        target_username: login.to_string(),
        target_year: YearOption::Specific(current_year),
        target_auth_mode: AuthMode::Gh,
        persist_username: false,
    })
}

pub fn startup_identity(
    identity_touched: bool,
    saved_username: &str,
    fresh_account: Option<&GitHubAccountStatus>,
    known_account: Option<&GitHubAccountStatus>,
) -> StartupIdentity {
    if identity_touched {
        return StartupIdentity {
            auth_mode: None,
            username: None,
        };
    }

    let auth_mode = fresh_account.map(|acc| {
        if login_of(Some(acc)).is_some() {
            AuthMode::Gh
        } else {
            AuthMode::Public
        }
    });

    let trimmed = saved_username.trim();
    let username = if !trimmed.is_empty() {
        Some(trimmed.to_string())
    } else {
        login_of(known_account).map(str::to_string)
    };

    StartupIdentity {
        auth_mode,
        username,
    }
}

pub fn form_value<'a>(draft: Option<&'a str>, saved: &'a str) -> &'a str {
    draft.unwrap_or(saved)
}

pub fn is_repo_path_unbound(repo_path: &str, bound_repo_path: &str) -> bool {
    repo_path.trim() != bound_repo_path.trim()
}

pub fn is_author_save_disabled(
    config_loaded: bool,
    busy: bool,
    is_git_repo: bool,
    repo_path: &str,
    bound_repo_path: &str,
) -> bool {
    !config_loaded || busy || !is_git_repo || is_repo_path_unbound(repo_path, bound_repo_path)
}

pub fn is_origin_save_disabled(
    config_loaded: bool,
    busy: bool,
    is_git_repo: bool,
    repo_path: &str,
    bound_repo_path: &str,
    remote_url: &str,
) -> bool {
    !config_loaded
        || busy
        || !is_git_repo
        || is_repo_path_unbound(repo_path, bound_repo_path)
        || remote_url.trim().is_empty()
}

pub fn is_batch_pushed(status: Option<&RepoStatus>) -> bool {
    let Some(s) = status else {
        return false;
    };
    let Some(batch) = &s.latest_batch else {
        return false;
    };
    // Back at the commit before the batch: an undo that could not remove the record.
    if !s.has_upstream || s.head_sha == batch.before_head_sha {
        return false;
    }
    s.ahead_count < batch.commit_count
}

fn parse_hour(text: &str) -> Option<u8> {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.len() > 2 || !trimmed.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hour = trimmed.parse::<u8>().ok()?;
    (hour <= 23).then_some(hour)
}

pub fn validate_schedule(
    start_text: &str,
    end_text: &str,
    templates_text: &str,
) -> Result<ValidatedSchedule, String> {
    let (Some(start_hour), Some(end_hour)) = (parse_hour(start_text), parse_hour(end_text)) else {
        return Err(t!("Giờ phải là số nguyên từ 0 đến 23.", "Hours must be whole numbers from 0 to 23.").to_string());
    };
    if end_hour < start_hour {
        return Err(t!(
            "Giờ kết thúc không được nhỏ hơn giờ bắt đầu.",
            "The end hour cannot be before the start hour."
        ).to_string());
    }
    let message_templates: Vec<String> = templates_text
        .split(['\r', '\n'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .map(str::to_string)
        .collect();
    if message_templates.is_empty() {
        return Err(t!(
            "Cần nhập ít nhất một mẫu commit message.",
            "Enter at least one commit message template."
        ).to_string());
    }
    Ok(ValidatedSchedule {
        start_hour,
        end_hour,
        message_templates,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{BatchRecord, ContributionsSource, DayContribution};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).expect("valid test date")
    }

    fn sync_resp(username: &str, year: &str, days: &[(&str, u32)]) -> ContributionsResponse {
        let mut map = BTreeMap::new();
        let mut total = 0;
        for &(date, count) in days {
            total += count;
            map.insert(
                date.to_string(),
                DayContribution {
                    date: date.to_string(),
                    count,
                    level: if count > 0 { 1 } else { 0 },
                },
            );
        }
        ContributionsResponse {
            username: username.to_string(),
            year: year.to_string(),
            source: ContributionsSource::GhCli,
            includes_private: true,
            is_estimated_count: false,
            total_contributions: total,
            days: map,
        }
    }

    fn account(login: Option<&str>) -> GitHubAccountStatus {
        GitHubAccountStatus {
            gh_installed: true,
            authenticated: login.is_some(),
            login: login.map(str::to_string),
            name: None,
            avatar_url: None,
            html_url: None,
            user_id: None,
            noreply_email: None,
            verified_emails: Vec::new(),
            email_scope_missing: false,
            error: None,
        }
    }

    fn repo_status(ahead_count: u32, has_upstream: bool, commit_count: Option<u32>) -> RepoStatus {
        RepoStatus {
            repo_path: "C:\\Repo".to_string(),
            exists: true,
            is_git_repo: true,
            branch: Some("main".to_string()),
            is_detached_head: false,
            head_sha: Some("bbb".to_string()),
            author_name: "Octo".to_string(),
            author_email: "octo@example.com".to_string(),
            remote_url: Some("https://github.com/octo/repo.git".to_string()),
            remote_repo_label: Some("octo/repo".to_string()),
            ahead_count,
            behind_count: 0,
            has_upstream,
            is_working_tree_clean: true,
            tracked_file_count: 0,
            total_commit_count: 10,
            unsafe_config_key: None,
            latest_batch: commit_count.map(|cc| BatchRecord {
                id: "b1".to_string(),
                repo_path: "C:\\Repo".to_string(),
                branch_name: "main".to_string(),
                before_head_sha: Some("aaa".to_string()),
                after_head_sha: "bbb".to_string(),
                commit_count: cc,
                created_at: "2026-01-10T10:00:00Z".to_string(),
                first_date: "2026-01-10".to_string(),
                last_date: "2026-01-10".to_string(),
            }),
        }
    }

    #[test]
    fn planned_entries_exclude_locked_and_zero_and_sort_by_date() {
        let mut draft = BTreeMap::new();
        draft.insert("2026-01-12".to_string(), 2);
        draft.insert("2026-01-10".to_string(), 3);
        draft.insert("2026-01-11".to_string(), 5);
        draft.insert("2026-01-13".to_string(), 0);
        let locked = BTreeSet::from(["2026-01-11".to_string()]);

        assert_eq!(
            planned_entries_from(&draft, &locked),
            vec![
                CommitEntryInput {
                    date: "2026-01-10".to_string(),
                    count: 3,
                },
                CommitEntryInput {
                    date: "2026-01-12".to_string(),
                    count: 2,
                },
            ]
        );
    }

    #[test]
    fn sync_matches_checks_case_insensitive_trimmed_username_and_year() {
        let sync = sync_resp("octocat", "2025", &[]);
        assert!(sync_matches(Some(&sync), "octocat", "2025"));
        assert!(sync_matches(Some(&sync), " OctoCat ", "2025"));
        assert!(!sync_matches(Some(&sync), "octocat", "last-year"));
        assert!(!sync_matches(Some(&sync), "hubot", "2025"));
        assert!(!sync_matches(Some(&sync), "", "2025"));
        assert!(!sync_matches(None, "octocat", "2025"));
    }

    #[test]
    fn contribution_lock_from_handles_stale_fresh_and_disabled() {
        let stale = sync_resp("octocat", "last-year", &[("2025-03-03", 4)]);
        let lock = contribution_lock_from(Some(&stale), "octocat", "2025", true);
        assert!(lock.matched_sync.is_none());
        assert!(lock.lock_unverified);
        assert!(lock.locked_dates.is_empty());

        let fresh_resp = sync_resp("octocat", "2025", &[("2025-03-03", 4), ("2025-03-04", 0)]);
        let fresh = contribution_lock_from(Some(&fresh_resp), "octocat", "2025", true);
        assert!(fresh.matched_sync.is_some());
        assert!(!fresh.lock_unverified);
        assert_eq!(fresh.locked_dates, BTreeSet::from(["2025-03-03".to_string()]));

        let off = contribution_lock_from(Some(&stale), "octocat", "2025", false);
        assert!(!off.lock_unverified);
        assert!(off.locked_dates.is_empty());
    }

    #[test]
    fn visible_plan_from_filters_to_year_range() {
        let mut draft = BTreeMap::new();
        draft.insert("2024-12-31".to_string(), 1);
        draft.insert("2025-01-01".to_string(), 2);
        draft.insert("2026-01-01".to_string(), 3);

        assert_eq!(
            visible_plan_from(&draft, &BTreeSet::new(), YearOption::Specific(2025), d(2026, 2, 1)),
            vec![CommitEntryInput {
                date: "2025-01-01".to_string(),
                count: 2,
            }]
        );
    }

    /// A day painted further east can still be tomorrow: it is kept, and planned on its day.
    #[test]
    fn visible_plan_from_ends_at_today() {
        let draft = BTreeMap::from([
            ("2026-03-02".to_string(), 1),
            ("2026-03-03".to_string(), 2),
            ("2026-03-04".to_string(), 3),
        ]);
        let days = |today| -> Vec<String> {
            visible_plan_from(&draft, &BTreeSet::new(), YearOption::Specific(2026), today)
                .into_iter()
                .map(|entry| entry.date)
                .collect()
        };
        assert_eq!(days(d(2026, 3, 3)), ["2026-03-02", "2026-03-03"]);
        assert_eq!(days(d(2026, 3, 4)), ["2026-03-02", "2026-03-03", "2026-03-04"]);
    }

    #[test]
    fn paint_cell_and_apply_brush_respect_busy_and_idempotence() {
        let mut draft = BTreeMap::from([("2026-01-10".to_string(), 3)]);
        assert!(!paint_cell(&mut draft, "2026-01-11", 6, true));
        assert_eq!(draft.get("2026-01-11"), None);

        assert!(paint_cell(&mut draft, "2026-01-11", 6, false));
        assert_eq!(draft.get("2026-01-11"), Some(&6));

        assert!(!apply_brush(&mut draft, "2026-01-10", 3));
        assert!(!apply_brush(&mut draft, "2026-01-12", 0));
        assert!(apply_brush(&mut draft, "2026-01-10", 0));
        assert!(!draft.contains_key("2026-01-10"));
    }

    #[test]
    fn auto_fill_changed_nothing_ignores_locked_and_out_of_range_cells() {
        let today = d(2026, 1, 1);
        let locked = BTreeSet::from(["2025-03-03".to_string()]);
        let current = BTreeMap::from([("2025-03-01".to_string(), 2)]);

        assert!(auto_fill_changed_nothing(
            &current,
            &current,
            &locked,
            YearOption::Specific(2025),
            today
        ));
        let only_locked_and_oob = BTreeMap::from([
            ("2025-03-01".to_string(), 2),
            ("2025-03-03".to_string(), 5),
            ("2019-01-01".to_string(), 5),
        ]);
        assert!(auto_fill_changed_nothing(
            &current,
            &only_locked_and_oob,
            &locked,
            YearOption::Specific(2025),
            today
        ));
        let with_new_cell = BTreeMap::from([
            ("2025-03-01".to_string(), 2),
            ("2025-03-02".to_string(), 1),
        ]);
        assert!(!auto_fill_changed_nothing(
            &current,
            &with_new_cell,
            &locked,
            YearOption::Specific(2025),
            today
        ));
    }

    #[test]
    fn preview_input_key_changes_when_any_input_changes() {
        let entries = vec![CommitEntryInput {
            date: "2026-01-10".to_string(),
            count: 1,
        }];
        let templates = vec!["a".to_string()];
        let base = preview_input_key(&entries, 9, 22, &templates, "C:\\Repo", false);

        assert_eq!(
            preview_input_key(&entries, 9, 22, &templates, "C:\\Repo", false),
            base
        );
        assert_ne!(
            preview_input_key(
                &[CommitEntryInput {
                    date: "2026-01-10".to_string(),
                    count: 2
                }],
                9,
                22,
                &templates,
                "C:\\Repo",
                false
            ),
            base
        );
        assert_ne!(
            preview_input_key(&entries, 10, 22, &templates, "C:\\Repo", false),
            base
        );
        assert_ne!(
            preview_input_key(&entries, 9, 21, &templates, "C:\\Repo", false),
            base
        );
        assert_ne!(
            preview_input_key(&entries, 9, 22, &["b".to_string()], "C:\\Repo", false),
            base
        );
        assert_ne!(
            preview_input_key(&entries, 9, 22, &templates, "C:\\Other", false),
            base
        );
        assert_ne!(
            preview_input_key(&entries, 9, 22, &templates, "C:\\Repo", true),
            base
        );
    }

    #[test]
    fn keep_for_repo_and_is_large_batch_confirmed() {
        #[derive(Debug, PartialEq, Eq)]
        struct Created<'a> {
            repo_path: &'a str,
            id: u32,
        }

        let val = Created {
            repo_path: "C:\\Repo",
            id: 1,
        };
        assert_eq!(
            keep_for_repo(Some(val), |v| v.repo_path, "C:\\Repo"),
            Some(Created {
                repo_path: "C:\\Repo",
                id: 1
            })
        );
        let val2 = Created {
            repo_path: "C:\\Repo",
            id: 1,
        };
        assert_eq!(keep_for_repo(Some(val2), |v| v.repo_path, "C:\\Other"), None);
        assert_eq!(
            keep_for_repo::<Created<'_>>(None, |v| v.repo_path, "C:\\Repo"),
            None
        );

        let preview = PreviewResponse {
            total_commits: 600,
            exceeds_safe_threshold: true,
            threshold: 500,
            commits: Vec::new(),
        };
        assert!(is_large_batch_confirmed(
            Some(600),
            Some("k1"),
            Some(&preview),
            "k1"
        ));
        assert!(!is_large_batch_confirmed(
            Some(600),
            Some("k1"),
            Some(&preview),
            "k2"
        ));
        assert!(!is_large_batch_confirmed(
            Some(550),
            Some("k1"),
            Some(&preview),
            "k1"
        ));
        assert!(!is_large_batch_confirmed(Some(600), Some("k1"), None, "k1"));
        assert!(!is_large_batch_confirmed(None, None, Some(&preview), "k1"));
    }

    #[test]
    fn adjust_cell_clamps_at_max_planned_count() {
        let mut draft = BTreeMap::new();
        assert!(adjust_cell(&mut draft, "2026-01-01", i32::MAX));
        assert_eq!(draft.get("2026-01-01").copied(), Some(MAX_PLANNED_COUNT));
        assert!(!adjust_cell(&mut draft, "2026-01-01", 1));
    }

    #[test]
    fn adjust_cell_clamps_and_removes_zero() {
        let mut draft = BTreeMap::new();
        assert!(adjust_cell(&mut draft, "2026-01-01", 1));
        assert_eq!(draft.get("2026-01-01"), Some(&1));
        assert!(adjust_cell(&mut draft, "2026-01-01", -1));
        assert!(!draft.contains_key("2026-01-01"));
        assert!(!adjust_cell(&mut draft, "2026-01-01", -1));
        draft.insert("2026-01-02".to_string(), 50);
        assert!(!adjust_cell(&mut draft, "2026-01-02", 1));
        assert_eq!(draft.get("2026-01-02"), Some(&50));
        assert!(adjust_cell(&mut draft, "2026-01-02", -100));
        assert!(!draft.contains_key("2026-01-02"));
    }

    #[test]
    fn boot_fetch_request_and_startup_identity() {
        let octo = account(Some("octocat"));
        assert_eq!(
            boot_fetch_request(Some(&octo), false, 2026),
            Some(BootFetchParams {
                target_username: "octocat".to_string(),
                target_year: YearOption::Specific(2026),
                target_auth_mode: AuthMode::Gh,
                persist_username: false,
            })
        );
        assert_eq!(boot_fetch_request(Some(&octo), true, 2026), None);
        assert_eq!(boot_fetch_request(Some(&account(None)), false, 2026), None);
        assert_eq!(boot_fetch_request(None, false, 2026), None);

        assert_eq!(
            startup_identity(false, " saved ", Some(&octo), Some(&octo)),
            StartupIdentity {
                auth_mode: Some(AuthMode::Gh),
                username: Some("saved".to_string()),
            }
        );
        assert_eq!(
            startup_identity(false, "", Some(&octo), Some(&octo)),
            StartupIdentity {
                auth_mode: Some(AuthMode::Gh),
                username: Some("octocat".to_string()),
            }
        );
        assert_eq!(
            startup_identity(false, "saved", Some(&account(None)), Some(&account(None))),
            StartupIdentity {
                auth_mode: Some(AuthMode::Public),
                username: Some("saved".to_string()),
            }
        );
        assert_eq!(
            startup_identity(false, "saved", None, Some(&octo)),
            StartupIdentity {
                auth_mode: None,
                username: Some("saved".to_string()),
            }
        );
        assert_eq!(
            startup_identity(true, "saved", Some(&octo), Some(&octo)),
            StartupIdentity {
                auth_mode: None,
                username: None,
            }
        );
    }

    #[test]
    fn form_value_and_repo_path_unbound_guard_locks_both_author_and_origin() {
        assert_eq!(form_value(None, "saved"), "saved");
        assert_eq!(form_value(Some("typing"), "refreshed"), "typing");
        assert_eq!(form_value(Some(""), "refreshed"), "");

        assert!(!is_repo_path_unbound(" C:\\Repo ", "C:\\Repo"));
        assert!(is_repo_path_unbound("C:\\Other", "C:\\Repo"));

        assert!(!is_author_save_disabled(true, false, true, "C:\\Repo", "C:\\Repo"));
        assert!(is_author_save_disabled(false, false, true, "C:\\Repo", "C:\\Repo"));
        assert!(is_author_save_disabled(true, true, true, "C:\\Repo", "C:\\Repo"));
        assert!(is_author_save_disabled(true, false, false, "C:\\Repo", "C:\\Repo"));
        assert!(is_author_save_disabled(true, false, true, "C:\\Other", "C:\\Repo"));

        assert!(!is_origin_save_disabled(
            true,
            false,
            true,
            "C:\\Repo",
            "C:\\Repo",
            "https://github.com/octo/repo.git"
        ));
        assert!(is_origin_save_disabled(
            false,
            false,
            true,
            "C:\\Repo",
            "C:\\Repo",
            "https://github.com/octo/repo.git"
        ));
        assert!(is_origin_save_disabled(
            true,
            true,
            true,
            "C:\\Repo",
            "C:\\Repo",
            "https://github.com/octo/repo.git"
        ));
        assert!(is_origin_save_disabled(
            true,
            false,
            false,
            "C:\\Repo",
            "C:\\Repo",
            "https://github.com/octo/repo.git"
        ));
        assert!(is_origin_save_disabled(
            true,
            false,
            true,
            "C:\\Other",
            "C:\\Repo",
            "https://github.com/octo/repo.git"
        ));
        assert!(is_origin_save_disabled(
            true,
            false,
            true,
            "C:\\Repo",
            "C:\\Repo",
            "   "
        ));
    }

    #[test]
    fn is_batch_pushed_checks_upstream_and_ahead_count() {
        assert!(!is_batch_pushed(Some(&repo_status(3, true, Some(3)))));
        assert!(is_batch_pushed(Some(&repo_status(2, true, Some(3)))));
        assert!(!is_batch_pushed(Some(&repo_status(0, false, Some(3)))));
        assert!(!is_batch_pushed(Some(&repo_status(0, true, None))));
        assert!(!is_batch_pushed(None));
    }

    #[test]
    fn validate_schedule_boundaries_and_crlf_templates() {
        assert_eq!(
            validate_schedule("0", "23", " a \r\n\r\n b \r\n"),
            Ok(ValidatedSchedule {
                start_hour: 0,
                end_hour: 23,
                message_templates: vec!["a".to_string(), "b".to_string()],
            })
        );
        assert_eq!(
            validate_schedule("9", "9", "single"),
            Ok(ValidatedSchedule {
                start_hour: 9,
                end_hour: 9,
                message_templates: vec!["single".to_string()],
            })
        );
        for (s, e) in [("", "22"), ("9", ""), ("9.5", "22"), ("-1", "22"), ("9", "24")] {
            let err = validate_schedule(s, e, "a").unwrap_err();
            assert!(err.contains("số nguyên từ 0 đến 23"), "{s}-{e}: {err}");
        }
        let reversed = validate_schedule("20", "9", "a").unwrap_err();
        assert!(reversed.contains("Giờ kết thúc"));
        let blank = validate_schedule("9", "22", " \r\n \n ").unwrap_err();
        assert!(blank.contains("ít nhất một mẫu"));
    }
}
