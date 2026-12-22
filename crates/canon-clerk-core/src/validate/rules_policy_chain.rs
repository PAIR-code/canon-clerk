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

//! Static lint rules for `<scope>/.canons/policy-chains.yaml` (`SPEC.md` §7, `docs/architecture/nodes/validate.md`).

use super::rules_trigger_chain::is_bare_catch_all_glob;
use crate::caseload::{AnnotationLevel, CodeAnnotation};
use crate::discover::GlobPattern;
use crate::policy::{
    CompiledCanonPolicyRule, CompiledPathPolicyRule, PathPolicySelector, PolicyCanonSelector,
    PolicyFilePathKind, classify_policy_file_path, diagnose_unmatched_extended_glob,
    diagnose_unmatched_standard_glob, parse_policy_file,
};

const CANON_POLICY_CHAIN_KEY: &str = "canon-policy-chain";
const SURVEY_CONTEXT_CHAIN_KEY: &str = "survey-context-chain";

/// Lints a single `<scope>/.canons/policy-chains.yaml` file in-memory and returns
/// 1-based line-anchored [`CodeAnnotation`] diagnostics.
pub(crate) fn lint_policy_file_source(path: &str, raw_yaml: &str) -> Vec<CodeAnnotation> {
    let compiled = match parse_policy_file(path, raw_yaml) {
        Ok(c) => c,
        Err(err) => {
            return vec![CodeAnnotation {
                path: path.to_string(),
                start_line: 1,
                end_line: 1,
                start_column: Some(1),
                end_column: Some(1),
                annotation_level: AnnotationLevel::Failure,
                message: err.to_string(),
                title: Some("valid-policy-chains".to_string()),
            }];
        }
    };

    let scope = match classify_policy_file_path(path) {
        PolicyFilePathKind::Direct { scope } => scope,
        _ => None,
    };

    let mut out = Vec::new();
    lint_canon_policy_chain(
        path,
        scope.as_deref(),
        raw_yaml,
        &compiled.canon_policy_chain,
        &mut out,
    );
    lint_survey_context_chain(path, raw_yaml, &compiled.survey_context_chain, &mut out);
    out
}

fn lint_canon_policy_chain(
    path: &str,
    scope: Option<&str>,
    raw_yaml: &str,
    rules: &[CompiledCanonPolicyRule],
    out: &mut Vec<CodeAnnotation>,
) {
    if rules.is_empty() {
        return;
    }

    let coords = extract_chain_entry_coords(raw_yaml, CANON_POLICY_CHAIN_KEY);

    for (idx, rule) in rules.iter().enumerate() {
        let (line, col) = coords.get(idx).copied().unwrap_or((1, 1));

        if scope.is_none()
            && let PolicyCanonSelector::Parents(_) = &rule.selector
        {
            out.push(CodeAnnotation {
                path: path.to_string(),
                start_line: line,
                end_line: line,
                start_column: Some(col),
                end_column: Some(col),
                annotation_level: AnnotationLevel::Warning,
                message: format!(
                    "Selector '{}' in '{CANON_POLICY_CHAIN_KEY}' of root '{path}' can never match because the repository root has no enclosing ancestor scope. Remove this entry or move it to a scoped '<scope>/.canons/policy-chains.yaml'.",
                    format_canon_selector(&rule.selector)
                ),
                title: Some("root-parents-selector-noop".to_string()),
            });
        }

        match &rule.selector {
            PolicyCanonSelector::Standard(glob) => {
                if let Some(message) = diagnose_unmatched_standard_glob(glob) {
                    out.push(CodeAnnotation {
                        path: path.to_string(),
                        start_line: line,
                        end_line: line,
                        start_column: Some(col),
                        end_column: Some(col),
                        annotation_level: AnnotationLevel::Warning,
                        message,
                        title: Some("unmatched-standard-selector".to_string()),
                    });
                }
            }
            PolicyCanonSelector::Extended(glob) => {
                if let Some(message) = diagnose_unmatched_extended_glob(glob) {
                    out.push(CodeAnnotation {
                        path: path.to_string(),
                        start_line: line,
                        end_line: line,
                        start_column: Some(col),
                        end_column: Some(col),
                        annotation_level: AnnotationLevel::Warning,
                        message,
                        title: Some("unmatched-extended-selector".to_string()),
                    });
                }
            }
            _ => {}
        }

        if let Some((prev_idx, prev)) = rules[..idx]
            .iter()
            .enumerate()
            .find(|(_, earlier)| canon_rule_subsumes(earlier, rule))
        {
            let (prev_line, _) = coords.get(prev_idx).copied().unwrap_or((1, 1));
            let remediation = if prev.action != rule.action {
                format!(
                    "Move narrower '{}' entries before broader '{}' entries.",
                    rule.action.as_str(),
                    prev.action.as_str()
                )
            } else {
                "Remove the redundant entry.".to_string()
            };
            out.push(CodeAnnotation {
                path: path.to_string(),
                start_line: line,
                end_line: line,
                start_column: Some(col),
                end_column: Some(col),
                annotation_level: AnnotationLevel::Warning,
                message: format!(
                    "Entry '{}' (line {line}) in '{CANON_POLICY_CHAIN_KEY}' is unreachable because earlier entry '{}' (line {prev_line}) already matches all of its targets (first-match-wins, SPEC.md §7.3). {remediation}",
                    format_canon_rule(rule),
                    format_canon_rule(prev),
                ),
                title: Some("unreachable-policy-entry".to_string()),
            });
        }
    }
}

fn lint_survey_context_chain(
    path: &str,
    raw_yaml: &str,
    rules: &[CompiledPathPolicyRule],
    out: &mut Vec<CodeAnnotation>,
) {
    if rules.is_empty() {
        return;
    }

    let coords = extract_chain_entry_coords(raw_yaml, SURVEY_CONTEXT_CHAIN_KEY);

    for (idx, rule) in rules.iter().enumerate() {
        let (line, col) = coords.get(idx).copied().unwrap_or((1, 1));

        if let Some((prev_idx, prev)) = rules[..idx]
            .iter()
            .enumerate()
            .find(|(_, earlier)| survey_rule_subsumes(earlier, rule))
        {
            let (prev_line, _) = coords.get(prev_idx).copied().unwrap_or((1, 1));
            let remediation = if prev.action != rule.action {
                format!(
                    "Move narrower '{}' entries before broader '{}' entries.",
                    rule.action.as_str(),
                    prev.action.as_str()
                )
            } else {
                "Remove the redundant entry.".to_string()
            };
            out.push(CodeAnnotation {
                path: path.to_string(),
                start_line: line,
                end_line: line,
                start_column: Some(col),
                end_column: Some(col),
                annotation_level: AnnotationLevel::Warning,
                message: format!(
                    "Entry '{}' (line {line}) in '{SURVEY_CONTEXT_CHAIN_KEY}' is unreachable because earlier entry '{}' (line {prev_line}) already matches all of its targets (first-match-wins, SPEC.md §7.3). {remediation}",
                    format_survey_rule(rule),
                    format_survey_rule(prev),
                ),
                title: Some("unreachable-policy-entry".to_string()),
            });
        } else if let PathPolicySelector::Glob(glob) = &rule.selector
            && is_bare_catch_all_glob(glob.as_str())
        {
            out.push(CodeAnnotation {
                path: path.to_string(),
                start_line: line,
                end_line: line,
                start_column: Some(col),
                end_column: Some(col),
                annotation_level: AnnotationLevel::Warning,
                message: format!(
                    "Prefer canonical 'all' sentinel over bare catch-all glob '{}' in '{SURVEY_CONTEXT_CHAIN_KEY}' (use '{}: all').",
                    glob.as_str(),
                    rule.action.as_str()
                ),
                title: Some("prefer-all-sentinel".to_string()),
            });
        }
    }
}

fn canon_rule_subsumes(earlier: &CompiledCanonPolicyRule, later: &CompiledCanonPolicyRule) -> bool {
    canon_selector_subsumes(&earlier.selector, &later.selector)
        && exhibits_subsumes(earlier.exhibits.as_deref(), later.exhibits.as_deref())
}

fn canon_selector_subsumes(earlier: &PolicyCanonSelector, later: &PolicyCanonSelector) -> bool {
    match (earlier, later) {
        (PolicyCanonSelector::All, _) => true,
        (
            PolicyCanonSelector::Default,
            PolicyCanonSelector::Default
            | PolicyCanonSelector::Standard(_)
            | PolicyCanonSelector::Parents(_)
            | PolicyCanonSelector::Local(_),
        ) => true,
        (PolicyCanonSelector::Standard(e), PolicyCanonSelector::Standard(l))
        | (PolicyCanonSelector::Extended(e), PolicyCanonSelector::Extended(l))
        | (PolicyCanonSelector::Parents(e), PolicyCanonSelector::Parents(l))
        | (PolicyCanonSelector::Local(e), PolicyCanonSelector::Local(l)) => {
            is_bare_catch_all_glob(e.as_str())
                || normalize_pattern(e.as_str()) == normalize_pattern(l.as_str())
        }
        _ => false,
    }
}

fn exhibits_subsumes(earlier: Option<&[GlobPattern]>, later: Option<&[GlobPattern]>) -> bool {
    match (earlier, later) {
        (None, _) => true,
        (Some(e), None) => e.iter().any(|g| is_bare_catch_all_glob(g.as_str())),
        (Some(e), Some(l)) => {
            e.iter().any(|g| is_bare_catch_all_glob(g.as_str()))
                || l.iter().all(|lg| {
                    let l_norm = normalize_pattern(lg.as_str());
                    e.iter().any(|eg| normalize_pattern(eg.as_str()) == l_norm)
                })
        }
    }
}

fn survey_rule_subsumes(earlier: &CompiledPathPolicyRule, later: &CompiledPathPolicyRule) -> bool {
    match (&earlier.selector, &later.selector) {
        (PathPolicySelector::All, _) => true,
        (PathPolicySelector::Glob(e), _) if is_bare_catch_all_glob(e.as_str()) => true,
        (PathPolicySelector::Glob(e), PathPolicySelector::Glob(l)) => {
            normalize_pattern(e.as_str()) == normalize_pattern(l.as_str())
        }
        _ => false,
    }
}

fn normalize_pattern(raw: &str) -> &str {
    raw.trim().trim_start_matches("./")
}

fn format_canon_selector(selector: &PolicyCanonSelector) -> String {
    match selector {
        PolicyCanonSelector::All => "all".to_string(),
        PolicyCanonSelector::Default => "default".to_string(),
        PolicyCanonSelector::Standard(g) => format!("standard:{}", g.as_str()),
        PolicyCanonSelector::Extended(g) => format!("extended:{}", g.as_str()),
        PolicyCanonSelector::Parents(g) => format!("parents:{}", g.as_str()),
        PolicyCanonSelector::Local(g) => g.as_str().to_string(),
    }
}

fn format_canon_rule(rule: &CompiledCanonPolicyRule) -> String {
    format!(
        "{}: {}",
        rule.action.as_str(),
        format_canon_selector(&rule.selector)
    )
}

fn format_survey_rule(rule: &CompiledPathPolicyRule) -> String {
    match &rule.selector {
        PathPolicySelector::All => format!("{}: all", rule.action.as_str()),
        PathPolicySelector::Glob(g) => format!("{}: {}", rule.action.as_str(), g.as_str()),
    }
}

/// Scans `raw_yaml` for the top-level YAML sequence under `section_key` and returns
/// 1-based `(line, column)` coordinates for each sequence entry.
fn extract_chain_entry_coords(raw_yaml: &str, section_key: &str) -> Vec<(usize, usize)> {
    let lines: Vec<&str> = raw_yaml.lines().collect();
    let mut section_line_idx: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        if indent != 0 {
            continue;
        }
        if let Some(after_key) = trimmed.strip_prefix(section_key) {
            let after_ws = after_key.trim_start();
            if let Some(after_colon) = after_ws.strip_prefix(':') {
                let value_part = after_colon.trim();
                if value_part.starts_with('[') {
                    // Inline flow sequence: map each `{` object entry to this line.
                    let line_no = idx + 1;
                    let mut flow_coords = Vec::new();
                    for (byte_idx, ch) in line.char_indices() {
                        if ch == '{' {
                            flow_coords.push((line_no, byte_idx + 1));
                        }
                    }
                    if !flow_coords.is_empty() {
                        return flow_coords;
                    }
                    return vec![(line_no, 1)];
                }
                section_line_idx = Some(idx);
                break;
            }
        }
    }

    let Some(start_idx) = section_line_idx else {
        return Vec::new();
    };

    let mut coords = Vec::new();
    let mut item_indent: Option<usize> = None;

    for (idx, line) in lines.iter().enumerate().skip(start_idx + 1) {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = line.len() - line.trim_start_matches([' ', '\t']).len();
        let is_seq_item = trimmed == "-" || trimmed.starts_with("- ") || trimmed.starts_with("-\t");

        if indent == 0 && !is_seq_item {
            break;
        }

        if is_seq_item {
            let expected = *item_indent.get_or_insert(indent);
            if indent == expected {
                coords.push((idx + 1, indent + 1));
            }
        }
    }

    coords
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_canon_policy_chain_unreachable_after_all_and_builtin_wildcard() {
        let yaml = "\
canon-policy-chain:
  - deny: \"standard:**\"
  - allow: \"standard:cli/*\"
  - allow: default
  - deny: \"security/*\"
";
        let diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        let titles: Vec<&str> = diags.iter().filter_map(|d| d.title.as_deref()).collect();
        assert_eq!(
            titles,
            vec!["unreachable-policy-entry", "unreachable-policy-entry"],
            "{diags:?}"
        );
        assert_eq!(diags[0].start_line, 3);
        assert!(diags[0].message.contains("line 2"));
        assert!(
            diags[0]
                .message
                .contains("Move narrower 'allow' entries before broader 'deny'")
        );
        assert_eq!(diags[1].start_line, 5);
        assert!(diags[1].message.contains("line 4"));
    }

    #[test]
    fn test_canon_policy_chain_exhibits_narrowing_has_no_false_positives() {
        let yaml = "\
canon-policy-chain:
  - deny: \"standard:cli/*\"
    exhibits:
      - \"vendor/**\"
  - allow: \"standard:cli/*\"
  - deny: \"standard:cli/*\"
    exhibits:
      - \"vendor/**\"
";
        let diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        // Entry 1 (unconditional allow) is NOT shadowed by entry 0 (exhibits-narrowed).
        // Entry 2 (exhibits: vendor/**) IS shadowed by entry 0 (same selector + same exhibits).
        assert_eq!(diags.len(), 1, "{diags:?}");
        assert_eq!(diags[0].title.as_deref(), Some("unreachable-policy-entry"));
        assert_eq!(diags[0].start_line, 6);
        assert!(diags[0].message.contains("line 2"));
    }

    #[test]
    fn test_root_parents_selector_noop_vs_scoped_parents_allowed() {
        let yaml = "\
canon-policy-chain:
  - deny: \"parents:**\"
";
        let root_diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        assert_eq!(root_diags.len(), 1, "{root_diags:?}");
        assert_eq!(
            root_diags[0].title.as_deref(),
            Some("root-parents-selector-noop")
        );
        assert_eq!(root_diags[0].start_line, 2);

        let scoped_diags = lint_policy_file_source("packages/ui/.canons/policy-chains.yaml", yaml);
        assert!(scoped_diags.is_empty(), "{scoped_diags:?}");
    }

    #[test]
    fn test_survey_context_chain_unreachable_and_prefer_all_sentinel() {
        let yaml = "\
survey-context-chain:
  - deny: \"vendor/**\"
  - allow: \"**\"
  - allow: \"README.md\"
";
        let diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        assert_eq!(diags.len(), 2, "{diags:?}");
        assert_eq!(diags[0].title.as_deref(), Some("prefer-all-sentinel"));
        assert_eq!(diags[0].start_line, 3);
        assert_eq!(diags[1].title.as_deref(), Some("unreachable-policy-entry"));
        assert_eq!(diags[1].start_line, 4);
        assert!(diags[1].message.contains("line 3"));
    }

    #[test]
    fn test_survey_context_chain_clean_with_all_sentinel() {
        let yaml = "\
survey-context-chain:
  - deny: \"vendor/**\"
  - allow: all
";
        let diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        assert!(diags.is_empty(), "{diags:?}");
    }

    #[test]
    fn test_unmatched_builtin_selector_warnings_have_line_coords_and_suggestions() {
        let yaml = "\
canon-policy-chain:
  - allow: \"standard:cli/**\"
  - deny: \"standard:api-desgin/**\"
  - deny: \"standard:*\"
  - deny: \"standard:cli/boolean-cli-flags-must-use-positive-polarty\"
";
        let diags = lint_policy_file_source(".canons/policy-chains.yaml", yaml);
        let unmatched: Vec<&CodeAnnotation> = diags
            .iter()
            .filter(|d| d.title.as_deref() == Some("unmatched-standard-selector"))
            .collect();
        assert_eq!(unmatched.len(), 3, "{diags:?}");

        assert_eq!(unmatched[0].start_line, 3);
        assert!(
            unmatched[0]
                .message
                .contains("Did you mean domain 'api-design'")
        );
        assert!(unmatched[0].message.contains("Available standard domains:"));

        assert_eq!(unmatched[1].start_line, 4);
        assert!(unmatched[1].message.contains("standard:**"));

        assert_eq!(unmatched[2].start_line, 5);
        assert!(
            unmatched[2].message.contains(
                "Did you mean 'standard:cli/boolean-cli-flags-must-use-positive-polarity'"
            )
        );
    }

    mod extended_realm_lints {
        use super::*;

        #[test]
        fn test_default_vs_all_subsumption_and_cross_realm_unmatched_diagnostics() {
            // deny: default does NOT subsume extended:, while deny: all DOES subsume extended:.
            let yaml_reachable = "\
canon-policy-chain:
  - deny: default
  - allow: \"extended:readme-authoring/**\"
";
            let diags_ok = lint_policy_file_source(".canons/policy-chains.yaml", yaml_reachable);
            assert!(diags_ok.is_empty(), "{diags_ok:?}");

            let yaml_unreachable = "\
canon-policy-chain:
  - deny: all
  - allow: \"extended:readme-authoring/**\"
";
            let diags_unreach =
                lint_policy_file_source(".canons/policy-chains.yaml", yaml_unreachable);
            let titles: Vec<&str> = diags_unreach
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert_eq!(
                titles,
                vec!["unreachable-policy-entry"],
                "{diags_unreach:?}"
            );

            // Cross-realm zero-match annotations emit unmatched-standard-selector and unmatched-extended-selector
            let yaml_cross = "\
canon-policy-chain:
  - deny: \"standard:readme-authoring/**\"
  - allow: \"extended:cli/**\"
";
            let diags_cross = lint_policy_file_source(".canons/policy-chains.yaml", yaml_cross);
            let cross_titles: Vec<&str> = diags_cross
                .iter()
                .filter_map(|d| d.title.as_deref())
                .collect();
            assert_eq!(
                cross_titles,
                vec!["unmatched-standard-selector", "unmatched-extended-selector"],
                "{diags_cross:?}"
            );
            assert!(
                diags_cross[0]
                    .message
                    .contains("extended:readme-authoring/**")
            );
            assert!(diags_cross[1].message.contains("standard:cli/**"));
        }
    }
}
