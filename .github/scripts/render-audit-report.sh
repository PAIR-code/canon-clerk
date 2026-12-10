#!/usr/bin/env bash
# Copyright 2026 Google LLC
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     https://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.
#
# Renders report.html from caseload.json (joining telemetry.jsonl when present)
# and records PR_NUMBER in pr-number.txt for downstream workflow_run publishing.

set -euo pipefail

BIN="${CANON_CLERK_BIN:-./target/debug/canon-clerk}"
CASELOAD="${CASELOAD_PATH:-caseload.json}"
TELEMETRY="${TELEMETRY_PATH:-telemetry.jsonl}"
OUTPUT="${REPORT_OUTPUT:-report.html}"
PR_NUMBER_FILE="${PR_NUMBER_FILE:-pr-number.txt}"

if [ ! -f "${CASELOAD}" ]; then
  echo "No ${CASELOAD} found; skipping interactive HTML report rendering."
  exit 0
fi

if [ -z "${PR_NUMBER:-}" ] || [[ ! "${PR_NUMBER}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: PR_NUMBER must be a positive integer." >&2
  exit 1
fi

if [ -f "${TELEMETRY}" ]; then
  "${BIN}" report "${CASELOAD}" --telemetry "${TELEMETRY}" -o "${OUTPUT}"
else
  "${BIN}" report "${CASELOAD}" -o "${OUTPUT}"
fi

printf '%s\n' "${PR_NUMBER}" > "${PR_NUMBER_FILE}"
