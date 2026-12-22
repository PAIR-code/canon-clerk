// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Sticky GitHub Issue advisory comment body formatting, provenance footers, and 65,535-character guards.

use super::GITHUB_CHECKS_MAX_OUTPUT_CHARS;
use super::issue_comment::GITHUB_ADVISORY_COMMENT_MARKER;
use crate::telemetry::format_unix_millis_iso8601;
use reqwest::Url;
use std::time::{SystemTime, UNIX_EPOCH};

const COMMENT_TRUNCATION_NOTICE: &str =
    "\n\n...(truncated to fit GitHub's 65,535-character Issue comment limit)";

fn format_utc_timestamp(ts: SystemTime) -> String {
    let ms = ts
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let iso = format_unix_millis_iso8601(ms);
    let prefix = iso.get(..16).unwrap_or(&iso).replace('T', " ");
    format!("{prefix} UTC")
}

fn render_provenance_footer(run_url: Option<&Url>, updated_at: Option<SystemTime>) -> String {
    let stamp = updated_at.map(|ts| format!(" on {}", format_utc_timestamp(ts)));
    let link = run_url.map(|url| {
        let label = if url.path().contains("/job/") {
            "View job logs"
        } else {
            "View workflow run"
        };
        format!("[{label}]({url})")
    });
    match (stamp, link) {
        (Some(s), Some(l)) => format!("\n\n---\n<sub>Updated by Canon Clerk{s} · {l}</sub>"),
        (Some(s), None) => format!("\n\n---\n<sub>Updated by Canon Clerk{s}</sub>"),
        (None, Some(l)) => format!("\n\n---\n<sub>Updated by Canon Clerk · {l}</sub>"),
        (None, None) => String::new(),
    }
}

/// Formats an active advisory Markdown brief into a sticky GitHub Issue comment body,
/// prepending [`GITHUB_ADVISORY_COMMENT_MARKER`], appending the optional provenance footer
/// (omitting the run link when `run_url` is `None` and the timestamp when `updated_at` is `None`),
/// and enforcing GitHub's 65,535-character limit at valid Unicode scalar boundaries while preserving
/// both the sticky marker and the provenance footer.
pub(super) fn format_advisory_issue_comment_body(
    markdown: &str,
    run_url: Option<&Url>,
    updated_at: Option<SystemTime>,
) -> String {
    format_bounded_sticky_comment(
        markdown.trim(),
        run_url,
        updated_at,
        GITHUB_CHECKS_MAX_OUTPUT_CHARS,
    )
}

/// Formats a concise neutral status note used to clear an existing sticky comment in place,
/// preserving [`GITHUB_ADVISORY_COMMENT_MARKER`] and the optional provenance footer
/// (omitting the run link when `run_url` is `None` and the timestamp when `updated_at` is `None`).
pub(super) fn format_cleared_issue_comment_body(
    reason: &str,
    run_url: Option<&Url>,
    updated_at: Option<SystemTime>,
) -> String {
    let note = format!("_{}_", reason.trim());
    format_bounded_sticky_comment(&note, run_url, updated_at, GITHUB_CHECKS_MAX_OUTPUT_CHARS)
}

fn format_bounded_sticky_comment(
    content: &str,
    run_url: Option<&Url>,
    updated_at: Option<SystemTime>,
    max_chars: usize,
) -> String {
    let prefix = format!("{GITHUB_ADVISORY_COMMENT_MARKER}\n\n");
    let footer = render_provenance_footer(run_url, updated_at);
    let full = format!("{prefix}{content}{footer}");
    if full.chars().count() <= max_chars {
        return full;
    }

    let prefix_chars = prefix.chars().count();
    let footer_chars = footer.chars().count();
    let notice_chars = COMMENT_TRUNCATION_NOTICE.chars().count();

    if max_chars >= prefix_chars + notice_chars + footer_chars {
        let budget = max_chars - prefix_chars - notice_chars - footer_chars;
        let truncated: String = content.chars().take(budget).collect();
        return format!("{prefix}{truncated}{COMMENT_TRUNCATION_NOTICE}{footer}");
    }
    if max_chars >= prefix_chars + notice_chars {
        let budget = max_chars - prefix_chars - notice_chars;
        let truncated: String = content.chars().take(budget).collect();
        return format!("{prefix}{truncated}{COMMENT_TRUNCATION_NOTICE}");
    }

    full.chars().take(max_chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    mod comment_formatting {
        use super::*;

        #[test]
        fn test_truncation_preserves_unicode_marker_timestamp_and_provenance_footer() {
            let huge_body = "🦀".repeat(GITHUB_CHECKS_MAX_OUTPUT_CHARS + 500);
            let run_url =
                Url::parse("https://github.com/PAIR-code/canon-clerk/actions/runs/12345/job/67890")
                    .expect("valid url");
            let ts = Some(UNIX_EPOCH + Duration::from_secs(1_797_859_600));
            let formatted = format_advisory_issue_comment_body(&huge_body, Some(&run_url), ts);

            assert!(formatted.chars().count() <= GITHUB_CHECKS_MAX_OUTPUT_CHARS);
            assert!(formatted.starts_with(GITHUB_ADVISORY_COMMENT_MARKER));
            assert!(
                formatted
                    .contains("truncated to fit GitHub's 65,535-character Issue comment limit")
            );
            assert!(formatted.contains("Updated by Canon Clerk on 2026-12-21 13:26 UTC"));
            assert!(formatted.contains(
                "[View job logs](https://github.com/PAIR-code/canon-clerk/actions/runs/12345/job/67890)"
            ));
        }
    }
}
