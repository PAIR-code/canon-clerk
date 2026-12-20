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
# Validates a downloaded Canon Clerk artifact (report.html + pr-number.txt) and RUN_ID,
# publishes it to reports/pr-<number>/<run-id>/index.html on the gh-pages branch
# (with a latest redirect at reports/pr-<number>/index.html), and prunes stale per-run
# reports beyond MAX_REPORTS (default: 200).
#
# Architectural rationale for native git over standard Pages actions:
# - Third-party deploy actions are forbidden by .canons/third-party-github-apps-are-forbidden.canon.md.
# - First-party actions/deploy-pages deploys a stateless whole-site tarball and cannot
#   incrementally retain multiple concurrent PR report directories across runs.
# - Passing GITHUB_TOKEN via ephemeral git -c http.extraheader avoids writing credentials
#   to .git/config (satisfying zizmor artipacked).

set -euo pipefail

ARTIFACT_DIR="${ARTIFACT_DIR:-audit-artifact}"
MAX_REPORTS="${MAX_REPORTS:-200}"
PAGES_DIR="${PAGES_DIR:-pages-repo}"

REPORT_FILE="${ARTIFACT_DIR}/report.html"
PR_FILE="${ARTIFACT_DIR}/pr-number.txt"

if [ ! -f "${REPORT_FILE}" ] || [ ! -f "${PR_FILE}" ]; then
  echo "No report.html or pr-number.txt in ${ARTIFACT_DIR}; skipping publication." >&2
  exit 0
fi

PR_NUMBER="$(tr -d '[:space:]' < "${PR_FILE}")"
if [[ ! "${PR_NUMBER}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: invalid PR number in ${PR_FILE}." >&2
  exit 1
fi

: "${RUN_ID:?RUN_ID must be set}"
if [[ ! "${RUN_ID}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: RUN_ID must be a positive integer." >&2
  exit 1
fi

if [[ ! "${MAX_REPORTS}" =~ ^[1-9][0-9]*$ ]]; then
  echo "Error: MAX_REPORTS must be a positive integer." >&2
  exit 1
fi

: "${GITHUB_TOKEN:?GITHUB_TOKEN must be set}"
: "${GITHUB_REPOSITORY:?GITHUB_REPOSITORY must be set}"

if [ -z "${PAGES_DIR}" ] || [ "${PAGES_DIR}" = "/" ] || [ "${PAGES_DIR}" = "." ] || [ "${PAGES_DIR}" = ".." ]; then
  echo "Error: unsafe PAGES_DIR '${PAGES_DIR}'." >&2
  exit 1
fi

for cmd in git base64; do
  if ! command -v "${cmd}" >/dev/null 2>&1; then
    echo "Error: required tool '${cmd}' was not found on PATH." >&2
    exit 1
  fi
done

REPORT_ABS="$(cd "${ARTIFACT_DIR}" && pwd)/report.html"
if [ ! -f "${REPORT_ABS}" ]; then
  echo "Error: resolved report file '${REPORT_ABS}' does not exist." >&2
  exit 1
fi

REMOTE_URL="https://github.com/${GITHUB_REPOSITORY}.git"
AUTH_HEADER="$(printf 'x-access-token:%s' "${GITHUB_TOKEN}" | base64 | tr -d '\n')"
GIT_AUTH=(-c "http.https://github.com/.extraheader=AUTHORIZATION: basic ${AUTH_HEADER}")

LS_STATUS=0
git "${GIT_AUTH[@]}" ls-remote --exit-code --heads "${REMOTE_URL}" gh-pages >/dev/null || LS_STATUS=$?
if [ "${LS_STATUS}" -eq 0 ]; then
  HAS_GH_PAGES=true
elif [ "${LS_STATUS}" -eq 2 ]; then
  HAS_GH_PAGES=false
else
  echo "Error: failed to query remote gh-pages branch (exit ${LS_STATUS})." >&2
  exit "${LS_STATUS}"
fi

rm -rf "${PAGES_DIR}"
mkdir -p "${PAGES_DIR}"
cd "${PAGES_DIR}"
git init --initial-branch=gh-pages
git remote add origin "${REMOTE_URL}"
git config user.name "github-actions[bot]"
git config user.email "41898282+github-actions[bot]@users.noreply.github.com"

if [ "${HAS_GH_PAGES}" = true ]; then
  git "${GIT_AUTH[@]}" fetch --depth=1 origin gh-pages
  git checkout -B gh-pages FETCH_HEAD
else
  git checkout --orphan gh-pages
fi

touch .nojekyll
mkdir -p "reports/pr-${PR_NUMBER}/${RUN_ID}"
cp "${REPORT_ABS}" "reports/pr-${PR_NUMBER}/${RUN_ID}/index.html"
cat > "reports/pr-${PR_NUMBER}/index.html" <<EOF
<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta http-equiv="refresh" content="0; url=./${RUN_ID}/">
  <title>PR #${PR_NUMBER} Latest Audit Report</title>
</head>
<body>
  <p>Redirecting to <a href="./${RUN_ID}/">latest audit report (run ${RUN_ID})</a>...</p>
</body>
</html>
EOF

# Retain the most recent MAX_REPORTS per-run reports (sorted by numeric run ID descending),
# always preserving the report just published.
if [ -d reports ]; then
  find reports -mindepth 2 -maxdepth 2 -type d -path 'reports/pr-*/*' -printf '%P\n' \
    | awk -F/ '$1 ~ /^pr-[1-9][0-9]*$/ && $2 ~ /^[1-9][0-9]*$/ { print $2 "\t" $0 }' \
    | sort -t$'\t' -k1,1rn \
    | tail -n +$((MAX_REPORTS + 1)) \
    | while IFS=$'\t' read -r _ old_rel; do
        if [ "${old_rel}" != "pr-${PR_NUMBER}/${RUN_ID}" ]; then
          rm -rf "reports/${old_rel}"
        fi
      done

  # Remove pr-<number> directories that no longer contain any per-run report directories.
  find reports -mindepth 1 -maxdepth 1 -type d -name 'pr-*' | while read -r pr_dir; do
    if [ "${pr_dir}" != "reports/pr-${PR_NUMBER}" ] \
      && [ -z "$(find "${pr_dir}" -mindepth 1 -maxdepth 1 -type d -print -quit)" ]; then
      rm -rf "${pr_dir}"
    fi
  done
fi

git add -A .nojekyll reports
if git diff --cached --quiet; then
  echo "No report changes to publish for PR #${PR_NUMBER} (run ${RUN_ID})." >&2
else
  git commit -m "chore(pages): publish PR #${PR_NUMBER} run ${RUN_ID} audit report"
  git "${GIT_AUTH[@]}" push origin gh-pages
fi
