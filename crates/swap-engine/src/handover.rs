//! The handover sheet: one row for every cell of the schedule.
//!
//! A host can save the sheet at any time. Before the event starts the rows
//! show the planned cells. During the event they show the person who holds
//! each cell now. A plan gap and a fill-in turn each have their own row, so
//! the sheet matches what happened after an offline rebuild.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde::Serialize;
use swap_core::{AssignmentStatus, Role};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Db, FileRecord, FileRepo, ParticipantRepo,
    PlanAssignmentRecord, PlanRepo, RoundRepo, TrackRepo, TrackTitleRepo,
};

use crate::engine::{EngineError, load_event, parse_settings};
use crate::round_summary::{ChangeSummary, summaries_for_event};
use crate::settings::Mode;

/// The event facts at the top of the sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverHeader {
    pub event_name: String,
    pub mode: String,
    /// The plan version, or 0 before a plan exists.
    pub schedule_version: u32,
    /// The export time in UTC seconds.
    pub exported_at: i64,
    /// All rounds: the seed round plus the exchange rounds.
    pub rounds: u32,
    pub tracks: usize,
    /// The planned exchange cells (rounds times tracks, less the gaps).
    pub planned_cells: usize,
    /// The empty planned cells that the matrix calls gaps.
    pub gaps: usize,
    /// The rows that show a fill-in turn.
    pub fill_ins: usize,
    pub rows: usize,
}

/// One readable line of the sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverRow {
    /// The round as people see it. R1 is the seed round.
    pub round: u32,
    /// The queue step, 1-based. `None` for the seed row and for rounds mode
    /// (D-124). The export prints "seed" or "Step N" from this field.
    pub step: Option<u32>,
    pub track_code: String,
    /// The title, when the host has set one.
    pub title: Option<String>,
    /// The person who holds the cell now, or the planned person before the
    /// round opens. Empty for a gap.
    pub holder: Option<String>,
    /// The planned person, when the plan has a cell.
    pub planned_holder: Option<String>,
    /// planned, offered, claimed, submitted, skipped, or gap.
    pub status: String,
    /// True when the holder is a fill-in, or is not the planned person.
    pub fill_in: bool,
    /// The deadline in UTC seconds. The turn time wins over the round time.
    pub deadline_at: Option<i64>,
    /// The SHA-256 of the delivered file for this cell, when one exists.
    pub file_sha256: Option<String>,
    /// The file version at this cell. The seed file is version 1.
    pub version_count: u32,
    /// True when the host imported the version at this cell with an explicit
    /// override (MSW-118).
    pub imported_by_host: bool,
    /// The overridden rule and the host's reason, when the host imported it.
    pub import_override: Option<HandoverImport>,
    /// What the file at this cell holds and what its editor changed (D-102).
    /// `None` for a cell with no file. The sheet is host-only, so the summary
    /// is too (D-100).
    pub summary: Option<ChangeSummary>,
}

/// The audit facts of one overridden host import, for the handover sheet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverImport {
    pub rule: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HandoverSheet {
    pub header: HandoverHeader,
    pub rows: Vec<HandoverRow>,
}

/// Read every cell for one event. This is the single read behind both
/// exports. It writes nothing.
pub fn handover_sheet(db: &Db, event_id: &str, now: i64) -> Result<HandoverSheet, EngineError> {
    let event = load_event(db, event_id)?;
    let settings = parse_settings(&event)?;
    let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
    let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
    let plan = PlanRepo::latest(db.conn(), event_id)?;
    let planned = match &plan {
        Some(plan) => PlanRepo::list_assignments(db.conn(), event_id, plan.version)?,
        None => Vec::new(),
    };
    let assignments = AssignmentRepo::list_for_event(db.conn(), event_id)?;
    let titles: HashMap<String, String> = TrackTitleRepo::list_for_event(db.conn(), event_id)?
        .into_iter()
        .map(|title| (title.track_code, title.title))
        .filter(|(_, title)| !title.trim().is_empty())
        .collect();
    let rounds = RoundRepo::list_for_event(db.conn(), event_id)?;
    let round_deadline = |round_no: u32| {
        rounds
            .iter()
            .find(|round| round.round_no == round_no)
            .and_then(|round| round.deadline_at)
    };
    let name_for = |user_id: &str| {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .map(|participant| participant.display_name.clone())
            .unwrap_or_else(|| user_id.to_string())
    };
    let is_fill_in = |user_id: &str| {
        participants
            .iter()
            .find(|participant| participant.user_id == user_id)
            .is_some_and(|participant| participant.role == Role::FillIn)
    };
    let mut files: HashMap<String, Vec<FileRecord>> = HashMap::new();
    for track in &tracks {
        files.insert(
            track.code.clone(),
            FileRepo::list_for_track(db.conn(), event_id, &track.code)?,
        );
    }
    let file_for = |track: &str, holder: &str| -> Option<&FileRecord> {
        files.get(track).and_then(|versions| {
            versions
                .iter()
                .filter(|file| file.holder_id == holder)
                .max_by_key(|file| file.created_at)
        })
    };

    let mut rows = Vec::new();

    // R1: the seed round. One row for each seeded track.
    for track in &tracks {
        let owner = name_for(&track.owner_id);
        let file = file_for(&track.code, &track.owner_id);
        rows.push(HandoverRow {
            round: 1,
            step: None,
            track_code: track.code.clone(),
            title: titles.get(&track.code).cloned(),
            holder: Some(owner.clone()),
            planned_holder: Some(owner),
            status: if file.is_some() {
                "submitted".to_string()
            } else {
                "planned".to_string()
            },
            fill_in: false,
            deadline_at: round_deadline(1),
            file_sha256: file.map(|file| file.sha256.clone()),
            version_count: file.map(|file| file.version).unwrap_or(0),
            imported_by_host: false,
            import_override: None,
            summary: None,
        })
    }

    let track_codes: Vec<&str> = tracks.iter().map(|track| track.code.as_str()).collect();
    match &plan {
        Some(plan) => {
            let cells: BTreeMap<(u32, &str), &PlanAssignmentRecord> = planned
                .iter()
                .map(|cell| ((cell.round, cell.track_code.as_str()), cell))
                .collect();
            for round in 0..plan.rounds {
                let round_no = round + 2;
                for track_code in &track_codes {
                    let planned_cell = cells.get(&(round, *track_code));
                    let actual = latest_assignment(&assignments, round, track_code);
                    let row = match (planned_cell, actual) {
                        (Some(cell), Some(assignment)) => holder_row(
                            round_no,
                            None,
                            track_code,
                            &titles,
                            &name_for(&assignment.participant_id),
                            Some(&name_for(&cell.participant_id)),
                            assignment.status,
                            assignment.participant_id != cell.participant_id
                                || is_fill_in(&assignment.participant_id),
                            assignment.due_at.or(round_deadline(round_no)),
                            file_for(track_code, &assignment.participant_id),
                        ),
                        (Some(cell), None) => {
                            let planned_name = name_for(&cell.participant_id);
                            if round_opened(&assignments, round) {
                                // The plan cell became a gap before the round
                                // opened, because the person left.
                                gap_row(round_no, track_code, &titles, round_deadline(round_no))
                            } else {
                                HandoverRow {
                                    round: round_no,
                                    step: None,
                                    track_code: track_code.to_string(),
                                    title: titles.get(*track_code).cloned(),
                                    holder: Some(planned_name.clone()),
                                    planned_holder: Some(planned_name),
                                    status: "planned".to_string(),
                                    fill_in: false,
                                    deadline_at: round_deadline(round_no),
                                    file_sha256: None,
                                    version_count: 0,
                                    imported_by_host: false,
                                    import_override: None,
                                    summary: None,
                                }
                            }
                        }
                        (None, Some(assignment)) => holder_row(
                            round_no,
                            None,
                            track_code,
                            &titles,
                            &name_for(&assignment.participant_id),
                            None,
                            assignment.status,
                            true,
                            assignment.due_at.or(round_deadline(round_no)),
                            file_for(track_code, &assignment.participant_id),
                        ),
                        (None, None) => {
                            gap_row(round_no, track_code, &titles, round_deadline(round_no))
                        }
                    };
                    rows.push(row);
                }
            }
        }
        None => {
            // Queue events have no plan. Each offer is a row, in wave order.
            let mut live: Vec<&AssignmentRecord> = assignments.iter().collect();
            live.sort_by(|left, right| {
                (left.round, left.track_code.as_str(), left.created_at).cmp(&(
                    right.round,
                    right.track_code.as_str(),
                    right.created_at,
                ))
            });
            for assignment in live {
                rows.push(holder_row(
                    assignment.round + 2,
                    Some(assignment.round + 1),
                    &assignment.track_code,
                    &titles,
                    &name_for(&assignment.participant_id),
                    None,
                    assignment.status,
                    is_fill_in(&assignment.participant_id),
                    assignment.due_at.or(round_deadline(assignment.round + 2)),
                    file_for(&assignment.track_code, &assignment.participant_id),
                ));
            }
        }
    }

    // D-102: what the file at each cell holds, and what its editor changed.
    let summaries = summaries_for_event(db, event_id)?;
    for row in &mut rows {
        if row.version_count > 0 {
            let file_id = format!("{event_id}:{}:{}", row.track_code, row.version_count);
            row.summary = summaries.get(&file_id).cloned();
        }
    }

    // MSW-118: the sheet shows the rule and the reason behind an overridden
    // host import. The audit log is the source; no extra table is needed.
    let mut imported_names: HashSet<(String, String)> = HashSet::new();
    for (track, versions) in &files {
        let mut latest: HashMap<&str, &FileRecord> = HashMap::new();
        for file in versions {
            latest.insert(file.holder_id.as_str(), file);
        }
        for (holder, file) in latest {
            if file.source == "host_import" {
                imported_names.insert((track.clone(), name_for(holder)));
            }
        }
    }
    let mut override_for: HashMap<(String, String), HandoverImport> = HashMap::new();
    for entry in AuditRepo::list_for_event(db.conn(), event_id)? {
        if entry.action != "File imported by host with override" {
            continue;
        }
        let Ok(detail) = serde_json::from_str::<serde_json::Value>(&entry.detail_json) else {
            continue;
        };
        let track = detail.get("trackCode").and_then(|value| value.as_str());
        let user = detail.get("userId").and_then(|value| value.as_str());
        let rule = detail.get("rule").and_then(|value| value.as_str());
        let reason = detail.get("reason").and_then(|value| value.as_str());
        if let (Some(track), Some(user), Some(rule), Some(reason)) = (track, user, rule, reason) {
            override_for
                .entry((track.to_string(), name_for(user)))
                .or_insert_with(|| HandoverImport {
                    rule: rule.to_string(),
                    reason: reason.to_string(),
                });
        }
    }
    for row in &mut rows {
        let Some(holder) = &row.holder else {
            continue;
        };
        let key = (row.track_code.clone(), holder.clone());
        row.imported_by_host = imported_names.contains(&key);
        row.import_override = override_for.get(&key).cloned();
    }

    let planned_cells = planned.len();
    let gaps = match &plan {
        Some(plan) => crate::counts::plan_gaps(plan.rounds, tracks.len(), planned_cells) as usize,
        None => 0,
    };
    let fill_ins = rows.iter().filter(|row| row.fill_in).count();
    let total_rounds = crate::counts::total_rounds(
        plan.as_ref().map(|plan| plan.rounds),
        !rounds.is_empty(),
        tracks.len(),
        settings.rounds,
    );
    let header = HandoverHeader {
        event_name: event.name.clone(),
        mode: match settings.mode {
            Mode::Classic => "Classic".to_string(),
            Mode::Queue => "Queue".to_string(),
        },
        schedule_version: plan.as_ref().map(|plan| plan.version).unwrap_or(0),
        exported_at: now,
        rounds: total_rounds,
        tracks: tracks.len(),
        planned_cells,
        gaps,
        fill_ins,
        rows: rows.len(),
    };
    Ok(HandoverSheet { header, rows })
}

fn latest_assignment<'a>(
    assignments: &'a [AssignmentRecord],
    round: u32,
    track_code: &str,
) -> Option<&'a AssignmentRecord> {
    assignments
        .iter()
        .filter(|assignment| assignment.round == round && assignment.track_code == track_code)
        .max_by_key(|assignment| (assignment.offered_at, assignment.created_at))
}

/// A round has started once the engine has an assignment in it. A future
/// round has no row yet.
fn round_opened(assignments: &[AssignmentRecord], round: u32) -> bool {
    assignments
        .iter()
        .any(|assignment| assignment.round == round)
}

#[allow(clippy::too_many_arguments)]
fn holder_row(
    round: u32,
    step: Option<u32>,
    track_code: &str,
    titles: &HashMap<String, String>,
    holder: &str,
    planned_holder: Option<&str>,
    status: AssignmentStatus,
    fill_in: bool,
    deadline_at: Option<i64>,
    file: Option<&FileRecord>,
) -> HandoverRow {
    HandoverRow {
        round,
        step,
        track_code: track_code.to_string(),
        title: titles.get(track_code).cloned(),
        holder: Some(holder.to_string()),
        planned_holder: planned_holder.map(str::to_string),
        status: status_label(status).to_string(),
        fill_in,
        deadline_at,
        file_sha256: file.map(|file| file.sha256.clone()),
        version_count: file.map(|file| file.version).unwrap_or(0),
        imported_by_host: false,
        import_override: None,
        summary: None,
    }
}

fn gap_row(
    round: u32,
    track_code: &str,
    titles: &HashMap<String, String>,
    round_deadline: Option<i64>,
) -> HandoverRow {
    HandoverRow {
        round,
        step: None,
        track_code: track_code.to_string(),
        title: titles.get(track_code).cloned(),
        holder: None,
        planned_holder: None,
        status: "gap".to_string(),
        fill_in: false,
        deadline_at: round_deadline,
        file_sha256: None,
        version_count: 0,
        imported_by_host: false,
        import_override: None,
        summary: None,
    }
}

/// The six statuses that the sheet promises. A late turn is still claimed,
/// and an expired offer is the same dead end as a skip.
fn status_label(status: AssignmentStatus) -> &'static str {
    match status {
        AssignmentStatus::Offered => "offered",
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => "claimed",
        AssignmentStatus::Submitted => "submitted",
        AssignmentStatus::SkippedBeforeClaim
        | AssignmentStatus::SkippedAfterClaim
        | AssignmentStatus::Expired
        | AssignmentStatus::Revoked
        | AssignmentStatus::Superseded => "skipped",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{
        JoinRequest, SubmitRequest, claim, create_event_with_secret, generate_schedule,
        join_with_seed, lock_roster, open_round, open_seed_round, start_event, start_queue_event,
        submit,
    };
    use crate::prepare::PassthroughPreparer;
    use crate::settings::EventSettings;
    use swap_db::ParticipantRepo;
    use swap_files::BlobStore;

    fn seed(db: &Db, store: &BlobStore, index: u8, now: i64) {
        let user = format!("user-{index}");
        let mut bytes = b"IMPM".to_vec();
        bytes.push(index);
        bytes.resize(64, index);
        join_with_seed(
            db,
            store,
            &PassthroughPreparer,
            &JoinRequest {
                event_id: "evt-1",
                user_id: &user,
                display_name: &format!("Person {index}"),
                timezone: "Europe/Stockholm",
                max_handoffs: 5,
                filename: "seed.it",
                bytes: &bytes,
            },
            now,
        )
        .unwrap();
    }

    /// Five seeds and a committed two-round plan with no round open.
    fn scheduled_event(db: &Db, store: &BlobStore) {
        let settings = EventSettings {
            rounds: Some(2),
            ..EventSettings::default()
        };
        create_event_with_secret(
            db,
            "evt-1",
            "Handover Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(db, "evt-1", 2_000, None, 1_000).unwrap();
        for index in 1..=5 {
            seed(db, store, index, 1_100);
        }
        lock_roster(db, "evt-1", 1_500).unwrap();
        generate_schedule(db, "evt-1", 1_600).unwrap();
    }

    /// A MOD with named samples. Each sample holds 8 bytes of audio, filled
    /// with its `fill` byte, so two samples with one fill are the same audio.
    fn mod_with(title: &str, samples: &[(&str, u8)], patterns: u8) -> Vec<u8> {
        let mut bytes = vec![0u8; 1084];
        bytes[..title.len()].copy_from_slice(title.as_bytes());
        for (index, (name, _)) in samples.iter().enumerate() {
            let header = 20 + index * 30;
            bytes[header..header + name.len()].copy_from_slice(name.as_bytes());
            // The length in 16-bit words, big-endian: 8 bytes.
            bytes[header + 22..header + 24].copy_from_slice(&4u16.to_be_bytes());
        }
        bytes[950] = patterns;
        for index in 0..patterns {
            bytes[952 + index as usize] = index;
        }
        bytes[1080..1084].copy_from_slice(b"M.K.");
        bytes.resize(1084 + patterns as usize * 1024, 0);
        for (_, fill) in samples {
            bytes.extend_from_slice(&[*fill; 8]);
        }
        bytes
    }

    fn mod_event(db: &Db) {
        let settings = EventSettings {
            rounds: Some(2),
            track_format: Some("mod".to_string()),
            ..EventSettings::default()
        };
        create_event_with_secret(
            db,
            "evt-1",
            "Names Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(db, "evt-1", 2_000, None, 1_000).unwrap();
    }

    // scenario: The scrub keeps the sample names and the instrument names
    // scenario: The scrub blanks a name that holds the sender's own name
    // scenario: The host sees what one edit changed
    // scenario: The change summary never reaches a participant
    #[test]
    fn names_survive_the_handoff_and_the_host_sees_what_an_edit_changed() {
        use crate::engine::join_with_seed_from;
        use crate::prepare::OpenMptPreparer;
        use swap_db::DeliveryRepo;

        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        mod_event(&db);
        // The real scrub, without the sidecar: no A/B render, no length.
        let preparer = OpenMptPreparer::unverified();
        for (index, name, handle) in [
            (1u8, "Hana", "hana_k"),
            (2, "Tove", "tove"),
            (3, "Ari", "ari"),
        ] {
            let seed = mod_with(
                "My secret song",
                &[("Trumpet", 10 + index), ("hana_vox", 20 + index)],
                1,
            );
            join_with_seed_from(
                &db,
                &store,
                &preparer,
                &JoinRequest {
                    event_id: "evt-1",
                    user_id: &format!("user-{index}"),
                    display_name: name,
                    timezone: "Europe/Stockholm",
                    max_handoffs: 5,
                    filename: "seed.mod",
                    bytes: &seed,
                },
                &[handle],
                1_100,
            )
            .unwrap();
        }

        // Hana's delivered seed: the title is gone, the pack's name stays, and
        // the name with her own name is blank.
        let hana_track = TrackRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .into_iter()
            .find(|track| track.owner_id == "user-1")
            .unwrap();
        let seed_file = FileRepo::list_for_track(db.conn(), "evt-1", &hana_track.code)
            .unwrap()
            .remove(0);
        let delivered = store.read(&seed_file.sha256).unwrap();
        assert!(delivered[..20].iter().all(|byte| *byte == 0), "the title");
        assert_eq!(&delivered[20..27], b"Trumpet");
        assert!(delivered[50..72].iter().all(|byte| *byte == 0), "her name");
        // Tove's seed keeps "hana_vox": it is not Tove's name.
        let tove_track = TrackRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .into_iter()
            .find(|track| track.owner_id == "user-2")
            .unwrap();
        let tove_seed = FileRepo::list_for_track(db.conn(), "evt-1", &tove_track.code)
            .unwrap()
            .remove(0);
        assert_eq!(&store.read(&tove_seed.sha256).unwrap()[50..58], b"hana_vox");

        lock_roster(&db, "evt-1", 1_500).unwrap();
        generate_schedule(&db, "evt-1", 1_600).unwrap();
        start_event(&db, "evt-1", 1_700).unwrap();
        open_round(&db, "evt-1", 0, 2_000).unwrap();
        let turn = AssignmentRepo::list_active(db.conn(), "evt-1")
            .unwrap()
            .into_iter()
            .find(|assignment| assignment.track_code == hana_track.code)
            .unwrap();
        claim(&db, &store, "evt-1", &turn.id, &turn.participant_id, 2_100).unwrap();
        // The editor keeps both samples of the seed, adds a riser, and writes
        // two more patterns. The second sample has no name: the scrub blanked
        // it in the seed, and its audio is the same.
        let edit = mod_with("", &[("Trumpet", 11), ("", 21), ("Riser", 99)], 3);
        submit(
            &db,
            &store,
            &preparer,
            &SubmitRequest {
                event_id: "evt-1",
                user_id: &turn.participant_id,
                filename: "edit.mod",
                bytes: &edit,
            },
            2_200,
        )
        .unwrap();

        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();
        let seed_row = sheet
            .rows
            .iter()
            .find(|row| row.round == 1 && row.track_code == hana_track.code)
            .unwrap();
        let seed_summary = seed_row.summary.as_ref().expect("the seed has a file");
        assert!(seed_summary.summarised);
        // A seed has no version before it, and no sidecar means no length.
        assert_eq!(seed_summary.change, None);
        assert_eq!(seed_summary.length, None);
        let edit_row = sheet
            .rows
            .iter()
            .find(|row| row.round == 2 && row.track_code == hana_track.code)
            .unwrap();
        let summary = edit_row.summary.as_ref().expect("the edit has a file");
        assert!(summary.summarised);
        assert_eq!(summary.change.as_deref(), Some("1 sample added"));
        assert_eq!(summary.new_names, ["Riser"]);

        // D-100: the summary is for the host. No queued message carries it.
        for row in DeliveryRepo::pending(db.conn(), 1_000).unwrap() {
            let payload = String::from_utf8_lossy(&row.payload).into_owned();
            for leak in ["sample added", "Riser", "not measured"] {
                assert!(!payload.contains(leak), "{leak} is in a message: {payload}");
            }
        }
    }

    #[test]
    fn the_sheet_has_every_planned_cell_and_totals_match_the_matrix() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);

        let plan = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        let planned = PlanRepo::list_assignments(db.conn(), "evt-1", plan.version).unwrap();
        let tracks = TrackRepo::list_for_event(db.conn(), "evt-1").unwrap();
        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();

        assert_eq!(sheet.header.schedule_version, plan.version);
        assert_eq!(sheet.header.planned_cells, planned.len());
        assert_eq!(
            sheet.header.gaps,
            plan.rounds as usize * tracks.len() - planned.len()
        );
        assert_eq!(sheet.header.tracks, tracks.len());
        assert_eq!(sheet.header.rounds, plan.rounds + 1);
        assert_eq!(sheet.header.rows, tracks.len() * (plan.rounds as usize + 1));

        // Every planned cell is in the sheet, one row per round and track.
        for cell in &planned {
            let row = sheet
                .rows
                .iter()
                .find(|row| row.round == cell.round + 2 && row.track_code == cell.track_code)
                .expect("the planned cell has a row");
            assert_eq!(row.status, "planned");
            assert!(!row.fill_in);
            assert!(row.planned_holder.is_some());
        }
        // The seed round rows carry the seed file.
        assert_eq!(
            sheet
                .rows
                .iter()
                .filter(|row| row.round == 1 && row.status == "submitted")
                .count(),
            tracks.len()
        );
    }

    // scenario: The host saves the sheet during the event
    #[test]
    fn the_sheet_reports_the_actual_holder_and_the_delivered_hash() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);
        start_event(&db, "evt-1", 1_700).unwrap();
        open_round(&db, "evt-1", 0, 2_000).unwrap();
        let active = AssignmentRepo::list_active(db.conn(), "evt-1").unwrap();
        let target = active.first().unwrap().clone();
        claim(
            &db,
            &store,
            "evt-1",
            &target.id,
            &target.participant_id,
            2_100,
        )
        .unwrap();
        let mut bytes = b"IMPM".to_vec();
        bytes.resize(128, 7);
        let submitted = submit(
            &db,
            &store,
            &PassthroughPreparer,
            &SubmitRequest {
                event_id: "evt-1",
                user_id: &target.participant_id,
                filename: "edit.it",
                bytes: &bytes,
            },
            2_200,
        )
        .unwrap();

        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();
        let row = sheet
            .rows
            .iter()
            .find(|row| row.round == 2 && row.track_code == target.track_code)
            .expect("the submitted cell has a row");
        let participant = ParticipantRepo::get(db.conn(), "evt-1", &target.participant_id)
            .unwrap()
            .unwrap();
        assert_eq!(
            row.holder.as_deref(),
            Some(participant.display_name.as_str())
        );
        assert_eq!(row.status, "submitted");
        assert_eq!(row.file_sha256.as_deref(), Some(submitted.sha256.as_str()));
        assert_eq!(row.version_count, submitted.version);
        assert!(!row.fill_in);
    }

    // scenario: A gap and a fill-in are explicit rows
    #[test]
    fn a_gap_and_a_fill_in_are_explicit_rows() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        scheduled_event(&db, &store);
        let plan = PlanRepo::latest(db.conn(), "evt-1").unwrap().unwrap();
        let planned = PlanRepo::list_assignments(db.conn(), "evt-1", plan.version).unwrap();
        let first = planned.iter().find(|cell| cell.round == 0).unwrap().clone();
        let second = planned
            .iter()
            .find(|cell| cell.round == 0 && cell.track_code != first.track_code)
            .unwrap()
            .clone();
        // The first cell is gone: a gap. The second gets another person.
        for cell in [&first, &second] {
            db.conn()
                .execute(
                    "DELETE FROM plan_assignments
                     WHERE event_id = ?1 AND plan_version = ?2 AND round = ?3 AND track_code = ?4",
                    rusqlite::params![
                        &cell.event_id,
                        cell.plan_version as i64,
                        cell.round as i64,
                        &cell.track_code
                    ],
                )
                .unwrap();
        }
        let fill_in = ParticipantRepo::list_for_event(db.conn(), "evt-1")
            .unwrap()
            .into_iter()
            .find(|participant| participant.user_id != second.participant_id)
            .unwrap();
        AssignmentRepo::insert(
            db.conn(),
            &AssignmentRecord {
                id: "fill-in-cell".to_string(),
                event_id: "evt-1".to_string(),
                track_code: second.track_code.clone(),
                participant_id: fill_in.user_id.clone(),
                round: 0,
                status: AssignmentStatus::Submitted,
                offered_at: 2_000,
                claimed_at: Some(2_050),
                due_at: Some(2_500),
                submitted_at: Some(2_100),
                created_at: 2_000,
                updated_at: 2_100,
                extension_secs: 0,
                claim_deadline_at: Some(2_100),
                late_by_host: false,
            },
        )
        .unwrap();

        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();
        let gap = sheet
            .rows
            .iter()
            .find(|row| row.round == 2 && row.track_code == first.track_code)
            .unwrap();
        assert_eq!(gap.status, "gap");
        assert!(gap.holder.is_none());
        assert!(gap.planned_holder.is_none());
        assert!(gap.file_sha256.is_none());

        let filled = sheet
            .rows
            .iter()
            .find(|row| row.round == 2 && row.track_code == second.track_code)
            .unwrap();
        assert_eq!(filled.status, "submitted");
        assert!(filled.fill_in);
        assert_eq!(
            filled.holder.as_deref(),
            Some(fill_in.display_name.as_str())
        );
        assert_eq!(sheet.header.fill_ins, 1);
    }

    // D-124: the queue sheet uses Step N rows, and the seed row has no step.
    #[test]
    fn a_queue_sheet_uses_step_rows() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        let settings = EventSettings {
            mode: crate::settings::Mode::Queue,
            handoff_policy: Some("Flexible".to_string()),
            queue_claims_per_participant: Some(2),
            ..EventSettings::default()
        };
        create_event_with_secret(
            &db,
            "evt-1",
            "Queue Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(&db, "evt-1", 2_000, None, 1_000).unwrap();
        for index in 0..3 {
            seed(&db, &store, index, 1_100);
        }
        lock_roster(&db, "evt-1", 1_500).unwrap();
        start_queue_event(&db, "evt-1", 1_600).unwrap();
        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();
        assert!(
            sheet
                .rows
                .iter()
                .filter(|row| row.round == 1)
                .all(|row| row.step.is_none()),
            "the seed rows have no step"
        );
        let steps: Vec<u32> = sheet.rows.iter().filter_map(|row| row.step).collect();
        assert_eq!(steps, vec![1, 1, 1], "the first wave is Step 1");
    }

    #[test]
    fn the_sheet_before_a_plan_has_the_seed_rows() {
        let directory = tempfile::tempdir().unwrap();
        let store = BlobStore::new(directory.path().join("files"));
        let db = Db::open_in_memory().unwrap();
        let settings = EventSettings {
            ..EventSettings::default()
        };
        create_event_with_secret(
            &db,
            "evt-1",
            "Early Swap",
            42,
            &settings,
            Some("0000000000000000000000000000002a"),
            1_000,
        )
        .unwrap();
        open_seed_round(&db, "evt-1", 2_000, None, 1_000).unwrap();
        seed(&db, &store, 1, 1_100);
        seed(&db, &store, 2, 1_100);
        let sheet = handover_sheet(&db, "evt-1", 9_000).unwrap();
        assert_eq!(sheet.header.schedule_version, 0);
        // One seed round plus the one exchange round that 2 seeds allow.
        assert_eq!(sheet.header.rounds, 2);
        assert_eq!(sheet.header.rows, 2);
        assert!(sheet.rows.iter().all(|row| row.round == 1));
        assert!(
            sheet
                .rows
                .iter()
                .all(|row| row.status == "submitted" && row.version_count == 1)
        );
    }
}
