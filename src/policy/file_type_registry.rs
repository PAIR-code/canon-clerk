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

//! Authoritative v1 `file-type` registry data (`SPEC.md` §4.2.3).
//!
//! Reference alignment:
//! - GitHub Linguist `languages.yml` coarse format classes (`programming`, `markup`, `data`, `prose`)
//! - `pre-commit`/`identify` composable lowercase tags (`text`, `binary`, language slugs)

/// Declarative specification of a canonical `file-type` slug.
pub(super) struct FileTypeSpec {
    pub(super) slug: &'static str,
    pub(super) parents: &'static [&'static str],
    pub(super) extensions: &'static [&'static str],
    pub(super) filenames: &'static [&'static str],
    pub(super) shebangs: &'static [&'static str],
}

macro_rules! ft {
    ($slug:expr, [$($p:expr),*], [$($e:expr),*], [$($f:expr),*], [$($s:expr),*]) => {
        FileTypeSpec {
            slug: $slug,
            parents: &[$($p),*],
            extensions: &[$($e),*],
            filenames: &[$($f),*],
            shebangs: &[$($s),*],
        }
    };
}

/// Authoritative v1 `file-type` registry table (`SPEC.md` §4.2.3).
pub(super) const FILE_TYPE_SPECS: &[FileTypeSpec] = &[
    // Content classes (`identify`)
    ft!("text", [], [], [], []),
    ft!("binary", [], [], [], []),
    // Coarse format classes (GitHub Linguist)
    ft!("programming", ["text"], [], [], []),
    ft!("markup", ["text"], [], [], []),
    ft!("data", ["text"], [], [], []),
    ft!("prose", ["text"], [], [], []),
    // Language traits (Canon Clerk)
    ft!("static-typed", ["programming"], [], [], []),
    ft!("shell", ["programming"], [], [], []),
    // Role traits (Canon Clerk, orthogonal to format/language tags)
    ft!("ci-config", ["text"], [], [], []),
    // Static-typed programming languages
    ft!("c", ["static-typed"], ["c", "h"], [], []),
    ft!(
        "cpp",
        ["static-typed"],
        ["cc", "cpp", "cxx", "hh", "hpp", "hxx"],
        [],
        []
    ),
    ft!("csharp", ["static-typed"], ["cs"], [], []),
    ft!("dart", ["static-typed"], ["dart"], [], ["dart"]),
    ft!("go", ["static-typed"], ["go"], [], []),
    ft!("java", ["static-typed"], ["java"], [], []),
    ft!("kotlin", ["static-typed"], ["kt", "kts"], [], []),
    ft!("rust", ["static-typed"], ["rs"], [], []),
    ft!("scala", ["static-typed"], ["scala", "sc"], [], []),
    ft!("swift", ["static-typed"], ["swift"], [], ["swift"]),
    ft!(
        "typescript",
        ["static-typed"],
        ["ts", "tsx", "mts", "cts"],
        [],
        []
    ),
    ft!("zig", ["static-typed"], ["zig"], [], []),
    // Shell languages
    ft!(
        "bash",
        ["shell"],
        ["bash"],
        [".bashrc", ".bash_profile", ".bash_login", ".bash_logout"],
        ["bash"]
    ),
    ft!("fish", ["shell"], ["fish"], [], ["fish"]),
    ft!(
        "sh",
        ["shell"],
        ["sh"],
        [".profile"],
        ["sh", "dash", "ash", "ksh"]
    ),
    ft!(
        "zsh",
        ["shell"],
        ["zsh"],
        [".zshrc", ".zshenv", ".zprofile", ".zlogin", ".zlogout"],
        ["zsh"]
    ),
    // Other programming languages
    ft!(
        "dockerfile",
        ["programming"],
        ["dockerfile"],
        ["Dockerfile", "Containerfile"],
        []
    ),
    ft!("elixir", ["programming"], ["ex", "exs"], [], ["elixir"]),
    ft!(
        "groovy",
        ["programming"],
        ["groovy", "gradle"],
        ["Jenkinsfile"],
        ["groovy"]
    ),
    ft!(
        "haskell",
        ["programming"],
        ["hs", "lhs"],
        [],
        ["runhaskell", "runghc"]
    ),
    ft!(
        "javascript",
        ["programming"],
        ["js", "jsx", "mjs", "cjs"],
        [],
        ["node", "nodejs", "deno", "bun"]
    ),
    ft!("lua", ["programming"], ["lua"], [], ["lua", "luajit"]),
    ft!(
        "makefile",
        ["programming"],
        ["mk", "mak"],
        ["Makefile", "GNUmakefile", "makefile"],
        []
    ),
    ft!("nix", ["programming"], ["nix"], [], []),
    ft!("ocaml", ["programming"], ["ml", "mli"], [], ["ocaml"]),
    ft!("perl", ["programming"], ["pl", "pm"], [], ["perl"]),
    ft!("php", ["programming"], ["php"], [], ["php"]),
    ft!(
        "powershell",
        ["programming"],
        ["ps1", "psm1", "psd1"],
        [],
        ["pwsh", "powershell"]
    ),
    ft!(
        "python",
        ["programming"],
        ["py", "pyi", "pyw"],
        [],
        ["python", "python3", "python2", "pypy", "pypy3"]
    ),
    ft!("r", ["programming"], ["r"], [], ["Rscript"]),
    ft!(
        "ruby",
        ["programming"],
        ["rb", "rake", "gemspec"],
        ["Rakefile", "Gemfile"],
        ["ruby"]
    ),
    ft!("sql", ["programming"], ["sql"], [], []),
    ft!(
        "starlark",
        ["programming"],
        ["bzl", "star"],
        [
            "BUILD",
            "BUILD.bazel",
            "WORKSPACE",
            "WORKSPACE.bazel",
            "MODULE.bazel"
        ],
        []
    ),
    // Markup formats
    ft!("css", ["markup"], ["css", "scss", "sass", "less"], [], []),
    ft!("html", ["markup"], ["html", "htm", "xhtml"], [], []),
    ft!("svg", ["markup"], ["svg"], [], []),
    ft!(
        "xml",
        ["markup"],
        ["xml", "xsd", "xsl", "xslt", "plist"],
        [],
        []
    ),
    // Data formats
    ft!("csv", ["data"], ["csv", "tsv"], [], []),
    ft!("graphql", ["data"], ["graphql", "gql"], [], []),
    ft!(
        "ini",
        ["data"],
        ["ini", "cfg", "conf"],
        [".editorconfig"],
        []
    ),
    ft!(
        "json",
        ["data"],
        ["json", "jsonc", "json5", "jsonl", "ndjson"],
        [],
        []
    ),
    ft!("protobuf", ["data"], ["proto"], [], []),
    ft!("toml", ["data"], ["toml"], [], []),
    ft!("yaml", ["data"], ["yaml", "yml"], [], []),
    // Prose formats
    ft!("asciidoc", ["prose"], ["adoc", "asciidoc"], [], []),
    ft!("markdown", ["prose"], ["md", "markdown", "mdx"], [], []),
    ft!(
        "plaintext",
        ["prose"],
        ["txt"],
        ["LICENSE", "NOTICE", "AUTHORS", "COPYING"],
        []
    ),
    ft!("rst", ["prose"], ["rst"], [], []),
    // Binary formats
    ft!(
        "archive",
        ["binary"],
        [
            "zip", "tar", "gz", "tgz", "bz2", "xz", "zst", "7z", "rar", "jar", "whl"
        ],
        [],
        []
    ),
    ft!(
        "font",
        ["binary"],
        ["woff", "woff2", "ttf", "otf", "eot"],
        [],
        []
    ),
    ft!(
        "image",
        ["binary"],
        [
            "png", "jpg", "jpeg", "gif", "webp", "ico", "bmp", "tiff", "tif", "avif", "heic"
        ],
        [],
        []
    ),
    ft!("pdf", ["binary"], ["pdf"], [], []),
    ft!("wasm", ["binary"], ["wasm"], [], []),
];

/// Curated alias hints for cold-boot AI ergonomics when a non-canonical slug is authored.
pub(super) const ALIAS_HINTS: &[(&str, &str)] = &[
    ("ts", "typescript"),
    ("tsx", "typescript"),
    ("js", "javascript"),
    ("jsx", "javascript"),
    ("py", "python"),
    ("py3", "python"),
    ("rs", "rust"),
    ("golang", "go"),
    ("c++", "cpp"),
    ("cxx", "cpp"),
    ("cc", "cpp"),
    ("c#", "csharp"),
    ("cs", "csharp"),
    ("kt", "kotlin"),
    ("rb", "ruby"),
    ("ex", "elixir"),
    ("exs", "elixir"),
    ("md", "markdown"),
    ("yml", "yaml"),
    ("txt", "plaintext"),
    ("proto", "protobuf"),
    ("docker", "dockerfile"),
    ("make", "makefile"),
    ("ps1", "powershell"),
    ("pwsh", "powershell"),
    ("gql", "graphql"),
    ("adoc", "asciidoc"),
    ("htm", "html"),
    ("shell-script", "shell"),
    ("shellscript", "shell"),
    ("code", "programming"),
    ("source", "programming"),
    ("src", "programming"),
    ("doc", "prose"),
    ("docs", "prose"),
    ("config", "data"),
    ("ci", "ci-config"),
];

/// Returns `true` when `rel_path` matches a vendor-mandated CI/CD pipeline, workflow,
/// or action definition path for the `ci-config` role trait (`SPEC.md` §4.2.3).
///
/// Strictly deterministic and zero-I/O; evaluated scope-relatively with case-insensitive extensions.
pub(super) fn is_ci_config_path(rel_path: &str) -> bool {
    let path = rel_path.trim_start_matches("./");
    if path.is_empty() {
        return false;
    }
    if path.rsplit('/').next() == Some("Jenkinsfile") {
        return true;
    }
    if matches_exact_yml(path, ".gitlab-ci")
        || matches_exact_yml(path, ".circleci/config")
        || matches_exact_yml(path, "azure-pipelines")
        || matches_exact_yml(path, "bitbucket-pipelines")
        || matches_exact_yml(path, ".woodpecker")
        || matches_exact_yml(path, ".drone")
        || matches_exact_yml(path, ".travis")
    {
        return true;
    }
    if let Some(rest) = path.strip_prefix(".github/workflows/") {
        return !rest.contains('/') && is_yaml_filename(rest);
    }
    if let Some(rest) = path.strip_prefix(".github/actions/") {
        let basename = rest.rsplit('/').next().unwrap_or(rest);
        return matches_stem_yaml(basename, "action");
    }
    if let Some(rest) = path.strip_prefix(".buildkite/") {
        return !rest.contains('/') && rest.starts_with("pipeline") && is_yaml_filename(rest);
    }
    if let Some(rest) = path.strip_prefix(".woodpecker/") {
        return !rest.contains('/') && is_yaml_filename(rest);
    }
    false
}

fn matches_exact_yml(path: &str, stem: &str) -> bool {
    let Some(ext) = path
        .strip_prefix(stem)
        .and_then(|rest| rest.strip_prefix('.'))
    else {
        return false;
    };
    ext.eq_ignore_ascii_case("yml")
}

fn matches_stem_yaml(filename: &str, expected_stem: &str) -> bool {
    let Some((stem, ext)) = filename.rsplit_once('.') else {
        return false;
    };
    stem == expected_stem && (ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
}

fn is_yaml_filename(filename: &str) -> bool {
    let Some((stem, ext)) = filename.rsplit_once('.') else {
        return false;
    };
    !stem.is_empty() && (ext.eq_ignore_ascii_case("yml") || ext.eq_ignore_ascii_case("yaml"))
}
