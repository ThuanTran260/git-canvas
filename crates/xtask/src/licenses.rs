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

/// The crates whose package has no license file: the crate, the version the text was copied for,
/// and the file in `packaging/licenses/` with the text of its upstream project. Each was copied
/// from that repository at the commit the package was made from (`.cargo_vcs_info.json`):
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
const UPSTREAM: &[(&str, &str, &str)] = &[
    ("clipboard-win", "5.4.3", "clipboard-win.txt"),
    ("gpu-alloc", "0.6.2", "gpu-alloc.txt"),
    ("gpu-alloc-types", "0.3.1", "gpu-alloc.txt"),
    ("gpu-descriptor", "0.3.2", "gpu-descriptor.txt"),
    ("gpu-descriptor-types", "0.2.0", "gpu-descriptor.txt"),
    ("hexf-parse", "0.2.1", "hexf.txt"),
    ("iced_core", "0.14.0", "iced.txt"),
    ("iced_debug", "0.14.0", "iced.txt"),
    ("iced_futures", "0.14.0", "iced.txt"),
    ("iced_graphics", "0.14.0", "iced.txt"),
    ("iced_program", "0.14.0", "iced.txt"),
    ("iced_renderer", "0.14.0", "iced.txt"),
    ("iced_runtime", "0.14.0", "iced.txt"),
    ("iced_wgpu", "0.14.0", "iced.txt"),
    ("iced_widget", "0.14.2", "iced.txt"),
    ("iced_winit", "0.14.1", "iced.txt"),
    ("lyon", "1.0.19", "lyon.txt"),
    ("lyon_algorithms", "1.0.22", "lyon.txt"),
    ("lyon_geom", "1.0.20", "lyon.txt"),
    ("lyon_path", "1.0.19", "lyon.txt"),
    ("lyon_tessellation", "1.0.23", "lyon.txt"),
    ("profiling", "1.0.18", "profiling.txt"),
    ("single-instance", "0.3.3", "single-instance.txt"),
    ("spirv", "0.3.0+sdk-1.3.268.0", "rspirv.txt"),
    ("svg_fmt", "0.4.5", "rust_debug.txt"),
];

/// A font in the exe, with its text. It is not a crate.
struct Font {
    name: &'static str,
    license: &'static str,
    source: &'static str,
    /// The text, from the root of the repository.
    file: &'static str,
    /// The crate that brings the font, and the version whose glyphs were looked at.
    from: Option<(&'static str, &'static str)>,
}

const FONTS: &[Font] = &[
    Font {
        name: "Inter 4.001, subset by this project",
        license: "OFL-1.1",
        source: "https://github.com/rsms/inter",
        file: "crates/desktop/assets/fonts/OFL-Inter.txt",
        from: None,
    },
    Font {
        name: "JetBrains Mono 2.305, subset by this project",
        license: "OFL-1.1",
        source: "https://github.com/JetBrains/JetBrainsMono",
        file: "crates/desktop/assets/fonts/OFL-JetBrainsMono.txt",
        from: None,
    },
    // Font Awesome 4.7.0 gives the link to the OFL and no file of its own: the copyright line is
    // the one in its `fonts/fontawesome-webfont.svg`, the text under it the standard OFL 1.1.
    Font {
        name: "Iced-Icons, with icons from Font Awesome by Dave Gandy, by way of Fontello",
        license: "OFL-1.1",
        source: "https://github.com/FortAwesome/Font-Awesome",
        file: "packaging/licenses/OFL-FontAwesome.txt",
        from: Some(("iced_graphics", "0.14.0")),
    },
];

/// The toolchain of `rust-toolchain.toml` that the two tables below were made for.
const STD_CHANNEL: &str = "1.100.1";

/// The text of the standard library itself: rust-lang/rust 1.100.1, `LICENSE-MIT`, `LICENSE-APACHE`.
const STD_TEXT: &str = "rust.txt";

/// What the standard library brings along for x86_64-pc-windows-msvc, and the file in
/// `packaging/licenses/` with its texts. Which crates: `library/Cargo.lock` and the target
/// conditions of the manifests at that tag. Their texts are from the tags of their versions,
/// `compiler_builtins` and `Unicode-3.0` from rust-lang/rust at the tag of the toolchain.
const STD_PARTS: &[(&str, &str)] = &[
    (
        "hashbrown 0.17.1 (MIT OR Apache-2.0), https://github.com/rust-lang/hashbrown",
        "std-hashbrown.txt",
    ),
    (
        "rustc-demangle 0.1.28 (MIT OR Apache-2.0), https://github.com/rust-lang/rustc-demangle",
        "std-rustc-demangle.txt",
    ),
    (
        "cfg-if 1.0.4 (MIT OR Apache-2.0), https://github.com/rust-lang/cfg-if",
        "std-cfg-if.txt",
    ),
    (
        "compiler_builtins 0.1.160 with its libm (MIT AND Apache-2.0 WITH LLVM-exception AND \
         (MIT OR Apache-2.0)), https://github.com/rust-lang/compiler-builtins",
        "std-compiler-builtins.txt",
    ),
    (
        "core::unicode, std::sync::mpmc and backtrace, https://github.com/rust-lang/rust",
        "std-library.txt",
    ),
];

/// A notice for code or data inside a crate that comes from somewhere else than the crate.
struct Part {
    package: &'static str,
    version: &'static str,
    /// The file that holds the notice: in the package, or in `packaging/licenses/` when `kept`.
    file: &'static str,
    kept: bool,
    /// What the first and the last line of the notice contain. `None`: the whole file.
    lines: Option<(&'static str, &'static str)>,
    what: &'static str,
}

const fn whole(
    package: &'static str,
    version: &'static str,
    file: &'static str,
    what: &'static str,
) -> Part {
    Part { package, version, file, kept: false, lines: None, what }
}

/// Code ported from another project: the package does not bring the notice of that one.
const fn kept(
    package: &'static str,
    version: &'static str,
    file: &'static str,
    what: &'static str,
) -> Part {
    Part { package, version, file, kept: true, lines: None, what }
}

const fn excerpt_of(
    package: &'static str,
    version: &'static str,
    file: &'static str,
    (first, last): (&'static str, &'static str),
    what: &'static str,
) -> Part {
    Part { package, version, file, kept: false, lines: Some((first, last)), what }
}

/// The last line of the notice that the Rust project puts at the head of a file.
const RUST_HEAD_END: &str = "except according to those terms.";
/// The last line of the notice that Skia's code has at the head of a file.
const SKIA_HEAD_END: &str = "found in the LICENSE file.";

const ANDROID: &str = "The Android Open Source Project";
const SKIA: &str = "drawing code from Skia (BSD-3-Clause, see the license of this crate)";
const RUST_CODE: &str = "code from the Rust project (MIT OR Apache-2.0)";
const SUN: &str = "functions from Sun's math library";

const FREETYPE: &str = "code that skrifa holds, ported from FreeType (FreeType License), \
                        https://github.com/freetype/freetype";

// The kept texts of ported code, in `packaging/licenses/`:
// - freetype.txt: freetype/freetype VER-2-13-2, `docs/FTL.TXT`, under the two sentences it asks for.
//   skrifa cites commit 5761778 of FreeType 2.13.2, whose files say "Copyright (C) 1996-2023".
// - zmij-cpp.txt: vitaut/zmij b32688a, `LICENSE`, the commit the README of the port names
// - paperjs.txt: paperjs/paper.js 0deddeb, `LICENSE.txt`, the commit lyon_geom names
// - cu2qu.txt: fonttools/fonttools 3b9a73f, the head of `Lib/fontTools/cu2qu/cu2qu.py`, the commit
//   kurbo names; the text of Apache-2.0 is in the output with the crates that have it
// - font-kit.txt: servo/font-kit v0.14.3, the head of `src/matching.rs` and `LICENSE-MIT`
// - libwebp.txt: webmproject/libwebp e4f7a9f, `COPYING`, a commit image-webp names

/// Found by a look through the sources of the linked crates for notices of others than their
/// authors. A new version of one of them asks for that look again.
const PARTS: &[Part] = &[
    excerpt_of("arrayvec", "0.7.9", "src/char.rs", ("Copyright 2012-2016", RUST_HEAD_END), RUST_CODE),
    excerpt_of("chrono", "0.4.45", "src/time_delta.rs", ("Copyright 2012-2014", RUST_HEAD_END), RUST_CODE),
    excerpt_of(
        "chrono",
        "0.4.45",
        "src/offset/local/windows.rs",
        ("Copyright 2012-2014", RUST_HEAD_END),
        RUST_CODE,
    ),
    excerpt_of(
        "chrono",
        "0.4.45",
        "src/format/parse.rs",
        ("This is a part of Chrono", "See README.md and LICENSE.txt"),
        "date and time parsing, in part by John Nagle (MIT OR Apache-2.0)",
    ),
    excerpt_of(
        "cursor-icon",
        "1.2.0",
        "src/lib.rs",
        ("This file contains a portion of the CSS", "END OF W3C SHORT NOTICE"),
        "the cursor names, from the CSS specification of the W3C (W3C Software License)",
    ),
    excerpt_of("flate2", "1.1.11", "src/bufreader.rs", ("Copyright 2013", RUST_HEAD_END), RUST_CODE),
    kept(
        "fontdb",
        "0.23.0",
        "font-kit.txt",
        "the font matching, from font-kit (MIT OR Apache-2.0), https://github.com/servo/font-kit",
    ),
    excerpt_of(
        "futures-channel",
        "0.3.34",
        "src/mpsc/queue.rs",
        ("Copyright (c) 2010-2011 Dmitry Vyukov", "policies, either expressed or implied, of Dmitry Vyukov."),
        "the message queue, by Dmitry Vyukov (BSD-2-Clause)",
    ),
    whole("glam", "0.25.0", "ATTRIBUTION.md", "maths ported from DirectXMath, Realtime Math and GLM (MIT)"),
    whole(
        "harfrust",
        "0.3.2",
        "scripts/ms-use/COPYING",
        "data of the shaping table for the Universal Shaping Engine, by Microsoft (MIT)",
    ),
    whole("iced_core", "0.14.0", "src/layout/DRUID_LICENSE", "the flex layout, from Druid (Apache-2.0)"),
    excerpt_of(
        "iced_core",
        "0.14.0",
        "src/layout/flex.rs",
        ("This code is heavily inspired", "limitations under the License."),
        "the flex layout, from Druid: its copyright line",
    ),
    excerpt_of(
        "icu_provider",
        "2.4.0",
        "src/marker.rs",
        ("This code is adapted from https://github.com/rust-lang/rustc-hash", RUST_HEAD_END),
        "a hash function from rustc-hash (MIT OR Apache-2.0)",
    ),
    kept(
        "image-webp",
        "0.2.4",
        "libwebp.txt",
        "code ported from libwebp (BSD-3-Clause), https://github.com/webmproject/libwebp",
    ),
    kept(
        "kurbo",
        "0.10.4",
        "cu2qu.txt",
        "curve functions ported from cu2qu of fontTools (Apache-2.0), \
         https://github.com/fonttools/fonttools",
    ),
    excerpt_of("libm", "0.2.16", "src/math/acos.rs", ("Copyright (C) 1993 by Sun", "is preserved."), SUN),
    excerpt_of("libm", "0.2.16", "src/math/exp.rs", ("Copyright (C) 2004 by Sun", "is preserved."), SUN),
    excerpt_of(
        "libm",
        "0.2.16",
        "src/math/exp2.rs",
        ("Copyright (c) 2005 David Schultz", "SUCH DAMAGE."),
        "exp2, from FreeBSD (BSD-2-Clause)",
    ),
    excerpt_of(
        "libm",
        "0.2.16",
        "src/math/cbrt.rs",
        ("origin: core-math", "Ported to Rust"),
        "cbrt, from CORE-MATH (MIT)",
    ),
    kept(
        "lyon_geom",
        "1.0.20",
        "paperjs.txt",
        "curve intersections ported from paper.js (MIT), https://github.com/paperjs/paper.js",
    ),
    excerpt_of(
        "minisign-verify",
        "0.3.2",
        "src/crypto/cryptoutil.rs",
        ("Copyright 2012-2013", RUST_HEAD_END),
        RUST_CODE,
    ),
    whole(
        "regex-syntax",
        "0.8.12",
        "src/unicode_tables/LICENSE-UNICODE",
        "the Unicode tables (Unicode data files license)",
    ),
    kept("skrifa", "0.37.0", "freetype.txt", FREETYPE),
    kept("skrifa", "0.44.0", "freetype.txt", FREETYPE),
    excerpt_of("socket2", "0.6.5", "src/lib.rs", ("Copyright 2015", RUST_HEAD_END), RUST_CODE),
    excerpt_of("tiny-skia", "0.11.4", "src/alpha_runs.rs", (ANDROID, SKIA_HEAD_END), SKIA),
    excerpt_of("tiny-skia", "0.11.4", "src/edge_clipper.rs", (ANDROID, SKIA_HEAD_END), SKIA),
    excerpt_of("tiny-skia", "0.11.4", "src/scan/hairline_aa.rs", (ANDROID, SKIA_HEAD_END), SKIA),
    excerpt_of("tiny-skia-path", "0.11.4", "src/floating_point.rs", (ANDROID, SKIA_HEAD_END), SKIA),
    excerpt_of("tiny-skia-path", "0.11.4", "src/stroker.rs", (ANDROID, SKIA_HEAD_END), SKIA),
    excerpt_of(
        "unicode-bidi",
        "0.3.18",
        "src/utf16.rs",
        ("Copyright 2023 The Mozilla Foundation", RUST_HEAD_END),
        "UTF-16 text, by the Mozilla Foundation (MIT OR Apache-2.0)",
    ),
    excerpt_of("unicode-script", "0.5.9", "src/tables.rs", ("Copyright 2012-2018", RUST_HEAD_END), RUST_CODE),
    excerpt_of(
        "winit",
        "0.30.13",
        "src/keyboard.rs",
        ("This file contains a substantial portion", "END OF W3C SHORT NOTICE"),
        "the key names, from the UI Events specification of the W3C (W3C Software License)",
    ),
    kept(
        "zmij",
        "1.0.23",
        "zmij-cpp.txt",
        "a line-by-line port of the C++ zmij (MIT), https://github.com/vitaut/zmij",
    ),
];

/// A license-named file that is not printed: crate, version, path, and why its code or data is
/// not in the exe.
type LeftOut = (&'static str, &'static str, &'static str, &'static str);

const LEFT_OUT: &[LeftOut] = &[
    ("cosmic-text", "0.15.0", "fonts/FiraMono-LICENSE", "no font of this crate is in the exe"),
    ("cosmic-text", "0.15.0", "fonts/Inter-LICENSE", "no font of this crate is in the exe"),
    ("cosmic-text", "0.15.0", "fonts/NotoSans-LICENSE", "no font of this crate is in the exe"),
    ("fontdb", "0.23.0", "tests/fonts/LICENSE.txt", "a font of its tests"),
    ("tracing-core", "0.1.36", "src/spin/LICENSE", "only without the std feature, which is on"),
    ("ttf-parser", "0.25.1", "tests/fonts/colr_1_LICENSE", "a font of its tests"),
    ("winit", "0.30.13", "docs/res/ATTRIBUTION.md", "pictures of its documentation"),
];

/// Words that a license or a notice goes by, anywhere in a file name.
const NOTICE_WORDS: &[&str] =
    &["license", "licence", "copying", "copyright", "notice", "attribution"];

/// The channel of the toolchain file has to be the one the tables of the standard library are for.
fn check_toolchain(toml: &str) -> Result<(), String> {
    let channel = toml.lines().find_map(|line| {
        let value = line.trim().strip_prefix("channel")?.trim_start().strip_prefix('=')?;
        Some(value.trim().trim_matches('"'))
    });
    match channel {
        Some(STD_CHANNEL) => Ok(()),
        Some(other) => Err(format!(
            "rust-toolchain.toml dùng Rust {other}, còn STD_TEXT và STD_PARTS được lập cho \
             {STD_CHANNEL}. Xem lại thư viện chuẩn của bản mới (library/Cargo.lock và \
             COPYRIGHT-library.html) rồi sửa các bảng và STD_CHANNEL."
        )),
        None => Err("Không đọc được channel trong rust-toolchain.toml.".to_string()),
    }
}

/// What is wrong with a row of a table that was made for one version of a crate, if anything.
fn version_problem(packages: &[Package], table: &str, name: &str, version: &str) -> Option<String> {
    if packages.iter().any(|package| package.name == name && package.version == version) {
        return None;
    }
    let linked: Vec<&str> = packages
        .iter()
        .filter(|package| package.name == name)
        .map(|package| package.version.as_str())
        .collect();
    Some(if linked.is_empty() {
        format!("Bảng {table} có dòng không crate nào dùng nữa, hãy xóa: {name} {version}.")
    } else {
        format!(
            "{name} giờ là {}, còn bảng {table} được lập cho {version}: xem lại văn bản của dự án \
             gốc rồi sửa bảng.",
            linked.join(", ")
        )
    })
}

/// The `candidates` that are linked beside the version a table was made for: they have not been
/// looked at. A version that replaced that one is told by `version_problem`.
fn other_versions<'a>(
    candidates: impl IntoIterator<Item = &'a Package>,
    packages: &[Package],
    table: &str,
    rows: &[(&str, &str)],
) -> Vec<String> {
    candidates
        .into_iter()
        .filter_map(|package| {
            let made_for: BTreeSet<&str> = rows
                .iter()
                .filter(|(name, _)| *name == package.name)
                .map(|(_, version)| *version)
                .collect();
            let also_linked = packages
                .iter()
                .any(|p| p.name == package.name && made_for.contains(p.version.as_str()));
            (also_linked && !made_for.contains(package.version.as_str())).then(|| {
                format!(
                    "{} {} cũng được link, còn bảng {table} chỉ được lập cho {}: xem lại bản đó rồi \
                     sửa bảng.",
                    package.name,
                    package.version,
                    made_for.into_iter().collect::<Vec<_>>().join(", ")
                )
            })
        })
        .collect()
}

fn check_fonts(packages: &[Package], fonts: &[Font]) -> Result<(), String> {
    let rows: Vec<(&str, &str)> = fonts.iter().filter_map(|font| font.from).collect();
    let mut problems: Vec<String> = rows
        .iter()
        .filter_map(|(name, version)| version_problem(packages, "FONTS", name, version))
        .collect();
    problems.extend(other_versions(packages, packages, "FONTS", &rows));
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" "))
    }
}

/// Texts in the order they come in, each once: those that differ in white space only are one.
struct Texts<T> {
    groups: Vec<(String, Vec<T>)>,
    place: BTreeMap<String, usize>,
}

impl<T> Texts<T> {
    fn new() -> Self {
        Self { groups: Vec::new(), place: BTreeMap::new() }
    }

    /// Those that have `text`.
    fn users_of(&mut self, text: String) -> &mut Vec<T> {
        let folded = text.split_whitespace().collect::<Vec<_>>().join(" ");
        let at = *self.place.entry(folded).or_insert_with(|| {
            self.groups.push((text, Vec::new()));
            self.groups.len() - 1
        });
        &mut self.groups[at].1
    }
}

/// The lines from the first one that contains `first` to the next one that contains `last`.
fn excerpt(text: &str, first: &str, last: &str) -> Result<String, String> {
    let lines: Vec<&str> = text.lines().collect();
    let start = lines
        .iter()
        .position(|line| line.contains(first))
        .ok_or_else(|| format!("không có dòng nào chứa {first:?}"))?;
    let length = lines[start..]
        .iter()
        .position(|line| line.contains(last))
        .ok_or_else(|| format!("không có dòng nào sau đó chứa {last:?}"))?;
    Ok(lines[start..=start + length].join("\n"))
}

/// The notices of the parts, each text once, with the crates and parts it is for.
fn part_texts(
    packages: &[Package],
    parts: &[Part],
    kept_dir: &Path,
) -> Result<Vec<(String, Vec<String>)>, String> {
    let mut texts = Texts::new();
    let mut problems = Vec::new();
    for part in parts {
        let Part { package: name, version, file, kept, lines, what } = part;
        let package = packages.iter().find(|p| p.name == *name && p.version == *version);
        let Some(package) = package else {
            problems.extend(version_problem(packages, "PARTS", name, version));
            continue;
        };
        let folder = if *kept { kept_dir } else { package.folder.as_path() };
        let mut text = read_text(&folder.join(file))?;
        if let Some((first, last)) = lines {
            match excerpt(&text, first, last) {
                Ok(found) => text = found,
                Err(why) => problems.push(format!("{name} {version}, {file}: {why}.")),
            }
        }
        // A kept text has no file in the package to point at.
        let at = if *kept { String::new() } else { format!(" ({file})") };
        texts.users_of(text).push(format!("{name} {version}, part: {what}{at}"));
    }
    let rows: Vec<(&str, &str)> = parts.iter().map(|part| (part.package, part.version)).collect();
    problems.extend(other_versions(packages, packages, "PARTS", &rows));
    if problems.is_empty() {
        Ok(texts.groups)
    } else {
        Err(problems.join(" "))
    }
}

/// Every file below `folder`, however deep.
fn files_below(folder: &Path) -> Result<Vec<PathBuf>, String> {
    let failed = |err| format!("Không thể đọc thư mục {}: {err}", folder.display());
    let mut waiting = vec![folder.to_path_buf()];
    let mut files = Vec::new();
    while let Some(here) = waiting.pop() {
        for entry in fs::read_dir(&here).map_err(failed)? {
            let entry = entry.map_err(failed)?;
            // A link is not followed, so the walk ends.
            if entry.file_type().map_err(failed)?.is_dir() {
                waiting.push(entry.path());
            } else {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

/// Every file named like a license or a notice, anywhere in a package, has to be printed with the
/// crate or in a table: as a part of it, or with a reason to leave it out.
fn check_notice_files(
    packages: &[Package],
    parts: &[Part],
    left_out: &[LeftOut],
) -> Result<(), String> {
    let mut problems = Vec::new();
    let mut strays = Vec::new();
    for package in packages {
        let taken = license_files(package)?;
        for file in files_below(&package.folder)? {
            let file_name = file.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            // Code, such as `license.rs`, is not a notice.
            if file_name.ends_with(".rs")
                || !NOTICE_WORDS.iter().any(|word| file_name.contains(word))
                || taken.contains(&file)
            {
                continue;
            }
            let path = file.strip_prefix(&package.folder).unwrap_or(&file);
            let path = path.to_string_lossy().replace('\\', "/");
            let this = |name: &str, version: &str, listed: &str| {
                name == package.name && version == package.version && listed == path
            };
            if !parts.iter().any(|part| !part.kept && this(part.package, part.version, part.file))
                && !left_out.iter().any(|(name, version, listed, _)| this(name, version, listed))
            {
                strays.push(format!("{} {}: {path}", package.name, package.version));
            }
        }
    }
    for (name, version, path, _) in left_out {
        let package = packages.iter().find(|p| p.name == *name && p.version == *version);
        match package {
            None => problems.extend(version_problem(packages, "LEFT_OUT", name, version)),
            Some(package) if !package.folder.join(path).is_file() => problems.push(format!(
                "Bảng LEFT_OUT nêu {name} {version}: {path}, nhưng package không có tệp đó."
            )),
            Some(_) => {}
        }
    }
    if !strays.is_empty() {
        problems.push(format!(
            "Có tệp giấy phép hoặc thông báo chưa được xét: {}. Thêm vào bảng PARTS để in ra, hoặc \
             vào bảng LEFT_OUT kèm lý do.",
            strays.join(", ")
        ));
    }
    if problems.is_empty() {
        Ok(())
    } else {
        Err(problems.join(" "))
    }
}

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
/// A crate without a text, and a row of `upstream` that no crate needs or that was made for another
/// version, are errors.
fn group_texts<'a>(
    packages: &'a [Package],
    upstream: &[(&str, &str, &str)],
    upstream_dir: &Path,
) -> Result<Vec<(String, Vec<&'a Package>)>, String> {
    let mut groups = Texts::new();
    let mut used = BTreeSet::new();
    let mut missing = Vec::new();
    let mut without_text = Vec::new();
    for package in packages {
        let mut texts = Vec::new();
        for file in license_files(package)? {
            texts.push(read_text(&file)?);
        }
        texts.retain(|text| !text.is_empty());
        if texts.is_empty() {
            let row = upstream
                .iter()
                .position(|(name, version, _)| *name == package.name && *version == package.version);
            match row {
                Some(row) => {
                    used.insert(row);
                    texts.push(read_text(&upstream_dir.join(upstream[row].2))?);
                }
                // A row for another version of it is reported below.
                None if upstream.iter().any(|(name, ..)| *name == package.name) => {
                    without_text.push(package);
                }
                None => missing.push(format!("{} {}", package.name, package.version)),
            }
        }
        for text in texts {
            let users: &mut Vec<&Package> = groups.users_of(text);
            if !users.last().is_some_and(|last| std::ptr::eq(*last, package)) {
                users.push(package);
            }
        }
    }

    let rows: Vec<(&str, &str)> =
        upstream.iter().map(|(name, version, _)| (*name, *version)).collect();
    let mut problems = other_versions(without_text, packages, "UPSTREAM", &rows);
    if !missing.is_empty() {
        problems.push(format!(
            "Không có văn bản giấy phép cho: {}. Thêm văn bản của dự án gốc vào {UPSTREAM_DIR}/ và một dòng vào bảng UPSTREAM.",
            missing.join(", ")
        ));
    }
    for (row, (name, version, _)) in upstream.iter().enumerate() {
        if used.contains(&row) {
            continue;
        }
        problems.push(version_problem(packages, "UPSTREAM", name, version).unwrap_or_else(|| {
            format!("Bảng UPSTREAM có dòng không còn cần nữa, hãy xóa: {name} {version}.")
        }));
    }
    if problems.is_empty() {
        Ok(groups.groups)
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
    check_toolchain(&read_text(&root.join("rust-toolchain.toml"))?)?;
    let packages = linked_packages(&cargo_metadata(root)?)?;
    check_fonts(&packages, FONTS)?;
    // Before the look for stray files: a new version is told as such.
    let parts = part_texts(&packages, PARTS, &root.join(UPSTREAM_DIR))?;
    check_notice_files(&packages, PARTS, LEFT_OUT)?;
    let upstream_dir = root.join(UPSTREAM_DIR);
    let mut out = format!(
        "{TITLE}\n\n\
         GitHub Contribution Filler has a license of its own. It also holds the work of\n\
         others, which stays under the licenses below.\n\
         The list may name a few crates that Cargo resolves for other systems.\n\n\
         `cargo xtask licenses` makes this file; do not edit it by hand.\n"
    );

    heading(&mut out, "Fonts");
    for Font { name, license, source, file, .. } in FONTS {
        let text = read_text(&root.join(file))?;
        block(&mut out, &[format!("{name} ({license}), {source}")], &text);
    }

    heading(&mut out, "The Rust standard library");
    block(
        &mut out,
        &["The Rust standard library, The Rust Project Contributors (MIT OR Apache-2.0), \
           https://github.com/rust-lang/rust"
            .to_string()],
        &read_text(&upstream_dir.join(STD_TEXT))?,
    );
    for (owner, file) in STD_PARTS {
        block(&mut out, &[owner.to_string()], &read_text(&upstream_dir.join(file))?);
    }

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

    heading(&mut out, "Parts of crates that come from somewhere else");
    out.push_str("\nEach text below names the crate it is part of and says what part it is.\n");
    for (text, owners) in parts {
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

        let groups = group_texts(&packages, &[("bare", "1.0.0", "project.txt")], tmp.path()).expect("texts");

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
        let table = [("gone", "1.0.0", "project.txt"), ("ships-now", "1.0.0", "project.txt")];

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
    fn a_second_version_of_a_crate_in_a_table_is_not_passed_over() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("project.txt"), "words").expect("write");
        let first = folder(tmp.path(), "bare", &[("src/lib.rs", b"// Copyright A")]);
        let mut second = first.clone();
        second.version = "2.0.0".to_string();
        let packages = [first, second];

        let upstream = group_texts(&packages, &[("bare", "1.0.0", "project.txt")], tmp.path())
            .expect_err("a crate without a text");
        let parts = part_texts(&packages, &[whole("bare", "1.0.0", "src/lib.rs", "a part")], tmp.path())
            .expect_err("a crate that was not looked at");
        let font = Font {
            name: "Icons",
            license: "OFL-1.1",
            source: "",
            file: "icons.txt",
            from: Some(("bare", "1.0.0")),
        };
        let fonts = check_fonts(&packages, &[font]).expect_err("glyphs that were not looked at");

        for err in [upstream, parts, fonts] {
            assert!(err.contains("bare") && err.contains("2.0.0") && err.contains("1.0.0"), "{err}");
        }
    }

    #[test]
    fn a_text_of_an_upstream_project_is_for_one_version() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("project.txt"), "words").expect("write");
        let packages = [folder(tmp.path(), "bare", &[])];

        let err = group_texts(&packages, &[("bare", "0.9.0", "project.txt")], tmp.path())
            .expect_err("another version");

        assert!(err.contains("bare") && err.contains("1.0.0") && err.contains("0.9.0"), "{err}");
    }

    fn part(package: &'static str, file: &'static str, lines: Option<(&'static str, &'static str)>) -> Part {
        Part { package, version: "1.0.0", file, kept: false, lines, what: "the borrowed part" }
    }

    #[test]
    fn a_part_is_printed_under_its_crate_with_what_it_is() {
        let tmp = TempDir::new().expect("temp dir");
        let source = b"code\r\n// Copyright A\r\n// terms\r\n// end of it\r\nmore code\r\n// Copyright A again\r\n";
        let packages = [
            folder(tmp.path(), "one", &[("src/unicode/LICENSE-DATA", b"data words\n")]),
            folder(tmp.path(), "two", &[("src/queue.rs", source)]),
        ];
        let parts = [
            part("one", "src/unicode/LICENSE-DATA", None),
            part("two", "src/queue.rs", Some(("Copyright A", "end of it"))),
        ];

        let texts = part_texts(&packages, &parts, tmp.path()).expect("parts");

        assert_eq!(
            texts,
            [
                (
                    "data words".to_string(),
                    vec!["one 1.0.0, part: the borrowed part (src/unicode/LICENSE-DATA)".to_string()]
                ),
                (
                    "// Copyright A\n// terms\n// end of it".to_string(),
                    vec!["two 1.0.0, part: the borrowed part (src/queue.rs)".to_string()]
                ),
            ]
        );
    }

    #[test]
    fn a_part_can_take_its_text_from_the_kept_folder() {
        let tmp = TempDir::new().expect("temp dir");
        fs::write(tmp.path().join("origin.txt"), "Copyright B\r\nterms\r\n").expect("write");
        let packages = [folder(tmp.path(), "port", &[("origin.txt", b"not this one")])];
        let parts = [kept("port", "1.0.0", "origin.txt", "ported from elsewhere")];

        let texts = part_texts(&packages, &parts, tmp.path()).expect("parts");

        // The line names no file: there is none in the package to look at.
        let owner = "port 1.0.0, part: ported from elsewhere".to_string();
        assert_eq!(texts, [("Copyright B\nterms".to_string(), vec![owner])]);
    }

    #[test]
    fn a_kept_text_does_not_cover_a_file_of_the_package() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(tmp.path(), "port", &[("x/NOTICE", b"words")])];
        let parts = [kept("port", "1.0.0", "x/NOTICE", "ported from elsewhere")];

        let err = check_notice_files(&packages, &parts, &[]).expect_err("stray");

        assert!(err.contains("port 1.0.0: x/NOTICE"), "{err}");
    }

    #[test]
    fn a_part_that_is_no_longer_as_the_table_says_is_an_error() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(tmp.path(), "one", &[("src/a.rs", b"// Copyright A\n// end\n")])];
        let refused = |part: Part| part_texts(&packages, &[part], tmp.path()).expect_err("refused");

        let other_version = refused(Part { version: "0.9.0", ..part("one", "src/a.rs", None) });
        assert!(other_version.contains("1.0.0") && other_version.contains("0.9.0"), "{other_version}");
        assert!(refused(part("gone", "src/a.rs", None)).contains("gone"));
        assert!(refused(part("one", "src/b.rs", None)).contains("b.rs"));
        let no_first = refused(part("one", "src/a.rs", Some(("Copyright B", "end"))));
        assert!(no_first.contains("Copyright B"), "{no_first}");
        let no_last = refused(part("one", "src/a.rs", Some(("Copyright A", "the close"))));
        assert!(no_last.contains("the close"), "{no_last}");
    }

    #[test]
    fn a_license_named_file_that_is_neither_taken_nor_left_out_is_an_error_that_names_it() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(
            tmp.path(),
            "one",
            &[
                ("LICENSE", b"own"),
                ("src/data/LICENSE-DATA", b"data"),
                ("src/deep/er/Third_Party_Notices.txt", b"notices"),
                ("x/COPYING", b"copying"),
                ("x/about-licence.md", b"licence"),
                ("x/copyright", b"copyright"),
                ("x/Attribution.md", b"attribution"),
                ("src/license.rs", b"code"),
                ("x/readme.md", b"readme"),
            ],
        )];

        let err = check_notice_files(&packages, &[], &[]).expect_err("strays");

        for named in [
            "src/data/LICENSE-DATA",
            "src/deep/er/Third_Party_Notices.txt",
            "x/COPYING",
            "x/about-licence.md",
            "x/copyright",
            "x/Attribution.md",
        ] {
            assert!(err.contains(&format!("one 1.0.0: {named}")), "{named}: {err}");
        }
        assert!(!err.contains("license.rs") && !err.contains("readme") && !err.contains(": LICENSE"), "{err}");
    }

    #[test]
    fn a_file_that_a_table_names_is_not_a_stray_one() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(
            tmp.path(),
            "one",
            &[("src/LICENSE-DATA", b"data"), ("tests/LICENSE", b"test font")],
        )];
        let parts = [part("one", "src/LICENSE-DATA", None)];
        let left_out = [("one", "1.0.0", "tests/LICENSE", "a font of its tests")];

        check_notice_files(&packages, &parts, &left_out).expect("all of them named");
    }

    #[test]
    fn a_left_out_entry_that_does_not_fit_any_more_is_an_error() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(tmp.path(), "one", &[("tests/LICENSE", b"test font")])];
        let refused = |entry: LeftOut| {
            check_notice_files(&packages, &[], &[("one", "1.0.0", "tests/LICENSE", "tests"), entry])
                .expect_err("refused")
        };

        assert!(refused(("gone", "1.0.0", "x/NOTICE", "why")).contains("gone"));
        assert!(refused(("one", "1.0.0", "x/NOTICE", "why")).contains("x/NOTICE"));
        let other_version = refused(("one", "0.9.0", "tests/LICENSE", "why"));
        assert!(other_version.contains("0.9.0"), "{other_version}");
    }

    #[test]
    fn a_font_of_a_crate_is_for_one_version() {
        let tmp = TempDir::new().expect("temp dir");
        let packages = [folder(tmp.path(), "toolkit", &[])];
        let font = |from| {
            [Font { name: "Icons", license: "OFL-1.1", source: "", file: "icons.txt", from }]
        };

        check_fonts(&packages, &font(None)).expect("no crate behind it");
        check_fonts(&packages, &font(Some(("toolkit", "1.0.0")))).expect("that version");
        let err = check_fonts(&packages, &font(Some(("toolkit", "0.9.0")))).expect_err("another");
        assert!(err.contains("toolkit") && err.contains("0.9.0") && err.contains("1.0.0"), "{err}");
    }

    #[test]
    fn another_toolchain_asks_for_a_new_look_at_the_standard_library() {
        let toml = |channel: &str| format!("[toolchain]\nchannel = \"{channel}\"\nprofile = \"minimal\"\n");
        let here = fs::read_to_string(workspace().join("rust-toolchain.toml")).expect("toolchain file");

        check_toolchain(&here).expect("the toolchain of this repository");
        let err = check_toolchain(&toml("9.9.9")).expect_err("another toolchain");
        assert!(err.contains("9.9.9"), "{err}");
        assert!(check_toolchain("[toolchain]\n").is_err(), "no channel");
    }

    #[test]
    fn the_text_holds_the_notices_of_what_crates_and_the_standard_library_borrow() {
        let text = render(&workspace()).expect("the licenses can be collected");

        for expected in [
            "The list may name a few crates that Cargo resolves for other systems.",
            // The fonts iced brings.
            "Iced-Icons, with icons from Font Awesome by Dave Gandy",
            "Copyright Dave Gandy 2016. All rights reserved.",
            // Parts inside crates.
            "Copyright \u{a9} 1991-2018 Unicode, Inc.",
            "Copyright (c) 2010-2011 Dmitry Vyukov. All rights reserved.",
            "Copyright 2018 The xi-editor Authors, H\u{e9}ctor Ram\u{f3}n",
            "iced_core 0.14.0, part:",
            "Copyright (c) Microsoft Corporation.",
            "Copyright (c) 2018 Nicholas Frechette",
            "Copyright \u{a9} 2018 W3C",
            "Copyright \u{a9} 2017 W3C",
            "Copyright 2006 The Android Open Source Project",
            "Copyright (c) 2005 David Schultz",
            "Portions copyright (c) 2015, John Nagle.",
            "Copyright 2023 The Mozilla Foundation.",
            // What the standard library brings.
            "- hashbrown 0.17.1 ",
            "Copyright (c) 2016 Amanieu d'Antras",
            "- rustc-demangle 0.1.28 ",
            "- cfg-if 1.0.4 ",
            "- compiler_builtins 0.1.160",
            "Copyright \u{a9} 1991-2024 Unicode, Inc.",
            "Copyright 2019 The Crossbeam Project Developers",
            // Code that crates hold ported from another project.
            "skrifa 0.37.0, part:",
            "skrifa 0.44.0, part:",
            "Portions of this software are copyright \u{a9} 1996-2023 The FreeType",
            "The software is based in part of the work of the FreeType Team.",
            "The FreeType Project LICENSE",
            "Copyright (c) 2025 Victor Zverovich",
            "Copyright (c) 2011 - 2016, Juerg Lehni & Jonathan Puckey",
            "Copyright 2015 Google Inc. All Rights Reserved.",
            "Copyright \u{a9} 2018 The Pathfinder Project Developers.",
            "Copyright (c) 2010, Google Inc. All rights reserved.",
        ] {
            assert!(text.contains(expected), "missing {expected:?}");
        }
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
