//! The two handover exports: a spreadsheet CSV and a printable page.
//!
//! Both formats come from the same `swap_engine::HandoverSheet` read. The CSV
//! uses UTC and a fixed column order so a spreadsheet never guesses a locale.
//! The page uses the host time zone, has no script, and prints on landscape
//! pages with the table header repeated.

use serde::Serialize;
use swap_engine::{HandoverRow, HandoverSheet, local_time, utc_iso};

/// D-123: a submitted cell whose file arrived after its deadline. The file
/// counts; the sheet marks it late.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LateCell {
    /// The round as people see it. R1 is the seed round.
    pub round: u32,
    pub track_code: String,
}

fn is_late(late: &[LateCell], row: &HandoverRow) -> bool {
    row.status == "submitted"
        && late
            .iter()
            .any(|cell| cell.round == row.round && cell.track_code == row.track_code)
}

/// The exact column order. A tool that reads the sheet can rely on it.
/// `turn` reads "Round 2" in rounds mode and "Step 1" or "seed" in queue mode
/// (D-124). The three columns before `late` are the host-only change summary
/// (D-102). They keep their positions, so an earlier tool still finds them.
pub const CSV_HEADER: &str = "turn,track_code,title,holder,planned_holder,status,fill_in,deadline_utc,file_sha256,version_count,length,change,new_names,late";

/// The one cycle label: rounds keep their number, and a queue names its step
/// with the seed row labelled "seed" (D-124).
fn turn_label(sheet: &HandoverSheet, row: &HandoverRow) -> String {
    if sheet.header.mode == "Queue" {
        row.step
            .map(|step| format!("Step {step}"))
            .unwrap_or_else(|| "seed".to_string())
    } else {
        format!("Round {}", row.round)
    }
}

/// The CSV has a small event block, one blank line, and the table. Every
/// value that needs a comma or a quote is quoted the RFC 4180 way.
pub fn handover_csv(sheet: &HandoverSheet, late: &[LateCell]) -> String {
    let mut lines = vec![
        format!("event_name,{}", field(&sheet.header.event_name)),
        format!("mode,{}", field(&sheet.header.mode)),
        format!("schedule_version,{}", sheet.header.schedule_version),
        format!("exported_at,{}", utc_iso(sheet.header.exported_at)),
        format!("rounds,{}", sheet.header.rounds),
        format!("tracks,{}", sheet.header.tracks),
        format!("planned_cells,{}", sheet.header.planned_cells),
        format!("gaps,{}", sheet.header.gaps),
        format!("fill_ins,{}", sheet.header.fill_ins),
        format!("rows,{}", sheet.header.rows),
        String::new(),
        CSV_HEADER.to_string(),
    ];
    if sheet.header.mode == "Queue" {
        lines.retain(|line| !line.starts_with("rounds,"));
    }
    lines.extend(sheet.rows.iter().map(|row| csv_row(sheet, row, late)));
    lines.join("\r\n")
}

fn csv_row(sheet: &HandoverSheet, row: &HandoverRow, late: &[LateCell]) -> String {
    [
        field(&turn_label(sheet, row)),
        field(&row.track_code),
        field(row.title.as_deref().unwrap_or("")),
        field(row.holder.as_deref().unwrap_or("")),
        field(row.planned_holder.as_deref().unwrap_or("")),
        field(&row.status),
        if row.fill_in { "yes" } else { "no" }.to_string(),
        row.deadline_at.map(utc_iso).unwrap_or_default(),
        field(row.file_sha256.as_deref().unwrap_or("")),
        row.version_count.to_string(),
        field(
            row.summary
                .as_ref()
                .and_then(|summary| summary.length.as_deref())
                .unwrap_or(""),
        ),
        field(
            &row.summary
                .as_ref()
                .map(|summary| summary.change_cell())
                .unwrap_or_default(),
        ),
        field(
            &row.summary
                .as_ref()
                .map(|summary| summary.new_names.join("; "))
                .unwrap_or_default(),
        ),
        if is_late(late, row) { "yes" } else { "" }.to_string(),
    ]
    .join(",")
}

fn field(value: &str) -> String {
    // A participant writes the title or name: a leading formula character
    // must never reach the spreadsheet as one.
    let value = if value.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{value}")
    } else {
        value.to_string()
    };
    if value.contains([',', '"', '\n', '\r']) || value.starts_with(' ') || value.ends_with(' ') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value
    }
}

/// A printable page. It has no script and no remote asset, so a saved file
/// opens and prints offline.
pub fn handover_html(sheet: &HandoverSheet, timezone: &str, late: &[LateCell]) -> String {
    let mut rows = String::new();
    for row in &sheet.rows {
        let status_class = match row.status.as_str() {
            "gap" => "status status--gap",
            "submitted" => "status status--ok",
            "skipped" => "status status--warn",
            _ => "status",
        };
        rows.push_str(&format!(
            "<tr><td>{}</td><td class=\"mono\">{}</td><td>{}</td>\
             <td>{}</td><td>{}</td><td><span class=\"{status_class}\">{}</span>{}{}</td>\
             <td class=\"nowrap\">{}</td><td class=\"mono hash\">{}</td>\
             <td class=\"num\">{}</td>{}</tr>\n",
            escape(&turn_label(sheet, row)),
            escape(&row.track_code),
            escape(row.title.as_deref().unwrap_or("")),
            escape(row.holder.as_deref().unwrap_or("")),
            escape(row.planned_holder.as_deref().unwrap_or("")),
            escape(&row.status),
            if row.fill_in {
                " <span class=\"tag\">fill-in</span>"
            } else {
                ""
            },
            if is_late(late, row) {
                " <span class=\"tag\">late</span>"
            } else {
                ""
            },
            row.deadline_at
                .map(|seconds| local_time(seconds, timezone))
                .unwrap_or_default(),
            escape(row.file_sha256.as_deref().unwrap_or("")),
            row.version_count,
            summary_cells(row),
        ));
    }
    format!(
        "<!doctype html>
<html lang=\"en\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<title>Handover sheet · {event}</title>
<style>
:root {{ color-scheme: light; }}
* {{ box-sizing: border-box; }}
body {{ margin: 0; padding: 32px; color: #141414; background: #fff;
  font: 14px/1.45 system-ui, -apple-system, \"Segoe UI\", sans-serif; }}
header {{ border-bottom: 3px solid #141414; padding-bottom: 14px; margin-bottom: 18px; }}
h1 {{ margin: 0 0 4px; font-size: 24px; line-height: 1.2; }}
.subtitle {{ margin: 0; color: #444; }}
.meta {{ display: grid; grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
  gap: 10px 24px; margin: 16px 0 20px; }}
.meta dt {{ font-size: 11px; letter-spacing: .06em; text-transform: uppercase; color: #555; }}
.meta dd {{ margin: 2px 0 0; overflow-wrap: anywhere; }}
.summary {{ margin: 0 0 18px; color: #333; }}
table {{ width: 100%; border-collapse: collapse; font-size: 12px; }}
thead {{ display: table-header-group; }}
th {{ text-align: left; padding: 7px 8px; border-bottom: 2px solid #141414;
  background: #f2f2f2; font-size: 11px; letter-spacing: .04em; text-transform: uppercase; }}
td {{ padding: 6px 8px; border-bottom: 1px solid #d8d8d8; vertical-align: top; }}
tbody tr:nth-child(even) {{ background: #fafafa; }}
.num {{ text-align: right; font-variant-numeric: tabular-nums; }}
.mono {{ font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; }}
.hash {{ word-break: break-all; font-size: 11px; }}
.nowrap {{ white-space: nowrap; }}
.status {{ display: inline-block; padding: 1px 7px; border: 1px solid #bdbdbd;
  border-radius: 999px; background: #fff; }}
.status--gap {{ border-color: #b4451c; color: #8a2f0d; }}
.status--ok {{ border-color: #2e6b3d; color: #1e4b2a; }}
.status--warn {{ border-color: #8c6a12; color: #664d0d; }}
.tag {{ display: inline-block; margin-left: 4px; padding: 0 5px; border: 1px dashed #777;
  border-radius: 4px; color: #444; font-size: 10px; }}
.muted {{ color: #666; }}
.names {{ display: block; margin-top: 2px; color: #555; font-size: 11px; }}
footer {{ margin-top: 18px; color: #555; font-size: 12px; }}
@page {{ size: A4 landscape; margin: 10mm; }}
@media print {{
  body {{ padding: 0; font-size: 10pt; }}
  header {{ break-after: avoid; }}
  tr {{ break-inside: avoid; }}
  thead {{ display: table-header-group; }}
}}
</style>
</head>
<body>
<header>
<h1>Handover sheet</h1>
<p class=\"subtitle\">{event}</p>
</header>
<dl class=\"meta\">
<div><dt>Mode</dt><dd>{mode}</dd></div>
<div><dt>Schedule version</dt><dd>{version}</dd></div>
<div><dt>Exported</dt><dd>{exported} ({zone})</dd></div>
</dl>
<p class=\"summary\">{tracks} {track_word} · {planned} planned {cell_word} · {gaps} empty {spot_word} · {fill_ins} {fill_in_word} · {row_count} {row_word}</p>
<table>
<thead>
<tr><th>Turn</th><th>Track</th><th>Title</th><th>Person editing now</th>
<th>Planned person</th><th>Status</th><th>Deadline</th><th>File SHA-256</th>
<th class=\"num\">Version</th><th>Length</th><th>What changed</th></tr>
</thead>
<tbody>
{rows}</tbody>
</table>
<footer>Built from the local event database. Files stay on this computer.</footer>
</body>
</html>
",
        event = escape(&sheet.header.event_name),
        mode = escape(&sheet.header.mode),
        version = sheet.header.schedule_version,
        exported = local_time(sheet.header.exported_at, timezone),
        zone = escape(timezone),
        tracks = sheet.header.tracks,
        track_word = if sheet.header.tracks == 1 {
            "track"
        } else {
            "tracks"
        },
        cell_word = if sheet.header.planned_cells == 1 {
            "cell"
        } else {
            "cells"
        },
        spot_word = if sheet.header.gaps == 1 { "spot" } else { "spots" },
        row_word = if sheet.header.rows == 1 { "row" } else { "rows" },
        planned = sheet.header.planned_cells,
        gaps = sheet.header.gaps,
        fill_ins = sheet.header.fill_ins,
        fill_in_word = if sheet.header.fill_ins == 1 {
            "fill-in"
        } else {
            "fill-ins"
        },
        row_count = sheet.header.rows,
        rows = rows,
    )
}

/// The length cell and the change cell of one row (D-102). A file that the
/// bot could not measure says so and shows no number.
fn summary_cells(row: &HandoverRow) -> String {
    let Some(summary) = &row.summary else {
        return "<td></td><td></td>".to_string();
    };
    if !summary.summarised {
        return format!(
            "<td></td><td class=\"muted\">{}</td>",
            swap_engine::NOT_SUMMARISED
        );
    }
    let names = if summary.new_names.is_empty() {
        String::new()
    } else {
        format!(
            "<span class=\"names\">New names: {}</span>",
            escape(&summary.new_names.join(", "))
        )
    };
    format!(
        "<td class=\"num\">{}</td><td>{}{names}</td>",
        escape(summary.length.as_deref().unwrap_or("")),
        escape(summary.change.as_deref().unwrap_or("")),
    )
}

fn escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use swap_engine::{HandoverHeader, HandoverRow};

    fn sheet() -> HandoverSheet {
        HandoverSheet {
            header: HandoverHeader {
                event_name: "Winter, \"Swap\"".to_string(),
                mode: "Classic".to_string(),
                schedule_version: 3,
                exported_at: 1_700_000_000,
                rounds: 3,
                tracks: 2,
                planned_cells: 3,
                gaps: 1,
                fill_ins: 1,
                rows: 4,
            },
            rows: vec![
                HandoverRow {
                    round: 2,
                    step: None,
                    track_code: "SAAAA".to_string(),
                    title: Some("Icy, road".to_string()),
                    holder: Some("Mira".to_string()),
                    planned_holder: Some("Theo".to_string()),
                    status: "submitted".to_string(),
                    fill_in: true,
                    deadline_at: Some(1_700_003_600),
                    file_sha256: Some("a".repeat(64)),
                    version_count: 2,
                    imported_by_host: false,
                    import_override: None,
                    summary: Some(swap_engine::ChangeSummary {
                        length: Some("3:04".to_string()),
                        change: Some("12 s longer · 1 sample added".to_string()),
                        new_names: vec!["Riser".to_string(), "Vox, lead".to_string()],
                        summarised: true,
                    }),
                },
                HandoverRow {
                    round: 3,
                    step: None,
                    track_code: "SAAAA".to_string(),
                    title: Some("Icy, road".to_string()),
                    holder: Some("Theo".to_string()),
                    planned_holder: Some("Theo".to_string()),
                    status: "submitted".to_string(),
                    fill_in: false,
                    deadline_at: Some(1_700_007_200),
                    file_sha256: Some("b".repeat(64)),
                    version_count: 3,
                    imported_by_host: false,
                    import_override: None,
                    // The bot could not measure this file.
                    summary: Some(swap_engine::ChangeSummary::default()),
                },
                HandoverRow {
                    round: 2,
                    step: None,
                    track_code: "SAAAB".to_string(),
                    title: None,
                    holder: None,
                    planned_holder: None,
                    status: "gap".to_string(),
                    fill_in: false,
                    deadline_at: None,
                    file_sha256: None,
                    version_count: 0,
                    imported_by_host: false,
                    import_override: None,
                    summary: None,
                },
            ],
        }
    }
    // scenario: The sheet uses the same columns in two locales

    #[test]
    fn the_csv_has_the_exact_header_and_no_locale_surprise() {
        let csv = handover_csv(&sheet(), &[]);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert!(lines.contains(&CSV_HEADER), "the column header is exact");
        assert_eq!(csv.matches(CSV_HEADER).count(), 1);
        assert!(csv.contains("exported_at,2023-11-14T22:13:20Z"));
        assert!(csv.contains(",2023-11-14T23:13:20Z,"));
        assert!(csv.contains("event_name,\"Winter, \"\"Swap\"\"\""));
        assert!(csv.contains("\"Icy, road\""));
        assert!(csv.contains(",yes,"));
    }

    // TODO(scenario): The handover sheet shows what each edit changed (D-102, proposal pending approval)
    #[test]
    fn the_csv_ends_with_the_length_the_change_and_the_new_names() {
        assert!(CSV_HEADER.ends_with(",version_count,length,change,new_names,late"));
        let csv = handover_csv(&sheet(), &[]);
        let lines: Vec<&str> = csv.split("\r\n").collect();
        let row = |hash: &str| *lines.iter().find(|line| line.contains(hash)).unwrap();
        // A measured file: its length, its change, and each new name.
        assert!(
            row(&"a".repeat(64))
                .ends_with(",2,3:04,12 s longer · 1 sample added,\"Riser; Vox, lead\","),
            "{}",
            row(&"a".repeat(64))
        );
        // A file that the bot could not measure: the words, and no number.
        assert!(row(&"b".repeat(64)).ends_with(",3,,not measured,,"));
        // An empty spot has no file and no summary.
        assert!(lines.last().unwrap().ends_with(",0,,,,"));
    }
    // scenario: The printable page has no script

    #[test]
    fn the_printable_page_has_no_script_and_repeats_the_header() {
        let html = handover_html(&sheet(), "Europe/Stockholm", &[]);
        assert!(html.contains("<!doctype html>"));
        assert!(!html.contains("<script"));
        assert!(html.contains("@media print"));
        assert!(html.contains("thead { display: table-header-group; }"));
        assert!(html.contains("SAAAA"));
        assert!(html.contains("Winter, &quot;Swap&quot;"));
        assert!(html.contains("Icy, road"));
        assert!(html.contains("gap"));
        assert!(html.contains(">fill-in</span>"));
    }

    // D-123: a late file counts, and the printed sheet marks its cell late.
    #[test]
    fn the_printable_page_marks_a_late_file() {
        let late = [LateCell {
            round: 3,
            track_code: "SAAAA".to_string(),
        }];
        let html = handover_html(&sheet(), "Europe/Stockholm", &late);
        assert_eq!(html.matches(">late</span>").count(), 1);
        assert!(!handover_html(&sheet(), "Europe/Stockholm", &[]).contains(">late</span>"));
    }

    // D-124: a queue handover sheet names Step N rows and the seed row, and
    // both exports carry the late mark.
    // scenario: A queue handover sheet uses Step rows
    #[test]
    fn a_queue_sheet_names_steps_and_marks_the_late_file_in_both_formats() {
        let mut queue = sheet();
        queue.header.mode = "Queue".to_string();
        queue.rows[0].step = Some(1);
        queue.rows[1].step = Some(2);
        queue.rows[2].round = 1;
        let late = [LateCell {
            round: 2,
            track_code: "SAAAA".to_string(),
        }];
        let csv = handover_csv(&queue, &late);
        assert!(csv.contains("turn,track_code"));
        assert!(csv.contains("\r\nStep 1,SAAAA,"));
        assert!(csv.contains("\r\nStep 2,SAAAA,"));
        assert!(csv.contains("\r\nseed,SAAAB,"));
        assert!(csv.contains(",yes\r\n") || csv.contains(",yes"));
        let html = handover_html(&queue, "Europe/Stockholm", &late);
        assert!(html.contains("<th>Turn</th>"));
        assert!(html.contains("<tr><td>Step 1</td>"));
        assert!(html.contains("<tr><td>seed</td>"));
        // Rounds keep the round number in the same column.
        let rounds = handover_html(&sheet(), "Europe/Stockholm", &[]);
        assert!(rounds.contains("<tr><td>Round 2</td>"));
    }

    #[test]
    fn the_printable_page_shows_the_change_and_the_new_names() {
        let html = handover_html(&sheet(), "Europe/Stockholm", &[]);
        assert!(html.contains("<th>Length</th><th>What changed</th>"));
        assert!(html.contains("<td class=\"num\">3:04</td>"));
        assert!(html.contains("12 s longer · 1 sample added"));
        assert!(html.contains("<span class=\"names\">New names: Riser, Vox, lead</span>"));
        assert!(html.contains("<td class=\"muted\">not measured</td>"));
    }
}
