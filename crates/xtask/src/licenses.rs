//! `cargo xtask licenses`: the license texts of everything that is compiled into the app.

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

/// The generated file, in the root of the repository.
pub const OUTPUT: &str = "THIRD-PARTY-LICENSES.txt";

/// The first line of the output. Only that text has it, so `dist-win` looks for it in the exe.
pub const TITLE: &str = "THIRD-PARTY LICENSES OF GITHUB CONTRIBUTION FILLER";

/// The crate that becomes the exe, and what it is built for.
const APP_CRATE: &str = "git-canvas-desktop";
const TARGET: &str = "x86_64-pc-windows-msvc";

/// Where the texts are kept that no package brings along.
const UPSTREAM_DIR: &str = "packaging/licenses";
const FONT_DIR: &str = "crates/desktop/assets/fonts";

/// The crates whose package has no license file, and the file in `packaging/licenses/` with the
/// text of their upstream project. Each was copied from that repository at the commit the package
/// was made from (`.cargo_vcs_info.json`):
/// - clipboard-win.txt: DoumanAsh/clipboard-win ed27008, `LICENSE`
/// - gpu-alloc.txt: zakarumych/gpu-alloc 61020bd, `COPYING`, `license/MIT`, `license/APACHE`
/// - gpu-descriptor.txt: zakarumych/gpu-descriptor bb28b4e, the same three files
/// - hexf.txt: lifthrasiir/hexf has no license file; the standard text of CC0 1.0
/// - iced.txt: iced-rs/iced 3997291, `LICENSE`
/// - lyon.txt: nical/lyon db98d26, `LICENSE-MIT`, `LICENSE-APACHE`
/// - profiling.txt: aclysma/profiling 8271551, `LICENSE-MIT`, `LICENSE-APACHE`
/// - rspirv.txt: gfx-rs/rspirv e91a5de, `LICENSE`
/// - rust_debug.txt: nical/rust_debug 93f414c, `LICENSE`
/// - single-instance.txt: WLBF/single-instance ffb5879, `LICENSE`
/// - rust.txt, for the standard library: rust-lang/rust 1.100.1, `LICENSE-MIT`, `LICENSE-APACHE`
const UPSTREAM: &[(&str, &str)] = &[
    ("clipboard-win", "clipboard-win.txt"),
    ("gpu-alloc", "gpu-alloc.txt"),
    ("gpu-alloc-types", "gpu-alloc.txt"),
    ("gpu-descriptor", "gpu-descriptor.txt"),
    ("gpu-descriptor-types", "gpu-descriptor.txt"),
    ("hexf-parse", "hexf.txt"),
    ("iced_core", "iced.txt"),
    ("iced_debug", "iced.txt"),
    ("iced_futures", "iced.txt"),
    ("iced_graphics", "iced.txt"),
    ("iced_program", "iced.txt"),
    ("iced_renderer", "iced.txt"),
    ("iced_runtime", "iced.txt"),
    ("iced_wgpu", "iced.txt"),
    ("iced_widget", "iced.txt"),
    ("iced_winit", "iced.txt"),
    ("lyon", "lyon.txt"),
    ("lyon_algorithms", "lyon.txt"),
    ("lyon_geom", "lyon.txt"),
    ("lyon_path", "lyon.txt"),
    ("lyon_tessellation", "lyon.txt"),
    ("profiling", "profiling.txt"),
    ("single-instance", "single-instance.txt"),
    ("spirv", "rspirv.txt"),
    ("svg_fmt", "rust_debug.txt"),
];

/// Name, license, source and the file with the text, for what is not a crate.
const FONTS: &[(&str, &str, &str, &str)] = &[
    ("Inter 4.001, subset by this project", "OFL-1.1", "https://github.com/rsms/inter", "OFL-Inter.txt"),
    (
        "JetBrains Mono 2.305, subset by this project",
        "OFL-1.1",
        "https://github.com/JetBrains/JetBrainsMono",
        "OFL-JetBrainsMono.txt",
    ),
];

#[derive(Debug, Clone, PartialEq, Eq)]
struct Package {
    name: String,
    version: String,
    license: String,
    source: String,
    folder: PathBuf,
    license_file: Option<String>,
    /// A copy kept in this repository.
    vendored: bool,
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn cargo_metadata(root: &Path) -> Result<Value, String> {
    let cargo = env::var_os("CARGO").unwrap_or_else(|| OsString::from("cargo"));
    let output = Command::new(cargo)
        .current_dir(root)
        .args(["metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET])
        .output()
        .map_err(|err| format!("Không thể chạy cargo metadata: {err}"))?;
    if !output.status.success() {
        return Err(format!(
            "cargo metadata thất bại với mã {}: {}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        ));
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|err| format!("Không đọc được kết quả của cargo metadata: {err}"))
}

/// Every third-party package the app reaches through normal dependencies, by name and version.
/// Proc macros are among them; build and dev dependencies are not.
fn linked_packages(metadata: &Value) -> Result<Vec<Package>, String> {
    let by_id = |values: &'_ Value| -> BTreeMap<String, Value> {
        list(values)
            .iter()
            .filter_map(|value| Some((value["id"].as_str()?.to_string(), value.clone())))
            .collect()
    };
    let packages = by_id(&metadata["packages"]);
    let nodes = by_id(&metadata["resolve"]["nodes"]);
    let own: BTreeSet<&str> = list(&metadata["workspace_members"]).iter().filter_map(Value::as_str).collect();
    let app = packages
        .iter()
        .find(|(_, package)| package["name"] == APP_CRATE)
        .map(|(id, _)| id.as_str())
        .ok_or_else(|| format!("cargo metadata không có crate {APP_CRATE}"))?;

    let mut reached = BTreeSet::new();
    let mut waiting = vec![app];
    while let Some(id) = waiting.pop() {
        if !reached.insert(id) {
            continue;
        }
        let node = nodes.get(id).ok_or_else(|| format!("cargo metadata thiếu nút của {id}"))?;
        for dep in list(&node["deps"]) {
            if list(&dep["dep_kinds"]).iter().any(|kind| kind["kind"].is_null()) {
                waiting.extend(dep["pkg"].as_str());
            }
        }
    }

    let mut linked = Vec::new();
    for id in reached.difference(&own) {
        let package = packages.get(*id).ok_or_else(|| format!("cargo metadata thiếu package {id}"))?;
        let text = |key: &str| package[key].as_str().filter(|value| !value.is_empty());
        let (Some(name), Some(version), Some(manifest)) =
            (text("name"), text("version"), text("manifest_path"))
        else {
            return Err(format!("cargo metadata thiếu tên, phiên bản hoặc đường dẫn của {id}"));
        };
        linked.push(Package {
            name: name.to_string(),
            version: version.to_string(),
            license: text("license").unwrap_or("see the license file").to_string(),
            source: text("repository")
                .map_or_else(|| format!("https://crates.io/crates/{name}"), str::to_string),
            folder: Path::new(manifest).parent().unwrap_or(Path::new(".")).to_path_buf(),
            license_file: text("license_file").map(str::to_string),
            // Not from a registry, and not a member of the workspace.
            vendored: package["source"].is_null(),
        });
    }
    linked.sort_by(|a, b| (&a.name, &a.version).cmp(&(&b.name, &b.version)));
    Ok(linked)
}

fn is_license_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    ["license", "licence", "copying", "copyright", "notice", "unlicense"]
        .iter()
        .any(|start| name.starts_with(start))
}

/// The license files of a package: what its folder holds under such a name (all of a folder
/// named so), and the file its manifest names.
fn license_files(package: &Package) -> Result<BTreeSet<PathBuf>, String> {
    let entries = |folder: &Path| -> Result<Vec<PathBuf>, String> {
        fs::read_dir(folder)
            .and_then(|entries| entries.map(|entry| entry.map(|entry| entry.path())).collect())
            .map_err(|err| format!("Không thể đọc thư mục {}: {err}", folder.display()))
    };
    let mut waiting: Vec<PathBuf> = entries(&package.folder)?
        .into_iter()
        .filter(|path| path.file_name().is_some_and(|name| is_license_name(&name.to_string_lossy())))
        .collect();
    waiting.extend(package.license_file.iter().map(|file| package.folder.join(file)));
    let mut files = BTreeSet::new();
    while let Some(path) = waiting.pop() {
        if path.is_dir() {
            waiting.extend(entries(&path)?);
        } else {
            files.insert(path);
        }
    }
    Ok(files)
}

/// A text as it is printed: no byte order mark, LF line ends, no empty lines around it.
fn read_text(path: &Path) -> Result<String, String> {
    let text = fs::read_to_string(path)
        .map_err(|err| format!("Không thể đọc {}: {err}", path.display()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    Ok(text.trim_start_matches('\n').trim_end().to_string())
}

/// Each distinct text with the crates that have it. Texts that differ in white space only are one.
/// A crate without a text and an entry of `upstream` that no crate needs are errors.
fn group_texts<'a>(
    packages: &'a [Package],
    upstream: &[(&str, &str)],
    upstream_dir: &Path,
) -> Result<Vec<(String, Vec<&'a Package>)>, String> {
    let mut groups: Vec<(String, Vec<&Package>)> = Vec::new();
    let mut place = BTreeMap::new();
    let mut used = BTreeSet::new();
    let mut missing = Vec::new();
    for package in packages {
        let mut texts = Vec::new();
        for file in license_files(package)? {
            texts.push(read_text(&file)?);
        }
        texts.retain(|text| !text.is_empty());
        if texts.is_empty() {
            match upstream.iter().find(|(name, _)| *name == package.name) {
                Some((name, file)) => {
                    used.insert(*name);
                    texts.push(read_text(&upstream_dir.join(file))?);
                }
                None => missing.push(format!("{} {}", package.name, package.version)),
            }
        }
        for text in texts {
            let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
            let at = *place.entry(folded).or_insert_with(|| {
                groups.push((text, Vec::new()));
                groups.len() - 1
            });
            let users = &mut groups[at].1;
            if !users.last().is_some_and(|last| std::ptr::eq(*last, package)) {
                users.push(package);
            }
        }
    }

    let unused: Vec<&str> =
        upstream.iter().map(|(name, _)| *name).filter(|name| !used.contains(name)).collect();
    let mut problems = Vec::new();
    if !missing.is_empty() {
        problems.push(format!(
            "Không có văn bản giấy phép cho: {}. Thêm văn bản của dự án gốc vào {UPSTREAM_DIR}/ và một dòng vào bảng UPSTREAM.",
            missing.join(", ")
        ));
    }
    if !unused.is_empty() {
        problems.push(format!(
            "Bảng UPSTREAM có dòng không crate nào dùng nữa, hãy xóa: {}",
            unused.join(", ")
        ));
    }
    if problems.is_empty() {
        Ok(groups)
    } else {
        Err(problems.join(" "))
    }
}

const RULE: &str = "================================================================================";
const THIN_RULE: &str = "--------------------------------------------------------------------------------";

fn heading(out: &mut String, title: &str) {
    let _ = write!(out, "\n{RULE}\n{title}\n{RULE}\n");
}

/// One text, under the lines that say what it belongs to.
fn block(out: &mut String, owners: &[String], text: &str) {
    let _ = write!(out, "\n{THIN_RULE}\n");
    for owner in owners {
        let _ = writeln!(out, "- {owner}");
    }
    let _ = write!(out, "{THIN_RULE}\n\n{text}\n");
}

/// The whole file, the same bytes on every run and every machine.
pub fn render(root: &Path) -> Result<String, String> {
    let packages = linked_packages(&cargo_metadata(root)?)?;
    let upstream_dir = root.join(UPSTREAM_DIR);
    let mut out = format!(
        "{TITLE}\n\n\
         GitHub Contribution Filler has a license of its own. It also holds the work of\n\
         others, which stays under the licenses below.\n\n\
         `cargo xtask licenses` makes this file; do not edit it by hand.\n"
    );

    heading(&mut out, "Fonts");
    for (name, license, source, file) in FONTS {
        let text = read_text(&root.join(FONT_DIR).join(file))?;
        block(&mut out, &[format!("{name} ({license}), {source}")], &text);
    }

    heading(&mut out, "The Rust standard library");
    block(
        &mut out,
        &["The Rust standard library, The Rust Project Contributors (MIT OR Apache-2.0), \
           https://github.com/rust-lang/rust"
            .to_string()],
        &read_text(&upstream_dir.join("rust.txt"))?,
    );

    heading(&mut out, "Rust crates");
    out.push_str("\nA text below belongs to every crate listed above it.\n");
    for (text, users) in group_texts(&packages, UPSTREAM, &upstream_dir)? {
        let owners: Vec<String> = users
            .iter()
            .map(|package| {
                let Package { name, version, license, source, .. } = package;
                let changed = if package.vendored {
                    format!(" (a copy changed by this project: vendor/{name}/PATCH.md)")
                } else {
                    String::new()
                };
                format!("{name} {version} ({license}), {source}{changed}")
            })
            .collect();
        block(&mut out, &owners, &text);
    }
    Ok(out)
}

/// Writes the file in the root of the repository.
pub fn write(root: &Path) -> Result<(), String> {
    let text = render(root)?;
    let file = root.join(OUTPUT);
    fs::write(&file, &text).map_err(|err| format!("Không thể ghi {}: {err}", file.display()))?;
    println!("Wrote {} ({} bytes)", file.display(), text.len());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::fs;
    use tempfile::TempDir;

    fn package(name: &str, folder: &Path) -> Package {
        Package {
            name: name.to_string(),
            version: "1.0.0".to_string(),
            license: "MIT".to_string(),
            source: format!("https://example.invalid/{name}"),
            folder: folder.to_path_buf(),
            license_file: None,
            vendored: false,
        }
    }

    /// A package folder with these files.
    fn folder(root: &Path, name: &str, files: &[(&str, &[u8])]) -> Package {
        let folder = root.join(name);
        fs::create_dir_all(&folder).expect("mkdir");
        for (file, contents) in files {
            let path = folder.join(file);
            fs::create_dir_all(path.parent().expect("parent")).expect("mkdir");
            fs::write(path, contents).expect("write");
        }
        package(name, &folder)
    }

    fn names(users: &[&Package]) -> Vec<String> {
        users.iter().map(|package| package.name.clone()).collect()
    }

    #[test]
    fn only_third_party_crates_behind_normal_dependencies_are_linked() {
        let entry = |name: &str, repository: Value| {
            json!({
                "id": name, "name": name, "version": "1.0.0", "license": "MIT",
                "repository": repository, "license_file": null,
                "manifest_path": format!("C:/reg/{name}/Cargo.toml"),
                "source": if name == "patched" { Value::Null } else { json!("registry") },
            })
        };
        let dep = |name: &str, kinds: &[Value]| {
            json!({ "pkg": name, "dep_kinds": kinds.iter().map(|kind| json!({ "kind": kind })).collect::<Vec<_>>() })
        };
        let normal = [Value::Null];
        let metadata = json!({
            "packages": [
                entry("git-canvas-desktop", Value::Null), entry("git-canvas-core", Value::Null),
                entry("linked", json!("https://example.invalid/linked")), entry("behind", Value::Null),
                entry("patched", json!("")), entry("for-tests", Value::Null),
                entry("for-the-build", Value::Null), entry("elsewhere", Value::Null),
            ],
            "workspace_members": ["git-canvas-desktop", "git-canvas-core"],
            "resolve": { "nodes": [
                { "id": "git-canvas-desktop", "deps": [
                    dep("git-canvas-core", &normal), dep("linked", &normal),
                    dep("for-tests", &[json!("dev")]), dep("for-the-build", &[json!("build")]),
                ] },
                { "id": "git-canvas-core", "deps": [dep("patched", &[json!("dev"), Value::Null])] },
                { "id": "linked", "deps": [dep("behind", &normal)] },
                { "id": "behind", "deps": [] }, { "id": "patched", "deps": [] },
                { "id": "for-tests", "deps": [dep("elsewhere", &normal)] },
                { "id": "for-the-build", "deps": [] }, { "id": "elsewhere", "deps": [] },
            ] },
        });

        let linked = linked_packages(&metadata).expect("metadata");

        assert_eq!(
            linked.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
            ["behind", "linked", "patched"]
        );
        assert_eq!(linked[0].source, "https://crates.io/crates/behind");
        assert_eq!(linked[1].source, "https://example.invalid/linked");
        assert_eq!(linked[2].source, "https://crates.io/crates/patched");
        assert_eq!(linked[2].folder, Path::new("C:/reg/patched"));
        assert!(linked[2].vendored && !linked[1].vendored);
    }

    #[test]
    fn every_license_file_of_a_package_is_taken_and_no_other() {
        let tmp = TempDir::new().expect("temp dir");
        let one = folder(
            tmp.path(),
            "one",
            &[
                ("LICENSE-MIT", b"mit"),
                ("license-apache-2.0", b"apache"),
                ("LICENCE", b"licence"),
                ("COPYING", b"copying"),
                ("Copyright", b"copyright"),
                ("NOTICE.md", b"notice"),
                ("UNLICENSE", b"unlicense"),
                ("LICENSES/ZLIB.txt", b"zlib"),
                ("README.md", b"readme"),
                ("src/license.rs", b"code"),
            ],
        );
        let mut named = folder(tmp.path(), "named", &[("docs/terms.txt", b"terms")]);
        named.license_file = Some("docs/terms.txt".to_string());
        let packages = [named, one];

        let groups = group_texts(&packages, &[], tmp.path()).expect("texts");

        let mut texts: Vec<&str> = groups.iter().map(|(text, _)| text.as_str()).collect();
        texts.sort_unstable();
        assert_eq!(
            texts,
            ["apache", "copying", "copyright", "licence", "mit", "notice", "terms", "unlicense", "zlib"]
        );
    }

    #[test]
    fn a_text_is_printed_once_under_every_crate_that_has_it() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [
            folder(tmp.path(), "first", &[("LICENSE", b"Some   words\nhere.\n")]),
            folder(
                tmp.path(),
                "second",
                &[("LICENSE", "\u{feff}Some words\r\nhere.\r\n\r\n".as_bytes()), ("COPYING", b"Some words here.")],
            ),
            folder(tmp.path(), "third", &[("LICENSE", b"Other words.\rAnd more.")]),
        ];

        let groups = group_texts(&packages, &[], tmp.path()).expect("texts");

        let seen: Vec<_> = groups.iter().map(|(text, users)| (text.as_str(), names(users))).collect();
        assert_eq!(
            seen,
            [
                // As the first crate has it, without the byte order mark and with LF line ends.
                ("Some   words\nhere.", vec!["first".to_string(), "second".to_string()]),
                ("Other words.\nAnd more.", vec!["third".to_string()]),
            ]
        );
    }

    #[test]
    fn a_crate_without_a_file_takes_the_one_of_its_upstream_project() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("project.txt"), "upstream words\r\n").expect("write");
        let packages = [folder(tmp.path(), "bare", &[("README.md", b"readme")])];

        let groups = group_texts(&packages, &[("bare", "project.txt")], tmp.path()).expect("texts");

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].0, "upstream words");
        assert_eq!(names(&groups[0].1), ["bare"]);
    }

    #[test]
    fn a_crate_without_any_text_is_an_error_that_names_it() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(tmp.path(), "bare-one", &[]), folder(tmp.path(), "bare-two", &[])];

        let err = group_texts(&packages, &[], tmp.path()).expect_err("no text");

        assert!(err.contains("bare-one 1.0.0") && err.contains("bare-two 1.0.0"), "{err}");
    }

    #[test]
    fn an_entry_that_no_crate_uses_is_an_error_that_names_it() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("project.txt"), "words").expect("write");
        // One crate has gone, the other has begun to ship its own file.
        let packages = [folder(tmp.path(), "ships-now", &[("LICENSE", b"own")])];
        let table = [("gone", "project.txt"), ("ships-now", "project.txt")];

        let err = group_texts(&packages, &table, tmp.path()).expect_err("unused");

        assert!(err.contains("gone") && err.contains("ships-now"), "{err}");
    }

    fn workspace() -> PathBuf {
        crate::resolve_workspace_root().expect("workspace root")
    }

    #[test]
    fn the_text_holds_the_fonts_the_standard_library_and_the_changed_copy() {
        let text = render(&workspace()).expect("the licenses can be collected");

        assert_eq!(text.lines().next(), Some(TITLE));
        for expected in [
            "Copyright (c) 2016 The Inter Project Authors",
            "Copyright 2020 The JetBrains Mono Project Authors",
            "SIL OPEN FONT LICENSE Version 1.1",
            "Copyright (c) The Rust Project Contributors",
            "- iced_tiny_skia 0.14.1 (MIT)",
            "vendor/iced_tiny_skia/PATCH.md",
            "- serde_core ",
        ] {
            assert!(text.contains(expected), "missing {expected:?}");
        }
        assert!(!text.contains("- git-canvas-core") && !text.contains("- xtask"));
        assert!(!text.contains('\r'), "LF line ends only");
        assert!(text.len() < 1_000_000, "{} bytes", text.len());
    }

    #[test]
    fn the_committed_file_is_up_to_date() {
        let root = workspace();
        let fresh = render(&root).expect("the licenses can be collected");
        let committed = fs::read_to_string(root.join(OUTPUT)).unwrap_or_default();

        assert!(
            fresh == committed,
            "{OUTPUT} không còn đúng với các dependency. Hãy chạy `cargo xtask licenses` rồi commit tệp đó."
        );
    }
}
