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

use crate::canon::CANON_FILE_EXT;
use crate::caseload::{
    AdvisoryGuidanceGroup, AdvisoryGuidanceItem, AdvisoryOmission, AdvisoryProvenance,
    AdvisoryRisk, CaseloadAdvisory, InquiryKind,
};
use crate::provider::ProviderError;
use serde_json::{Map, Value};
use std::collections::BTreeSet;

struct DecodeContext<'a> {
    projected: &'a BTreeSet<String>,
    pass2_baseline: &'a BTreeSet<String>,
    model_specifier: &'a str,
}

struct FieldLocator<'a> {
    container: &'a str,
    field: &'a str,
}

impl DecodeContext<'_> {
    fn schema_err(&self, detail: impl AsRef<str>) -> ProviderError {
        ProviderError::MalformedResponse {
            model_specifier: self.model_specifier.to_string(),
            reason: format!(
                "`advise` response violated structured schema: {}",
                detail.as_ref()
            ),
        }
    }

    fn req_non_empty_str(
        &self,
        obj: &Map<String, Value>,
        loc: FieldLocator<'_>,
    ) -> Result<String, ProviderError> {
        obj.get(loc.field)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .ok_or_else(|| {
                self.schema_err(format!(
                    "missing or empty `{}.{}` string",
                    loc.container, loc.field
                ))
            })
    }

    fn resolve_in_set<'a>(set: &'a BTreeSet<String>, raw: &str) -> Option<&'a str> {
        if let Some(exact) = set.get(raw) {
            return Some(exact.as_str());
        }
        if !raw.ends_with(CANON_FILE_EXT) {
            let suffixed = format!("{raw}{CANON_FILE_EXT}");
            if let Some(canonical) = set.get(&suffixed) {
                return Some(canonical.as_str());
            }
        }
        None
    }

    fn decode_canon_path_array(
        &self,
        obj: &Map<String, Value>,
        loc: FieldLocator<'_>,
    ) -> Result<Vec<String>, ProviderError> {
        let arr = obj
            .get(loc.field)
            .and_then(Value::as_array)
            .ok_or_else(|| {
                self.schema_err(format!(
                    "missing or non-array `{}.{}`",
                    loc.container, loc.field
                ))
            })?;
        let mut set = BTreeSet::new();
        for (idx, val) in arr.iter().enumerate() {
            let raw = val
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    self.schema_err(format!(
                        "`{}.{}[{idx}]` must be a non-empty string",
                        loc.container, loc.field
                    ))
                })?;
            let Some(canonical) = Self::resolve_in_set(self.projected, raw) else {
                if Self::resolve_in_set(self.pass2_baseline, raw).is_some() {
                    return Err(self.schema_err(format!(
                        "`{}.{}[{idx}]` cites unprojected Pass-2 baseline canon `{raw}` (not in projected salient set)",
                        loc.container, loc.field
                    )));
                }
                return Err(self.schema_err(format!(
                    "`{}.{}[{idx}]` cites unknown or non-applicable canon `{raw}` (not in `.apprisal` projected set)",
                    loc.container, loc.field
                )));
            };
            set.insert(canonical.to_string());
        }
        Ok(set.into_iter().collect())
    }

    fn decode_optional_string_list(
        &self,
        obj: &Map<String, Value>,
        loc: FieldLocator<'_>,
    ) -> Result<Vec<String>, ProviderError> {
        let Some(val) = obj.get(loc.field) else {
            return Ok(Vec::new());
        };
        let arr = val.as_array().ok_or_else(|| {
            self.schema_err(format!(
                "`{}.{}` must be a JSON array",
                loc.container, loc.field
            ))
        })?;
        let mut set = BTreeSet::new();
        for (idx, item) in arr.iter().enumerate() {
            let s = item.as_str().ok_or_else(|| {
                self.schema_err(format!(
                    "`{}.{}[{idx}]` must be a string",
                    loc.container, loc.field
                ))
            })?;
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                set.insert(trimmed.to_string());
            }
        }
        Ok(set.into_iter().collect())
    }

    fn decode_risks(
        &self,
        obj: &Map<String, Value>,
        cited: &mut BTreeSet<String>,
    ) -> Result<Vec<AdvisoryRisk>, ProviderError> {
        let items = obj
            .get("risks")
            .and_then(Value::as_array)
            .ok_or_else(|| self.schema_err("missing or non-array `risks` field"))?;

        let mut out = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            let ctx = format!("risks[{idx}]");
            let map = item
                .as_object()
                .ok_or_else(|| self.schema_err(format!("{ctx} must be a JSON object")))?;
            let title = self.req_non_empty_str(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "title",
                },
            )?;
            let detail = self.req_non_empty_str(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "detail",
                },
            )?;
            let canon_paths = self.decode_canon_path_array(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "canon_paths",
                },
            )?;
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
        &self,
        obj: &Map<String, Value>,
        cited: &mut BTreeSet<String>,
    ) -> Result<Vec<AdvisoryOmission>, ProviderError> {
        let items = obj
            .get("omissions")
            .and_then(Value::as_array)
            .ok_or_else(|| self.schema_err("missing or non-array `omissions` field"))?;

        let mut out = Vec::with_capacity(items.len());
        for (idx, item) in items.iter().enumerate() {
            let ctx = format!("omissions[{idx}]");
            let map = item
                .as_object()
                .ok_or_else(|| self.schema_err(format!("{ctx} must be a JSON object")))?;
            let title = self.req_non_empty_str(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "title",
                },
            )?;
            let detail = self.req_non_empty_str(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "detail",
                },
            )?;
            let artifact_paths = self.decode_optional_string_list(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "artifact_paths",
                },
            )?;
            let canon_paths = self.decode_canon_path_array(
                map,
                FieldLocator {
                    container: &ctx,
                    field: "canon_paths",
                },
            )?;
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
        &self,
        obj: &Map<String, Value>,
        cited: &mut BTreeSet<String>,
    ) -> Result<Vec<AdvisoryGuidanceGroup>, ProviderError> {
        let groups = obj
            .get("guidance")
            .and_then(Value::as_array)
            .ok_or_else(|| self.schema_err("missing or non-array `guidance` field"))?;

        let mut out = Vec::with_capacity(groups.len());
        for (g_idx, group) in groups.iter().enumerate() {
            let g_ctx = format!("guidance[{g_idx}]");
            let g_map = group
                .as_object()
                .ok_or_else(|| self.schema_err(format!("{g_ctx} must be a JSON object")))?;
            let theme = self.req_non_empty_str(
                g_map,
                FieldLocator {
                    container: &g_ctx,
                    field: "theme",
                },
            )?;
            let raw_directives = g_map
                .get("directives")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    self.schema_err(format!("{g_ctx}.directives must be a JSON array"))
                })?;
            let mut directives = Vec::with_capacity(raw_directives.len());
            for (i_idx, item) in raw_directives.iter().enumerate() {
                let i_ctx = format!("{g_ctx}.directives[{i_idx}]");
                let i_map = item
                    .as_object()
                    .ok_or_else(|| self.schema_err(format!("{i_ctx} must be a JSON object")))?;
                let guidance = self.req_non_empty_str(
                    i_map,
                    FieldLocator {
                        container: &i_ctx,
                        field: "guidance",
                    },
                )?;
                let canon_paths = self.decode_canon_path_array(
                    i_map,
                    FieldLocator {
                        container: &i_ctx,
                        field: "canon_paths",
                    },
                )?;
                cited.extend(canon_paths.iter().cloned());
                directives.push(AdvisoryGuidanceItem {
                    guidance,
                    canon_paths,
                });
            }
            out.push(AdvisoryGuidanceGroup { theme, directives });
        }
        Ok(out)
    }
}

/// Decodes and validates a structured `advise` response payload, canonicalizing an omitted
/// `.canon.md` suffix when the exact suffixed path belongs to `projected_canons`, rejecting any
/// `canon_path` outside `projected_canons`, merging `pass2_baseline_canons` into
/// `suppressed_baseline_canons`, and deterministically computing [`AdvisoryProvenance`] against
/// `applicable_canons`.
#[allow(
    clippy::too_many_arguments,
    reason = "Decoder threads projected/applicable/baseline canon sets alongside provenance metadata"
)]
pub(super) fn decode_advisory(
    payload: &Value,
    projected_canons: &BTreeSet<String>,
    applicable_canons: &BTreeSet<String>,
    pass2_baseline_canons: &BTreeSet<String>,
    inquiry_kind: Option<InquiryKind>,
    mut survey_files: Vec<String>,
    mut grounded_references: Vec<String>,
    mut omitted_references: Vec<String>,
    model_specifier: &str,
) -> Result<CaseloadAdvisory, ProviderError> {
    let ctx = DecodeContext {
        projected: projected_canons,
        pass2_baseline: pass2_baseline_canons,
        model_specifier,
    };
    let obj = payload
        .as_object()
        .ok_or_else(|| ctx.schema_err("expected top-level JSON object"))?;

    let summary = ctx.req_non_empty_str(
        obj,
        FieldLocator {
            container: "advisory",
            field: "summary",
        },
    )?;
    let mut cited = BTreeSet::new();

    let risks = ctx.decode_risks(obj, &mut cited)?;
    let omissions = ctx.decode_omissions(obj, &mut cited)?;
    let guidance = ctx.decode_guidance(obj, &mut cited)?;
    let mut suppressed: BTreeSet<String> = pass2_baseline_canons.iter().cloned().collect();
    if obj.contains_key("suppressed_baseline_canons") {
        let generator_suppressed = ctx.decode_canon_path_array(
            obj,
            FieldLocator {
                container: "advisory",
                field: "suppressed_baseline_canons",
            },
        )?;
        suppressed.extend(generator_suppressed);
    }
    let suppressed_baseline_canons: Vec<String> = suppressed.into_iter().collect();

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
