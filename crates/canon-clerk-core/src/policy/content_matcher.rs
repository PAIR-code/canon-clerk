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

//! Optional content-matching riders (`match-str:` and `match-regex:`) for `trigger-policy-chain`
//! entries (`SPEC.md` §4.2.3).

use super::path_chain::PathPolicyEntryError;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_yaml::Value;
use std::fmt;

/// Optional content-matching rider on a `trigger-policy-chain` entry (`SPEC.md` §4.2.3).
///
/// Mutually exclusive (`match-str:` or `match-regex:`) and evaluated disjunctively (logical OR)
/// only after the entry's path glob matches.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum ContentMatcher {
    /// Disjunctive case-sensitive literal substring patterns (`match-str:`).
    MatchStr(Vec<String>),
    /// Disjunctive regular expression patterns (`match-regex:`).
    MatchRegex(Vec<String>),
}

impl fmt::Display for ContentMatcher {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (key, patterns) = match self {
            Self::MatchStr(p) => ("match-str", p),
            Self::MatchRegex(p) => ("match-regex", p),
        };
        write!(f, "{key}: ")?;
        for (i, pat) in patterns.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "{pat:?}")?;
        }
        Ok(())
    }
}

/// Compiled content-matching rider for a path policy chain rule (`SPEC.md` §4.2.3).
#[derive(Debug, Clone)]
pub enum CompiledContentMatcher {
    /// Disjunctive case-sensitive literal substring needles.
    MatchStr(Vec<String>),
    /// Disjunctive compiled linear-time regular expressions.
    MatchRegex(Vec<Regex>),
}

impl PartialEq for CompiledContentMatcher {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::MatchStr(a), Self::MatchStr(b)) => a == b,
            (Self::MatchRegex(a), Self::MatchRegex(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.as_str() == y.as_str())
            }
            _ => false,
        }
    }
}

impl Eq for CompiledContentMatcher {}

impl CompiledContentMatcher {
    /// Returns `true` when `content` matches at least one configured pattern.
    pub fn matches(&self, content: &str) -> bool {
        match self {
            Self::MatchStr(needles) => needles.iter().any(|n| content.contains(n.as_str())),
            Self::MatchRegex(regexes) => regexes.iter().any(|re| re.is_match(content)),
        }
    }
}

pub(super) fn parse_optional_content_matcher(
    mapping: &serde_yaml::Mapping,
) -> Result<Option<ContentMatcher>, PathPolicyEntryError> {
    let str_val = mapping.get(Value::String("match-str".to_string()));
    let regex_val = mapping.get(Value::String("match-regex".to_string()));

    match (str_val, regex_val) {
        (None, None) => Ok(None),
        (Some(_), Some(_)) => Err(PathPolicyEntryError::BothMatchStrAndMatchRegex),
        (Some(v), None) => {
            parse_pattern_list("match-str", v).map(|p| Some(ContentMatcher::MatchStr(p)))
        }
        (None, Some(v)) => {
            parse_pattern_list("match-regex", v).map(|p| Some(ContentMatcher::MatchRegex(p)))
        }
    }
}

fn parse_pattern_list(key: &'static str, val: &Value) -> Result<Vec<String>, PathPolicyEntryError> {
    match val {
        Value::String(s) => {
            if s.is_empty() {
                Err(PathPolicyEntryError::EmptyContentMatcher { key })
            } else {
                Ok(vec![s.clone()])
            }
        }
        Value::Sequence(seq) => {
            if seq.is_empty() {
                return Err(PathPolicyEntryError::EmptyContentMatcher { key });
            }
            let mut out = Vec::with_capacity(seq.len());
            for item in seq {
                let Some(s) = item.as_str() else {
                    return Err(PathPolicyEntryError::InvalidContentMatcherType { key });
                };
                if s.is_empty() {
                    return Err(PathPolicyEntryError::EmptyContentMatcher { key });
                }
                out.push(s.to_string());
            }
            Ok(out)
        }
        _ => Err(PathPolicyEntryError::InvalidContentMatcherType { key }),
    }
}

pub(super) fn compile_content_matcher(
    matcher: &ContentMatcher,
) -> Result<CompiledContentMatcher, PathPolicyEntryError> {
    match matcher {
        ContentMatcher::MatchStr(needles) => {
            if needles.is_empty() || needles.iter().any(String::is_empty) {
                return Err(PathPolicyEntryError::EmptyContentMatcher { key: "match-str" });
            }
            Ok(CompiledContentMatcher::MatchStr(needles.clone()))
        }
        ContentMatcher::MatchRegex(patterns) => {
            if patterns.is_empty() || patterns.iter().any(String::is_empty) {
                return Err(PathPolicyEntryError::EmptyContentMatcher { key: "match-regex" });
            }
            let mut compiled = Vec::with_capacity(patterns.len());
            for pat in patterns {
                let re = Regex::new(pat).map_err(|err| PathPolicyEntryError::InvalidRegex {
                    pattern: pat.clone(),
                    message: err.to_string(),
                })?;
                compiled.push(re);
            }
            Ok(CompiledContentMatcher::MatchRegex(compiled))
        }
    }
}
