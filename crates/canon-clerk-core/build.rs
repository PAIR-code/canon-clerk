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

use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

struct EmbeddedEntry {
    source_ref: String,
    domain: String,
    stem: String,
    rel_path: String,
}

#[derive(Clone, Copy)]
enum EmbeddedRealm {
    Standard,
    Extended,
}

impl EmbeddedRealm {
    fn dir_name(self) -> &'static str {
        match self {
            Self::Standard => "canons/standard",
            Self::Extended => "canons/extended",
        }
    }

    fn realm_prefix(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Extended => "extended",
        }
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let repo_root = manifest_dir
        .parent()
        .and_then(|p| p.parent())
        .ok_or("canon-clerk-core must reside under <repo-root>/crates/canon-clerk-core")?;
    let standard_root = repo_root.join(EmbeddedRealm::Standard.dir_name());
    let extended_root = repo_root.join(EmbeddedRealm::Extended.dir_name());
    println!("cargo:rerun-if-changed=../../canons/standard");
    println!("cargo:rerun-if-changed=../../canons/file-types.yaml");
    println!("cargo:rerun-if-changed=../../canons/semantic-classes.yaml");
    println!("cargo:rerun-if-changed=../../canons/extended");

    let mut standard_entries = collect_embedded_entries(&standard_root, EmbeddedRealm::Standard)?;
    standard_entries.sort_by(|a, b| a.source_ref.cmp(&b.source_ref));

    let mut extended_entries = if extended_root.is_dir() {
        collect_embedded_entries(&extended_root, EmbeddedRealm::Extended)?
    } else {
        Vec::new()
    };
    extended_entries.sort_by(|a, b| a.source_ref.cmp(&b.source_ref));

    let mut generated = String::new();
    write_embedded_array(&mut generated, "STANDARD_CANONS", &standard_entries);
    write_embedded_array(&mut generated, "EXTENDED_CANONS", &extended_entries);

    let out_dir = PathBuf::from(env::var("OUT_DIR")?);
    fs::write(out_dir.join("embedded_generated.rs"), generated)?;
    Ok(())
}

fn write_embedded_array(generated: &mut String, const_name: &str, entries: &[EmbeddedEntry]) {
    let _ = writeln!(generated, "pub const {const_name}: &[EmbeddedCanon] = &[");
    for entry in entries {
        let _ = writeln!(generated, "    EmbeddedCanon {{");
        let _ = writeln!(generated, "        source_ref: {:?},", entry.source_ref);
        let _ = writeln!(generated, "        domain: {:?},", entry.domain);
        let _ = writeln!(generated, "        stem: {:?},", entry.stem);
        let _ = writeln!(
            generated,
            "        raw_markdown: include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), {:?})),",
            format!("/../../{}", entry.rel_path)
        );
        let _ = writeln!(generated, "    }},");
    }
    generated.push_str("];\n");
}

fn collect_embedded_entries(
    realm_root: &PathBuf,
    realm: EmbeddedRealm,
) -> Result<Vec<EmbeddedEntry>, Box<dyn Error>> {
    let dir_name = realm.dir_name();
    let realm_prefix = realm.realm_prefix();
    let mut entries = Vec::new();
    let mut domain_dirs = Vec::new();

    for item in fs::read_dir(realm_root)? {
        let item = item?;
        let path = item.path();
        if !path.is_dir() {
            continue;
        }
        let domain = item.file_name().to_string_lossy().into_owned();
        if domain.starts_with('.') {
            continue;
        }
        domain_dirs.push((domain, path));
    }
    domain_dirs.sort_by(|a, b| a.0.cmp(&b.0));

    for (domain, dir_path) in domain_dirs {
        println!("cargo:rerun-if-changed=../../{dir_name}/{domain}");
        let mut files = Vec::new();
        for item in fs::read_dir(&dir_path)? {
            let item = item?;
            let path = item.path();
            if !path.is_file() {
                continue;
            }
            let file_name = item.file_name().to_string_lossy().into_owned();
            if let Some(stem) = file_name.strip_suffix(".canon.md") {
                files.push((file_name.clone(), stem.to_string()));
            }
        }
        files.sort_by(|a, b| a.0.cmp(&b.0));

        for (file_name, stem) in files {
            let rel_path = format!("{dir_name}/{domain}/{file_name}");
            println!("cargo:rerun-if-changed=../../{rel_path}");
            entries.push(EmbeddedEntry {
                source_ref: format!("{realm_prefix}:{domain}/{stem}"),
                domain: domain.clone(),
                stem,
                rel_path,
            });
        }
    }

    Ok(entries)
}
