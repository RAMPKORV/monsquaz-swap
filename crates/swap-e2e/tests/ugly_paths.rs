//! The ugly paths a real host hits: a blocked DM, an oversize file, a wrong
//! file, a second computer with the writer lock, and a mid-event restore.

use std::time::Duration;

use swap_core::AssignmentStatus;
use swap_e2e::{BASE_TIME, HeadlessApp, invalid_module, mod_track, pack_zip};

fn timeout() -> Duration {
    Duration::from_secs(20)
}

fn day() -> i64 {
    24 * 60 * 60
}

/// Four seeded people, a locked roster, a locked schedule, and the first
/// exchange open, so every offer is queued.
async fn setup() -> (HeadlessApp, String, Vec<&'static str>) {
    let (app, event, people) = setup_before_first_exchange().await;
    app.open_round(&event, 0)
        .expect("the first exchange must open");
    (app, event, people)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_blocked_dm_lands_in_a_private_thread_and_the_host_sees_it() {
    let (app, event, _) = setup_before_first_exchange().await;
    let mira = app.sim.participant("mira").unwrap();
    app.sim.block_dm(mira, true);

    app.open_round(&event, 0)
        .expect("the first exchange must open");
    app.wait_until("the fallback offer", timeout(), || {
        app.sim.fallback_threads_for(mira).iter().any(|thread| {
            thread
                .messages
                .iter()
                .any(|message| message.content.contains("A track for you."))
        })
    })
    .await
    .expect("the offer must reach the private thread");

    // The offer is still real: the participant can claim it from the thread.
    let code = app
        .wait_for_assignment(&event, mira, AssignmentStatus::Offered, timeout())
        .await
        .expect("the offer must exist");
    app.claim(mira).expect("the claim must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");
    app.wait_until("the fallback file", timeout(), || {
        app.sim
            .fallback_threads_for(mira)
            .iter()
            .flat_map(|thread| thread.messages.iter())
            .any(|message| {
                message
                    .attachments
                    .iter()
                    .any(|name| name.ends_with(".mod"))
            })
    })
    .await
    .expect("the claim file must reach the private thread");
    assert!(!code.is_empty());

    let fallback_rows = app.with_db(|db| {
        swap_db::AuditRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .filter(|row| row.action == "delivery.fallback")
            .count()
    });
    assert!(fallback_rows >= 1, "the host must see the fallback");
    app.shutdown().await;
}

/// Seeds four people but leaves the first exchange closed.
async fn setup_before_first_exchange() -> (HeadlessApp, String, Vec<&'static str>) {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("Ugly paths")
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");
    let people = vec!["mira", "jonas", "selma", "theo"];
    for (index, name) in people.iter().enumerate() {
        let user = app.sim.participant(name).unwrap();
        app.join(user).expect("the join must send");
        app.send_file(
            user,
            &format!("{name}.mod"),
            &mod_track(&format!("Seed {index}"), index as u8, 0),
            "my seed",
        )
        .expect("the seed must send");
        app.wait_for_dm(user, "Your seed is in:", timeout())
            .await
            .expect("the seed receipt must arrive");
    }
    app.lock_roster(&event).expect("the roster must lock");
    app.generate_schedule(&event)
        .expect("the plan must generate");
    app.start_event(&event).expect("the event must start");
    (app, event, people)
}

// scenario: A file above the cap is refused
#[tokio::test(flavor = "multi_thread")]
async fn an_oversize_file_is_refused_before_the_download() {
    let (app, event, _people) = setup().await;
    let mira = app.sim.participant("mira").unwrap();
    app.claim(mira).expect("the claim must send");
    app.wait_for_assignment(&event, mira, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");

    let oversize = vec![0u8; swap_files::DEFAULT_MAX_SIZE as usize + 1];
    app.send_file(mira, "too-large.mod", &oversize, "my edit")
        .expect("the file must send");
    app.wait_for_dm(
        mira,
        "That file is a little more than 20 MB. This event takes up to 20 MB. Send a smaller file, or ask the host to raise the limit.",
        timeout(),
    )
    .await
    .expect("the host must see the oversize refusal");

    let assignment = app.with_db(|db| {
        swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, mira)
            .unwrap()
            .unwrap()
    });
    assert_eq!(assignment.status, AssignmentStatus::Claimed);
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_file_for_its_extension_is_refused() {
    let (app, event, _people) = setup().await;
    let jonas = app.sim.participant("jonas").unwrap();
    app.claim(jonas).expect("the claim must send");
    app.wait_for_assignment(&event, jonas, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");

    app.send_file(jonas, "not-a-module.mod", &invalid_module(), "my edit")
        .expect("the file must send");
    app.wait_for_dm(
        jonas,
        "The bot does not know that file type. Export the track from your tracker again and send the new file.",
        timeout(),
    )
    .await
    .expect("the host must see the file refusal");

    let assignment = app.with_db(|db| {
        swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, jonas)
            .unwrap()
            .unwrap()
    });
    assert_eq!(assignment.status, AssignmentStatus::Claimed);
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_computer_holds_the_lock_until_the_host_takes_over() {
    let (app, event, _people) = setup().await;
    let free = app.writer_status().expect("the writer state must read");
    assert_eq!(free.state, "free");

    let held = app
        .hold_writer_lock("second-computer")
        .expect("the second computer must claim");
    assert_eq!(held.state, "foreign");
    assert_eq!(held.machine.as_deref(), Some("second-c"));

    let taken = app.take_over_writer().expect("the host must take over");
    assert_eq!(taken.state, "own");
    assert!(taken.epoch > held.epoch);

    let rows = app.with_db(|db| {
        swap_db::AuditRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .filter(|row| row.action == "Writer takeover")
            .count()
    });
    assert_eq!(rows, 1, "the host must see one takeover entry");
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_gateway_goes_offline_and_comes_back() {
    let (app, _event, _people) = setup().await;
    app.sim.set_offline(true);
    app.wait_until("the gateway to drop", timeout(), || {
        !app.sim.is_ready()
            && app
                .gateway_health()
                .is_some_and(|health| health.state != swap_discord::GatewayState::Online)
    })
    .await
    .expect("the host must see the gateway drop");

    app.sim.set_offline(false);
    app.reconnect_gateway()
        .await
        .expect("the gateway must restart");
    app.wait_until("the gateway to be online", timeout(), || {
        app.gateway_health()
            .is_some_and(|health| health.state == swap_discord::GatewayState::Online)
    })
    .await
    .expect("the host must see the gateway online again");
    app.shutdown().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_backup_restore_rolls_the_event_back() {
    let app = HeadlessApp::start().await.expect("the app must start");
    let event = app
        .create_event("Restore path")
        .expect("the event must be created");
    let pack = pack_zip(&[("01-pack.mod", &mod_track("Pack one", 0, 0))]);
    app.upload_pack(&event, "pack.zip", &pack)
        .expect("the pack must upload");
    app.open_seed_round(&event, BASE_TIME + 7 * day())
        .expect("Round 1 must open");
    let mira = app.sim.participant("mira").unwrap();
    app.join(mira).expect("the join must send");
    app.send_file(mira, "mira.mod", &mod_track("Mira seed", 0, 0), "my seed")
        .expect("the seed must send");
    app.wait_for_dm(mira, "Your seed is in:", timeout())
        .await
        .expect("the seed receipt must arrive");

    let backup = app.backup().expect("the backup must be written");

    app.advance(60 * 60);
    let jonas = app.sim.participant("jonas").unwrap();
    app.join(jonas).expect("the second join must send");
    app.send_file(
        jonas,
        "jonas.mod",
        &mod_track("Jonas seed", 4, 0),
        "my seed",
    )
    .expect("the second seed must send");
    app.wait_for_dm(jonas, "Your seed is in:", timeout())
        .await
        .expect("the second seed receipt must arrive");
    let before = app.with_db(|db| {
        swap_db::ParticipantRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .len()
    });
    assert_eq!(before, 2);

    app.restore(&backup).await.expect("the restore must apply");
    let after = app.with_db(|db| {
        swap_db::ParticipantRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .len()
    });
    assert_eq!(after, 1, "the restore must roll the second seed back");
    let restored = app.with_db(|db| {
        swap_db::AuditRepo::list_for_event(db.conn(), &event)
            .unwrap()
            .into_iter()
            .filter(|row| row.action == "Backup restored")
            .count()
    });
    assert_eq!(restored, 1, "the host must see the restore entry");
    app.shutdown().await;
}

// D-110, MSW-304: the host bans a participant during a round, through the same
// engine call that the host app makes. The real gateway and the simulator
// carry the rest: the banned person's turn is revoked, the one removal message
// arrives, a later join gets the neutral reply, and a file in the DM gets no
// answer and is never fetched.
// scenario: The host bans a participant during the event
#[tokio::test(flavor = "multi_thread")]
async fn a_banned_participant_is_out_and_the_bot_answers_them_neutrally() {
    let (app, event, _people) = setup().await;
    let jonas = app.sim.participant("jonas").unwrap();
    app.claim(jonas).expect("the claim must send");
    app.wait_for_assignment(&event, jonas, AssignmentStatus::Claimed, timeout())
        .await
        .expect("the claim must land");

    app.with_db(|db| {
        swap_engine::blocks::block(
            db,
            &swap_engine::blocks::BlockRequest {
                event_id: Some(&event),
                user_id: jonas,
                display_name: "jonas",
                every_event: true,
                hide_credit: false,
                note: "rude in the server",
            },
            app.now(),
        )
        .expect("the ban must land")
    });
    let turn = app.with_db(|db| {
        swap_db::AssignmentRepo::latest_for_participant(db.conn(), &event, jonas)
            .unwrap()
            .unwrap()
    });
    assert_eq!(turn.status, AssignmentStatus::Revoked);
    app.drain().await.expect("the outbox must drain");
    app.wait_for_dm(jonas, "The host removed you from this swap.", timeout())
        .await
        .expect("the one removal message must arrive");

    // A join and a file after the ban.
    let replies_before = app.sim.ephemeral_replies().len();
    app.join(jonas).expect("the join must send");
    app.wait_until("the neutral reply", timeout(), || {
        app.sim
            .ephemeral_replies()
            .iter()
            .skip(replies_before)
            .any(|reply| reply.content == swap_engine::blocks::BLOCKED_TEXT)
    })
    .await
    .expect("the join must get the neutral reply");
    let messages_before = app.sim.bot_messages_for(jonas).len();
    let cursor = || {
        app.with_db(|db| {
            swap_db::DmCursorRepo::get(db.conn(), jonas)
                .ok()
                .flatten()
                .and_then(|cursor| cursor.last_seen_message_id)
        })
    };
    let cursor_before = cursor();
    app.send_file(jonas, "again.mod", &mod_track("Again", 9, 0), "let me back")
        .expect("the file must send");
    // The bot handles the DM: the cursor moves past it, with no answer.
    app.wait_until("the file is handled", timeout(), || {
        cursor() != cursor_before
    })
    .await
    .expect("the file must be handled");
    app.drain().await.expect("the outbox must drain");
    assert_eq!(
        app.sim.bot_messages_for(jonas).len(),
        messages_before,
        "a blocked person's file gets no answer"
    );
    app.shutdown().await;
}
