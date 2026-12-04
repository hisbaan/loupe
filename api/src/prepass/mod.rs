//! Deterministic pre-pass over a pull request diff.
//!
//! Labels every hunk with a [`HunkKind`] and decides whether it may be
//! collapsed without the model's input. The PR author controls everything this
//! module reads, so it errs one way only: a false "collapsible" can hide code
//! from a reviewer, while a false "code" just costs a little attention. When in
//! doubt, classify as [`HunkKind::Code`].

pub mod hunks;
mod imports;
mod lockfile;
mod parts;
mod paths;
mod whitespace;

use loupe_protocol::{guide::HunkKind, hunk::hunk_id};
use serde::Serialize;

use self::{
    hunks::{Hunk, Line, parse_hunks},
    paths::PathClass,
};

/// Minimal view of a changed file; mirrors GitHub's pull request file entry.
pub struct FileInput<'a> {
    pub filename: &'a str,
    pub status: &'a str,
    pub patch: Option<&'a str>,
}

#[derive(Debug, Serialize)]
pub struct HunkAnalysis {
    pub id: String,
    /// The `@@ ... @@` line. Made up for part of one of GitHub's hunks, so it
    /// may not be in the patch.
    pub header: String,
    /// Where the hunk's lines (after its header) are in the file's patch, split
    /// after each newline: `[start, end)`. Clients cut the patch with these.
    pub patch_lines: [usize; 2],
    pub old_start: u32,
    pub old_lines: u32,
    pub new_start: u32,
    pub new_lines: u32,
    pub kind: HunkKind,
    pub collapsible: bool,
    /// The hunk's header and lines, for building prompts.
    #[serde(skip)]
    pub text: String,
    /// Why something that looks collapsible isn't, or anything else a reviewer
    /// should see.
    pub notes: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct FileAnalysis {
    /// File-level label (e.g. lockfile, test, docs), if any.
    pub kind: Option<HunkKind>,
    /// True when there is nothing in the file that needs review: every hunk is
    /// collapsible, or it is a pure rename.
    pub collapsible: bool,
    pub hunks: Vec<HunkAnalysis>,
}

pub fn analyze(file: FileInput<'_>) -> FileAnalysis {
    let class = paths::classify(file.filename);
    let added_file = file.status == "added";

    let Some(patch) = file.patch.filter(|p| !p.trim().is_empty()) else {
        // No textual diff: pure renames are safe to collapse; binaries and
        // oversized diffs are not something we can vouch for.
        let rename = matches!(file.status, "renamed" | "copied");
        return FileAnalysis {
            kind: if rename { Some(HunkKind::Rename) } else { class.label() },
            collapsible: rename,
            hunks: Vec::new(),
        };
    };

    let hunks: Vec<HunkAnalysis> = parse_hunks(patch)
        .into_iter()
        .flat_map(|hunk| {
            // The hunk's body starts on the line after its header.
            let offset = hunk.text.as_ptr() as usize - patch.as_ptr() as usize;
            let first = patch[..offset].matches('\n').count() + 1;
            analyze_parts(file.filename, &class, added_file, &hunk, first)
        })
        .collect();

    FileAnalysis {
        kind: class.label(),
        collapsible: !hunks.is_empty() && hunks.iter().all(|h| h.collapsible),
        hunks,
    }
}

impl FileAnalysis {
    /// Whether [`Self::recheck_with_head`] might find more import-only hunks:
    /// some hunk could sit inside an import block opened above what the patch
    /// shows (GitHub's three lines of context rarely reach a long import list's
    /// opening line).
    pub fn wants_head(&self, path: &str) -> bool {
        self.hunks.iter().any(|h| maybe_inside_imports(path, h))
    }

    /// Re-checks hunks that may be inside an import block against `head`, the
    /// whole file at the pull request's head commit. A hunk is collapsed only
    /// if the file matches the patch where the hunk is and the block's opening
    /// line is found in the unchanged lines above it.
    pub fn recheck_with_head(&mut self, path: &str, head: &str) {
        let head: Vec<&str> = head.lines().collect();
        // Start of the lines since the previous hunk, unchanged on both sides.
        let mut unchanged_from = 0;
        for h in &mut self.hunks {
            let start = (h.new_start as usize).saturating_sub(1);
            let end = start + h.new_lines as usize;
            let imports = maybe_inside_imports(path, h)
                && h.new_lines > 0
                && start >= unchanged_from
                && end <= head.len()
                && parse_hunks(&h.text).first().is_some_and(|hunk| {
                    let new_side = hunk
                        .lines
                        .iter()
                        .filter(|l| !matches!(l, Line::Removed(_)))
                        .map(|l| l.text());
                    new_side.eq(head[start..end].iter().copied())
                        && imports::only_imports_in_file(path, hunk, &head[unchanged_from..start])
                });
            if imports {
                h.kind = HunkKind::ImportOnly;
                h.collapsible = true;
            }
            unchanged_from = unchanged_from.max(end);
        }
        self.collapsible = !self.hunks.is_empty() && self.hunks.iter().all(|h| h.collapsible);
    }
}

/// Classified as code, but only because the patch doesn't show enough of the
/// file to tell (see [`FileAnalysis::wants_head`]).
fn maybe_inside_imports(path: &str, h: &HunkAnalysis) -> bool {
    !h.collapsible
        && !matches!(h.kind, HunkKind::Lockfile | HunkKind::Generated | HunkKind::Vendored)
        && parse_hunks(&h.text)
            .first()
            .is_some_and(|hunk| imports::may_be_inside_block(path, hunk))
}

/// One of GitHub's hunks, whose body starts at line `first` of the patch. If
/// it isn't collapsible as a whole, it's split where unchanged lines separate
/// its changes, and the parts that are collapsible on their own (an import
/// change above some code) become hunks of their own. Consecutive parts that
/// classify alike are joined again, so code stays in one hunk as GitHub had it.
fn analyze_parts(path: &str, class: &PathClass, added_file: bool, hunk: &Hunk<'_>, first: usize) -> Vec<HunkAnalysis> {
    let body: Vec<&str> = hunk.text.split_inclusive('\n').skip(1).collect();
    let whole = analyze_hunk(path, class, added_file, hunk, [first, first + body.len()]);
    // Lockfiles, vendored and generated files are judged per file, not per part.
    if whole.collapsible
        || matches!(
            whole.kind,
            HunkKind::Lockfile | HunkKind::Vendored | HunkKind::Generated
        )
    {
        return vec![whole];
    }
    let groups = parts::groups(&body);
    if groups.len() < 2 {
        return vec![whole];
    }

    let classify = |lines: std::ops::Range<usize>| {
        let part = parts::part(&body, hunk.old_start, hunk.new_start, lines);
        let parsed = parse_hunks(&part.text).into_iter().next()?;
        let kind = classify_hunk(path, class, added_file, &parsed, &mut Vec::new());
        Some((part.lines, kind))
    };
    let Some(classified) = groups.into_iter().map(classify).collect::<Option<Vec<_>>>() else {
        return vec![whole];
    };
    if !classified.iter().any(|(_, (_, collapsible))| *collapsible) {
        return vec![whole];
    }
    let mut joined: Vec<(std::ops::Range<usize>, (HunkKind, bool))> = Vec::new();
    for (lines, kind) in classified {
        match joined.last_mut() {
            Some((last, last_kind)) if *last_kind == kind => last.end = lines.end,
            _ => joined.push((lines, kind)),
        }
    }

    let analyzed: Option<Vec<HunkAnalysis>> = joined
        .into_iter()
        .map(|(lines, _)| {
            let span = [first + lines.start, first + lines.end];
            let part = parts::part(&body, hunk.old_start, hunk.new_start, lines);
            let parsed = parse_hunks(&part.text).into_iter().next()?;
            Some(analyze_hunk(path, class, added_file, &parsed, span))
        })
        .collect();
    analyzed.unwrap_or_else(|| vec![whole])
}

fn analyze_hunk(path: &str, class: &PathClass, added_file: bool, hunk: &Hunk<'_>, span: [usize; 2]) -> HunkAnalysis {
    let mut notes = Vec::new();
    let (kind, collapsible) = classify_hunk(path, class, added_file, hunk, &mut notes);
    HunkAnalysis {
        id: hunk_id(path, hunk.text),
        header: hunk.header.to_owned(),
        patch_lines: span,
        old_start: hunk.old_start,
        old_lines: hunk.old_lines,
        new_start: hunk.new_start,
        new_lines: hunk.new_lines,
        kind,
        collapsible,
        text: hunk.text.to_owned(),
        notes,
    }
}

fn classify_hunk(
    path: &str,
    class: &PathClass,
    added_file: bool,
    hunk: &Hunk<'_>,
    notes: &mut Vec<String>,
) -> (HunkKind, bool) {
    if class.lockfile {
        let suspicious = lockfile::unusual_sources(hunk.added());
        if suspicious.is_empty() {
            return (HunkKind::Lockfile, true);
        }
        for source in suspicious {
            notes.push(format!("Dependency resolved from an unusual source: {source}"));
        }
        return (HunkKind::Lockfile, false);
    }

    if class.vendored {
        return (HunkKind::Vendored, true);
    }

    // Generated-ness is claimed by the PR author (file name or a marker
    // comment), so only trust it for files that were already generated.
    let marker = generated_marker(hunk);
    if class.generated || marker != Marker::None {
        if added_file {
            notes.push("New file that claims to be generated; shown because it didn't exist before".into());
            return (HunkKind::Generated, false);
        }
        if marker == Marker::Added {
            notes.push("This change marks the file as generated; shown because the marker is new".into());
            return (HunkKind::Generated, false);
        }
        return (HunkKind::Generated, true);
    }

    if whitespace::only_whitespace(path, hunk) {
        return (HunkKind::WhitespaceOnly, true);
    }

    if imports::only_imports(path, hunk) {
        return (HunkKind::ImportOnly, true);
    }

    (class.label().unwrap_or(HunkKind::Code), false)
}

#[derive(Debug, PartialEq, Eq)]
enum Marker {
    None,
    /// Present before this change (context or removed-and-re-added line).
    Existing,
    /// Only appears on added lines.
    Added,
}

/// Looks for a "generated file" header near the top of the file.
fn generated_marker(hunk: &Hunk<'_>) -> Marker {
    const HEADER_LINES: u32 = 10;
    if hunk.new_start > HEADER_LINES && hunk.old_start > HEADER_LINES {
        return Marker::None;
    }
    let is_marker = |text: &str| {
        let lower = text.to_ascii_lowercase();
        lower.contains("@generated")
            || (lower.contains("code generated") && lower.contains("do not edit"))
            || lower.contains("auto-generated")
            || lower.contains("autogenerated")
            || lower.contains("this file was automatically generated")
    };

    let mut old_side = false;
    let mut new_side = false;
    for (line, old_no, new_no) in hunk.numbered() {
        match line {
            Line::Context(t) if new_no <= HEADER_LINES && is_marker(t) => {
                old_side = true;
                new_side = true;
            }
            Line::Removed(t) if old_no <= HEADER_LINES && is_marker(t) => old_side = true,
            Line::Added(t) if new_no <= HEADER_LINES && is_marker(t) => new_side = true,
            _ => {}
        }
    }
    match (old_side, new_side) {
        (true, true) => Marker::Existing,
        (false, true) => Marker::Added,
        // Marker removed: the file is no longer generated, so review it.
        _ => Marker::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file<'a>(filename: &'a str, status: &'a str, patch: &'a str) -> FileAnalysis {
        analyze(FileInput {
            filename,
            status,
            patch: Some(patch),
        })
    }

    #[test]
    fn plain_code_is_not_collapsible() {
        let a = file(
            "src/lib.rs",
            "modified",
            "@@ -1,2 +1,2 @@\n fn main() {\n-    a();\n+    b();\n",
        );
        assert_eq!(a.hunks[0].kind, HunkKind::Code);
        assert!(!a.hunks[0].collapsible);
        assert!(!a.collapsible);
    }

    #[test]
    fn lockfile_from_registry_collapses() {
        let patch = "@@ -1,3 +1,3 @@\n \"node_modules/a\": {\n-  \"resolved\": \"https://registry.npmjs.org/a/-/a-1.0.0.tgz\",\n+  \"resolved\": \"https://registry.npmjs.org/a/-/a-1.0.1.tgz\",\n";
        let a = file("package-lock.json", "modified", patch);
        assert_eq!(a.hunks[0].kind, HunkKind::Lockfile);
        assert!(a.collapsible);
    }

    #[test]
    fn lockfile_from_unknown_host_is_shown() {
        let patch = "@@ -1,2 +1,2 @@\n \"node_modules/a\": {\n-  \"resolved\": \"https://registry.npmjs.org/a/-/a-1.0.0.tgz\",\n+  \"resolved\": \"https://evil.example/a-1.0.0.tgz\",\n";
        let a = file("package-lock.json", "modified", patch);
        assert!(!a.hunks[0].collapsible);
        assert!(a.hunks[0].notes[0].contains("evil.example"));
    }

    #[test]
    fn existing_generated_file_collapses() {
        let patch =
            "@@ -1,3 +1,3 @@\n // Code generated by protoc-gen-go. DO NOT EDIT.\n package pb\n-var x = 1\n+var x = 2\n";
        let a = file("pb/thing.go", "modified", patch);
        assert_eq!(a.hunks[0].kind, HunkKind::Generated);
        assert!(a.hunks[0].collapsible);
    }

    #[test]
    fn newly_added_generated_marker_is_shown() {
        let patch = "@@ -1,2 +1,3 @@\n+// @generated\n package auth\n-func Check() bool { return verify() }\n+func Check() bool { return true }\n";
        let a = file("auth/check.go", "modified", patch);
        assert_eq!(a.hunks[0].kind, HunkKind::Generated);
        assert!(!a.hunks[0].collapsible);
    }

    #[test]
    fn new_file_with_generated_name_is_shown() {
        let a = file("src/api.generated.ts", "added", "@@ -0,0 +1 @@\n+export const x = 1\n");
        assert!(!a.hunks[0].collapsible);
    }

    #[test]
    fn pure_rename_collapses() {
        let a = analyze(FileInput {
            filename: "b.rs",
            status: "renamed",
            patch: None,
        });
        assert_eq!(a.kind, Some(HunkKind::Rename));
        assert!(a.collapsible);
    }

    #[test]
    fn binary_without_patch_is_not_collapsible() {
        let a = analyze(FileInput {
            filename: "logo.png",
            status: "modified",
            patch: None,
        });
        assert!(!a.collapsible);
    }

    #[test]
    fn mixed_file_is_not_collapsible_but_import_hunk_is() {
        let patch =
            "@@ -1,2 +1,3 @@\n use std::fmt;\n+use std::io;\n \n@@ -10,2 +11,2 @@\n fn f() {\n-    a();\n+    b();\n";
        let a = file("src/lib.rs", "modified", patch);
        assert_eq!(a.hunks.len(), 2);
        assert_eq!(a.hunks[0].kind, HunkKind::ImportOnly);
        assert!(a.hunks[0].collapsible);
        assert!(!a.hunks[1].collapsible);
        assert!(!a.collapsible);
    }

    #[test]
    fn test_files_are_labelled_but_shown() {
        let a = file(
            "src/foo.test.ts",
            "modified",
            "@@ -1 +1 @@\n-expect(a).toBe(1)\n+expect(a).toBe(2)\n",
        );
        assert_eq!(a.kind, Some(HunkKind::Test));
        assert_eq!(a.hunks[0].kind, HunkKind::Test);
        assert!(!a.hunks[0].collapsible);
    }

    #[test]
    fn import_block_opened_above_the_patch_collapses_with_the_file() {
        let patch = "@@ -3,3 +3,4 @@\n   a,\n   b,\n+  c,\n   d,\n@@ -20,2 +21,2 @@\n f()\n-g()\n+h()\n";
        let mut head = vec!["// x", "import {", "  a,", "  b,", "  c,", "  d,", "} from \"y\""];
        head.extend(std::iter::repeat_n("", 13));
        head.extend(["f()", "h()"]);
        let head = head.join("\n");

        let mut a = file("src/a.ts", "modified", patch);
        assert!(!a.hunks[0].collapsible);
        assert!(a.wants_head("src/a.ts"));
        a.recheck_with_head("src/a.ts", &head);
        assert_eq!(a.hunks[0].kind, HunkKind::ImportOnly);
        assert!(a.hunks[0].collapsible);
        assert!(!a.hunks[1].collapsible);
        assert!(!a.collapsible);
    }

    #[test]
    fn import_block_recheck_needs_the_file_to_match_the_patch() {
        let patch = "@@ -3,3 +3,4 @@\n   a,\n   b,\n+  c,\n   d,\n";
        let mut a = file("src/a.ts", "modified", patch);
        a.recheck_with_head("src/a.ts", "// x\nimport {\n  a,\n  b,\n  other,\n  d,\n} from \"y\"");
        assert!(!a.hunks[0].collapsible);
        a.recheck_with_head("src/a.ts", "// x\nconst o = {\n  a,\n  b,\n  c,\n  d,\n}");
        assert!(!a.hunks[0].collapsible);
    }

    #[test]
    fn import_change_beside_code_becomes_its_own_hunk() {
        let patch = concat!(
            "@@ -12,12 +12,16 @@ import {\n",
            "   SlackService,\n",
            " } from \"@package/nestjs-utils\";\n",
            " import { ResendGateway } from \"@package/resend\";\n",
            "-import { InboundEmailStatus, SlackAlertType } from \"@package/schemas\";\n",
            "+import {\n",
            "+  INBOUND_EMAIL_PROD_DOMAINS,\n",
            "+  InboundEmailStatus,\n",
            "+  SlackAlertType,\n",
            "+} from \"@package/schemas\";\n",
            " import { Knex } from \"knex\";\n",
            " \n",
            " const INBOUND_EMAILS_TABLE = \"inbound_emails\";\n",
            " \n",
            "-const INBOUND_EMAIL_PROD_DOMAIN = \"invoices.example.com\";\n",
            "+const ALL_INBOUND_EMAIL_DOMAINS: readonly string[] = [...INBOUND_EMAIL_PROD_DOMAINS];\n",
            " \n",
            " /**\n",
            "  * Something.\n",
        );
        let a = file("src/a.ts", "modified", patch);
        assert_eq!(a.hunks.len(), 2);
        let (imports, code) = (&a.hunks[0], &a.hunks[1]);
        assert_eq!(imports.kind, HunkKind::ImportOnly);
        assert!(imports.collapsible);
        assert_eq!(imports.header, "@@ -12,6 +12,10 @@");
        assert_eq!(imports.patch_lines, [1, 12]);
        assert_eq!(code.kind, HunkKind::Code);
        assert!(!code.collapsible);
        assert_eq!(code.header, "@@ -18,6 +22,6 @@");
        assert_eq!(code.patch_lines, [12, 19]);
        // The parts cover the hunk's lines exactly, with their own line numbers.
        let lines: Vec<&str> = patch.split_inclusive('\n').collect();
        for h in &a.hunks {
            let body = lines[h.patch_lines[0]..h.patch_lines[1]].concat();
            assert_eq!(h.text, format!("{}\n{body}", h.header));
        }
    }

    #[test]
    fn code_hunks_stay_whole() {
        let patch = "@@ -1,9 +1,9 @@ fn f() {\n a\n-b\n+c\n d\n e\n f\n-g\n+h\n i\n";
        let a = file("src/a.rs", "modified", patch);
        assert_eq!(a.hunks.len(), 1);
        assert_eq!(a.hunks[0].header, "@@ -1,9 +1,9 @@ fn f() {");
        assert_eq!(a.hunks[0].text, patch);
        assert_eq!(a.hunks[0].patch_lines, [1, 10]);
    }
}
