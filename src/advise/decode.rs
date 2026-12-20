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

//! Constrained structured response decoder and strict `canon_path` grounding validator for `advise`
//! (`docs/architecture/nodes/advise.md` §3–§4).

use crate::caseload::{
    AdvisoryGuidanceGroup, AdvisoryGuidanceItem, AdvisoryOmission, AdvisoryProvenance,
    AdvisoryRisk, CaseloadAdvisory, InquiryKind,
};
use crate::provider::ProviderError;
use serde_json::Value;
use std::collections::BTreeSet;

/// Decodes and validates a structured `advise` response payload, rejecting any `canon_path`
/// outside `applicable_canons` and deterministically computing [`AdvisoryProvenance`].
pub(super) fn decode_advisory(
    payload: &Value,
    applicable_canons: &BTreeSet<String>,
    inquiry_kind: Option<InquiryKind>,
    mut survey_files: Vec<String>,
    mut grounded_references: Vec<String>,
    mut omitted_references: Vec<String>,
    model_specifier: &str,
) -> Result<CaseloadAdvisory, ProviderError> {
    let obj = payload
        .as_object()
        .ok_or_else(|| schema_err(model_specifier, "expected top-level JSON object"))?;

    let summary = req_non_empty_str(obj, "summary", "advisory", model_specifier)?;
    let mut cited = BTreeSet::new();

    let risks = decode_risks(obj, applicable_canons, &mut cited, model_specifier)?;
    let omissions = decode_omissions(obj, applicable_canons, &mut cited, model_specifier)?;
    let guidance = decode_guidance(obj, applicable_canons, &mut cited, model_specifier)?;
    let suppressed_baseline_canons = decode_optional_canon_list(
        obj,
        "suppressed_baseline_canons",
        applicable_canons,
        model_specifier,
    )?;

    survey_files.sort();
    survey_files.dedup();
    grounded_references.sort();
    grounded_references.dedup();
    omitted_references.sort();
    omitted_references.dedup();

    Ok(CaseloadAdvisory {
        summary,
        inquiry_kind,
        risks,
        omissions,
        guidance,
        suppressed_baseline_canons,
        provenance: AdvisoryProvenance {
            applicable_canons: applicable_canons.iter().cloned().collect(),
            cited_canons: cited.into_iter().collect(),
            survey_files,
            grounded_references,
            omitted_references,
        },
    })
}

fn decode_risks(
    obj: &serde_json::Map<String, Value>,
    applicable: &BTreeSet<String>,
    cited: &mut BTreeSet<String>,
    model: &str,
) -> Result<Vec<AdvisoryRisk>, ProviderError> {
    let items = obj
        .get("risks")
        .and_then(Value::as_array)
        .ok_or_else(|| schema_err(model, "missing or non-array `risks` field"))?;

    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let ctx = format!("risks[{idx}]");
        let map = item
            .as_object()
            .ok_or_else(|| schema_err(model, &format!("{ctx} must be a JSON object")))?;
        let title = req_non_empty_str(map, "title", &ctx, model)?;
        let detail = req_non_empty_str(map, "detail", &ctx, model)?;
        let canon_paths = decode_canon_path_array(map, "canon_paths", &ctx, applicable, model)?;
        cited.extend(canon_paths.iter().cloned());
        out.push(AdvisoryRisk {
            title,
            detail,
            canon_paths,
        });
    }
    Ok(out)
}

fn decode_omissions(
    obj: &serde_json::Map<String, Value>,
    applicable: &BTreeSet<String>,
    cited: &mut BTreeSet<String>,
    model: &str,
) -> Result<Vec<AdvisoryOmission>, ProviderError> {
    let items = obj
        .get("omissions")
        .and_then(Value::as_array)
        .ok_or_else(|| schema_err(model, "missing or non-array `omissions` field"))?;

    let mut out = Vec::with_capacity(items.len());
    for (idx, item) in items.iter().enumerate() {
        let ctx = format!("omissions[{idx}]");
        let map = item
            .as_object()
            .ok_or_else(|| schema_err(model, &format!("{ctx} must be a JSON object")))?;
        let title = req_non_empty_str(map, "title", &ctx, model)?;
        let detail = req_non_empty_str(map, "detail", &ctx, model)?;
        let artifact_paths = decode_optional_string_list(map, "artifact_paths", &ctx, model)?;
        let canon_paths = decode_canon_path_array(map, "canon_paths", &ctx, applicable, model)?;
        cited.extend(canon_paths.iter().cloned());
        out.push(AdvisoryOmission {
            title,
            detail,
            artifact_paths,
            canon_paths,
        });
    }
    Ok(out)
}

fn decode_guidance(
    obj: &serde_json::Map<String, Value>,
    applicable: &BTreeSet<String>,
    cited: &mut BTreeSet<String>,
    model: &str,
) -> Result<Vec<AdvisoryGuidanceGroup>, ProviderError> {
    let groups = obj
        .get("guidance")
        .and_then(Value::as_array)
        .ok_or_else(|| schema_err(model, "missing or non-array `guidance` field"))?;

    let mut out = Vec::with_capacity(groups.len());
    for (g_idx, group) in groups.iter().enumerate() {
        let g_ctx = format!("guidance[{g_idx}]");
        let g_map = group
            .as_object()
            .ok_or_else(|| schema_err(model, &format!("{g_ctx} must be a JSON object")))?;
        let theme = req_non_empty_str(g_map, "theme", &g_ctx, model)?;
        let raw_items = g_map
            .get("items")
            .and_then(Value::as_array)
            .ok_or_else(|| schema_err(model, &format!("{g_ctx}.items must be a JSON array")))?;
        let mut items = Vec::with_capacity(raw_items.len());
        for (i_idx, item) in raw_items.iter().enumerate() {
            let i_ctx = format!("{g_ctx}.items[{i_idx}]");
            let i_map = item
                .as_object()
                .ok_or_else(|| schema_err(model, &format!("{i_ctx} must be a JSON object")))?;
            let guidance = req_non_empty_str(i_map, "guidance", &i_ctx, model)?;
            let canon_paths =
                decode_canon_path_array(i_map, "canon_paths", &i_ctx, applicable, model)?;
            cited.extend(canon_paths.iter().cloned());
            items.push(AdvisoryGuidanceItem {
                guidance,
                canon_paths,
            });
        }
        out.push(AdvisoryGuidanceGroup { theme, items });
    }
    Ok(out)
}

fn decode_optional_canon_list(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    applicable: &BTreeSet<String>,
    model: &str,
) -> Result<Vec<String>, ProviderError> {
    if !obj.contains_key(field) {
        return Ok(Vec::new());
    }
    decode_canon_path_array(obj, field, "advisory", applicable, model)
}

fn decode_canon_path_array(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    ctx: &str,
    applicable: &BTreeSet<String>,
    model: &str,
) -> Result<Vec<String>, ProviderError> {
    let arr = obj
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| schema_err(model, &format!("missing or non-array `{ctx}.{field}`")))?;
    let mut set = BTreeSet::new();
    for (idx, val) in arr.iter().enumerate() {
        let raw = val
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                schema_err(
                    model,
                    &format!("`{ctx}.{field}[{idx}]` must be a non-empty string"),
                )
            })?;
        if !applicable.contains(raw) {
            return Err(schema_err(
                model,
                &format!(
                    "`{ctx}.{field}[{idx}]` cites unknown or non-applicable canon `{raw}` (not in `.apprisal` applicable set)"
                ),
            ));
        }
        set.insert(raw.to_string());
    }
    Ok(set.into_iter().collect())
}

fn decode_optional_string_list(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    ctx: &str,
    model: &str,
) -> Result<Vec<String>, ProviderError> {
    let Some(val) = obj.get(field) else {
        return Ok(Vec::new());
    };
    let arr = val
        .as_array()
        .ok_or_else(|| schema_err(model, &format!("`{ctx}.{field}` must be a JSON array")))?;
    let mut set = BTreeSet::new();
    for (idx, item) in arr.iter().enumerate() {
        let s = item.as_str().ok_or_else(|| {
            schema_err(model, &format!("`{ctx}.{field}[{idx}]` must be a string"))
        })?;
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            set.insert(trimmed.to_string());
        }
    }
    Ok(set.into_iter().collect())
}

fn req_non_empty_str(
    obj: &serde_json::Map<String, Value>,
    field: &str,
    ctx: &str,
    model: &str,
) -> Result<String, ProviderError> {
    obj.get(field)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| schema_err(model, &format!("missing or empty `{ctx}.{field}` string")))
}

fn schema_err(model: &str, detail: &str) -> ProviderError {
    ProviderError::MalformedResponse {
        model_specifier: model.to_string(),
        reason: format!("`advise` response violated structured schema: {detail}"),
    }
}
