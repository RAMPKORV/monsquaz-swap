//! The two handover exports: a spreadsheet CSV and a printable page.
//!
//! Both formats come from the same `swap_engine::HandoverSheet` read. The CSV
//! uses UTC and a fixed column order so a spreadsheet never guesses a locale.
//! The page uses the host time zone, has no script, and prints on landscape
//! pages with the table header repeated.

use chrono::{DateTime, Utc};
use chrono_tz::Tz;
use swap_engine::{HandoverRow, HandoverSheet};

/// The exact column order. A tool that reads the sheet can rely on it.
pub const CSV_HEADER: &str = "round,track_code,title,holder,planned_holder,status,fill_in,deadline_utc,file_sha256,version_count";

/// The CSV has a small event block, one blank line, and the table. Every
/// value that needs a comma or a quote is quoted the RFC 4180 way.
pub fn handover_csv(sheet: &HandoverSheet) -> String {
    let mut lines = vec![
        format!("event_name,{}", field(&sheet.header.event_name)),
        format!("mode,{}", field(&sheet.header.mode)),
        format!("commitment,{}", field(&sheet.header.commitment)),
        format!("schedule_version,{}", sheet.header.schedule_version),
        format!("exported_at,{}", iso_utc(sheet.header.exported_at)),
        format!("rounds,{}", sheet.header.rounds),
        format!("tracks,{}", sheet.header.tracks),
        format!("planned_cells,{}", sheet.header.planned_cells),
        format!("gaps,{}", sheet.header.gaps),
        format!("fill_ins,{}", sheet.header.fill_ins),
        format!("rows,{}", sheet.header.rows),
        String::new(),
        CSV_HEADER.to_string(),
    ];
    lines.extend(sheet.rows.iter().map(csv_row));
    lines.join("\r\n")
}

fn csv_row(row: &HandoverRow) -> String {
    [
        row.round.to_string(),
        field(&row.track_code),
        field(row.title.as_deref().unwrap_or("")),
        field(row.holder.as_deref().unwrap_or("")),
        field(row.planned_holder.as_deref().unwrap_or("")),
        field(&row.status),
        if row.fill_in { "yes" } else { "no" }.to_string(),
        row.deadline_at.map(iso_utc).unwrap_or_default(),
        field(row.file_sha256.as_deref().unwrap_or("")),
        row.version_count.to_string(),
    ]
    .join(",")
}

fn field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) || value.starts_with(' ') || value.ends_with(' ') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

fn iso_utc(seconds: i64) -> String {
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| instant.to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
        .unwrap_or_default()
}

fn local_time(seconds: i64, timezone: &str) -> String {
    let zone: Tz = timezone.parse().unwrap_or(chrono_tz::UTC);
    DateTime::<Utc>::from_timestamp(seconds, 0)
        .map(|instant| {
            instant
                .with_timezone(&zone)
                .format("%Y-%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

/// A printable page. It has no script and no remote asset, so a saved file
/// opens and prints offline.
pub fn handover_html(sheet: &HandoverSheet, timezone: &str) -> String {
    let mut rows = String::new();
    for row in &sheet.rows {
        let status_class = match row.status.as_str() {
            "gap" => "status status--gap",
            "submitted" => "status status--ok",
            "skipped" => "status status--warn",
            _ => "status",
        };
        rows.push_str(&format!(
            "<tr><td class=\"num\">{}</td><td class=\"mono\">{}</td><td>{}</td>\
             <td>{}</td><td>{}</td><td><span class=\"{status_class}\">{}</span>{}</td>\
             <td class=\"nowrap\">{}</td><td class=\"mono hash\">{}</td>\
             <td class=\"num\">{}</td></tr>\n",
            row.round,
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
            row.deadline_at
                .map(|seconds| local_time(seconds, timezone))
                .unwrap_or_default(),
            escape(row.file_sha256.as_deref().unwrap_or("")),
            row.version_count,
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
<div><dt>Commitment</dt><dd class=\"mono hash\">{commitment}</dd></div>
<div><dt>Exported</dt><dd>{exported} ({zone})</dd></div>
</dl>
<p class=\"summary\">{tracks} tracks · {planned} planned cells · {gaps} gaps · {fill_ins} {fill_in_word} · {row_count} rows</p>
<table>
<thead>
<tr><th class=\"num\">Round</th><th>Track</th><th>Title</th><th>Holder</th>
<th>Planned holder</th><th>Status</th><th>Deadline</th><th>File SHA-256</th>
<th class=\"num\">Version</th></tr>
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
        commitment = escape(&sheet.header.commitment),
        exported = local_time(sheet.header.exported_at, timezone),
        zone = escape(timezone),
        tracks = sheet.header.tracks,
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
                commitment: "abc123".to_string(),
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
                },
                HandoverRow {
                    round: 2,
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
                },
            ],
        }
    }
    // scenario: The sheet uses the same columns in two locales

    #[test]
    fn the_csv_has_the_exact_header_and_no_locale_surprise() {
        let csv = handover_csv(&sheet());
        let lines: Vec<&str> = csv.split("\r\n").collect();
        assert!(lines.contains(&CSV_HEADER), "the column header is exact");
        assert_eq!(csv.matches(CSV_HEADER).count(), 1);
        assert!(csv.contains("exported_at,2023-11-14T22:13:20Z"));
        assert!(csv.contains(",2023-11-14T23:13:20Z,"));
        assert!(csv.contains("event_name,\"Winter, \"\"Swap\"\"\""));
        assert!(csv.contains("\"Icy, road\""));
        assert!(csv.contains(",yes,"));
    }
    // scenario: The printable page has no script

    #[test]
    fn the_printable_page_has_no_script_and_repeats_the_header() {
        let html = handover_html(&sheet(), "Europe/Stockholm");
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
}
