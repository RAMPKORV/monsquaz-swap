//! MSW-124: the pack review at seed intake.
//!
//! A seed that differs from the starter pack gets a host review mark. The mark
//! never rejects the seed and never reaches the participant. The host keeps the
//! seed or asks for a new one, and the audit log records the decision.

use swap_db::{AuditRepo, Db, DeliveryRepo};
use swap_engine::{
    EngineError, EventSettings, JoinRequest, PassthroughPreparer, create_event_with_secret,
    decide_seed_review, join_with_seed, lock_roster, open_seed_round, record_seed_review,
    review_card, seed_reviews, upload_pack,
};
use swap_files::{BlobStore, FileError, FileKind, module_profile};

const EVENT: &str = "evt-review";
const SECRET: &str = "0000000000000000000000000000002a";
const T0: i64 = 1_000;
const T1: i64 = 1_100;

struct Fixture {
    db: Db,
    store: BlobStore,
    _directory: tempfile::TempDir,
}

fn fixture() -> Fixture {
    let directory = tempfile::tempdir().unwrap();
    let store = BlobStore::new(directory.path().join("blobs"));
    let db = Db::open_in_memory().unwrap();
    let settings = EventSettings {
        ..EventSettings::default()
    };
    create_event_with_secret(&db, EVENT, "Pack Review", 42, &settings, Some(SECRET), T0).unwrap();
    Fixture {
        db,
        store,
        _directory: directory,
    }
}

/// A minimal IT module with one instrument and one 4-byte sample.
fn it_module(instruments: &[&str], sample_name: &str, sample_data: &[u8]) -> Vec<u8> {
    let data_offset = 0x800usize;
    let mut bytes = vec![0u8; data_offset];
    bytes[..4].copy_from_slice(b"IMPM");
    bytes[0x20..0x22].copy_from_slice(&1u16.to_le_bytes());
    bytes[0x22..0x24].copy_from_slice(&(instruments.len() as u16).to_le_bytes());
    bytes[0x24..0x26].copy_from_slice(&1u16.to_le_bytes());
    let instrument_table = 0xC1;
    for (index, name) in instruments.iter().enumerate() {
        let offset = 0x400 + index * 0x100;
        bytes[instrument_table + index * 4..instrument_table + index * 4 + 4]
            .copy_from_slice(&(offset as u32).to_le_bytes());
        bytes[offset..offset + 4].copy_from_slice(b"IMPI");
        let mut padded = [0u8; 26];
        padded[..name.len()].copy_from_slice(name.as_bytes());
        bytes[offset + 0x20..offset + 0x3A].copy_from_slice(&padded);
    }
    let sample_table = instrument_table + instruments.len() * 4;
    let sample = 0x700usize;
    bytes[sample_table..sample_table + 4].copy_from_slice(&(sample as u32).to_le_bytes());
    bytes[sample..sample + 4].copy_from_slice(b"IMPS");
    let mut padded = [0u8; 26];
    padded[..sample_name.len()].copy_from_slice(sample_name.as_bytes());
    // An IT sample header: the name is at 0x14 and the length at 0x30.
    bytes[sample + 0x14..sample + 0x2E].copy_from_slice(&padded);
    bytes[sample + 0x30..sample + 0x34].copy_from_slice(&(sample_data.len() as u32).to_le_bytes());
    bytes[sample + 0x48..sample + 0x4C].copy_from_slice(&(data_offset as u32).to_le_bytes());
    bytes.extend_from_slice(sample_data);
    bytes
}

fn pack_fixture() -> Fixture {
    let fixture = fixture();
    let pack = it_module(&["Bass"], "kick", b"1234");
    upload_pack(&fixture.db, &fixture.store, EVENT, "template.it", &pack, T0).unwrap();
    open_seed_round(&fixture.db, EVENT, 100_000, None, T0).unwrap();
    fixture
}

fn submit_seed(fixture: &Fixture, user: &str, name: &str, bytes: &[u8]) -> String {
    let join = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: user,
            display_name: name,
            timezone: "Europe/Stockholm",
            max_handoffs: 3,
            filename: "seed.it",
            bytes,
        },
        T1,
    )
    .unwrap();
    join.track_code
}

fn review(
    fixture: &Fixture,
    track: &str,
    user: &str,
    name: &str,
    bytes: &[u8],
) -> Option<swap_engine::SeedReview> {
    record_seed_review(
        &fixture.db,
        &fixture.store,
        EVENT,
        &swap_engine::SeedIntake {
            track_code: track,
            user_id: user,
            display_name: name,
            filename: "seed.it",
            bytes,
        },
        T1,
    )
    .unwrap()
}

fn audit_actions(fixture: &Fixture) -> Vec<(String, String, String)> {
    AuditRepo::list_for_event(fixture.db.conn(), EVENT)
        .unwrap()
        .into_iter()
        .map(|record| {
            (
                record.action,
                record.actor,
                record.subject.unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn a_seed_with_an_added_instrument_is_flagged_and_can_be_kept() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);

    let mark = review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");
    assert_eq!(mark.display_name, "Hana");
    assert_eq!(mark.track_code, track);
    assert!(
        mark.reasons.iter().any(|reason| reason.contains("Lead")),
        "{:?}",
        mark.reasons
    );
    assert!(!mark.fix.is_empty());

    let open = seed_reviews(&fixture.db, EVENT).unwrap();
    assert_eq!(open, vec![mark.clone()]);
    let card = review_card(&open);
    assert!(card.contains("Hana's seed"));
    assert!(!card.contains(&track));
    assert!(card.contains("Lead"));
    assert!(card.contains(&mark.fix));

    let outcome = decide_seed_review(&fixture.db, EVENT, &track, true, "Robin", T1).unwrap();
    assert!(outcome.kept);
    assert!(seed_reviews(&fixture.db, EVENT).unwrap().is_empty());

    let audit = audit_actions(&fixture);
    assert!(
        audit
            .iter()
            .any(|(action, actor, subject)| action == "Seed pack kept"
                && actor == "Robin"
                && subject == &track),
        "{audit:?}"
    );
    // No silent accept: the card is closed, so a new accept fails.
    assert!(matches!(
        decide_seed_review(&fixture.db, EVENT, &track, true, "Robin", T1),
        Err(swap_engine::SeedReviewError::NotOpen(_))
    ));
}

#[test]
fn an_altered_sample_is_flagged() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass"], "kick", b"9999");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);

    let mark = review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");
    assert!(
        mark.reasons.iter().any(|reason| reason.contains("kick")),
        "{:?}",
        mark.reasons
    );
    assert_eq!(seed_reviews(&fixture.db, EVENT).unwrap().len(), 1);
}

#[test]
fn a_seed_that_matches_the_pack_is_not_reported() {
    let fixture = pack_fixture();
    let pack = it_module(&["Bass"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &pack);

    assert!(review(&fixture, &track, "user-hana", "Hana", &pack).is_none());
    assert!(seed_reviews(&fixture.db, EVENT).unwrap().is_empty());
    assert!(
        !audit_actions(&fixture)
            .iter()
            .any(|(action, _, _)| action == "Seed pack review"),
        "a matching seed makes no audit entry"
    );
}

#[test]
fn an_unknown_type_is_refused_and_not_a_review_mark() {
    let fixture = pack_fixture();
    let error = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-hana",
            display_name: "Hana",
            timezone: "Europe/Stockholm",
            max_handoffs: 3,
            filename: "seed.it",
            bytes: b"this is not a module",
        },
        T1,
    )
    .unwrap_err();
    assert!(
        matches!(error, EngineError::File(FileError::UnknownType)),
        "{error}"
    );
    assert!(module_profile(b"this is not a module", FileKind::It).is_none());
    assert!(seed_reviews(&fixture.db, EVENT).unwrap().is_empty());
}

#[test]
fn a_resend_ask_is_audited_and_carries_no_review_mark() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);
    review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");

    let outcome = decide_seed_review(&fixture.db, EVENT, &track, false, "Robin", T1 + 10).unwrap();
    assert!(!outcome.kept);
    assert!(seed_reviews(&fixture.db, EVENT).unwrap().is_empty());
    assert!(
        audit_actions(&fixture)
            .iter()
            .any(|(action, actor, _)| action == "Seed pack resent" && actor == "Robin")
    );
    let pending = DeliveryRepo::pending(fixture.db.conn(), 100).unwrap();
    assert!(
        pending
            .iter()
            .any(|row| row.kind == "dm" && row.recipient_id.as_deref() == Some("user-hana")),
        "the person gets one ask: {pending:?}"
    );
    let text = swap_engine::seed_review::RESEND_DM;
    for forbidden in ["review", "instrument", "sample", "starter pack", "pack"] {
        assert!(
            !text.to_lowercase().contains(forbidden),
            "the participant ask must not name the mark: {text}"
        );
    }
}

// scenario: The pack review ask is disabled after the first step closes
#[test]
fn a_resend_ask_is_disabled_after_round_one_closes() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);
    review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");
    submit_seed(
        &fixture,
        "user-bea",
        "Bea",
        &it_module(&["Bass"], "kick", b"5678"),
    );
    lock_roster(&fixture.db, EVENT, 2_000).unwrap();
    let reason = swap_engine::seed_review::resend_blocked_reason(&fixture.db, EVENT, 2_000)
        .unwrap()
        .expect("the closed step names a reason");
    assert!(reason.contains("Round 1 is closed"), "{reason}");
    assert!(reason.contains("Reopen Round 1"), "{reason}");
    assert!(matches!(
        decide_seed_review(&fixture.db, EVENT, &track, false, "Robin", 2_010),
        Err(swap_engine::seed_review::SeedReviewError::ResendBlocked(_))
    ));
    assert!(
        seed_reviews(&fixture.db, EVENT)
            .unwrap()
            .iter()
            .any(|review| review.track_code == track),
        "the blocked ask keeps the card open"
    );
    // The host can still keep the seed after the close.
    decide_seed_review(&fixture.db, EVENT, &track, true, "Robin", 2_020).unwrap();
}

// The seed deadline also closes the ask: a new seed after it is refused.
#[test]
fn a_resend_ask_is_disabled_after_the_seed_deadline() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);
    review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");
    let after = 100_001;
    let reason = swap_engine::seed_review::resend_blocked_reason(&fixture.db, EVENT, after)
        .unwrap()
        .expect("the passed deadline names a reason");
    assert!(reason.contains("Round 1 deadline passed"), "{reason}");
    assert!(reason.contains("Reopen Round 1"), "{reason}");
    assert!(matches!(
        decide_seed_review(&fixture.db, EVENT, &track, false, "Robin", after),
        Err(swap_engine::seed_review::SeedReviewError::ResendBlocked(_))
    ));
}

#[test]
fn a_matching_replacement_clears_an_older_mark() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);
    review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");

    let fixed = it_module(&["Bass"], "kick", b"1234");
    let joined = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-hana",
            display_name: "Hana",
            timezone: "Europe/Stockholm",
            max_handoffs: 3,
            filename: "seed.it",
            bytes: &fixed,
        },
        T1 + 20,
    )
    .unwrap();
    assert_eq!(joined.track_code, track);
    assert!(review(&fixture, &track, "user-hana", "Hana", &fixed).is_none());
    assert!(seed_reviews(&fixture.db, EVENT).unwrap().is_empty());
}

#[test]
fn an_unrelated_audit_entry_does_not_close_a_mark() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let track = submit_seed(&fixture, "user-hana", "Hana", &seed);
    review(&fixture, &track, "user-hana", "Hana", &seed).expect("a review mark");

    AuditRepo::insert(
        fixture.db.conn(),
        EVENT,
        T1 + 1,
        "Host",
        "Pack uploaded",
        Some(&track),
        "{\"note\":\"an unrelated entry\"}",
    )
    .unwrap();
    assert_eq!(seed_reviews(&fixture.db, EVENT).unwrap().len(), 1);
}

#[test]
fn the_seed_receipt_does_not_name_the_pack_review() {
    let fixture = pack_fixture();
    let seed = it_module(&["Bass", "Lead"], "kick", b"1234");
    let join = join_with_seed(
        &fixture.db,
        &fixture.store,
        &PassthroughPreparer,
        &JoinRequest {
            event_id: EVENT,
            user_id: "user-hana",
            display_name: "Hana",
            timezone: "Europe/Stockholm",
            max_handoffs: 3,
            filename: "seed.it",
            bytes: &seed,
        },
        T1,
    )
    .unwrap();
    review(&fixture, &join.track_code, "user-hana", "Hana", &seed).expect("a review mark");
    for effect in &join.effects {
        if let swap_engine::Effect::Dm { content, .. } = effect {
            for forbidden in ["review", "instrument", "starter pack", "sample"] {
                assert!(
                    !content.to_lowercase().contains(forbidden),
                    "the receipt must not name the mark: {content}"
                );
            }
        }
    }
}
