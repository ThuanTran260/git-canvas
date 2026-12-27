use crate::{t, tf};
use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use crate::gh_cli::GhService;
use crate::models::{ContributionsResponse, ContributionsSource, DayContribution};
use crate::path_guard::redact_secrets;

pub const CONTRIBUTION_CALENDAR_GRAPHQL_QUERY: &str = "
  query($login: String!, $from: DateTime!, $to: DateTime!) {
    user(login: $login) {
      contributionsCollection(from: $from, to: $to) {
        contributionCalendar {
          totalContributions
          weeks {
            contributionDays {
              date
              contributionCount
              contributionLevel
            }
          }
        }
      }
    }
  }
";

const LEVEL_FALLBACK_COUNTS: [u32; 5] = [0, 1, 3, 6, 10];
const GITHUB_FETCH_TIMEOUT: Duration = Duration::from_secs(15);

static USERNAME_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-zA-Z0-9-]{1,39}$").expect("valid GitHub username regex"));
static YEAR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{4}$").expect("valid year regex"));

static TOOLTIP_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?is)<tool-tip\b([^>]*)>(.*?)</tool-tip>").expect("valid tooltip regex")
});
static TD_TAG_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?is)<td\b[^>]*>").expect("valid td tag regex"));
static HEADING_TOTAL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<h2[^>]*id="js-contribution-activity-description"[^>]*>(.*?)</h2>"#)
        .expect("valid heading total regex")
});

static ATTR_FOR_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\bfor="([^"]*)""#).expect("valid for attr regex"));
static ATTR_DATA_DATE_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\bdata-date="([^"]*)""#).expect("valid data-date attr regex")
});
static ATTR_DATA_LEVEL_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)\bdata-level="([^"]*)""#).expect("valid data-level attr regex")
});
static ATTR_ID_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\bid="([^"]*)""#).expect("valid id attr regex"));

static WHITESPACE_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\s+").expect("valid whitespace regex"));
static NO_CONTRIBUTIONS_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^No contributions\b").expect("valid no contributions regex")
});
static TOOLTIP_COUNT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^([\d,]+)\s+contributions?\b").expect("valid tooltip count regex")
});
static HEADING_COUNT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([\d,]+)\s+contributions?").expect("valid heading count regex")
});

fn extract_attr(tag: &str, re: &Regex) -> Option<String> {
    re.captures(tag)
        .and_then(|caps| caps.get(1))
        .map(|m| m.as_str().to_string())
}

fn parse_comma_u32(raw: &str) -> Option<u32> {
    let cleaned = raw.replace(',', "");
    cleaned.parse::<u32>().ok()
}

fn parse_tooltip_count(text: &str) -> Option<u32> {
    let collapsed = WHITESPACE_RE.replace_all(text, " ");
    let normalized = collapsed.trim();
    if NO_CONTRIBUTIONS_RE.is_match(normalized) {
        return Some(0);
    }
    let caps = TOOLTIP_COUNT_RE.captures(normalized)?;
    parse_comma_u32(caps.get(1)?.as_str())
}

/// Maps a GitHub GraphQL contribution level enum string into the `0..=4` scale.
pub fn map_graphql_level(level_str: &str) -> u8 {
    match level_str {
        "FIRST_QUARTILE" => 1,
        "SECOND_QUARTILE" => 2,
        "THIRD_QUARTILE" => 3,
        "FOURTH_QUARTILE" => 4,
        _ => 0,
    }
}

/// Computes ISO UTC date bounds (`fromIso`, `toIso`) for a contribution calendar query.
pub fn build_contribution_date_range(year: &str) -> (String, String) {
    if year == "last-year" {
        let now = chrono::Utc::now();
        let from = now - chrono::Duration::days(365);
        return (
            from.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
            now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true),
        );
    }
    (
        format!("{year}-01-01T00:00:00Z"),
        format!("{year}-12-31T23:59:59Z"),
    )
}

/// Normalizes a GitHub GraphQL `contributionCalendar` response into [`ContributionsResponse`].
pub fn build_contributions_from_graphql_payload(
    payload: &serde_json::Value,
    username: &str,
    year: &str,
    source: ContributionsSource,
) -> Result<ContributionsResponse, String> {
    if let Some(errors) = payload.get("errors").and_then(|v| v.as_array()) {
        if !errors.is_empty() {
            let messages: Vec<String> = errors
                .iter()
                .map(|err| {
                    err.get("message")
                        .and_then(|m| m.as_str())
                        .map(str::to_string)
                        .unwrap_or_else(|| err.to_string())
                })
                .collect();
            return Err(messages.join("; "));
        }
    }

    let calendar = payload
        .get("data")
        .and_then(|d| d.get("user"))
        .and_then(|u| u.get("contributionsCollection"))
        .and_then(|c| c.get("contributionCalendar"))
        .and_then(|cal| cal.as_object())
        .ok_or_else(|| tf!(
            "Không tìm thấy tài khoản GitHub \"{username}\".",
            "GitHub account \"{username}\" was not found."
        ))?;

    let total_contributions = calendar
        .get("totalContributions")
        .and_then(|v| v.as_u64())
        .and_then(|n| u32::try_from(n).ok())
        .unwrap_or(0);

    let mut days = BTreeMap::new();
    if let Some(weeks) = calendar.get("weeks").and_then(|v| v.as_array()) {
        for week in weeks {
            let Some(contribution_days) = week.get("contributionDays").and_then(|v| v.as_array())
            else {
                continue;
            };
            for day in contribution_days {
                let Some(date) = day.get("date").and_then(|v| v.as_str()) else {
                    continue;
                };
                if date.is_empty() {
                    continue;
                }
                let count = day
                    .get("contributionCount")
                    .and_then(|v| v.as_u64())
                    .and_then(|n| u32::try_from(n).ok())
                    .unwrap_or(0);
                let level = day
                    .get("contributionLevel")
                    .and_then(|v| v.as_str())
                    .map(map_graphql_level)
                    .unwrap_or(0);

                days.insert(
                    date.to_string(),
                    DayContribution {
                        date: date.to_string(),
                        count,
                        level,
                    },
                );
            }
        }
    }

    Ok(ContributionsResponse {
        username: username.to_string(),
        year: year.to_string(),
        source,
        includes_private: true,
        is_estimated_count: false,
        total_contributions,
        days,
    })
}

/// Parses GitHub's public contributions calendar HTML fragment into [`ContributionsResponse`],
/// supporting arbitrary `<td ...>` / `<tool-tip ...>` attribute ordering and level fallbacks.
pub fn parse_public_contributions_html(
    html: &str,
    username: &str,
    year: &str,
) -> Result<ContributionsResponse, String> {
    let mut tooltip_counts: HashMap<String, u32> = HashMap::new();
    for caps in TOOLTIP_RE.captures_iter(html) {
        let attrs = caps.get(1).map(|m| m.as_str()).unwrap_or("");
        let body = caps.get(2).map(|m| m.as_str()).unwrap_or("");
        let Some(for_id) = extract_attr(attrs, &ATTR_FOR_RE).filter(|s| !s.is_empty()) else {
            continue;
        };
        if let Some(count) = parse_tooltip_count(body) {
            tooltip_counts.insert(for_id, count);
        }
    }

    let mut days = BTreeMap::new();
    let mut is_estimated_count = false;
    let mut summed_count: u32 = 0;

    for td_match in TD_TAG_RE.find_iter(html) {
        let tag = td_match.as_str();
        let Some(date) = extract_attr(tag, &ATTR_DATA_DATE_RE).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(level_attr) = extract_attr(tag, &ATTR_DATA_LEVEL_RE) else {
            continue;
        };

        let raw_level = level_attr.trim().parse::<i32>().unwrap_or(0);
        let level = raw_level.clamp(0, 4) as u8;
        let cell_id = extract_attr(tag, &ATTR_ID_RE);
        let exact_count = cell_id
            .as_deref()
            .and_then(|id| tooltip_counts.get(id).copied());

        let count = match exact_count {
            Some(c) => c,
            None => {
                if level > 0 {
                    is_estimated_count = true;
                }
                LEVEL_FALLBACK_COUNTS[level as usize]
            }
        };

        summed_count = summed_count.saturating_add(count);
        days.insert(date.clone(), DayContribution { date, count, level });
    }

    if days.is_empty() {
        return Err(tf!(
                "Không đọc được bảng contribution cho \"{username}\".",
                "Could not read the contribution graph of \"{username}\"."
            ));
    }

    let mut total_contributions = summed_count;
    if let Some(heading_caps) = HEADING_TOTAL_RE.captures(html) {
        if let Some(heading_inner) = heading_caps.get(1) {
            let collapsed = WHITESPACE_RE.replace_all(heading_inner.as_str(), " ");
            if let Some(num_caps) = HEADING_COUNT_RE.captures(collapsed.trim()) {
                if let Some(parsed_total) = num_caps.get(1).and_then(|m| parse_comma_u32(m.as_str()))
                {
                    total_contributions = parsed_total;
                }
            }
        }
    }

    Ok(ContributionsResponse {
        username: username.to_string(),
        year: year.to_string(),
        source: ContributionsSource::PublicHtml,
        includes_private: false,
        is_estimated_count,
        total_contributions,
        days,
    })
}

/// Builds the shared `reqwest::Client` configured with a 15-second timeout,
/// a bounded idle connection pool, and User-Agent.
pub fn build_http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .timeout(GITHUB_FETCH_TIMEOUT)
        .pool_max_idle_per_host(1)
        .pool_idle_timeout(Duration::from_secs(10))
        .user_agent("github-contribution-filler-local")
        .build()
        .map_err(|e| redact_secrets(&tf!("Không thể khởi tạo HTTP client: {e}", "Could not create the HTTP client: {e}")))
}

async fn fetch_via_graphql(
    client: &reqwest::Client,
    username: &str,
    year: &str,
    token: &str,
) -> Result<ContributionsResponse, String> {
    let (from_iso, to_iso) = build_contribution_date_range(year);
    let body = serde_json::json!({
        "query": CONTRIBUTION_CALENDAR_GRAPHQL_QUERY,
        "variables": {
            "login": username,
            "from": from_iso,
            "to": to_iso,
        }
    });

    let response = client
        .post("https://api.github.com/graphql")
        .header("Content-Type", "application/json")
        .header("Authorization", format!("Bearer {token}"))
        .json(&body)
        .send()
        .await
        .map_err(|e| tf!("Không thể kết nối GitHub GraphQL: {e}", "Could not connect to GitHub GraphQL: {e}"))?;

    let status = response.status();
    if !status.is_success() {
        if status == reqwest::StatusCode::UNAUTHORIZED {
            return Err(t!(
                "GitHub Token không hợp lệ hoặc đã hết hạn (401 Unauthorized).",
                "The GitHub token is not valid or has expired (401 Unauthorized)."
            ).to_string());
        }
        return Err(tf!(
                "GitHub GraphQL trả về lỗi HTTP {}.",
                "GitHub GraphQL returned HTTP error {}.", status.as_u16()
            ));
    }

    let payload: serde_json::Value = response
        .json()
        .await
        .map_err(|e| tf!(
            "Không đọc được phản hồi JSON từ GitHub GraphQL: {e}",
            "Could not read the JSON reply from GitHub GraphQL: {e}"
        ))?;

    build_contributions_from_graphql_payload(&payload, username, year, ContributionsSource::Graphql)
}

async fn fetch_via_public_html(
    client: &reqwest::Client,
    username: &str,
    year: &str,
) -> Result<ContributionsResponse, String> {
    let base_url = format!("https://github.com/users/{username}/contributions");
    let url = if year == "last-year" {
        base_url
    } else {
        format!("{base_url}?from={year}-01-01&to={year}-12-31")
    };

    let response = client
        .get(&url)
        .header("X-Requested-With", "XMLHttpRequest")
        .header("Accept", "text/html")
        .send()
        .await
        .map_err(|e| tf!("Không thể tải dữ liệu từ GitHub: {e}", "Could not load data from GitHub: {e}"))?;

    let status = response.status();
    if status == reqwest::StatusCode::NOT_FOUND {
        return Err(tf!(
            "Không tìm thấy người dùng GitHub \"{username}\" (404).",
            "GitHub user \"{username}\" was not found (404)."
        ));
    }
    if !status.is_success() {
        return Err(tf!(
                "Không thể tải dữ liệu từ GitHub (HTTP {}).",
                "Could not load data from GitHub (HTTP {}).", status.as_u16()
            ));
    }

    let html = response
        .text()
        .await
        .map_err(|e| tf!(
            "Không đọc được nội dung HTML từ GitHub: {e}",
            "Could not read the HTML from GitHub: {e}"
        ))?;

    parse_public_contributions_html(&html, username, year)
}

/// Fetches a user's GitHub contribution calendar using PAT GraphQL, `gh` CLI, or public HTML fallback.
pub async fn fetch_contributions(
    client: &reqwest::Client,
    gh: &GhService,
    username: &str,
    year: &str,
    auth_mode: Option<&str>,
    token: Option<&str>,
) -> Result<ContributionsResponse, String> {
    let username = username.trim();
    if !USERNAME_RE.is_match(username) {
        return Err(t!("GitHub username không hợp lệ.", "The GitHub username is not valid.").to_string());
    }

    let trimmed_year = year.trim();
    let year = if trimmed_year.is_empty() {
        "last-year"
    } else {
        trimmed_year
    };
    if year != "last-year" && !YEAR_RE.is_match(year) {
        return Err(t!("Năm được chọn không hợp lệ.", "The selected year is not valid.").to_string());
    }

    let trimmed_token = token.map(str::trim).filter(|t| !t.is_empty());

    let result = if let Some(tok) = trimmed_token {
        fetch_via_graphql(client, username, year, tok).await
    } else if auth_mode == Some("gh") {
        gh.fetch_contributions_via_gh(username, year).await
    } else {
        fetch_via_public_html(client, username, year).await
    };

    result.map_err(|err| redact_secrets(&err))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Arc;
    use serde_json::json;

    use crate::gh_cli::{GhRunError, GhRunner};

    struct StaticGhRunner(String);

    impl GhRunner for StaticGhRunner {
        fn run<'a>(
            &'a self,
            _args: &'a [String],
        ) -> Pin<Box<dyn Future<Output = Result<String, GhRunError>> + Send + 'a>> {
            let out = self.0.clone();
            Box::pin(async move { Ok(out) })
        }
    }

    #[test]
    fn test_parse_public_html_reordered_attrs_and_tooltip_fallback() {
        let html = r#"
            <div>
              <h2 id="js-contribution-activity-description" class="f4 text-normal mb-2">
                1,362 contributions in the last year
              </h2>
              <table>
                <tbody>
                  <tr>
                    <td data-level="2" id="c1" data-date="2025-05-01" class="ContributionCalendar-day"></td>
                    <td data-level="3" id="c2" data-date="2025-05-02"></td>
                    <td data-level="0" data-date="2025-05-03"></td>
                  </tr>
                </tbody>
              </table>
              <tool-tip class="sr-only" for="c1" popover="manual">1,234 contributions on May 1.</tool-tip>
            </div>
        "#;

        let res = parse_public_contributions_html(html, "octocat", "last-year")
            .expect("valid contribution HTML");
        assert_eq!(res.username, "octocat");
        assert_eq!(res.year, "last-year");
        assert_eq!(res.source, ContributionsSource::PublicHtml);
        assert!(!res.includes_private);
        assert!(res.is_estimated_count);
        assert_eq!(res.total_contributions, 1362);

        let d1 = res.days.get("2025-05-01").expect("day 1");
        assert_eq!(d1.count, 1234);
        assert_eq!(d1.level, 2);

        let d2 = res.days.get("2025-05-02").expect("day 2");
        assert_eq!(d2.count, 6);
        assert_eq!(d2.level, 3);

        let d3 = res.days.get("2025-05-03").expect("day 3");
        assert_eq!(d3.count, 0);
        assert_eq!(d3.level, 0);

        // When only level=0 is missing tooltip, is_estimated_count must stay false
        let html_zero_only = r#"
            <table><tr>
              <td data-level="0" data-date="2025-05-03"></td>
              <td data-level="1" id="c1" data-date="2025-05-04"></td>
            </tr></table>
            <tool-tip for="c1">No contributions on May 4.</tool-tip>
        "#;
        let res_zero = parse_public_contributions_html(html_zero_only, "octocat", "2025")
            .expect("valid zero-only html");
        assert!(!res_zero.is_estimated_count);
        assert_eq!(res_zero.days["2025-05-03"].count, 0);
        assert_eq!(res_zero.days["2025-05-04"].count, 0);
        assert_eq!(res_zero.total_contributions, 0);

        // Empty / invalid HTML returns exact Vietnamese error
        let empty_err = parse_public_contributions_html("<div>no table</div>", "octocat", "2025")
            .expect_err("empty calendar rejected");
        assert_eq!(
            empty_err,
            "Không đọc được bảng contribution cho \"octocat\"."
        );
    }

    #[tokio::test]
    async fn test_fetch_contributions_validation_and_graphql_parser() {
        let client = build_http_client().expect("build http client");
        let gh = GhService::new();

        let bad_user = fetch_contributions(&client, &gh, "bad user!", "2025", None, None)
            .await
            .expect_err("invalid username rejected");
        assert_eq!(bad_user, "GitHub username không hợp lệ.");

        let bad_year = fetch_contributions(&client, &gh, "octocat", "202a", None, None)
            .await
            .expect_err("invalid year rejected");
        assert_eq!(bad_year, "Năm được chọn không hợp lệ.");

        let valid_payload = json!({
            "data": {
                "user": {
                    "contributionsCollection": {
                        "contributionCalendar": {
                            "totalContributions": 42,
                            "weeks": [
                                {
                                    "contributionDays": [
                                        {
                                            "date": "2025-01-01",
                                            "contributionCount": 5,
                                            "contributionLevel": "THIRD_QUARTILE"
                                        },
                                        {
                                            "date": "2025-01-02",
                                            "contributionCount": 0,
                                            "contributionLevel": "NONE"
                                        }
                                    ]
                                }
                            ]
                        }
                    }
                }
            }
        });
        let parsed = build_contributions_from_graphql_payload(
            &valid_payload,
            "octocat",
            "2025",
            ContributionsSource::Graphql,
        )
        .expect("valid graphql payload");
        assert_eq!(parsed.source, ContributionsSource::Graphql);
        assert!(parsed.includes_private);
        assert!(!parsed.is_estimated_count);
        assert_eq!(parsed.total_contributions, 42);
        assert_eq!(parsed.days["2025-01-01"].count, 5);
        assert_eq!(parsed.days["2025-01-01"].level, 3);
        assert_eq!(parsed.days["2025-01-02"].level, 0);

        // Also test gh-cli dispatch via mock GhRunner and empty year -> "last-year"
        let gh_mock = GhService::with_runner(Arc::new(StaticGhRunner(valid_payload.to_string())));
        let via_gh = fetch_contributions(&client, &gh_mock, " octocat ", "   ", Some("gh"), None)
            .await
            .expect("gh cli dispatch");
        assert_eq!(via_gh.source, ContributionsSource::GhCli);
        assert_eq!(via_gh.username, "octocat");
        assert_eq!(via_gh.year, "last-year");

        let (from_2025, to_2025) = build_contribution_date_range("2025");
        assert_eq!(from_2025, "2025-01-01T00:00:00Z");
        assert_eq!(to_2025, "2025-12-31T23:59:59Z");

        let (from_last, to_last) = build_contribution_date_range("last-year");
        assert!(from_last.ends_with('Z'));
        assert!(to_last.ends_with('Z'));
        assert!(from_last < to_last);

        let missing_user = json!({ "data": { "user": null } });
        let missing_err = build_contributions_from_graphql_payload(
            &missing_user,
            "ghost",
            "2025",
            ContributionsSource::GhCli,
        )
        .expect_err("missing user rejected");
        assert_eq!(missing_err, "Không tìm thấy tài khoản GitHub \"ghost\".");

        let gql_errors = json!({
            "errors": [
                { "message": "API rate limit exceeded" },
                { "message": "Try again later" }
            ]
        });
        let gql_err = build_contributions_from_graphql_payload(
            &gql_errors,
            "octocat",
            "2025",
            ContributionsSource::Graphql,
        )
        .expect_err("graphql errors rejected");
        assert_eq!(gql_err, "API rate limit exceeded; Try again later");
    }

    /// A page GitHub changed or the network cut never ends the app: each reply becomes data the
    /// grid takes, or an error.
    #[test]
    fn a_cut_or_changed_page_is_data_or_an_error() {
        use crate::calendar::{build_calendar_grid, YearOption};
        let page = r#"<h2 class="f4" id="js-contribution-activity-description"> 1,362
            contributions in 2026 </h2><table><tr>
            <td data-level="2" id="c1" data-date="2026-05-01" class="day"></td>
            <td data-level="99999999999" id="c2" data-date="2026-05-02"></td>
            <td data-level="-7" data-date="0000-00-00"></td>
            <td data-level="4" id="é" data-date="ngày 1"></td></tr></table>
            <tool-tip for="c1">99,999,999,999 contributions on May 1.</tool-tip>
            <tool-tip for="c2">4,294,967,295 contributions on May 2.</tool-tip>
            <tool-tip for="é">, contributions</tool-tip>"#;
        let check = |html: &str| {
            let Ok(read) = parse_public_contributions_html(html, "octocat", "2026") else { return false };
            assert!(!read.days.is_empty() && read.days.values().all(|day| day.level <= 4));
            let today = chrono::NaiveDate::from_ymd_opt(2026, 12, 27).expect("date");
            for year in [YearOption::Specific(2026), YearOption::LastYear] {
                let grid = build_calendar_grid(year, today, &read.days, &BTreeMap::new(), true);
                assert!(grid.weeks.len() >= 52);
            }
            true
        };
        assert!(check(page));
        assert!(!check(""), "a page without a cell is an error");
        assert!(!check("<table><tr></tr></table>"), "a year without a cell is an error");
        let places: Vec<usize> = page.char_indices().map(|(at, _)| at).collect();
        for &at in &places {
            check(&page[..at]);
            check(&page[at..]);
        }
        // Pieces of the page taken out and put elsewhere, 3000 times.
        let mut seed = 1_u64;
        let mut next = |most: usize| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (seed >> 33) as usize % most
        };
        let mut read = 0;
        for _ in 0..3000 {
            let (a, b) = (places[next(places.len())], places[next(places.len())]);
            let (from, to) = (a.min(b), a.max(b));
            let at = places[next(places.len())];
            read += usize::from(check(&format!("{}{}{}", &page[..at], &page[from..to], &page[at..])));
        }
        assert!(read > 1000, "{read}");
    }
}
