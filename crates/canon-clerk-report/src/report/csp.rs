// Copyright 2026 Google LLC
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     https://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Content-Security-Policy header builder with SHA-256 script hashing.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use ring::digest::{SHA256, digest};

/// Builds a strict Content-Security-Policy directive for self-contained HTML reports,
/// pinning `script-src` to the exact SHA-256 hash of `inline_script`.
pub(crate) fn build_report_csp(inline_script: &str) -> String {
    let hash = sha256_base64(inline_script.as_bytes());
    format!(
        "default-src 'none'; style-src 'unsafe-inline'; script-src 'sha256-{hash}'; base-uri 'none'; form-action 'none'"
    )
}

fn sha256_base64(input: &[u8]) -> String {
    let sum = digest(&SHA256, input);
    STANDARD.encode(sum.as_ref())
}

#[cfg(test)]
mod tests {
    use super::build_report_csp;

    #[test]
    fn test_build_report_csp_matches_nist_sha256_vectors() {
        assert!(
            build_report_csp("")
                .contains("script-src 'sha256-47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU='")
        );
        assert!(
            build_report_csp("abc")
                .contains("script-src 'sha256-ungWv48Bz+pBQUDeXa4iI7ADYaOWF3qctBD/YfIAFa0='")
        );
        assert!(
            build_report_csp("abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq")
                .contains("script-src 'sha256-JI1qYdIGOLjlwCaTDD5gOaM85Flk/yFn9uzt1BnbBsE='")
        );
    }

    #[test]
    fn test_build_report_csp_pins_script_hash_and_blocks_network() {
        let csp = build_report_csp("console.log('hi');");
        assert!(csp.starts_with("default-src 'none'; "));
        assert!(csp.contains("style-src 'unsafe-inline'; "));
        assert!(csp.contains("script-src 'sha256-"));
        assert!(!csp.contains("unsafe-eval"));
        assert!(csp.contains("base-uri 'none'"));
        assert!(csp.contains("form-action 'none'"));
    }
}
