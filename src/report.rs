use std::fmt::Write;

use serde_json::{json, Value};

use crate::types::{GitCounts, Reachability, Report, Storage};

const SCOPE: &str = "refs/codex/turn-diffs";
const UNAVAILABLE: &str =
    "Git reachability totals could not be measured for the selected reference scope.";
const INVENTORY_BASIS: &str =
    "Inventory uses apparent regular-file lengths, not filesystem allocation or working-tree size.";
const COUNT_BASIS: &str =
    "Git count-objects reports rounded KiB for size counters, not exact file lengths.";
const REF_BASIS: &str = "Ref figures use Git object storage estimates, not uncompressed object size or filesystem allocation.";
const OVERLAP: &str = "Ref sets can overlap. Other refs means the other enumerated refs, not detached HEAD, reflogs, worktree roots, or other retention.";
const REPRESENTATION: &str = "Pack deltas and duplicate objects affect the selected representation and make these estimates sensitive to repacking.";
const REF_TARGETS: &str =
    "Counts cover only the direct targets of refs enumerated by Git, not malformed refs omitted by Git, descendant objects, or overall repository integrity.";
const TEMPORARY: &str =
    "Temporary names describe this scan only; matching files may still be active.";
const SAFETY: &str = "Read-only observation. No cleanup is performed, and nothing here estimates space that can be reclaimed.";

fn categories(storage: &Storage) -> [(&'static str, u64, &'static str); 7] {
    [
        ("Loose objects", storage.loose_object_bytes, "#71dec0"),
        ("Pack files", storage.pack_bytes, "#f3c678"),
        ("Pack indexes", storage.pack_index_bytes, "#b0bbf7"),
        ("Temporary files", storage.temporary_bytes, "#f0a890"),
        ("LFS storage", storage.lfs_bytes, "#86cadf"),
        ("Reflogs", storage.reflog_bytes, "#ccabeb"),
        ("Other observed files", storage.other_bytes, "#91a0b6"),
    ]
}

fn total_storage(storage: &Storage) -> u128 {
    categories(storage)
        .iter()
        .map(|(_, n, _)| u128::from(*n))
        .sum()
}

fn footprint(report: &Report) -> Option<&Reachability> {
    // If there was a measurement error, never present partial numerical output as complete.
    if report.git.reachability_error.is_some() {
        None
    } else {
        report.git.reachability.as_ref()
    }
}

fn storage_value(x: &Storage) -> Value {
    json!({
        "loose_object_bytes": x.loose_object_bytes,
        "pack_bytes": x.pack_bytes,
        "pack_index_bytes": x.pack_index_bytes,
        "temporary_bytes": x.temporary_bytes,
        "lfs_bytes": x.lfs_bytes,
        "reflog_bytes": x.reflog_bytes,
        "other_bytes": x.other_bytes,
        "file_count": x.file_count,
    })
}

fn counts_value(x: &GitCounts) -> Value {
    json!({
        "loose_count": x.loose_count,
        "loose_kib": x.loose_kib,
        "in_pack": x.in_pack,
        "packs": x.packs,
        "pack_kib": x.pack_kib,
        "prune_packable": x.prune_packable,
        "garbage_count": x.garbage_count,
        "garbage_kib": x.garbage_kib,
    })
}

fn refs_value(x: &Reachability) -> Value {
    json!({
        "agent_ref_count": x.agent_ref_count,
        "other_ref_count": x.other_ref_count,
        "agent_reachable_bytes": x.agent_reachable_bytes,
        "other_reachable_bytes": x.other_reachable_bytes,
        "union_reachable_bytes": x.union_reachable_bytes,
        "shared_reachable_bytes": x.shared_reachable_bytes,
        "agent_exclusive_bytes": x.agent_exclusive_bytes,
    })
}

/// Structured report: deliberately never serializes Git's raw stderr or input paths.
pub fn render_json(report: &Report) -> Result<String, serde_json::Error> {
    let refs = footprint(report);
    serde_json::to_string_pretty(&json!({
        "schema_version": report.schema_version,
        "storage": storage_value(&report.storage),
        "git": {
            "counts": counts_value(&report.git.counts),
            "ref_targets": report.git.ref_targets.as_ref(),
            "reachability": refs.map(refs_value),
            "reachability_status": if refs.is_some() { "measured" } else { "unavailable" },
            "reachability_error": refs.is_none().then_some(UNAVAILABLE),
        },
        "measurement": {
            "inventory_unit": "apparent_bytes",
            "git_count_size_unit": "reported_kib",
            "ref_size_unit": "git_object_storage_estimate_bytes",
            "scope": SCOPE,
            "scope_includes_descendants": true,
            "raw_paths_or_ref_names_included": false,
            "cleanup_performed": false,
            "reclaimable_space_estimated": false,
        },
        "notes": [INVENTORY_BASIS, COUNT_BASIS, REF_BASIS, REF_TARGETS, OVERLAP, REPRESENTATION, TEMPORARY, SAFETY],
    }))
}

/// Round binary units using integer arithmetic; no float rounding of stored-byte counters.
fn bytes(value: u128) -> String {
    if value < 1_024 {
        return format!("{value} B");
    }
    let mut scale = 1_024_u128;
    let names = ["KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];
    let mut unit = 0;
    while value / scale >= 1_024 && unit + 1 < names.len() {
        unit += 1;
        scale *= 1_024;
    }
    let hundredths = (value % scale * 100 + scale / 2) / scale;
    let whole = value / scale + hundredths / 100;
    format!("{whole}.{:02} {}", hundredths % 100, names[unit])
}

fn byte_label(value: u64) -> String {
    format!("{} ({} bytes)", bytes(value.into()), value)
}

pub fn render_text(report: &Report) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Git Disk Detective | read-only observation");
    let total = total_storage(&report.storage);
    let _ = writeln!(
        out,
        "Apparent inventory: {} ({} bytes) across {} files.\n{}",
        bytes(total),
        total,
        report.storage.file_count,
        INVENTORY_BASIS
    );
    for (label, n, _) in categories(&report.storage) {
        let _ = writeln!(out, "  {label}: {}", byte_label(n));
    }
    let count = &report.git.counts;
    let _ = writeln!(
        out,
        "\nGit counts (reported KiB)\n  Loose: {} objects, {} KiB\n  Packed: {} objects, {} packs, {} KiB\n  Also packed loose copies: {}\n  Garbage: {} items, {} KiB",
        count.loose_count,
        count.loose_kib,
        count.in_pack,
        count.packs,
        count.pack_kib,
        count.prune_packable,
        count.garbage_count,
        count.garbage_kib
    );
    let _ = writeln!(out, "{COUNT_BASIS}");
    let _ = writeln!(out, "\nRef reachability ({SCOPE} and descendants)");
    if let Some(health) = &report.git.ref_targets {
        let _ = writeln!(
            out,
            "  Missing direct targets: {} of {} in-scope refs; {} of {} other refs.",
            health.agent_missing_targets,
            health.agent_refs_checked,
            health.other_missing_targets,
            health.other_refs_checked
        );
    } else {
        let _ = writeln!(out, "  Direct target check: unavailable.");
    }
    let _ = writeln!(out, "  {REF_TARGETS}");
    if let Some(refs) = footprint(report) {
        let _ = writeln!(
            out,
            "  In scope: {} refs, {}\n  Other: {} refs, {}\n  Union (count once): {}\n  Reachable from both groups: {}\n  In-scope only, relative to other enumerated refs: {}",
            refs.agent_ref_count,
            byte_label(refs.agent_reachable_bytes),
            refs.other_ref_count,
            byte_label(refs.other_reachable_bytes),
            byte_label(refs.union_reachable_bytes),
            byte_label(refs.shared_reachable_bytes),
            byte_label(refs.agent_exclusive_bytes)
        );
    } else {
        let _ = writeln!(out, "  Unavailable. {UNAVAILABLE}");
    }
    let _ = writeln!(
        out,
        "{REF_BASIS}\n{OVERLAP}\n{REPRESENTATION}\n{TEMPORARY}\n{SAFETY}"
    );
    out
}

fn escape(value: &str) -> String {
    let mut escaped = String::new();
    for c in value.chars() {
        match c {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(c),
        }
    }
    escaped
}

fn stat(label: &str, value: &str) -> String {
    format!(
        "<div class=\"stat\"><dt>{}</dt><dd>{}</dd></div>",
        escape(label),
        escape(value)
    )
}

fn pill(label: &str) -> String {
    format!("<span class=\"pill\">{}</span>", escape(label))
}

pub fn render_html(report: &Report) -> String {
    let mut out = String::new();
    out.push_str(r#"<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>Git Disk Detective | Repository storage evidence</title>
<style>
:root{color-scheme:dark;--bg:#111723;--surface:#192332;--edge:#344355;--text:#ecf2fa;--soft:#bdcadb;--mint:#82e2c7;--sun:#f3c678;font:16px/1.5 system-ui,-apple-system,sans-serif;color:var(--text);background:var(--bg)}*{box-sizing:border-box}body{margin:0}main{width:min(1160px,100%);margin:auto;padding:28px 21px}
.hero{background:radial-gradient(ellipse at 96% 0,#334238,transparent 68%),#1a2637;border:1px solid var(--edge);border-radius:22px;padding:clamp(19px,4vw,39px)}.tag{margin:0;color:var(--mint);font-weight:730;font-family:ui-monospace,monospace;font-size:.75rem;letter-spacing:.1em;text-transform:uppercase}h1{margin:.2em 0 .12em;font-size:clamp(2.15rem,6vw,4.4rem);line-height:1.06;letter-spacing:-.059em}.hero p:not(.tag){color:var(--soft);margin:.5em 0;max-width:63ch}.pills{display:flex;flex-wrap:wrap;gap:6px;margin-top:13px}.pill{border:1px solid var(--edge);background:#152030;border-radius:999px;padding:3px 8px;font-size:.78rem;color:var(--mint)}.dashboard{display:grid;grid-template-columns:minmax(0,1.08fr) minmax(0,1fr);gap:13px;margin-top:18px}.pane{background:var(--surface);border:1px solid var(--edge);border-radius:16px;padding:15px 18px;min-width:0}.pane h2{font-size:1.22rem;letter-spacing:-.028em;margin:0 0 .4em}.pane p{margin:.48em 0}.pane h3{font-size:.96rem;margin:0}.lead{color:var(--mint);font-size:clamp(1.45rem,3vw,2.12rem);font-weight:770;letter-spacing:-.03em;font-variant-numeric:tabular-nums}.subtle,footer{color:var(--soft);font-size:.85rem}.bar{display:flex;height:11px;overflow:hidden;border-radius:13px;background:#35465b;margin:8px 0 12px}.bar i{flex:none;display:block}.stat{display:flex;justify-content:space-between;align-items:baseline;gap:12px;padding:.35em 0;border-top:1px solid var(--edge);font-size:.88rem}.stat dt{color:var(--soft)}.stat dd{margin:0;text-align:right;font-variant-numeric:tabular-nums;overflow-wrap:anywhere;font-weight:660}.key{display:inline-block;width:.72em;height:.72em;border-radius:2px;margin-right:.45em}.warning{color:var(--sun);font-weight:750}.scope{background:#182638;border:1px solid var(--edge);padding:2px 6px;border-radius:5px;overflow-wrap:anywhere}.wide{grid-column:1/-1}.wide dl{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));column-gap:18px}.pane dl{margin:.65em 0 0}footer{margin-top:16px;border-top:1px solid var(--edge);padding-top:10px}footer p{margin:.25em 0}@media(max-width:720px){main{padding:12px}.dashboard,.wide dl{grid-template-columns:1fr}.pane{padding:11px 12px}.stat{font-size:.81rem}}
</style></head><body><main>
<header class="hero"><p class="tag">Local snapshot / Read-only inspection</p><h1>Git Disk Detective</h1><p>Separate observed repository storage from the object sets that refs can reach.</p><div class="pills">"#);
    out.push_str(&pill("Apparent file bytes"));
    out.push_str(&pill("Git ref estimates"));
    out.push_str(&pill("No cleanup"));
    out.push_str("</div></header><div class=\"dashboard\"><section class=\"pane\" aria-labelledby=\"storage\"><h2 id=\"storage\">File inventory</h2>");
    let total = total_storage(&report.storage);
    let _ = write!(
        out,
        "<p class=\"lead\">{}</p><p class=\"subtle\">{} bytes across {} regular files</p><p class=\"subtle\">{}</p>",
        bytes(total),
        total,
        report.storage.file_count,
        INVENTORY_BASIS
    );
    out.push_str("<div class=\"bar\" aria-hidden=\"true\">");
    for (_, n, color) in categories(&report.storage) {
        if total > 0 && n > 0 {
            let percentage = (u128::from(n) * 10_000) / total;
            let _ = write!(
                out,
                "<i style=\"width:{}.{:02}%;background:{}\"></i>",
                percentage / 100,
                percentage % 100,
                color
            );
        }
    }
    out.push_str("</div><dl>");
    for (label, n, color) in categories(&report.storage) {
        let _ = write!(
            out,
            "<div class=\"stat\"><dt><i class=\"key\" style=\"background:{color}\" aria-hidden=\"true\"></i>{}</dt><dd>{}</dd></div>",
            escape(label),
            escape(&byte_label(n))
        );
    }
    let _ = write!(out, "</dl><p class=\"subtle\">{TEMPORARY}</p></section>");
    let _ = write!(
        out,
        "<section class=\"pane\" aria-labelledby=\"reachability\"><h2 id=\"reachability\">Ref reachability</h2><p class=\"subtle\"><code class=\"scope\">{SCOPE}</code> and descendants</p>"
    );
    if let Some(health) = &report.git.ref_targets {
        out.push_str("<dl>");
        out.push_str(&stat(
            "Missing direct targets (in scope)",
            &format!(
                "{} of {}",
                health.agent_missing_targets, health.agent_refs_checked
            ),
        ));
        out.push_str(&stat(
            "Missing direct targets (other refs)",
            &format!(
                "{} of {}",
                health.other_missing_targets, health.other_refs_checked
            ),
        ));
        out.push_str("</dl>");
    } else {
        out.push_str("<p>Direct target check: unavailable.</p>");
    }
    let _ = write!(out, "<p class=\"subtle\">{REF_TARGETS}</p>");
    if let Some(refs) = footprint(report) {
        out.push_str("<dl>");
        out.push_str(&stat(
            "In-scope ref count",
            &refs.agent_ref_count.to_string(),
        ));
        out.push_str(&stat("Other ref count", &refs.other_ref_count.to_string()));
        out.push_str(&stat(
            "Reachable from in-scope refs",
            &byte_label(refs.agent_reachable_bytes),
        ));
        out.push_str(&stat(
            "Reachable from other refs",
            &byte_label(refs.other_reachable_bytes),
        ));
        out.push_str(&stat(
            "Reachable from either group (union)",
            &byte_label(refs.union_reachable_bytes),
        ));
        out.push_str(&stat(
            "Reachable from both groups",
            &byte_label(refs.shared_reachable_bytes),
        ));
        out.push_str(&stat(
            "In-scope only, relative to other refs",
            &byte_label(refs.agent_exclusive_bytes),
        ));
        out.push_str("</dl>");
    } else {
        let _ = write!(
            out,
            "<p class=\"warning\">Unavailable</p><p>{UNAVAILABLE}</p>"
        );
    }
    let _ = write!(
        out,
        "<p class=\"subtle\">{REF_BASIS}</p><p class=\"subtle\">{OVERLAP}</p><p class=\"subtle\">{REPRESENTATION}</p></section>"
    );
    let counts = &report.git.counts;
    let _ = write!(
        out,
        "<section class=\"pane wide\" aria-labelledby=\"counts\"><h2 id=\"counts\">Git count-objects</h2><p class=\"subtle\">{COUNT_BASIS}</p><dl>"
    );
    out.push_str(&stat("Loose object count", &counts.loose_count.to_string()));
    out.push_str(&stat(
        "Loose object size",
        &format!("{} KiB", counts.loose_kib),
    ));
    out.push_str(&stat("Packed object count", &counts.in_pack.to_string()));
    out.push_str(&stat("Pack file count", &counts.packs.to_string()));
    out.push_str(&stat("Packed size", &format!("{} KiB", counts.pack_kib)));
    out.push_str(&stat(
        "Also-packed loose copies",
        &counts.prune_packable.to_string(),
    ));
    out.push_str(&stat(
        "Git garbage count",
        &counts.garbage_count.to_string(),
    ));
    out.push_str(&stat(
        "Git garbage size",
        &format!("{} KiB", counts.garbage_kib),
    ));
    let _ = write!(
        out,
        "</dl></section></div><footer><p>{SAFETY}</p><p>Schema {} · No repository paths, object IDs, or individual ref names included.</p></footer></main></body></html>\n",
        report.schema_version
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::Collection;

    fn fixture() -> Report {
        Report {
            schema_version: 1,
            storage: Storage {
                loose_object_bytes: 512,
                pack_bytes: 12_600_000,
                pack_index_bytes: 7_500,
                temporary_bytes: 1_020,
                lfs_bytes: 10_000,
                reflog_bytes: 800,
                other_bytes: 292,
                file_count: 19,
            },
            git: Collection {
                counts: GitCounts {
                    loose_count: 8,
                    loose_kib: 16,
                    in_pack: 27,
                    packs: 3,
                    pack_kib: 12_401,
                    prune_packable: 2,
                    garbage_count: 1,
                    garbage_kib: 4,
                },
                reachability: Some(Reachability {
                    agent_ref_count: 2,
                    other_ref_count: 5,
                    agent_reachable_bytes: 9_000,
                    other_reachable_bytes: 5_500,
                    union_reachable_bytes: 10_500,
                    shared_reachable_bytes: 4_000,
                    agent_exclusive_bytes: 5_000,
                }),
                ref_targets: None,
                reachability_error: None,
            },
        }
    }

    fn json(v: &Report) -> Value {
        serde_json::from_str(&render_json(v).expect("JSON rendering")).expect("JSON decoding")
    }

    #[test]
    fn schema_keeps_raw_counters_as_unsigned_numbers() {
        let value = json(&fixture());
        assert_eq!(value["schema_version"], 1);
        assert_eq!(value["storage"]["pack_bytes"].as_u64(), Some(12_600_000));
        assert_eq!(value["storage"]["file_count"].as_u64(), Some(19));
    }

    #[test]
    fn json_storage_categories_neither_merge_pack_indexes_nor_temporary() {
        let value = json(&fixture());
        let m = &value["storage"];
        assert_eq!(m["pack_index_bytes"], 7_500);
        assert_eq!(m["temporary_bytes"], 1_020);
        assert_eq!(m["lfs_bytes"], 10_000);
        assert_eq!(m["reflog_bytes"], 800);
    }

    #[test]
    fn git_sizes_are_reported_kib_without_multiply_or_divide() {
        let value = json(&fixture());
        assert_eq!(value["git"]["counts"]["pack_kib"], 12_401);
        assert_eq!(value["git"]["counts"]["loose_kib"], 16);
        assert_eq!(value["git"]["counts"]["garbage_kib"], 4);
        assert_eq!(value["measurement"]["git_count_size_unit"], "reported_kib");
    }

    #[test]
    fn distinct_git_object_counts_are_retained() {
        let value = json(&fixture());
        assert_eq!(value["git"]["counts"]["loose_count"], 8);
        assert_eq!(value["git"]["counts"]["in_pack"], 27);
        assert_eq!(value["git"]["counts"]["prune_packable"], 2);
        assert_eq!(value["git"]["counts"]["garbage_count"], 1);
    }

    #[test]
    fn overlap_is_not_fabricated_as_additive_footprint() {
        let value = json(&fixture());
        let refs = &value["git"]["reachability"];
        assert_eq!(refs["agent_reachable_bytes"], 9_000);
        assert_eq!(refs["other_reachable_bytes"], 5_500);
        assert_eq!(refs["union_reachable_bytes"], 10_500);
        assert_eq!(refs["shared_reachable_bytes"], 4_000);
        assert_eq!(refs["agent_exclusive_bytes"], 5_000);
    }

    #[test]
    fn known_no_overlap_is_not_rendered_as_unknown() {
        let mut report = fixture();
        let refs = report.git.reachability.as_mut().unwrap();
        refs.shared_reachable_bytes = 0;
        let value = json(&report);
        assert_eq!(value["git"]["reachability"]["shared_reachable_bytes"], 0);
        assert_eq!(value["git"]["reachability_status"], "measured");
        assert!(value["git"]["reachability_error"].is_null());
    }

    #[test]
    fn unavailable_without_error_is_not_a_zero_reachability_measurement() {
        let mut report = fixture();
        report.git.reachability = None;
        let value = json(&report);
        assert_eq!(value["git"]["reachability_status"], "unavailable");
        assert!(value["git"]["reachability"].is_null());
        assert_eq!(value["storage"]["loose_object_bytes"], 512);
    }

    #[test]
    fn fail_closed_for_partial_reachability_with_collection_error() {
        let mut report = fixture();
        report.git.reachability_error = Some("partial numeric result".into());
        let value = json(&report);
        assert!(value["git"]["reachability"].is_null());
        assert_eq!(value["git"]["reachability_error"], UNAVAILABLE);
        assert!(!render_text(&report).contains("In-scope only, relative to other enumerated refs:"));
    }

    #[test]
    fn omits_raw_failures_from_all_formats() {
        let mut report = fixture();
        report.git.reachability_error = Some(
            "CANARY /Users/test/private-repo refs/heads/funding https://example.invalid/\u{001b}"
                .into(),
        );
        for value in [
            render_json(&report).unwrap(),
            render_text(&report),
            render_html(&report),
        ] {
            for needle in [
                "CANARY",
                "/Users/",
                "private-repo",
                "refs/heads",
                "example.invalid",
                "\u{001b}",
            ] {
                assert!(!value.contains(needle));
            }
            assert!(value.contains(UNAVAILABLE));
        }
    }

    #[test]
    fn synthetic_failure_with_markup_is_not_written_into_html() {
        let mut report = fixture();
        report.git.reachability_error =
            Some("<span title=\"do not copy\">unsafe label</span>".into());
        let html = render_html(&report);
        assert!(!html.contains("unsafe label"));
        assert!(!html.contains("do not copy"));
    }

    #[test]
    fn scope_is_fixed_and_descendants_explicit() {
        let value = json(&fixture());
        assert_eq!(value["measurement"]["scope"], "refs/codex/turn-diffs");
        assert_eq!(value["measurement"]["scope_includes_descendants"], true);
        assert!(render_text(&fixture()).contains("refs/codex/turn-diffs and descendants"));
    }

    #[test]
    fn json_declares_measurement_bases_and_no_recovery_claim() {
        let value = json(&fixture());
        assert_eq!(value["measurement"]["inventory_unit"], "apparent_bytes");
        assert_eq!(
            value["measurement"]["ref_size_unit"],
            "git_object_storage_estimate_bytes"
        );
        for key in [
            "raw_paths_or_ref_names_included",
            "cleanup_performed",
            "reclaimable_space_estimated",
        ] {
            assert_eq!(value["measurement"][key], false);
        }
    }

    #[test]
    fn binary_units_are_correct_at_exact_boundaries() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(1_023), "1023 B");
        assert_eq!(bytes(1_024), "1.00 KiB");
        assert_eq!(bytes(1_048_576), "1.00 MiB");
        assert_eq!(bytes(1_073_741_824), "1.00 GiB");
    }

    #[test]
    fn text_size_label_keeps_exact_byte_total_beside_rounded_display() {
        assert_eq!(byte_label(1_535), "1.50 KiB (1535 bytes)");
        assert_eq!(byte_label(1_024), "1.00 KiB (1024 bytes)");
    }

    #[test]
    fn apparent_total_only_sums_file_inventory_categories() {
        let report = fixture();
        assert_eq!(total_storage(&report.storage), 12_620_124);
        assert!(render_text(&report).contains("(12620124 bytes) across 19 files"));
    }

    #[test]
    fn maximal_counters_do_not_overflow_totals_or_json() {
        let mut report = fixture();
        report.storage.other_bytes = u64::MAX;
        report.storage.pack_bytes = u64::MAX;
        assert!(total_storage(&report.storage) > u128::from(u64::MAX));
        assert_eq!(
            json(&report)["storage"]["pack_bytes"].as_u64(),
            Some(u64::MAX)
        );
        assert!(render_html(&report).contains(&u64::MAX.to_string()));
    }

    #[test]
    fn report_deals_with_empty_inventory_without_nan_or_svg_guess() {
        let mut report = fixture();
        report.storage = Storage {
            loose_object_bytes: 0,
            pack_bytes: 0,
            pack_index_bytes: 0,
            temporary_bytes: 0,
            lfs_bytes: 0,
            reflog_bytes: 0,
            other_bytes: 0,
            file_count: 0,
        };
        let html = render_html(&report);
        assert!(html.contains("0 bytes across 0 regular files"));
        assert!(html.contains("<div class=\"bar\" aria-hidden=\"true\"></div>"));
        assert!(!html.contains("NaN"));
    }

    #[test]
    fn labels_and_values_are_html_escaped_at_the_display_boundary() {
        assert_eq!(
            stat("name&<", "'\" >"),
            "<div class=\"stat\"><dt>name&amp;&lt;</dt><dd>&#39;&quot; &gt;</dd></div>"
        );
    }

    #[test]
    fn deterministic_report_does_not_stamp_an_absolute_wall_time() {
        let value = fixture();
        assert_eq!(render_json(&value).unwrap(), render_json(&value).unwrap());
        assert_eq!(render_text(&value), render_text(&value));
        assert_eq!(render_html(&value), render_html(&value));
        assert!(json(&value).get("created_at").is_none());
    }

    #[test]
    fn standalone_html_has_no_fetchable_resources_or_scripts() {
        let html = render_html(&fixture());
        for needle in [
            "https://", "http://", "src=", "href=", "<script", "<iframe", "<form ",
        ] {
            assert!(!html.contains(needle));
        }
        assert!(html.contains("default-src 'none'"));
    }

    #[test]
    fn html_contains_accessible_sections_for_each_measurement_basis() {
        let html = render_html(&fixture());
        assert!(html.contains("<html lang=\"en\">"));
        assert!(html.contains("aria-labelledby=\"storage\""));
        assert!(html.contains("aria-labelledby=\"reachability\""));
        assert!(html.contains("aria-labelledby=\"counts\""));
    }

    #[test]
    fn ref_estimates_differ_from_apparent_or_uncompressed_sizes() {
        let html = render_html(&fixture());
        assert!(html.contains("apparent regular-file lengths, not filesystem allocation"));
        assert!(html.contains("not uncompressed object size or filesystem allocation"));
        assert!(html.contains("Pack deltas and duplicate objects"));
    }

    #[test]
    fn estimates_exclude_specific_unscanned_retention_roots() {
        let text = render_text(&fixture());
        assert!(text.contains("not detached HEAD, reflogs, worktree roots"));
        assert!(text.contains("relative to other enumerated refs"));
        assert!(text.contains("Ref sets can overlap"));
    }

    #[test]
    fn temporary_names_are_not_characterized_as_safe_deletion() {
        let html = render_html(&fixture());
        assert!(html.contains("matching files may still be active"));
        assert!(html.contains("No cleanup is performed"));
        assert!(html.contains("nothing here estimates space that can be reclaimed"));
    }

    #[test]
    fn same_error_state_redacts_regardless_of_underlying_path_or_wording() {
        let mut a = fixture();
        let mut b = fixture();
        a.git.reachability_error = Some("/secret/a".into());
        b.git.reachability_error = Some("a different error referring to /secret/b".into());
        assert_eq!(render_json(&a).unwrap(), render_json(&b).unwrap());
        assert_eq!(render_html(&a), render_html(&b));
    }

    #[test]
    fn storage_percentages_are_visual_only_and_topline_preserves_bytes() {
        let mut report = fixture();
        report.storage = Storage {
            loose_object_bytes: 5,
            pack_bytes: 5,
            pack_index_bytes: 0,
            temporary_bytes: 0,
            lfs_bytes: 0,
            reflog_bytes: 0,
            other_bytes: 0,
            file_count: 2,
        };
        let html = render_html(&report);
        assert_eq!(html.matches("width:50.00%").count(), 2);
        assert!(html.contains("10 bytes across 2 regular files"));
    }
}
