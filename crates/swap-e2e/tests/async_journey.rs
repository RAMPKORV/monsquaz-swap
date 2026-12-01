//! The full async journey: intake, two waves, expiry, the host decision, pause,
//! and reveal.

use std::time::Duration;

use swap_core::{AssignmentStatus, EventState, Readiness};
use swap_e2e::{BASE_TIME, HeadlessApp, mod_track, pack_zip};

fn timeout() -> Duration {
    Duration::from_secs(20)
}

fn hour() -> i64 {
    60 * 60
}

fn day() -> i64 {
    24 * hour()
}

fn next_midnight() -> i64 {
    (BASE_TIME / day() + 1) * day()
}

// scenario: A participant reads every time in their own timezone
#[tokio::test(flavor = "multi_thread")]
async fn the_full_async_journey_reaches_a_reveal() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event_with("Async all the way", app.async_setting())
        .expect("the async event must be created");
    let pack = pack_zip(&[
        ("01-pack.mod", &mod_track("Pack one", 0, 0)),
        ("02-pack.mod", &mod_track("Pack two", 4, 0)),
    ]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 2 * day())
        .expect("Round 1 must open");

    let mira = app.sim.participant("mira").unwrap();
    let jonas = app.sim.participant("jonas").unwrap();
    let selma = app.sim.participant("selma").unwrap();
    let theo = app.sim.participant("theo").unwrap();
    let people = [mira, jonas, selma, theo];

    for (index, user) in people.iter().enumerate() {
        app.join(user).expect("the join must send");
        // The pack and its seed ask arrive before the seed receipt, never
        // after it.
        app.wait_for_dm(user, "Starter pack", timeout())
            .await
            .expect("the pack DM must arrive");
        app.send_file(
            user,
            &format!("seed-{index}.mod"),
            &mod_track(&format!("Async seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Seed received", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    for user in people {
        let messages = app.sim.bot_messages_for(user);
        let Some(receipt) = messages
            .iter()
            .position(|message| message.contains("Seed received for track"))
        else {
            continue;
        };
        if let Some(ask) = messages
            .iter()
            .position(|message| message.contains("Send one track file"))
        {
            assert!(
                ask < receipt,
                "the seed ask must come before the receipt: {messages:?}"
            );
        }
    }
    let lock = app.lock_roster(&event).expect("the roster must lock");
    assert_eq!(lock.active, 4);
    assert_eq!(lock.fill_ins, 0);
    app.start_async_event(&event)
        .expect("the async event must start");
    assert_eq!(
        app.with_db(|db| {
            swap_db::EventRepo::get(db.conn(), &event)
                .unwrap()
                .unwrap()
                .state
        }),
        EventState::Active
    );

    // The start sent wave one with the offers (MSW-279). The daily release
    // at the first window finds every track held, so it adds no offer; the
    // offer DMs from the start wave are still in flight.
    let first_wave = next_midnight() + 30 * 60;
    app.advance(first_wave - app.now());
    app.dispatch_async_release(&event)
        .expect("the release must dispatch");
    for user in people {
        app.wait_for_dm(user, "A track for you.", timeout())
            .await
            .expect("the offer DM must arrive");
    }

    // One claim and submit, the others expire.
    app.claim(mira).expect("the claim must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    app.send_file(
        mira,
        "mira-edit.mod",
        &mod_track("Mira edit", 5, 0),
        "my edit",
    )
    .expect("the edit must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the edit must land");

    app.advance(day());
    for user in [jonas, selma, theo] {
        app.wait_for_dm(user, "expired", timeout())
            .await
            .expect("the expiry DM must arrive");
    }
    let coverage = app.async_coverage(&event).expect("coverage must build");
    assert_eq!(coverage.participants, 4);
    assert_eq!(coverage.tracks, 4);
    assert!(coverage.claimed_handoffs >= 1);
    assert!(coverage.gaps.iter().any(|gap| gap.reason == "expired"));

    // The next day: the daily release offers again.
    app.advance(day());
    app.dispatch_async_release(&event)
        .expect("the second day must dispatch");
    for user in people {
        app.wait_for_dm(user, "A track for you.", timeout())
            .await
            .expect("the second offer DM must arrive");
    }
    app.claim(mira).expect("the second claim must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the second claim must land");
    app.send_file(
        mira,
        "mira-second.mod",
        &mod_track("Mira second", 8, 0),
        "my second edit",
    )
    .expect("the second edit must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the second edit must land");

    // A second expiry no longer pauses anyone by default (D-103): the default
    // preset opens a host decision for the expired offer, and the participant
    // stays ready for the next wave.
    app.advance(day());
    app.wait_until("the second expiry", timeout(), || {
        app.with_db(|db| {
            swap_db::AssignmentRepo::list_for_event(db.conn(), &event)
                .unwrap()
                .iter()
                .filter(|assignment| assignment.round == 1)
                .all(|assignment| {
                    matches!(
                        assignment.status,
                        AssignmentStatus::Submitted | AssignmentStatus::Expired
                    )
                })
        })
    })
    .await
    .expect("the second offers must expire");
    let expired = app.with_db(|db| {
        swap_db::AssignmentRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .filter(|assignment| assignment.status == AssignmentStatus::Expired)
            .collect::<Vec<_>>()
    });
    assert_eq!(
        expired.iter().filter(|row| row.round == 1).count(),
        3,
        "the three unclaimed offers of the second wave expired"
    );
    for assignment in &expired {
        let readiness = app.with_db(|db| {
            swap_db::ParticipantRepo::get(db.conn(), &event, &assignment.participant_id)
                .unwrap()
                .unwrap()
                .readiness
        });
        assert_eq!(
            readiness,
            Readiness::Ready,
            "an expiry never pauses a person (D-103)"
        );
        assert!(
            app.with_db(|db| {
                swap_db::HostDecisionRepo::open_for_assignment(db.conn(), &assignment.id, "expiry")
                    .unwrap()
                    .is_some()
            }),
            "the expiry of {} opens a host decision",
            assignment.id
        );
    }

    // One person pauses their own offers. The others stay ready for the wave.
    app.sim
        .command(mira, "pause", Default::default())
        .expect("the pause must send");
    app.wait_until("the paused participant", timeout(), || {
        app.with_db(|db| {
            swap_db::ParticipantRepo::get(db.conn(), &event, mira)
                .unwrap()
                .unwrap()
                .readiness
                == Readiness::Paused
        })
    })
    .await
    .expect("the participant must be paused");

    app.advance(day());
    // The periodic worker and this host call can both dispatch the wave. If the
    // worker wins, the host call returns 0 even though jonas already has an
    // offer and the "A track for you." DM is on its way. Wait for the offer row,
    // not the host-call count. Advance one hour per retry, for up to three
    // attempts, in case the release boundary is still ahead.
    let mut offered = false;
    for _ in 0..3 {
        app.dispatch_async_wave(&event)
            .expect("the queue must offer again");
        offered = app.with_db(|db| {
            swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, jonas)
                .ok()
                .flatten()
                .is_some_and(|assignment| assignment.status == AssignmentStatus::Offered)
        });
        if offered {
            break;
        }
        app.advance(hour());
    }
    let (readiness, cooldown) = app.with_db(|db| {
        let readiness = swap_db::ParticipantRepo::get(db.conn(), &event, jonas)
            .unwrap()
            .unwrap()
            .readiness;
        let cooldown = swap_db::ExpiryStateRepo::get(db.conn(), &event, jonas)
            .unwrap()
            .and_then(|state| state.cooldown_until);
        (readiness, cooldown)
    });
    assert!(
        offered,
        "jonas must have an active offer after the pause wave; readiness={readiness:?}, \
         cooldown_until={cooldown:?}, now={}",
        app.now()
    );
    if let Err(error) = app.wait_for_dm(jonas, "A track for you.", timeout()).await {
        panic!(
            "the offer DM did not arrive: {error}; readiness={readiness:?}, \
             cooldown_until={cooldown:?}, now={}",
            app.now()
        );
    }
    app.claim(jonas).expect("the claim must send");
    app.wait_for_assignment(&event, jonas, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    app.send_file(
        jonas,
        "jonas-again.mod",
        &mod_track("Jonas again", 7, 1),
        "my second edit",
    )
    .expect("the edit must send");
    app.wait_for_assignment(&event, jonas, AssignmentStatus::Submitted, timeout())
        .await
        .expect("the edit must land");

    // Two people still hold the wave's offer and never claim it. An unclaimed
    // async offer cannot be marked missed, so the host stops the queue, lets
    // both claim windows close, and dismisses the two expiry cards the default
    // preset opens (D-103). An unclaimed offer is not seen, so the tracks stay
    // free for the reveal.
    app.with_db(|db| swap_engine::stop_async_event(db, &event, app.now()))
        .expect("the host must stop the queue");
    let open = app.with_db(|db| swap_db::AssignmentRepo::list_active(db.conn(), &event).unwrap());
    assert_eq!(
        open.len(),
        2,
        "only the two unclaimed offers are still open"
    );
    let last_claim = open
        .iter()
        .filter_map(|assignment| assignment.claim_deadline_at.or(assignment.due_at))
        .max()
        .expect("an open offer has a claim deadline");
    app.advance(last_claim - app.now() + 60);
    app.wait_until("the offer expiry", timeout(), || {
        app.with_db(|db| {
            swap_db::AssignmentRepo::list_active(db.conn(), &event)
                .unwrap()
                .is_empty()
        })
    })
    .await
    .expect("both offers must expire");
    let cards = app.with_db(|db| swap_db::HostDecisionRepo::list_open(db.conn(), &event).unwrap());
    assert!(
        cards.iter().filter(|card| card.kind == "expiry").count() >= 2,
        "each expired offer opens a host card"
    );
    app.with_db(|db| {
        for card in cards.iter().filter(|card| card.kind == "expiry") {
            swap_engine::decide_expiry(db, &card.id, "ignore", app.now())
                .expect("the host must dismiss the expiry card");
        }
        assert!(
            swap_db::HostDecisionRepo::list_open(db.conn(), &event)
                .unwrap()
                .is_empty(),
            "the host resolved every open card"
        );
    });

    let revealed = app.reveal(&event).expect("the host must reveal");
    assert_eq!(revealed.tracks.len(), 4);
    // The reveal credits only the delivered edits: mira's two turns and jonas's
    // one. The expired offers add no credit and name nobody.
    let mut submitted: Vec<(String, u32)> = revealed
        .tracks
        .iter()
        .flat_map(|track| track.entries.iter())
        .filter(|entry| entry.status == AssignmentStatus::Submitted)
        .map(|entry| (entry.participant_id.to_string(), entry.round))
        .collect();
    submitted.sort();
    assert_eq!(
        submitted,
        vec![
            (mira.to_string(), 0),
            (mira.to_string(), 1),
            (jonas.to_string(), 2),
        ]
    );
    assert_eq!(
        app.with_db(|db| {
            swap_db::EventRepo::get(db.conn(), &event)
                .unwrap()
                .unwrap()
                .state
        }),
        EventState::Reveal
    );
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
    let internal: Vec<String> = people
        .iter()
        .flat_map(|user| app.sim.bot_messages_for(user))
        .filter(|text| {
            !swap_e2e::copy::participant_dm_defects(text, "Async all the way").is_empty()
        })
        .collect();
    assert!(
        internal.is_empty(),
        "participant DM defects:\n{}",
        internal.join("\n")
    );

    app.shutdown().await;
}
