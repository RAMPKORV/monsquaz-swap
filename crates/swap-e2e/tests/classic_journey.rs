//! The full classic journey: host actions, participant DMs, and reveal.

use std::time::Duration;

use swap_core::{AssignmentStatus, EventState, Membership};
use swap_e2e::{BASE_TIME, HeadlessApp, mod_track, pack_zip};
use swap_engine::EventSettings;

fn timeout() -> Duration {
    Duration::from_secs(20)
}

fn day() -> i64 {
    24 * 60 * 60
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seed_round_collects_seeds_and_sends_the_pack() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("Classic smoke")
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");

    let mira = app.sim.participant("mira").unwrap();
    app.join(mira).expect("the join must send");
    app.wait_for_dm(mira, "Starter pack", timeout())
        .await
        .expect("the pack DM must arrive before the seed ask");
    app.send_file(mira, "mira.mod", &mod_track("Mira seed", 0, 0), "my seed")
        .expect("the seed must send");

    app.wait_for_participant(&event, mira, timeout())
        .await
        .expect("the participant must exist");
    app.wait_for_dm(mira, "Your seed is in:", timeout())
        .await
        .expect("the seed receipt must arrive");

    let membership = app.with_db(|db| {
        swap_db::ParticipantRepo::get(db.conn(), &event, mira)
            .unwrap()
            .unwrap()
            .membership
    });
    assert_eq!(membership, Membership::Seeded);
    let tracks = app.with_db(|db| swap_db::TrackRepo::list_for_event(db.conn(), &event).unwrap());
    assert_eq!(tracks.len(), 1);

    app.shutdown().await;
}

// scenario: A participant reads every time in their own timezone
#[tokio::test(flavor = "multi_thread")]
async fn the_full_classic_journey_reaches_a_reveal() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("The long way around")
        .expect("the event must be created");
    let pack = pack_zip(&[
        ("01-pack.mod", &mod_track("Pack one", 0, 0)),
        ("02-pack.mod", &mod_track("Pack two", 4, 0)),
    ]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");

    let mira = app.sim.participant("mira").unwrap();
    let jonas = app.sim.participant("jonas").unwrap();
    let selma = app.sim.participant("selma").unwrap();
    let theo = app.sim.participant("theo").unwrap();
    let ines = app.sim.participant("ines").unwrap();
    let ada = app.sim.participant("ada").unwrap();
    let rune = app.sim.participant("rune").unwrap();
    let seeded = [mira, jonas, selma, theo, ines];

    // Send one seed at a time. Concurrent seeds let the track-code order differ
    // from the owner order, and some valid Latin rectangles then have no legal
    // single-cell plan edit for the test below.
    for (index, user) in seeded.iter().enumerate() {
        app.join(user).expect("the join must send");
        app.send_file(
            user,
            &format!("seed-{index}.mod"),
            &mod_track(&format!("Seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    app.join(rune).expect("the fill-in join must send");
    for user in seeded {
        app.wait_for_dm(user, "Starter pack", timeout())
            .await
            .expect("the pack DM must arrive");
    }
    app.wait_for_participant(&event, rune, timeout())
        .await
        .expect("the fill-in signup must exist");

    // A second seed replaces the first before the deadline.
    let first_seed = app.with_db(|db| {
        let track = swap_db::TrackRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .find(|track| track.owner_id == mira)
            .expect("mira must own a track");
        swap_db::FileRepo::list_for_track(db.conn(), &event, &track.code)
            .unwrap()
            .first()
            .map(|file| file.sha256.clone())
            .expect("the seed must have a file")
    });
    let replacement = mod_track("Mira replacement", 7, 0);
    app.send_file(mira, "mira-2.mod", &replacement, "better seed")
        .expect("the replacement must send");
    app.wait_for_dm(mira, "It replaces your earlier file", timeout())
        .await
        .expect("the replacement receipt must arrive");
    let replaced_seed = app.with_db(|db| {
        let track = swap_db::TrackRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .find(|track| track.owner_id == mira)
            .unwrap();
        swap_db::FileRepo::list_for_track(db.conn(), &event, &track.code).unwrap()[0]
            .sha256
            .clone()
    });
    assert_ne!(first_seed, replaced_seed);

    // A late seed waits for the host.
    app.advance(8 * day());
    app.join(ada).expect("the late join must send");
    app.send_file(ada, "ada.mod", &mod_track("Late seed", 2, 0), "late seed")
        .expect("the late seed must send");
    app.wait_until("the late seed hold", timeout(), || {
        app.with_db(|db| {
            swap_engine::pending_late_seeds(db, &event)
                .map(|seeds| seeds.len() == 1)
                .unwrap_or(false)
        })
    })
    .await
    .expect("the late seed must wait for the host");
    let late_id = app.with_db(|db| {
        swap_engine::pending_late_seeds(db, &event).unwrap()[0]
            .id
            .clone()
    });
    app.with_db(|db| {
        swap_engine::accept_late_seed(db, &event, &late_id, app.now())
            .expect("the host must accept")
    });

    let lock = app.lock_roster(&event).expect("the roster must lock");
    assert_eq!(lock.active, 6);
    // D-117: the signup with no Round 1 track is dropped at the lock.
    assert_eq!(lock.dropped, 1);
    app.wait_for_dm(rune, "Round 1 closed without your track", timeout())
        .await
        .expect("the dropped signup gets one DM");
    // The host adds the person back as a fill-in.
    app.with_db(|db| {
        swap_engine::mid_event::add_person_as(
            db,
            &event,
            rune,
            "Rune",
            "UTC",
            app.now(),
            &swap_engine::cohost::Actor::Host,
        )
        .expect("the host must add the fill-in")
    });

    let schedule = app
        .generate_schedule(&event)
        .expect("the plan must generate");
    assert_eq!(schedule.rounds, 3);

    // Edit one assignment, then start on the new plan version.
    let edit = app.with_db(|db| {
        for assignment in &schedule.assignments {
            let candidates = swap_engine::plan_edit_candidates(
                db,
                &event,
                assignment.round,
                &assignment.track_code,
            )
            .unwrap_or_default();
            if let Some(candidate) = candidates.first() {
                return Some((
                    assignment.round,
                    assignment.track_code.clone(),
                    candidate.participant_id.clone(),
                ));
            }
        }
        None
    });
    let (edit_round, edit_track, edit_user) = edit.expect("a valid plan edit must exist");
    app.with_db(|db| {
        swap_engine::edit_plan_assignment(
            db,
            &event,
            edit_round,
            &edit_track,
            &edit_user,
            schedule.version,
            app.now(),
        )
        .expect("the host must edit the plan")
    });
    app.start_event(&event).expect("the event must start");
    assert_eq!(
        app.with_db(|db| {
            swap_db::EventRepo::get(db.conn(), &event)
                .unwrap()
                .unwrap()
                .state
        }),
        EventState::Active
    );

    // The first exchange: five submit, one skips, one fill-in picks up.
    app.open_round(&event, 0)
        .expect("the first exchange must open");
    let mut skipped_track = None;
    for (index, user) in [mira, jonas, selma, theo, ines, ada].iter().enumerate() {
        app.claim(user).expect("the claim must send");
        let track = app
            .wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
            .await
            .expect("the claim must land");
        if index == 3 {
            app.skip(user).expect("the skip must send");
            app.wait_for_assignment(&event, user, AssignmentStatus::SkippedAfterClaim, timeout())
                .await
                .expect("the skip must land");
            skipped_track = Some(track);
        } else {
            let edited = mod_track(&format!("Edit {index}"), index as u8 + 2, 1);
            app.send_file(user, &format!("edit-{index}.mod"), &edited, "my edit")
                .expect("the edit must send");
            app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
                .await
                .expect("the edit must land");
        }
    }

    let skipped_track = skipped_track.expect("one track must be skipped");
    app.assign_fill_in(&event, &skipped_track, 2, rune)
        .expect("the host must assign the fill-in");
    app.claim(rune).expect("the fill-in must claim");
    app.wait_for_assignment(&event, rune, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the fill-in must claim");
    app.send_file(
        rune,
        "rune-edit.mod",
        &mod_track("Rune edit", 4, 1),
        "the rescue",
    )
    .expect("the fill-in must submit");
    app.wait_for_assignment(&event, rune, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the fill-in must submit");

    // Move the open deadline. The planned rounds and the reveal shift with it.
    let reveal_before = app.with_db(|db| {
        swap_db::EventRepo::reveal_at(db.conn(), &event)
            .unwrap()
            .unwrap()
    });
    app.move_round_deadline(&event, 2, app.now() + 5 * day(), "A short extension")
        .expect("the host must move the deadline");
    let reveal_after = app.with_db(|db| {
        swap_db::EventRepo::reveal_at(db.conn(), &event)
            .unwrap()
            .unwrap()
    });
    assert!(reveal_after > reveal_before);

    // Three more exchange rounds. Everyone submits.
    for round in 1..3 {
        app.open_round(&event, round).expect("the round must open");
        let participants = [mira, jonas, selma, theo, ines, ada];
        for user in participants {
            app.claim(user).expect("the claim must send");
            app.wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
                .await
                .expect("the claim must land");
            app.send_file(
                user,
                &format!("round-{round}-{user}.mod"),
                &mod_track("Another pass", 1, 1),
                "my edit",
            )
            .expect("the edit must send");
            app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
                .await
                .expect("the edit must land");
        }
    }

    let revealed = app.reveal(&event).expect("the host must reveal");
    assert_eq!(revealed.tracks.len(), 6);
    assert_eq!(
        app.with_db(|db| {
            swap_db::EventRepo::get(db.conn(), &event)
                .unwrap()
                .unwrap()
                .state
        }),
        EventState::Reveal
    );
    assert!(!revealed.effects.is_empty());

    let zip = app.reveal_zip(&event).expect("the ZIP must build");
    assert!(zip.starts_with(b"PK"));

    // Every participant reads times in their own zone: no raw epoch, no time
    // labelled UTC, no unrendered placeholder in anything the bot sent.
    let defects: Vec<String> = app
        .sim
        .all_bot_messages()
        .iter()
        .filter_map(|text| {
            let found = swap_e2e::copy::copy_defects(text);
            (!found.is_empty()).then(|| format!("{found:?}: {text}"))
        })
        .collect();
    assert!(
        defects.is_empty(),
        "participant copy defects:\n{}",
        defects.join("\n")
    );
    // A participant DM uses no internal word of the domain model, and its
    // first line names the event.
    let internal: Vec<String> = [mira, jonas, selma, theo, ines, ada]
        .iter()
        .flat_map(|user| app.sim.bot_messages_for(user))
        .filter(|text| {
            !swap_e2e::copy::participant_dm_defects(text, "The long way around").is_empty()
        })
        .collect();
    assert!(
        internal.is_empty(),
        "participant DM defects:\n{}",
        internal.join("\n")
    );

    app.shutdown().await;
}

/// Every (participant, track) pair that the person worked on, from the
/// assignments. A pair twice is a repeat.
fn worked_pairs(app: &HeadlessApp, event: &str) -> Vec<(String, String)> {
    app.with_db(|db| {
        swap_db::AssignmentRepo::list_for_event(db.conn(), event)
            .unwrap()
            .into_iter()
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Claimed
                        | AssignmentStatus::Overdue
                        | AssignmentStatus::Submitted
                        | AssignmentStatus::SkippedAfterClaim
                )
            })
            .map(|assignment| (assignment.participant_id, assignment.track_code))
            .collect()
    })
}

// scenario: A restore during an event reads the bot DMs before the bot sends
#[tokio::test(flavor = "multi_thread")]
async fn a_restore_in_the_middle_of_an_event_gives_no_track_twice() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("Restore halfway")
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");
    let people: Vec<&str> = ["mira", "jonas", "selma", "theo"]
        .iter()
        .map(|name| app.sim.participant(name).unwrap())
        .collect();
    for (index, user) in people.iter().enumerate() {
        app.join(user).expect("the join must send");
        app.send_file(
            user,
            &format!("seed-{index}.mod"),
            &mod_track(&format!("Seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    app.advance(8 * day());
    app.lock_roster(&event).expect("the roster must lock");
    app.generate_schedule(&event)
        .expect("the plan must generate");
    app.start_event(&event).expect("the event must start");
    app.open_round(&event, 0)
        .expect("the first exchange must open");
    for user in &people {
        app.wait_for_dm(user, "A track for you.", timeout())
            .await
            .expect("the offer must arrive");
    }

    let backup = app.backup().expect("the backup must write");

    // After the backup: mira claims and submits, jonas claims.
    let (mira, jonas) = (people[0], people[1]);
    app.claim(mira).expect("the claim must send");
    let mira_track = app
        .wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    app.wait_for_dm(mira, "Edit the file and send it back here", timeout())
        .await
        .expect("the track file must arrive");
    app.send_file(mira, "mira-edit.mod", &mod_track("Mira edit", 3, 1), "edit")
        .expect("the edit must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the edit must land");
    app.wait_for_dm(mira, "Got your file for", timeout())
        .await
        .expect("the receipt must arrive");
    app.claim(jonas).expect("the claim must send");
    let jonas_track = app
        .wait_for_assignment(&event, jonas, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    app.wait_for_dm(jonas, "Edit the file and send it back here", timeout())
        .await
        .expect("the track file must arrive");
    let sent_before = app.sim.all_bot_messages().len();

    app.restore(&backup).await.expect("the restore must run");

    // The check read the DMs: both turns are back, nothing new was sent to a
    // participant, and the host gets one summary.
    app.wait_until("the restore check", timeout(), || {
        app.with_db(|db| !swap_db::restore_recovery::is_pending(db.conn()).unwrap())
    })
    .await
    .expect("the restore check must finish");
    for (user, track) in [(mira, &mira_track), (jonas, &jonas_track)] {
        assert!(
            app.with_db(|db| swap_db::SeenRepo::has(db.conn(), &event, track, user).unwrap()),
            "{user} must have {track} as seen"
        );
    }
    // The DM backfill reads mira's file again from the DM.
    app.wait_for_assignment(&event, mira, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the file from the DM must land again");
    app.wait_until("the host summary", timeout(), || {
        app.sim
            .all_bot_messages()
            .iter()
            .any(|text| text.starts_with("Restore check finished. 2 turns"))
    })
    .await
    .expect("the host summary must arrive");
    assert!(app.sim.all_bot_messages().len() > sent_before);
    assert!(
        app.sim
            .bot_messages_for(jonas)
            .iter()
            .filter(|text| text.contains("Edit the file and send it back here"))
            .count()
            == 1,
        "jonas must not get the file again"
    );

    // The event goes on to the next round without a repeat.
    for user in &people[1..] {
        if *user != jonas {
            app.claim(user).expect("the claim must send");
            app.wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
                .await
                .expect("the claim must land");
        }
        app.send_file(user, "edit.mod", &mod_track("Edit", 2, 1), "edit")
            .expect("the edit must send");
        app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
            .await
            .expect("the edit must land");
    }
    app.open_round(&event, 1)
        .expect("the second exchange must open");
    let mut pairs = worked_pairs(&app, &event);
    let offered: Vec<(String, String)> = app.with_db(|db| {
        swap_db::AssignmentRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .filter(|assignment| assignment.status == AssignmentStatus::Offered)
            .map(|assignment| (assignment.participant_id, assignment.track_code))
            .collect()
    });
    assert!(!offered.is_empty());
    for pair in &offered {
        assert!(!pairs.contains(pair), "{pair:?} is a repeat");
    }
    pairs.sort();
    let before = pairs.len();
    pairs.dedup();
    assert_eq!(pairs.len(), before, "a person worked on a track twice");

    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_extended_deadline_still_lets_the_round_finish() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event_with(
            "The late one",
            EventSettings {
                rounds: Some(2),
                ..app.setting()
            },
        )
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");

    let users: Vec<&str> = ["mira", "jonas", "selma"]
        .into_iter()
        .map(|name| app.sim.participant(name).unwrap())
        .collect();
    for (index, user) in users.iter().enumerate() {
        app.join(user).expect("the join must send");
        app.send_file(
            user,
            &format!("seed-{index}.mod"),
            &mod_track(&format!("Seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    app.advance(8 * day());
    app.lock_roster(&event).expect("the roster must lock");
    app.generate_schedule(&event)
        .expect("the plan must generate");
    app.start_event(&event).expect("the event must start");
    app.open_round(&event, 0).expect("the round must open");

    // Two people submit. One claims and then goes quiet past the deadline.
    for (index, user) in users[..2].iter().enumerate() {
        app.claim(user).expect("the claim must send");
        app.wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
            .await
            .expect("the claim must land");
        app.send_file(
            user,
            &format!("edit-{index}.mod"),
            &mod_track(&format!("Edit {index}"), index as u8 + 2, 1),
            "my edit",
        )
        .expect("the edit must send");
        app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
            .await
            .expect("the edit must land");
    }
    let late = &users[2];
    app.claim(late).expect("the late claim must send");
    app.wait_for_assignment(&event, late, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the late claim must land");
    let (assignment_id, due) = app.with_db(|db| {
        let assignment = swap_db::AssignmentRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .find(|assignment| assignment.participant_id == *late && assignment.round == 0)
            .expect("the late turn exists");
        (assignment.id, assignment.due_at.unwrap())
    });

    // The deadline passes. A decision opens.
    app.advance(due - app.now());
    app.tick().expect("the deadline tick must run");
    app.with_db(|db| {
        let open = swap_engine::open_decisions(db, &event).unwrap();
        assert_eq!(open.len(), 1, "the missed deadline opens one decision");
    });

    // The host extends. The decision closes and the turn returns to claimed.
    app.with_db(|db| {
        swap_engine::decide_deadline(db, &assignment_id, "extend", 1, "One more hour.", app.now())
            .expect("the host must extend")
    });
    app.with_db(|db| {
        assert!(
            swap_engine::open_decisions(db, &event).unwrap().is_empty(),
            "the extension closes the decision"
        );
    });

    // The new deadline passes. A closed decision must never mean a resolved
    // turn: a fresh decision opens, and the host can resolve it.
    let new_due = app.with_db(|db| {
        swap_db::AssignmentRepo::get(db.conn(), &assignment_id)
            .unwrap()
            .unwrap()
            .due_at
            .unwrap()
    });
    assert!(new_due > due);
    app.advance(new_due - app.now());
    app.tick().expect("the second deadline tick must run");
    app.with_db(|db| {
        let open = swap_engine::open_decisions(db, &event).unwrap();
        assert_eq!(
            open.len(),
            1,
            "the extended deadline opens a fresh decision"
        );
        assert_eq!(open[0].kind, "overdue");
    });

    // The host marks the turn missed. The round has no unresolved turn and
    // the one control that closes it (opening the next round) accepts.
    app.with_db(|db| {
        swap_engine::decide_deadline(
            db,
            &assignment_id,
            "missed",
            0,
            "No file after the extension.",
            app.now(),
        )
        .expect("the host must mark the turn missed");
        assert!(
            swap_engine::unresolved_turns(db, &event, 0)
                .unwrap()
                .is_empty(),
            "the missed turn is resolved"
        );
    });
    app.open_round(&event, 1)
        .expect("the next round must open once every turn is resolved");

    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_host_adds_a_file_for_a_participant_after_the_deadline() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("Spring swap")
        .expect("the event must be created");
    let pack = pack_zip(&[
        ("01-pack.mod", &mod_track("Pack one", 0, 0)),
        ("02-pack.mod", &mod_track("Pack two", 4, 0)),
    ]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");

    let mira = app.sim.participant("mira").unwrap();
    let jonas = app.sim.participant("jonas").unwrap();
    let selma = app.sim.participant("selma").unwrap();
    let theo = app.sim.participant("theo").unwrap();
    for (user, title) in [
        (mira, "Mira seed"),
        (jonas, "Jonas seed"),
        (selma, "Selma seed"),
        (theo, "Theo seed"),
    ] {
        app.join(user).expect("the join must send");
        app.send_file(user, "seed.mod", &mod_track(title, 0, 0), "my seed")
            .expect("the seed must send");
        // The participant row exists before the seed is ingested. Wait for the
        // app's own receipt so the roster lock sees a ready participant and a
        // track (MSW-233 timing race).
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive before the roster locks");
        app.wait_for_participant(&event, user, timeout())
            .await
            .expect("the participant must exist");
        // The participant row exists before the seed lands. The roster lock
        // needs every seed, so wait for the receipt.
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed must land");
    }
    app.lock_roster(&event).expect("the roster must lock");
    app.generate_schedule(&event)
        .expect("the plan must generate");
    app.start_event(&event).expect("the event must start");
    app.open_round(&event, 0)
        .expect("the first exchange must open");
    app.wait_for_dm(mira, "A track for you.", timeout())
        .await
        .expect("the offer must arrive");

    app.claim(mira).expect("the claim must send");
    let track = app
        .wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    let due_at = app
        .with_db(|db| {
            swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, mira)
                .unwrap()
                .unwrap()
                .due_at
        })
        .expect("the turn has a deadline");

    // The deadline passes and the overdue card opens.
    app.advance(due_at - app.now() + 660);
    app.tick().expect("the deadline tick must run");
    assert!(
        app.with_db(|db| {
            let assignment =
                swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, mira)
                    .unwrap()
                    .unwrap();
            swap_db::HostDecisionRepo::open_for_assignment(db.conn(), &assignment.id, "overdue")
                .unwrap()
                .is_some()
        }),
        "the overdue decision is open"
    );

    // The host adds the file that mira sent in a chat message.
    app.host_add_file(&event, mira, "mira-late.mod", &mod_track("Mira late", 5, 2))
        .expect("the host add must land");
    app.drain().await.expect("the outbox must drain");

    app.wait_for_assignment(&event, mira, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the turn must count as submitted");
    let assignment = app.with_db(|db| {
        swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, mira)
            .unwrap()
            .unwrap()
    });
    assert!(assignment.late_by_host, "the turn is marked late by host");
    assert_eq!(assignment.due_at, Some(due_at), "the deadline stays");
    assert!(
        app.with_db(|db| swap_db::SeenRepo::has(db.conn(), &event, &track, mira).unwrap()),
        "the pair stays seen"
    );
    assert!(
        app.with_db(|db| {
            swap_db::HostDecisionRepo::open_for_assignment(db.conn(), &assignment.id, "overdue")
                .unwrap()
                .is_none()
        }),
        "the overdue decision is closed"
    );
    let dm = app
        .wait_for_dm(mira, "The host added a file", timeout())
        .await
        .expect("the participant hears about the file");
    assert!(!dm.contains(&track), "{dm}");
    // D-123: a host add after the deadline closes the decision, so no newer
    // file is promised.
    assert!(!dm.contains("You can still send a newer file"), "{dm}");
    assert!(
        app.with_db(|db| {
            swap_db::AuditRepo::list_for_event(db.conn(), &event)
                .unwrap()
                .iter()
                .any(|entry| entry.action == "File added by host")
        }),
        "the audit records the host add"
    );
    assert!(
        !app.sim
            .all_bot_messages()
            .iter()
            .any(|text| text.contains("mira-late.mod")),
        "no DM names the file"
    );

    app.shutdown().await;
}

// TODO(scenario): A skip and a missed turn still let the event finish (proposal pending approval)
#[tokio::test(flavor = "multi_thread")]
async fn a_skip_and_a_missed_turn_still_reach_the_reveal() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event_with(
            "Pass the turn",
            EventSettings {
                rounds: Some(2),
                ..app.setting()
            },
        )
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");

    let users: Vec<&str> = ["mira", "jonas", "selma", "theo"]
        .into_iter()
        .map(|name| app.sim.participant(name).unwrap())
        .collect();
    for (index, user) in users.iter().enumerate() {
        app.join(user).expect("the join must send");
        app.send_file(
            user,
            &format!("seed-{index}.mod"),
            &mod_track(&format!("Seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    app.advance(8 * day());
    app.lock_roster(&event).expect("the roster must lock");
    app.generate_schedule(&event)
        .expect("the plan must generate");
    app.start_event(&event).expect("the event must start");
    app.open_round(&event, 0).expect("the round must open");

    let mut skipped_track = String::new();
    let mut missed_track = String::new();
    let mut missed_due = 0;
    for (index, user) in users.iter().enumerate() {
        app.claim(user).expect("the claim must send");
        let track = app
            .wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
            .await
            .expect("the claim must land");
        match index {
            0 => {
                app.skip(user).expect("the skip must send");
                app.wait_for_assignment(
                    &event,
                    user,
                    AssignmentStatus::SkippedAfterClaim,
                    timeout(),
                )
                .await
                .expect("the skip must land");
                skipped_track = track;
            }
            1 => {
                missed_track = track.clone();
                missed_due = app
                    .with_db(|db| {
                        swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, user)
                            .unwrap()
                            .unwrap()
                            .due_at
                    })
                    .expect("the missed turn has a deadline");
            }
            _ => {
                app.send_file(
                    user,
                    &format!("edit-{index}.mod"),
                    &mod_track("An edit", index as u8 + 1, 1),
                    "my edit",
                )
                .expect("the edit must send");
                app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
                    .await
                    .expect("the edit must land");
            }
        }
    }

    // The deadline passes. The turn is overdue and a host decision waits.
    app.advance(missed_due - app.now() + 60);
    app.tick().expect("the deadline tick must run");
    assert!(
        app.with_db(|db| { !swap_engine::open_decisions(db, &event).unwrap().is_empty() }),
        "the missed deadline opens a host decision"
    );

    // No fill-in candidate can take either track. The host passes both
    // unchanged; the pass resolves the missed turn exactly like a submission.
    let now = app.now();
    app.with_db(|db| {
        swap_engine::pass_fill_in_unchanged(db, &event, &skipped_track, 2, now).unwrap();
        swap_engine::pass_fill_in_unchanged(db, &event, &missed_track, 2, now + 1).unwrap();
        assert!(
            swap_engine::unresolved_turns(db, &event, 0)
                .unwrap()
                .is_empty(),
            "both turns are resolved"
        );
        assert!(
            swap_engine::open_decisions(db, &event).unwrap().is_empty(),
            "the pass closes the decision"
        );
    });

    app.open_round(&event, 1)
        .expect("the next round opens after the pass");

    // The last round runs normally.
    for (index, user) in users.iter().enumerate() {
        app.claim(user).expect("the claim must send");
        app.wait_for_assignment(&event, user, AssignmentStatus::Claimed, timeout())
            .await
            .expect("the claim must land");
        app.send_file(
            user,
            &format!("last-{index}.mod"),
            &mod_track("Last edit", index as u8 + 3, 1),
            "my edit",
        )
        .expect("the edit must send");
        app.wait_for_assignment(&event, user, AssignmentStatus::Submitted, timeout())
            .await
            .expect("the edit must land");
    }

    let revealed = app.reveal(&event).expect("the reveal must publish");
    assert_eq!(revealed.tracks.len(), 4);
    app.shutdown().await;
}
