//! Setup edits the current event (MSW-202).
//!
//! Before the roster lock every setting changes. After the lock only the
//! round length, the extension policy, and the auto-skip grace change. A change that would break the
//! plan, the stored files, or the stored people is refused. Each changed
//! field writes one audit entry.

use swap_core::{EventState, RoundKind, RoundStatus};
use swap_db::{AuditRepo, Db, EventRepo, FileRepo, PlanRecord, PlanRepo, RoundRepo, TrackRepo};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, RoundLengthReason, SettingsLock,
    create_event_with_secret, editable_fields, generate_schedule, join_with_seed, lock_roster,
    open_seed_round, start_event, update_event_settings,
};
use swap_files::BlobStore;

const EVENT: &str = "evt-1";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 2_000;
const T2: i64 = 2_100;
const T3: i64 = 2_200;
const HOUR: i64 = 3_600;

fn seed_bytes(tag: u8) -> Vec<u8> {
    let mut bytes = b"IMPM".to_vec();
    bytes.push(tag);
    bytes.resize(64, tag);
    bytes
}

struct Fixture {
    db: Db,
    _directory: tempfile::TempDir,
}

impl Fixture {
    /// A classic event in Signup with `seeds` seeded tracks.
    fn seeded(seeds: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let db = Db::open(directory.path().join("swap.db")).unwrap();
        let store = BlobStore::new(directory.path().join("blobs"));
        let settings = EventSettings {
            ..EventSettings::default()
        };
        create_event_with_secret(&db, EVENT, "Winter Swap", 42, &settings, Some(SECRET), T0)
            .unwrap();
        open_seed_round(&db, EVENT, T0 + 1_000_000, None, T0).unwrap();
        for index in 0..seeds {
            join_with_seed(
                &db,
                &store,
                &PassthroughPreparer,
                &JoinRequest {
                    event_id: EVENT,
                    user_id: &format!("u-{index}"),
                    display_name: &format!("User {index}"),
                    timezone: "UTC",
                    max_handoffs: 20,
                    filename: "seed.it",
                    bytes: &seed_bytes(index as u8),
                },
                T0,
            )
            .unwrap();
        }
        Self {
            db,
            _directory: directory,
        }
    }

    /// The same fixture with the roster locked, the plan generated, and the
    /// event started. Every stored condition is real.
    fn started(seeds: usize) -> Self {
        let fixture = Self::seeded(seeds);
        lock_roster(&fixture.db, EVENT, T1).unwrap();
        generate_schedule(&fixture.db, EVENT, T2).unwrap();
        start_event(&fixture.db, EVENT, T3).unwrap();
        fixture
    }

    fn settings(&self) -> EventSettings {
        let event = EventRepo::get(self.db.conn(), EVENT).unwrap().unwrap();
        serde_json::from_str(&event.settings_json).unwrap()
    }

    fn state(&self) -> EventState {
        EventRepo::get(self.db.conn(), EVENT)
            .unwrap()
            .unwrap()
            .state
    }

    fn audit_actions(&self) -> Vec<String> {
        AuditRepo::list_for_event(self.db.conn(), EVENT)
            .unwrap()
            .into_iter()
            .map(|entry| entry.action)
            .collect()
    }

    /// A plan that exists before the roster lock. The engine cannot create
    /// one in Signup, so the test writes the row directly.
    fn plant_plan(&self, rounds: u32) {
        PlanRepo::insert(
            self.db.conn(),
            &PlanRecord {
                event_id: EVENT.to_string(),
                version: 1,
                seed: 42,
                rounds,
                settings_json: serde_json::to_string(&self.settings()).unwrap(),
                committed_at: T1,
                reason: None,
            },
        )
        .unwrap();
    }
}
// scenario: A schedule change clears the plan

#[test]
fn the_host_edits_before_the_lock_and_the_plan_is_cleared() {
    let fixture = Fixture::seeded(3);
    assert_eq!(fixture.state(), EventState::Signup);
    assert_eq!(SettingsLock::of(fixture.state()), SettingsLock::Open);
    fixture.plant_plan(2);

    let mut next = fixture.settings();
    next.rounds = Some(4);
    next.extension_policy = swap_engine::ExtensionPolicy::AutoFirstSixHours;

    let outcome = update_event_settings(
        &fixture.db,
        EVENT,
        "Spring Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .expect("the host changes the rounds before the lock");

    assert!(outcome.plan_cleared);
    assert_eq!(
        outcome.notice.as_deref(),
        Some("The plan was cleared because the rounds changed. Generate it again.")
    );
    assert_eq!(fixture.settings().rounds, Some(4));
    let event = EventRepo::get(fixture.db.conn(), EVENT).unwrap().unwrap();
    assert_eq!(event.name, "Spring Swap");
    assert!(
        PlanRepo::latest(fixture.db.conn(), EVENT)
            .unwrap()
            .is_none(),
        "the plan that no longer matches the rounds is void"
    );
    let audit = fixture.audit_actions();
    assert!(
        audit
            .iter()
            .any(|action| action == "Settings changed: rounds Automatic -> 4"),
        "{audit:?}"
    );
    assert!(
        audit
            .iter()
            .any(|action| action == "Settings changed: extension policy Always ask the host -> Approve the first 6 hours at once"),
        "{audit:?}"
    );
    assert!(
        audit
            .iter()
            .any(|action| action.contains("name Winter Swap -> Spring Swap")),
        "{audit:?}"
    );
    assert_eq!(
        audit
            .iter()
            .filter(|a| a.starts_with("Settings changed"))
            .count(),
        3
    );
}
// scenario: A locked event refuses a core setting

#[test]
fn a_locked_field_refuses_and_names_when_it_locked() {
    let fixture = Fixture::started(3);

    let mut next = fixture.settings();
    next.rounds = Some(3);

    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 10,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The rounds cannot change after Round 1 closes."
    );
    assert_eq!(fixture.settings().rounds, None);
    assert!(
        !fixture
            .audit_actions()
            .iter()
            .any(|action| action.starts_with("Settings changed")),
        "a refused change writes no audit change"
    );
}

#[test]
fn the_safe_subset_applies_after_the_lock() {
    let fixture = Fixture::started(3);
    let before = RoundRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let round_2 = before
        .iter()
        .find(|round| round.round_no == 2)
        .unwrap()
        .deadline_at
        .unwrap();
    let round_3 = before
        .iter()
        .find(|round| round.round_no == 3)
        .unwrap()
        .deadline_at
        .unwrap();
    assert_eq!(
        round_3 - round_2,
        24 * HOUR,
        "the final round follows the round window"
    );

    let mut next = fixture.settings();
    next.round_window_secs = 48 * HOUR;
    next.extension_policy = swap_engine::ExtensionPolicy::AutoFirstSixHours;
    next.auto_skip_grace_hours = Some(12);

    let outcome = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 10,
    )
    .expect("the round length, the extension policy, and the auto-skip stay editable");

    assert!(!outcome.plan_cleared);
    assert_eq!(outcome.notice, None);
    let saved = fixture.settings();
    assert_eq!(saved.round_window_secs, 48 * HOUR);
    assert_eq!(
        saved.extension_policy,
        swap_engine::ExtensionPolicy::AutoFirstSixHours
    );
    assert_eq!(saved.auto_skip_grace_hours, Some(12));

    let after = RoundRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let moved_2 = after
        .iter()
        .find(|round| round.round_no == 2)
        .unwrap()
        .deadline_at
        .unwrap();
    let moved_3 = after
        .iter()
        .find(|round| round.round_no == 3)
        .unwrap()
        .deadline_at
        .unwrap();
    assert_eq!(moved_2, round_2 + 24 * HOUR);
    assert_eq!(
        moved_3,
        round_3 + 48 * HOUR,
        "R2 keeps its start and R3 is one new length after it"
    );
    assert_eq!(
        after
            .iter()
            .find(|round| round.round_no == 2)
            .unwrap()
            .status,
        RoundStatus::Planned
    );
}
// scenario: The round length changes after the lock

#[test]
fn a_planned_round_keeps_its_status_when_the_length_changes() {
    let fixture = Fixture::started(4);
    let before = RoundRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let mut next = fixture.settings();
    // 36 h is above the claim window, so the phase chain of a round fits.
    next.round_window_secs = 36 * HOUR;
    update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 10,
    )
    .unwrap();
    let after = RoundRepo::list_for_event(fixture.db.conn(), EVENT).unwrap();
    let mut chain = 0;
    for (before, round) in before.iter().zip(after.iter()) {
        if round.kind != RoundKind::Exchange {
            continue;
        }
        // The first exchange round moves by one delta, the next by two.
        chain += 1;
        assert_eq!(
            round.status,
            RoundStatus::Planned,
            "round {}",
            round.round_no
        );
        assert_eq!(round.deadline_moves, 0, "round {}", round.round_no);
        assert_eq!(
            round.deadline_at,
            Some(before.deadline_at.unwrap() + chain * 12 * HOUR),
            "round {}",
            round.round_no
        );
    }
}
// scenario: A change cannot break stored data

#[test]
fn the_length_cannot_go_below_the_planned_rounds() {
    let fixture = Fixture::seeded(3);
    fixture.plant_plan(2);

    let mut next = fixture.settings();
    next.rounds = Some(1);

    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The event already has 2 editing rounds. A shorter length would drop a planned round."
    );
    assert_eq!(fixture.settings().rounds, None);
}

#[test]
fn a_mode_change_is_refused_once_seeds_exist() {
    let fixture = Fixture::seeded(2);
    assert!(
        !TrackRepo::list_for_event(fixture.db.conn(), EVENT)
            .unwrap()
            .is_empty()
    );

    let mut next = fixture.settings();
    next.mode = swap_engine::Mode::Queue;

    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The mode cannot change because seeds exist."
    );
}

#[test]
fn an_allowlist_change_is_refused_once_files_are_stored() {
    let fixture = Fixture::seeded(2);

    let mut next = fixture.settings();
    next.allowed_extensions = vec!["xm".to_string()];

    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The allowlist cannot change because files are stored."
    );
}

#[test]
fn an_unstored_event_keeps_the_added_file_guard_untouched() {
    let fixture = Fixture::seeded(2);
    // A guard reads real rows. Remove the seed files: the allowlist is then
    // free to change because no file depends on it.
    fixture
        .db
        .conn()
        .execute("DELETE FROM files WHERE event_id = ?1", [EVENT])
        .unwrap();
    assert!(
        FileRepo::list_for_track(fixture.db.conn(), EVENT, "T01")
            .unwrap()
            .is_empty()
    );

    let mut next = fixture.settings();
    next.allowed_extensions = vec!["xm".to_string()];

    update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .expect("no stored file depends on the allowlist");
    assert_eq!(
        fixture.settings().allowed_extensions,
        vec!["xm".to_string()]
    );
}

#[test]
fn the_same_form_writes_nothing() {
    let fixture = Fixture::seeded(2);
    let next = fixture.settings();
    let audit_before = fixture.audit_actions().len();

    let outcome = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .expect("an unchanged form is a no-op");

    assert!(!outcome.plan_cleared);
    assert_eq!(outcome.notice, None);
    assert_eq!(fixture.audit_actions().len(), audit_before);
}
// scenario: A revealed event no longer changes

#[test]
fn a_revealed_event_refuses_every_change() {
    let fixture = Fixture::seeded(2);
    EventRepo::set_state(fixture.db.conn(), EVENT, EventState::Reveal, T2).unwrap();
    assert_eq!(SettingsLock::of(fixture.state()), SettingsLock::Revealed);
    assert!(editable_fields(SettingsLock::Revealed).is_empty());

    let mut next = fixture.settings();
    next.auto_skip_grace_hours = Some(6);
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The auto-skip grace cannot change after the reveal."
    );
}

#[test]
fn an_empty_name_is_refused() {
    let fixture = Fixture::seeded(2);
    let next = fixture.settings();
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "  ",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .unwrap_err();
    assert_eq!(error.to_string(), "the event name is empty");
}

#[test]
fn the_editable_fields_follow_the_lock() {
    let open = editable_fields(SettingsLock::Open);
    assert!(open.contains(&"name"));
    assert!(open.contains(&"rounds"));
    assert!(open.contains(&"allowlist"));
    assert_eq!(
        editable_fields(SettingsLock::RosterLocked),
        vec![
            "round_length",
            "final_round_length",
            "claim_window",
            "extension_policy",
            "auto_skip"
        ]
    );
    assert!(open.contains(&"final_round_length"));
}

// The lock time names the step the host closed: Round 1 in Rounds mode,
// joining in Queue mode.
#[test]
fn the_lock_time_names_round_1_or_joining() {
    use swap_engine::Mode;
    assert_eq!(
        SettingsLock::RosterLocked.when(Mode::Classic),
        Some("after Round 1 closes")
    );
    assert_eq!(
        SettingsLock::RosterLocked.when(Mode::Queue),
        Some("after joining closes")
    );
    assert_eq!(SettingsLock::Open.when(Mode::Queue), None);
    assert_eq!(
        SettingsLock::Revealed.when(Mode::Classic),
        Some("after the reveal")
    );
}

fn deadline(fixture: &Fixture, round_no: u32) -> i64 {
    RoundRepo::get(fixture.db.conn(), EVENT, round_no)
        .unwrap()
        .unwrap()
        .deadline_at
        .unwrap()
}

#[test]
fn the_final_round_follows_the_round_window_by_default() {
    let fixture = Fixture::started(3);
    assert_eq!(fixture.settings().final_round_window_secs, None);
    assert_eq!(
        deadline(&fixture, 3) - deadline(&fixture, 2),
        24 * HOUR,
        "the final round uses the round window"
    );
}

// scenario: The final round length changes after the lock
#[test]
fn the_final_round_length_changes_after_the_lock_and_moves_only_the_final_round() {
    let fixture = Fixture::started(3);
    let round_2 = deadline(&fixture, 2);
    let mut next = fixture.settings();
    next.final_round_window_secs = Some(72 * HOUR);
    update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 10,
    )
    .expect("the final round length stays editable after the lock");
    assert_eq!(fixture.settings().final_round_window_secs, Some(72 * HOUR));
    assert_eq!(deadline(&fixture, 2), round_2, "Round 2 keeps its deadline");
    assert_eq!(deadline(&fixture, 3), round_2 + 72 * HOUR);
    let actions = fixture.audit_actions();
    assert!(
        actions.iter().any(|action| action
            == "Settings changed: final round length Same as the round length -> 72 h"),
        "{actions:?}"
    );
    assert!(
        actions
            .iter()
            .any(|action| action == "Planned round deadlines shifted"),
        "{actions:?}"
    );
}

#[test]
fn the_final_round_length_stays_once_the_final_round_is_open() {
    let fixture = Fixture::started(3);
    let conn = fixture.db.conn();
    conn.execute(
        "UPDATE event_rounds SET status = 'closed' WHERE event_id = ?1 AND round_no = 3",
        [EVENT],
    )
    .unwrap();
    let mut next = fixture.settings();
    next.final_round_window_secs = Some(72 * HOUR);
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 10,
    )
    .unwrap_err();
    assert_eq!(
        error.to_string(),
        "The final round length cannot change after the final round opens."
    );
    assert_eq!(fixture.settings().final_round_window_secs, None);
}

#[test]
fn a_change_to_only_the_final_round_length_is_saved_and_audited() {
    let fixture = Fixture::seeded(2);
    let mut next = fixture.settings();
    next.final_round_window_secs = Some(72 * 3_600);
    update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T2,
    )
    .expect("the final round length changes before the lock");
    assert_eq!(fixture.settings().final_round_window_secs, Some(72 * 3_600));
    assert!(
        fixture.audit_actions().iter().any(|action| action
            == "Settings changed: final round length Same as the round length -> 72 h"),
        "{:?}",
        fixture.audit_actions()
    );
}

// D-033/D-126: the claim window changes until the event starts and locks
// after that (R7 host M4). The edit and claim windows then move together.
// scenario: The claim window locks when the event starts
#[test]
fn the_claim_window_is_editable_until_the_event_starts() {
    let fixture = Fixture::seeded(3);
    lock_roster(&fixture.db, EVENT, T1).unwrap();
    assert_eq!(fixture.state(), EventState::ScheduleReview);
    let mut next = fixture.settings();
    next.claim_window_secs = 6 * HOUR;
    update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &next,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T1 + 1,
    )
    .expect("the claim window changes after joining closes");
    assert_eq!(fixture.settings().claim_window_secs, 6 * HOUR);

    generate_schedule(&fixture.db, EVENT, T2).unwrap();
    start_event(&fixture.db, EVENT, T3).unwrap();
    let mut after = fixture.settings();
    after.claim_window_secs = 12 * HOUR;
    let error = update_event_settings(
        &fixture.db,
        EVENT,
        "Winter Swap",
        &after,
        "Host",
        RoundLengthReason::GroupNeedsTime,
        T3 + 1,
    )
    .unwrap_err();
    assert!(
        matches!(error, EngineError::SettingsLocked { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("claim window"), "{error}");
    assert!(
        error.to_string().contains("after the event starts"),
        "{error}"
    );
    assert_eq!(fixture.settings().claim_window_secs, 6 * HOUR);
}
