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
# Validates a downloaded PR Audit artifact (report.html + pr-number.txt),
# publishes it to reports/pr-<number>/index.html on the gh-pages branch,
# and prunes stale PR reports beyond MAX_REPORTS (default: 50).
#
# Architectural rationale for native git over standard Pages actions:
# - Third-party deploy actions are forbidden by .canons/third-party-github-apps-are-forbidden.canon.md.
# - First-party actions/deploy-pages deploys a stateless whole-site tarball and cannot
#   incrementally retain multiple concurrent PR report directories across runs.
# - Passing GITHUB_TOKEN via ephemeral git -c http.extraheader avoids writing credentials
#   to .git/config (satisfying zizmor artipacked).

set -euo pipefail

ARTIFACT_DIR="${ARTIFACT_DIR:-audit-artifact}"
MAX_REPORTS="${MAX_REPORTS:-50}"
PAGES_DIR="${PAGES_DIR:-pages-repo}"

REPORT_FILE="${ARTIFACT_DIR}/report.html"
PR_FILE="${ARTIFACT_DIR}/pr-number.txt"

if [ ! -f "${REPORT_FILE}" ] || [ ! -f "${PR_FILE}" ]; then
  echo "No report.html or pr-number.txt in ${ARTIFACT_DIR}; skipping publication."
  exit 0
fi

PR_NUMBER="$(tr -d '[:space:]' < "${PR_FILE}")"
if [[ ! "${PR_NUMBER}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: invalid PR number in ${PR_FILE}." >&2
  exit 1
fi

if [[ ! "${MAX_REPORTS}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: MAX_REPORTS must be a positive integer." >&2
  exit 1
fi

: "${GITHUB_TOKEN:?GITHUB_TOKEN must be set}"
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set}"

REPORT_ABS="$(cd "${ARTIFACT_DIR}" && pwd)/report.html"

rm -rf "${PAGES_DIR}"
mkdir -p "${PAGES_DIR}"
cd "${PAGES_DIR}"
git init --initial-branch=gh-pages
git remote add origin "https://github.com/${GITHUB_REPOSITORY}.git"
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"

AUTH_HEADER="$(printf 'x-access-token:%s' "${GITHUB_TOKEN}" | base64 | tr -d '\n')"
GIT_AUTH=(-c "http.https://github.com/.extraheader=AUTHORIZATION: basic ${AUTH_HEADER}")

if git "${GIT_AUTH[@]}" ls-remote --exit-code --heads origin gh-pages >/dev/null 2>&1; then
  git "${GIT_AUTH[@]}" fetch --depth=1 origin gh-pages
  git checkout -B gh-pages FETCH_HEAD
else
  LS_STATUS=0
  git "${GIT_AUTH[@]}" ls-remote --exit-code --heads origin gh-pages >/dev/null || LS_STATUS=$?
  if [ "${LS_STATUS}" -ne 2 ]; then
    echo "Error: failed to query remote gh-pages branch (exit ${LS_STATUS})." >&2
    exit "${LS_STATUS}"
  fi
  git checkout --orphan gh-pages
fi

touch .nojekyll
mkdir -p "reports/pr-${PR_NUMBER}"
cp "${REPORT_ABS}" "reports/pr-${PR_NUMBER}/index.html"

# Retain the most recent MAX_REPORTS PR reports (by numeric PR number),
# always preserving the report just published.
if [ -d reports ]; then
  find reports -mindepth 1 -maxdepth 1 -type d -name 'pr-*' -printf '%f\n' \
    | sed -n 's/^pr-\([0-9][0-9]*\)$/\1/p' \
    | sort -rn \
    | tail -n +$((MAX_REPORTS + 1)) \
    | while read -r old_pr; do
        if [ "${old_pr}" != "${PR_NUMBER}" ]; then
          rm -rf "reports/pr-${old_pr}"
        fi
      done
fi

git add -A .nojekyll reports
if git diff --cached --quiet; then
  echo "No report changes to publish for PR #${PR_NUMBER}."
else
  git commit -m "chore(pages): publish PR #${PR_NUMBER} audit report"
  git "${GIT_AUTH[@]}" push origin gh-pages
fi
