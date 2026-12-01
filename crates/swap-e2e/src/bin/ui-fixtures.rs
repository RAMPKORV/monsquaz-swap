//! Generate the host UI demo fixtures from the real engine.
//!
//! The generator runs `swap-engine` against a fresh database with a fixed
//! event secret and a fake clock. At each phase it asks the host command
//! surface (`monsquaz_swap_lib::e2e_api`) for the exact JSON that the host UI
//! receives, and writes one file per phase to `ui/src/data/fixtures/`.
//!
//! Usage: `cargo run -p swap-e2e --features bridge --bin ui-fixtures [out-dir]`
//!
//! `scripts/ui-fixtures.sh --check` regenerates into a temporary directory and
//! fails when the committed fixtures differ.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use monsquaz_swap_lib::e2e_api::{BotMapping, E2eDefaults, E2eHost};
use serde_json::{Value, json};
use swap_core::AssignmentStatus;
use swap_db::{AssignmentRecord, AssignmentRepo, Db, EventRepo};
use swap_discord::{GatewayHealth, GatewayState};
use swap_engine::{
    DeliveryPreparer, EventSettings, JoinRequest, PreparedBytes, SubmitRequest, add_availability,
    add_track_comment, assign_fill_in, claim, fill_in_candidates, join_with_seed, open_seed_round,
    record_online, recover_outage, request_extension, set_participant_ready, set_track_title,
    signup, skip, submit, tick_deadlines, upload_pack,
};
use swap_files::{
    BlobStore, FileKind, ModuleFacts, NameGuard, PrepareError, SampleFact, sha256_hex,
};

const SECRET: &str = "4d6f6e73717561772053776170203230";
const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
/// Monday 16 November 2026, 18:00 UTC. The event is created here.
const CREATED: i64 = 1_794_852_000;
/// Friday 27 November 2026, 17:00 UTC (18:00 in Stockholm). Round 3 closes.
const R3_CLOSE: i64 = 1_795_798_800;

type Result<T> = std::result::Result<T, String>;

fn err(error: impl std::fmt::Display) -> String {
    error.to_string()
}

/// One person in the generated roster.
#[derive(Clone)]
struct Person {
    id: String,
    name: String,
    timezone: &'static str,
    cap: u32,
}

const NAMES: [(&str, &str); 14] = [
    ("Noor", "Europe/Stockholm"),
    ("Mateus", "America/Sao_Paulo"),
    ("Aiko", "Asia/Tokyo"),
    ("Lena K", "Europe/Warsaw"),
    ("Kwame", "Africa/Accra"),
    ("Sofía", "Europe/Madrid"),
    ("Ilya", "Europe/Berlin"),
    ("Priya", "Asia/Kolkata"),
    ("Jonas", "Europe/Stockholm"),
    ("Zeynep", "Europe/Istanbul"),
    ("Tomáš", "Europe/Prague"),
    ("Hana", "Asia/Seoul"),
    ("Remy", "Europe/Paris"),
    ("Ada", "Europe/London"),
];

const LONG_NAMES: [&str; 6] = [
    "Maximiliana Fernández-Oyelaran",
    "Bartholomew \"Bassline\" Kristiansen",
    "Anastasiya Volodymyrivna Shevchenko",
    "Oluwaseun Adebayo-Lindqvist",
    "Guðmundur Sigurðsson-Haraldsdóttir",
    "Precious Thandiwe Ndlovu-Okonkwo",
];

const EXTRA_NAMES: [&str; 26] = [
    "Bruno", "Chiara", "Dmitri", "Elif", "Farah", "Gustav", "Hugo", "Ines", "Jae", "Kofi", "Leila",
    "Malik", "Nadia", "Oskar", "Paula", "Quentin", "Rosa", "Sven", "Tariq", "Uma", "Vera", "Wen",
    "Ximena", "Yusuf", "Zora", "Anouk",
];

const TITLES: [&str; 14] = [
    "Midnight Draft",
    "Glass Elevator",
    "Paper Lanterns",
    "Low Tide Loader",
    "Static Bloom",
    "Neon Orchard",
    "Vector Rain",
    "Chip Lullaby",
    "Ninth Order",
    "Sawtooth Sunrise",
    "Tracker Ghosts",
    "Pattern Zero",
    "Amiga Weather",
    "Four Channel Love",
];

fn roster(count: usize, long: bool) -> Vec<Person> {
    (0..count)
        .map(|index| {
            let (name, timezone) = if long && index < LONG_NAMES.len() {
                (LONG_NAMES[index].to_string(), NAMES[index % NAMES.len()].1)
            } else if index < NAMES.len() {
                (NAMES[index].0.to_string(), NAMES[index].1)
            } else {
                (
                    EXTRA_NAMES[(index - NAMES.len()) % EXTRA_NAMES.len()].to_string(),
                    NAMES[index % NAMES.len()].1,
                )
            };
            Person {
                // Discord user IDs are snowflakes.
                id: format!("{}", 284_019_376_512_385_024u64 + index as u64 * 7_919_131),
                name,
                timezone,
                cap: 20,
            }
        })
        .collect()
}

/// A module file that the intake accepts. The bytes vary by salt.
fn module_bytes(salt: u64) -> Vec<u8> {
    let mut bytes = vec![0u8; 96];
    bytes[..4].copy_from_slice(b"IMPM");
    let mixed = salt.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(17);
    for (index, byte) in bytes[4..].iter_mut().enumerate() {
        *byte = (mixed.rotate_left(index as u32 % 63) & 0xFF) as u8;
    }
    bytes
}

/// The names that a demo module can hold. Every module has the first four.
const DEMO_SAMPLES: [&str; 10] = [
    "Kick",
    "Snare",
    "Hat closed",
    "Bass",
    "Trumpet",
    "Pad warm",
    "Vox chop",
    "Riser",
    "Clap",
    "Lead saw",
];

/// The demo preparer keeps the bytes and gives each file a length, a shape,
/// and a sample set that follow from its bytes. The demo fixtures then show
/// the change summary of D-102 as a host sees it, with no sidecar and the same
/// result on every machine.
struct DemoPreparer;

impl DeliveryPreparer for DemoPreparer {
    fn prepare(
        &self,
        bytes: &[u8],
        _kind: FileKind,
        _extension: &str,
        _guard: &NameGuard,
    ) -> std::result::Result<PreparedBytes, PrepareError> {
        let sha256 = sha256_hex(bytes);
        // One number from the bytes: the fixture files differ only by salt.
        let seed = bytes.iter().fold(0u64, |sum, byte| {
            sum.wrapping_mul(31).wrapping_add(u64::from(*byte))
        });
        let patterns = 6 + (seed % 9) as u32;
        let samples: Vec<SampleFact> = DEMO_SAMPLES
            .iter()
            .enumerate()
            .filter(|(index, _)| *index < 4 || (seed >> index) & 1 == 1)
            .map(|(_, name)| SampleFact {
                name: (*name).to_string(),
                sha256: sha256_hex(name.as_bytes()),
            })
            .collect();
        Ok(PreparedBytes {
            delivery: bytes.to_vec(),
            original_sha256: sha256.clone(),
            delivery_sha256: sha256,
            audio_verified: false,
            scrub_summary_json: "{}".to_string(),
            facts: Some(ModuleFacts {
                duration_ms: Some(u64::from(patterns) * 9_600 + (seed % 7) * 1_000),
                size: Some(180_000 + (seed % 97) * 4_096),
                patterns: Some(patterns),
                orders: Some(patterns + (seed % 3) as u32),
                channels: Some(16),
                instruments: Some(samples.len() as u32),
                samples: Some(samples.len() as u32),
                sample_list: Some(samples),
                instrument_names: None,
            }),
        })
    }
}

struct Shape {
    name: &'static str,
    mode: &'static str,
    seeded: usize,
    fill_ins: usize,
    rounds: Option<u32>,
    groups: u32,
    policy: &'static str,
    long: bool,
}

impl Shape {
    fn classic() -> Self {
        Self {
            name: "Night Shift Vol. 2",
            mode: "Classic",
            seeded: 12,
            fill_ins: 2,
            rounds: None,
            groups: 2,
            policy: "Strict",
            long: false,
        }
    }
}

/// One generated world: a database, a content store, and the host surface.
struct World {
    _dir: tempfile::TempDir,
    clock: PathBuf,
    db: Db,
    store: BlobStore,
    host: E2eHost,
    event: String,
    people: Vec<Person>,
    fill_ins: Vec<Person>,
    now: i64,
}

impl World {
    fn new() -> Result<Self> {
        let dir = tempfile::tempdir().map_err(err)?;
        let clock = dir.path().join("clock");
        // SAFETY: the generator is single threaded at this point.
        // D-082: this process-wide environment write is the crate's only
        // unsafe block; the allow stays here instead of the whole crate.
        #[allow(unsafe_code)]
        unsafe {
            std::env::set_var("MSW_E2E", "1");
            std::env::set_var("MSW_E2E_CLOCK", &clock);
        }
        let db = Db::open(dir.path().join("swap.db")).map_err(err)?;
        let store = BlobStore::new(dir.path().join("files"));
        let mut host = E2eHost::new(
            dir.path().join("host"),
            E2eDefaults {
                guild_id: "1184276038192".to_string(),
                guild_name: "The Night Shift".to_string(),
                announcement_id: "1184276040001".to_string(),
                announcement_name: "swap-announcements".to_string(),
                reveal_id: "1184276040002".to_string(),
                reveal_name: "swap-reveal".to_string(),
                bot_identity: "Monsquaz Bot".to_string(),
                bot_owner_id: "1184276030001".to_string(),
                bot_owner_name: "Robin".to_string(),
            },
        );
        host.configure_bot(
            BotMapping {
                guild_id: "1184276038192",
                guild_name: "The Night Shift",
                announcement_id: "1184276040001",
                announcement_name: "swap-announcements",
                reveal_id: "1184276040002",
                reveal_name: "swap-reveal",
            },
            false,
        )?;
        host.set_audio(monsquaz_swap_lib::audio::AudioStatusDto::fixture_bundled());
        let mut world = Self {
            _dir: dir,
            clock,
            db,
            store,
            host,
            event: String::new(),
            people: Vec::new(),
            fill_ins: Vec::new(),
            now: CREATED,
        };
        world.at(CREATED)?;
        Ok(world)
    }

    /// Move the fake clock. The host reads it through `MSW_E2E_CLOCK`.
    fn at(&mut self, now: i64) -> Result<()> {
        self.now = now;
        fs::write(&self.clock, now.to_string()).map_err(err)?;
        self.host.set_gateway(Some(GatewayHealth {
            state: GatewayState::Online,
            attempt: 0,
            last_error: None,
            connected_at: Some(now - 14),
            last_event_at: Some(now - 14),
            handler_errors: 0,
        }));
        Ok(())
    }

    fn call(&mut self, command: &str, args: Value) -> Result<Value> {
        self.host
            .dispatch(&self.db, command, &args)
            .map_err(|error| format!("{command}: {error}"))
    }

    fn create(&mut self, shape: &Shape) -> Result<()> {
        let draft = json!({
            "name": shape.name,
            "mode": shape.mode,
            "rounds": shape.rounds,
            "claimWindowHours": 24,
            "roundWindowHours": 48,
            "quietHoursStart": 22,
            "quietHoursEnd": 8,
            "packType": "Module template + samples",
            "packRequired": true,
            "groupMode": if shape.groups > 1 { "Manual" } else { "Single group" },
            "groupCount": shape.groups,
            "groupSize": 7,
            "rotation": "Participants",
            "swapCadence": "K rounds",
            "scheduleVisibility": "Hidden",
            "handoffPolicy": shape.policy,
            "asyncExpectedSongs": if shape.mode == "Async" { json!(shape.seeded) } else { Value::Null },
            "asyncClaimsPerParticipant": if shape.mode == "Async" { json!(4) } else { Value::Null },
            "asyncReleaseTime": "18:00",
            "asyncLateSeeds": false,
            "hostTimezone": "Europe/Stockholm",
        });
        let summary = self.call(
            "host_create_event",
            json!({ "draft": draft, "secret": SECRET }),
        )?;
        self.event = summary["id"].as_str().unwrap_or_default().to_string();
        let everyone = roster(shape.seeded + shape.fill_ins, shape.long);
        self.people = everyone[..shape.seeded].to_vec();
        self.fill_ins = everyone[shape.seeded..].to_vec();
        Ok(())
    }

    fn pack_and_open(&mut self, seed_deadline: i64) -> Result<()> {
        let now = self.now;
        let pack = swap_e2e::pack_zip(&[("night-shift.mptm", b"IMPM module template")]);
        upload_pack(
            &self.db,
            &self.store,
            &self.event,
            "night-shift-pack.zip",
            &pack,
            now,
        )
        .map_err(err)?;
        open_seed_round(&self.db, &self.event, seed_deadline, None, now + 60).map_err(err)?;
        Ok(())
    }

    fn join(&mut self, index: usize, at: i64) -> Result<()> {
        let person = self.people[index].clone();
        join_with_seed(
            &self.db,
            &self.store,
            &DemoPreparer,
            &JoinRequest {
                event_id: &self.event,
                user_id: &person.id,
                display_name: &person.name,
                timezone: person.timezone,
                max_handoffs: person.cap,
                filename: "seed.mptm",
                bytes: &module_bytes(index as u64 + 1),
            },
            at,
        )
        .map_err(err)?;
        Ok(())
    }

    fn sign_up_fill_ins(&mut self, at: i64) -> Result<()> {
        for (index, person) in self.fill_ins.clone().iter().enumerate() {
            signup(
                &self.db,
                &self.event,
                &person.id,
                &person.name,
                person.timezone,
                person.cap,
                at + index as i64 * 600,
            )
            .map_err(err)?;
        }
        Ok(())
    }

    fn lock_and_plan(&mut self, at: i64) -> Result<()> {
        self.at(at)?;
        self.call("host_lock_roster", json!({}))?;
        self.at(at + 600)?;
        self.call("host_generate_plan", json!({}))?;
        Ok(())
    }

    fn start(&mut self, at: i64) -> Result<()> {
        self.at(at)?;
        self.call("host_start_event", json!({}))?;
        Ok(())
    }

    fn assignments(&self, round: u32) -> Result<Vec<AssignmentRecord>> {
        Ok(AssignmentRepo::list_for_event(self.db.conn(), &self.event)
            .map_err(err)?
            .into_iter()
            .filter(|assignment| assignment.round == round)
            .collect())
    }

    fn open(&mut self, round: u32, at: i64) -> Result<Vec<AssignmentRecord>> {
        self.at(at)?;
        self.call("host_open_round", json!({ "round": round }))?;
        let mut offered = self.assignments(round)?;
        offered.sort_by(|left, right| left.track_code.cmp(&right.track_code));
        Ok(offered)
    }

    fn claim_one(&mut self, assignment: &AssignmentRecord, at: i64) -> Result<()> {
        claim(
            &self.db,
            &self.store,
            &self.event,
            &assignment.id,
            &assignment.participant_id,
            at,
        )
        .map_err(err)?;
        Ok(())
    }

    fn submit_one(&mut self, assignment: &AssignmentRecord, at: i64, salt: u64) -> Result<()> {
        submit(
            &self.db,
            &self.store,
            &DemoPreparer,
            &SubmitRequest {
                event_id: &self.event,
                user_id: &assignment.participant_id,
                filename: "edit.mptm",
                bytes: &module_bytes(salt),
            },
            at,
        )
        .map_err(err)?;
        Ok(())
    }

    /// Everyone claims and submits, except the holders at `skip_index`.
    fn run_round(&mut self, round: u32, open_at: i64, skips: &[usize]) -> Result<()> {
        let offered = self.open(round, open_at)?;
        for (index, assignment) in offered.iter().enumerate() {
            let at = open_at + HOUR + index as i64 * 1_800;
            if skips.contains(&index) {
                skip(&self.db, &self.event, &assignment.participant_id, at).map_err(err)?;
                continue;
            }
            self.claim_one(assignment, at)?;
            self.submit_one(
                assignment,
                at + 20 * HOUR + index as i64 * 900,
                u64::from(round) * 100 + index as u64,
            )?;
        }
        Ok(())
    }

    fn snapshot(&mut self, state: &str, note: &str) -> Result<Value> {
        let mut views = BTreeMap::new();
        for (key, command) in [
            ("mission", "host_mission_control"),
            ("setup", "host_event_setup"),
            ("people", "host_people"),
            ("plan", "host_plan"),
            ("reveal", "host_reveal_package"),
            ("audit", "host_audit_log"),
            ("settings", "host_settings"),
        ] {
            let value = self
                .host
                .dispatch(&self.db, command, &json!({}))
                .unwrap_or(Value::Null);
            views.insert(key.to_string(), value);
        }
        let mut candidates = BTreeMap::new();
        if !self.event.is_empty() {
            for assignment in AssignmentRepo::list_for_event(self.db.conn(), &self.event)
                .map_err(err)?
                .iter()
                .filter(|assignment| {
                    matches!(
                        assignment.status,
                        AssignmentStatus::SkippedBeforeClaim
                            | AssignmentStatus::SkippedAfterClaim
                            | AssignmentStatus::Expired
                            | AssignmentStatus::Overdue
                    )
                })
            {
                let round_no = assignment.round + 2;
                let key = format!("{}|{}", assignment.track_code, round_no);
                if candidates.contains_key(&key) {
                    continue;
                }
                if let Ok(list) = self.host.dispatch(
                    &self.db,
                    "host_fill_in_candidates",
                    &json!({ "trackCode": assignment.track_code, "roundNo": round_no }),
                ) {
                    candidates.insert(key, list);
                }
            }
        }
        Ok(json!({
            "state": state,
            "note": note,
            "now": self.now,
            "views": views,
            "fillInCandidates": candidates,
        }))
    }
}

// ------------------------------------------------------------------ phases

fn first_run() -> Result<Value> {
    let mut world = World::new()?;
    world.snapshot(
        "first-run",
        "No event yet. The host opens the app for the first time.",
    )
}

fn draft() -> Result<Value> {
    let mut world = World::new()?;
    world.create(&Shape::classic())?;
    world.at(CREATED + 10 * 60)?;
    world.snapshot("draft", "The event exists. No pack and no seed round yet.")
}

/// The seed round is open. `seeds` people have sent a seed.
fn join_world(seeds: usize, shape: Shape) -> Result<World> {
    let mut world = World::new()?;
    world.create(&shape)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..seeds {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 5 * HOUR)?;
    }
    Ok(world)
}

fn join_phase() -> Result<Value> {
    let mut world = join_phase_world()?;
    world.at(CREATED + 2 * DAY + 3 * HOUR)?;
    world.snapshot(
        "join-phase",
        "The seed round is open. 6 of 12 seeds are in.",
    )
}

/// The seed round is open. Six people seeded and six signed up without one.
fn join_phase_world() -> Result<World> {
    let world = join_world(6, Shape::classic())?;
    // Six more people signed up without a seed. They become fill-ins when the
    // roster locks. The join card shows 6 of 12 expected seeds.
    for (index, person) in world.people[6..].to_vec().iter().enumerate() {
        signup(
            &world.db,
            &world.event,
            &person.id,
            &person.name,
            person.timezone,
            person.cap,
            CREATED + 3 * DAY + index as i64 * 900,
        )
        .map_err(err)?;
    }
    Ok(world)
}

/// The seed round is open and no seed has arrived.
fn join_empty() -> Result<Value> {
    let mut world = join_world(0, Shape::classic())?;
    for (index, person) in world.people.clone().iter().enumerate() {
        signup(
            &world.db,
            &world.event,
            &person.id,
            &person.name,
            person.timezone,
            person.cap,
            CREATED + 3 * DAY + index as i64 * 900,
        )
        .map_err(err)?;
    }
    world.at(CREATED + 3 * DAY + 3 * HOUR)?;
    world.snapshot("join-empty", "Seed intake is open. No seed is in yet.")
}

/// Every expected seed is in and the round still waits for the roster lock.
fn join_seeded() -> Result<Value> {
    let mut world = join_world(12, Shape::classic())?;
    world.at(CREATED + 4 * DAY)?;
    world.snapshot(
        "join-seeded",
        "Every expected seed is in. The round waits for the participants to be fixed.",
    )
}

/// The seed deadline passed three hours ago with no late seed yet.
fn join_closed() -> Result<Value> {
    let mut world = join_phase_world()?;
    world.at(CREATED + 7 * DAY + 3 * HOUR)?;
    world.snapshot(
        "join-closed",
        "The seed deadline passed three hours ago. Join instructions stay visible but closed.",
    )
}

/// The seed round is open and the bot is offline.
fn join_offline() -> Result<Value> {
    let mut world = join_phase_world()?;
    let now = CREATED + 2 * DAY + 3 * HOUR;
    world.at(now)?;
    world.host.set_gateway(Some(GatewayHealth {
        state: GatewayState::Reconnecting,
        attempt: 4,
        last_error: Some("Discord did not answer the gateway".to_string()),
        connected_at: None,
        last_event_at: Some(now - 40 * 60),
        handler_errors: 0,
    }));
    world.snapshot(
        "join-offline",
        "Seed intake is open and the bot cannot reach Discord.",
    )
}

fn lock_ready() -> Result<Value> {
    let mut world = join_world(12, Shape::classic())?;
    world.sign_up_fill_ins(CREATED + 3 * DAY)?;
    world.at(CREATED + 4 * DAY)?;
    world.snapshot(
        "lock-ready",
        "All 12 seeds are in and two fill-ins signed up.",
    )
}

fn join_late() -> Result<Value> {
    let mut world = join_world(11, Shape::classic())?;
    // The twelfth seed arrives after the seed deadline.
    world.join(11, CREATED + 7 * DAY + 2 * HOUR)?;
    world.at(CREATED + 7 * DAY + 3 * HOUR)?;
    world.snapshot(
        "join-late",
        "The seed deadline passed. One late seed waits for the host.",
    )
}

fn review(shape: Shape, state: &str, note: &str, low_cap: bool) -> Result<Value> {
    let shape_flexible = shape.policy == "Flexible";
    let mut world = World::new()?;
    world.create(&shape)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    if low_cap {
        world.people[4].cap = 3;
        world.people[9].cap = 6;
    }
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 5 * HOUR)?;
    }
    world.sign_up_fill_ins(CREATED + 3 * DAY)?;
    if shape_flexible {
        let away = world.people[2].id.clone();
        add_availability(
            &world.db,
            &world.event,
            &away,
            R3_CLOSE + 3 * DAY,
            R3_CLOSE + 5 * DAY,
            Some("Travelling"),
            CREATED + 4 * DAY,
        )
        .map_err(err)?;
    }
    world.at(CREATED + 7 * DAY)?;
    world.call("host_lock_roster", json!({}))?;
    world.at(CREATED + 7 * DAY + 600)?;
    // A strict event with a low cap cannot build a plan. The host sees why.
    let plan = world.call("host_generate_plan", json!({}));
    let plan_error = plan.err();
    if plan_error.is_some() && !low_cap {
        return Err(plan_error.unwrap_or_default());
    }
    world.at(CREATED + 7 * DAY + HOUR)?;
    let mut value = world.snapshot(state, note)?;
    if let Some(error) = plan_error {
        let plan = value
            .get_mut("views")
            .and_then(|views| views.get_mut("plan"))
            .ok_or_else(|| "the plan view is missing".to_string())?;
        plan["status"] = json!("Infeasible");
        plan["gaps"] = json!(0);
        // The host command returns plain copy; drop the fixture's own
        // "command: " prefix so the screen shows what the host sees.
        let detail = error
            .strip_prefix("host_generate_plan: ")
            .unwrap_or(&error)
            .to_string();
        plan["warnings"] = json!([
            {
                "id": "infeasible-strict",
                "severity": "danger",
                "title": "The plan cannot give everyone every round",
                "detail": detail
            }
        ]);
    }
    Ok(value)
}

/// A running classic event in Round 3. Round 2 had one gap.
fn active_world(shape: Shape) -> Result<World> {
    let mut world = World::new()?;
    world.create(&shape)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 5 * HOUR)?;
    }
    world.sign_up_fill_ins(CREATED + 3 * DAY)?;
    world.lock_and_plan(CREATED + 7 * DAY)?;
    world.start(CREATED + 7 * DAY + 2 * HOUR)?;
    // R2 opens Monday 23 November and closes 48 hours later.
    world.run_round(0, R3_CLOSE - 4 * DAY, &[5])?;
    Ok(world)
}

/// Round 3 opens Wednesday 25 November 17:00 UTC and closes Friday 18:00 in
/// Stockholm. `after_deadline` moves the clock past the close.
fn round_three(world: &mut World, after_deadline: bool, quiet: bool) -> Result<()> {
    let open_at = R3_CLOSE - 2 * DAY;
    let offered = world.open(1, open_at)?;
    let titles_at = open_at + 2 * HOUR;
    for (index, assignment) in offered.iter().enumerate() {
        let at = open_at + HOUR + index as i64 * 1_200;
        if quiet {
            if index == 3 || index == 9 {
                skip(&world.db, &world.event, &assignment.participant_id, at).map_err(err)?;
            } else {
                world.claim_one(assignment, at)?;
                world.submit_one(
                    assignment,
                    at + 26 * HOUR + index as i64 * 600,
                    300 + index as u64,
                )?;
            }
            continue;
        }
        match index {
            // Skips before claiming: the track needs a fill-in.
            3 | 9 => {
                skip(&world.db, &world.event, &assignment.participant_id, at).map_err(err)?;
            }
            // Claims and keeps working past the round deadline.
            6 => world.claim_one(assignment, at)?,
            // Claims and keeps working, then asks for more time.
            8 => {
                world.claim_one(assignment, at)?;
                request_extension(
                    &world.db,
                    &world.event,
                    &assignment.participant_id,
                    6,
                    R3_CLOSE - 10 * HOUR,
                    true,
                )
                .map_err(err)?;
                if after_deadline {
                    request_extension(
                        &world.db,
                        &world.event,
                        &assignment.participant_id,
                        6,
                        R3_CLOSE - 2 * HOUR,
                        true,
                    )
                    .map_err(err)?;
                }
            }
            _ => {
                world.claim_one(assignment, at)?;
                world.submit_one(
                    assignment,
                    at + 26 * HOUR + index as i64 * 600,
                    300 + index as u64,
                )?;
            }
        }
    }
    // Seed owners name their tracks while the event runs.
    let tracks = swap_db::TrackRepo::list_for_event(world.db.conn(), &world.event).map_err(err)?;
    for (index, track) in tracks.iter().enumerate() {
        if index % 3 == 2 {
            continue;
        }
        set_track_title(
            &world.db,
            &world.event,
            &track.code,
            TITLES[index % TITLES.len()],
            "host",
            titles_at,
        )
        .map_err(err)?;
    }
    if quiet {
        // Both skipped tracks get a fill-in offer. The offers wait for the
        // people, so nothing needs the host.
        for skipped in [&offered[3], &offered[9]] {
            let candidates =
                fill_in_candidates(&world.db, &world.event, &skipped.track_code, 3, world.now)
                    .map_err(err)?;
            if let Some(candidate) = candidates.first() {
                assign_fill_in(
                    &world.db,
                    &world.event,
                    &skipped.track_code,
                    3,
                    &candidate.participant_id,
                    None,
                    R3_CLOSE - 5 * HOUR,
                )
                .map_err(err)?;
            }
        }
    } else {
        // One skipped track gets a fill-in offer. The other stays a gap with
        // eligible fill-in candidates.
        let skipped = &offered[3];
        let candidates =
            fill_in_candidates(&world.db, &world.event, &skipped.track_code, 3, world.now)
                .map_err(err)?;
        if let Some(candidate) = candidates.first() {
            assign_fill_in(
                &world.db,
                &world.event,
                &skipped.track_code,
                3,
                &candidate.participant_id,
                None,
                R3_CLOSE - 5 * HOUR,
            )
            .map_err(err)?;
        }
    }
    if after_deadline {
        tick_deadlines(&world.db, R3_CLOSE + 2 * HOUR).map_err(err)?;
        world.at(R3_CLOSE + 2 * HOUR)?;
    } else {
        let now = R3_CLOSE - 6 * HOUR;
        tick_deadlines(&world.db, now).map_err(err)?;
        world.at(now)?;
    }
    Ok(())
}

fn active() -> Result<Value> {
    let mut world = active_world(Shape::classic())?;
    round_three(&mut world, true, false)?;
    world.snapshot(
        "active",
        "Round 3 closed 2 hours ago. Two tracks are overdue, one extension waits, and one skipped track needs a fill-in.",
    )
}

fn active_quiet() -> Result<Value> {
    let mut world = active_world(Shape::classic())?;
    round_three(&mut world, false, true)?;
    world.snapshot(
        "active-quiet",
        "Round 3 closes in 6 hours. Two fill-in offers wait for an answer. Nothing needs the host.",
    )
}

/// Both skipped tracks have a fill-in who claimed the offer and is at work.
fn fill_in_assigned() -> Result<Value> {
    let mut world = active_world(Shape::classic())?;
    round_three(&mut world, false, true)?;
    let offered = AssignmentRepo::list_active(world.db.conn(), &world.event)
        .map_err(err)?
        .into_iter()
        .filter(|assignment| assignment.status == AssignmentStatus::Offered)
        .collect::<Vec<_>>();
    for (index, assignment) in offered.iter().enumerate() {
        world.claim_one(assignment, R3_CLOSE - 4 * HOUR + index as i64 * 600)?;
    }
    world.at(R3_CLOSE - 3 * HOUR)?;
    world.snapshot(
        "fill-in-assigned",
        "Round 3 closes in 3 hours. The two fill-ins claimed their tracks and are at work.",
    )
}

fn round_ready() -> Result<Value> {
    let mut world = active_world(Shape::classic())?;
    world.run_round(1, R3_CLOSE - 2 * DAY, &[])?;
    world.at(R3_CLOSE + HOUR)?;
    world.snapshot(
        "round-ready",
        "Every Round 3 track is resolved. Round 4 is ready to open.",
    )
}

/// Round 2 is resolved apart from stranded tracks (MSW-253): two people
/// skipped and one missed the deadline, and nobody finished a turn. No person
/// can take an empty track, so Round 3 is the next step.
fn stranded_round() -> Result<Value> {
    let mut shape = Shape::classic();
    shape.seeded = 3;
    shape.fill_ins = 0;
    shape.rounds = Some(2);
    let mut world = World::new()?;
    world.create(&shape)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 5 * HOUR)?;
    }
    world.lock_and_plan(CREATED + 7 * DAY)?;
    world.start(CREATED + 7 * DAY + 2 * HOUR)?;
    let offered = world.open(0, R3_CLOSE - 4 * DAY)?;
    for (index, assignment) in offered.iter().enumerate() {
        let at = R3_CLOSE - 4 * DAY + HOUR + index as i64 * 1_800;
        if index < 2 {
            world.claim_one(assignment, at)?;
            skip(
                &world.db,
                &world.event,
                &assignment.participant_id,
                at + HOUR,
            )
            .map_err(err)?;
        }
    }
    // The last offer expires. Nobody submits a file, so no person is free to
    // take an empty track.
    tick_deadlines(&world.db, R3_CLOSE - 2 * DAY).map_err(err)?;
    world.at(R3_CLOSE - 2 * DAY + HOUR)?;
    world.snapshot(
        "stranded-round",
        "Round 2 is complete apart from tracks that no person can take. Round 3 is ready to open.",
    )
}

fn long() -> Result<Value> {
    let mut shape = Shape::classic();
    shape.name = "Night Shift Vol. 2: The Extended Director's Cut With Bonus Patterns";
    shape.long = true;
    let mut world = active_world(shape)?;
    round_three(&mut world, true, false)?;
    world.snapshot("long", "Long event and participant names in Round 3.")
}

fn dense() -> Result<Value> {
    let shape = Shape {
        name: "Winter Tracker Marathon",
        mode: "Classic",
        seeded: 20,
        fill_ins: 6,
        rounds: Some(10),
        groups: 3,
        policy: "Strict",
        long: false,
    };
    let mut world = World::new()?;
    world.create(&shape)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 2 * HOUR)?;
    }
    world.sign_up_fill_ins(CREATED + 3 * DAY)?;
    world.lock_and_plan(CREATED + 7 * DAY)?;
    world.start(CREATED + 7 * DAY + HOUR)?;
    for round in 0..4u32 {
        let skips: Vec<usize> = if round % 2 == 1 {
            vec![round as usize + 3]
        } else {
            Vec::new()
        };
        world.run_round(
            round,
            CREATED + 8 * DAY + i64::from(round) * 2 * DAY,
            &skips,
        )?;
    }
    let open_at = CREATED + 8 * DAY + 8 * DAY;
    let offered = world.open(4, open_at)?;
    for (index, assignment) in offered.iter().enumerate() {
        let at = open_at + HOUR + index as i64 * 900;
        if index % 5 == 4 {
            continue;
        }
        world.claim_one(assignment, at)?;
        if index % 3 != 0 {
            world.submit_one(assignment, at + 18 * HOUR, 900 + index as u64)?;
        }
    }
    world.at(open_at + 30 * HOUR)?;
    world.snapshot("dense", "20 tracks and 26 people in Round 6 of 11.")
}

fn set_expiry_review(world: &World) -> Result<()> {
    let event = EventRepo::get(world.db.conn(), &world.event)
        .map_err(err)?
        .ok_or_else(|| "the event is missing".to_string())?;
    let mut settings: Value = serde_json::from_str(&event.settings_json).map_err(err)?;
    settings["expiry_protection"] = json!("host_review");
    settings["reoffer_after_expiry"] = json!("host_decides");
    world
        .db
        .conn()
        .execute(
            "UPDATE events SET settings_json = ?1 WHERE id = ?2",
            [settings.to_string(), world.event.clone()],
        )
        .map_err(err)?;
    Ok(())
}

/// The bot was offline across the Round 3 deadline. One held deadline waits
/// on the welcome-back card (D-054).
fn outage() -> Result<Value> {
    let mut world = active_world(Shape::classic())?;
    round_three(&mut world, false, false)?;
    // The outbox drained before the window, so the held deadline is the news
    // on the card, not a queue of messages that never left the bot (MSW-270).
    world
        .db
        .conn()
        .execute("DELETE FROM deliveries", [])
        .map_err(err)?;
    record_online(&world.db, R3_CLOSE - HOUR).map_err(err)?;
    world.at(R3_CLOSE + 2 * HOUR)?;
    recover_outage(&world.db, world.now).map_err(err)?;
    world.snapshot(
        "outage",
        "The bot was offline for 3 hours across the Round 3 deadline. One deadline waits for the host.",
    )
}

/// One expired offer with a host decision, without a round.
fn expiry_active() -> Result<Value> {
    let shape = Shape {
        name: "Async Autumn Queue",
        mode: "Async",
        seeded: 10,
        fill_ins: 0,
        rounds: None,
        groups: 1,
        policy: "Flexible",
        long: false,
    };
    let mut world = World::new()?;
    world.create(&shape)?;
    set_expiry_review(&world)?;
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 4 * HOUR)?;
    }
    world.at(CREATED + 7 * DAY)?;
    world.call("host_lock_roster", json!({}))?;
    world.at(CREATED + 7 * DAY + HOUR)?;
    world.call("host_start_async_event", json!({}))?;
    for person in world.people.clone() {
        let _ = set_participant_ready(&world.db, &world.event, &person.id, true, world.now);
    }
    world.at(CREATED + 8 * DAY)?;
    world.call("host_async_dispatch", json!({}))?;
    // Leave every offer unclaimed past the 24-hour claim window.
    world.at(CREATED + 9 * DAY + 2 * HOUR)?;
    tick_deadlines(&world.db, world.now).map_err(err)?;
    world.snapshot(
        "expiry",
        "One async offer expired. The host must pause, cool down, ignore, or re-offer.",
    )
}

fn async_active() -> Result<Value> {
    let mut world = async_world(false)?;
    world.snapshot("async", "An async queue after the first release batch.")
}

/// The async queue with late seeds on and one seed that waits for review.
fn async_late() -> Result<Value> {
    let mut world = async_world(true)?;
    world.snapshot(
        "async-late",
        "An active async queue where a newcomer sent a late seed.",
    )
}

fn async_world(late_seeds: bool) -> Result<World> {
    let shape = Shape {
        name: "Async Autumn Queue",
        mode: "Async",
        seeded: 10,
        fill_ins: 0,
        rounds: None,
        groups: 1,
        policy: "Flexible",
        long: false,
    };
    let mut world = World::new()?;
    world.create(&shape)?;
    if late_seeds {
        let mut event = EventRepo::get(world.db.conn(), &world.event)
            .map_err(err)?
            .ok_or("the event is missing")?;
        let mut settings: EventSettings =
            serde_json::from_str(&event.settings_json).map_err(err)?;
        settings.async_late_seeds = Some(true);
        event.settings_json = serde_json::to_string(&settings).map_err(err)?;
        world
            .db
            .conn()
            .execute(
                "UPDATE events SET settings_json = ?2 WHERE id = ?1",
                [&world.event, &event.settings_json],
            )
            .map_err(err)?;
    }
    world.at(CREATED + HOUR)?;
    world.pack_and_open(CREATED + 7 * DAY)?;
    for index in 0..world.people.len() {
        world.join(index, CREATED + 2 * HOUR + index as i64 * 4 * HOUR)?;
    }
    world.at(CREATED + 7 * DAY)?;
    world.call("host_lock_roster", json!({}))?;
    world.at(CREATED + 7 * DAY + HOUR)?;
    world.call("host_start_async_event", json!({}))?;
    for person in world.people.clone() {
        let _ = set_participant_ready(&world.db, &world.event, &person.id, true, world.now);
    }
    // MSW-279: the start releases the first batch, and each offer has a
    // 24-hour claim window from that moment. The claims must follow the
    // start, not a dispatch one day later.
    world.call("host_async_dispatch", json!({}))?;
    let active = AssignmentRepo::list_active(world.db.conn(), &world.event).map_err(err)?;
    for (index, assignment) in active.iter().enumerate() {
        let at = CREATED + 7 * DAY + 2 * HOUR + index as i64 * 1_200;
        if index % 4 == 3 {
            continue;
        }
        world.claim_one(assignment, at)?;
        if index % 2 == 0 {
            world.submit_one(assignment, at + 10 * HOUR, 700 + index as u64)?;
        }
    }
    if late_seeds {
        join_with_seed(
            &world.db,
            &world.store,
            &DemoPreparer,
            &JoinRequest {
                event_id: &world.event,
                user_id: "200000000000000099",
                display_name: "Lou",
                timezone: "Europe/Berlin",
                max_handoffs: 4,
                filename: "late.mptm",
                bytes: &module_bytes(99),
            },
            CREATED + 7 * DAY + 20 * HOUR,
        )
        .map_err(err)?;
    }
    // One hour before the first claim window closes: every state of the
    // first batch is on the page, and no offer has expired yet.
    world.at(CREATED + 8 * DAY)?;
    Ok(world)
}

/// Run every classic round to the end.
fn finished_world() -> Result<World> {
    let mut world = active_world(Shape::classic())?;
    let rounds = swap_db::PlanRepo::latest(world.db.conn(), &world.event)
        .map_err(err)?
        .map(|plan| plan.rounds)
        .unwrap_or(0);
    let tracks = swap_db::TrackRepo::list_for_event(world.db.conn(), &world.event).map_err(err)?;
    for (index, track) in tracks.iter().enumerate() {
        set_track_title(
            &world.db,
            &world.event,
            &track.code,
            TITLES[index % TITLES.len()],
            "host",
            CREATED + 8 * DAY + index as i64 * 600,
        )
        .map_err(err)?;
    }
    for round in 1..rounds {
        let skips: Vec<usize> = if round == 4 { vec![7] } else { Vec::new() };
        world.run_round(
            round,
            R3_CLOSE - 2 * DAY + i64::from(round - 1) * 2 * DAY,
            &skips,
        )?;
    }
    let end = R3_CLOSE + i64::from(rounds) * 2 * DAY;
    let first = tracks
        .first()
        .map(|track| track.code.clone())
        .unwrap_or_default();
    let commenter = AssignmentRepo::list_for_event(world.db.conn(), &world.event)
        .map_err(err)?
        .into_iter()
        .find(|assignment| assignment.track_code == first)
        .map(|assignment| assignment.participant_id)
        .unwrap_or_else(|| world.people[1].id.clone());
    add_track_comment(
        &world.db,
        &world.event,
        &first,
        &commenter,
        "comment",
        "The bassline answer in the second half is the best thing I heard all week.",
        end,
    )
    .map_err(err)?;
    world.at(end + HOUR)?;
    Ok(world)
}

fn reveal_ready() -> Result<Value> {
    let mut world = finished_world()?;
    world.snapshot(
        "reveal-ready",
        "Every round is complete. The host can reveal.",
    )
}

/// One track stayed untitled, so the reveal view warns the host with the
/// count and the fix path before the publish.
fn reveal_untitled() -> Result<Value> {
    let mut world = finished_world()?;
    let code = swap_db::TrackRepo::list_for_event(world.db.conn(), &world.event)
        .map_err(err)?
        .first()
        .map(|track| track.code.clone())
        .unwrap_or_default();
    world
        .db
        .conn()
        .execute(
            "DELETE FROM track_titles WHERE event_id = ?1 AND track_code = ?2",
            (world.event.as_str(), code.as_str()),
        )
        .map_err(err)?;
    world.snapshot(
        "reveal-untitled",
        "One track has no title. The reveal shows its code.",
    )
}

fn published() -> Result<Value> {
    let mut world = finished_world()?;
    let at = world.now + HOUR;
    world.at(at)?;
    world.call("host_reveal", json!({}))?;
    world.at(at + 10 * 60)?;
    world.snapshot("published", "The reveal is published.")
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("ui/src/data/fixtures"));
    if let Err(error) = run(&out) {
        eprintln!("ui-fixtures: {error}");
        std::process::exit(1);
    }
}

type Phase = fn() -> Result<Value>;

/// The commitment nonce and the preview tokens are random by design. Replace
/// each one with a stable stand-in so that the fixtures diff cleanly.
fn normalize(value: &mut Value, phase: &str, seen: &mut BTreeMap<String, String>) {
    match value {
        Value::Object(map) => {
            for (key, entry) in map.iter_mut() {
                if (key == "commitment" || key == "fileId")
                    && let Value::String(text) = entry
                    && !text.is_empty()
                {
                    let next = seen.len();
                    let stable = seen
                        .entry(text.clone())
                        .or_insert_with(|| stable_hex(&format!("{phase}:{key}:{next}")))
                        .clone();
                    *text = stable;
                } else {
                    normalize(entry, phase, seen);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                normalize(item, phase, seen);
            }
        }
        _ => {}
    }
}

fn stable_hex(input: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut out = String::new();
    for round in 0..2u64 {
        for byte in input.bytes().chain(round.to_le_bytes()) {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
        out.push_str(&format!("{hash:016x}"));
    }
    out
}

fn run(out: &Path) -> Result<()> {
    fs::create_dir_all(out).map_err(err)?;
    let phases: [(&str, Phase); 18] = [
        ("first-run", first_run),
        ("draft", draft),
        ("join-phase", join_phase),
        ("lock-ready", lock_ready),
        ("join-late", join_late),
        ("schedule-review", || {
            review(
                Shape::classic(),
                "schedule-review",
                "The participants are fixed and the draft schedule waits for review.",
                false,
            )
        }),
        ("flexible", || {
            let mut shape = Shape::classic();
            shape.policy = "Flexible";
            review(
                shape,
                "flexible",
                "Flexible participation. Two people chose a low claim cap.",
                true,
            )
        }),
        ("infeasible", || {
            review(
                Shape::classic(),
                "infeasible",
                "Strict participation. Two caps are below the exchange count.",
                true,
            )
        }),
        ("active", active),
        ("active-quiet", active_quiet),
        ("round-ready", round_ready),
        ("long", long),
        ("dense", dense),
        ("async", async_active),
        ("expiry", expiry_active),
        ("reveal-ready", reveal_ready),
        ("outage", outage),
        ("async-late", async_late),
    ];
    let mut names = Vec::new();
    // New states go last: worlds share one event counter and one plan
    // generator, so a new world earlier would re-roll every fixture after it.
    let added: [(&str, Phase); 7] = [
        ("join-empty", join_empty),
        ("join-seeded", join_seeded),
        ("join-closed", join_closed),
        ("join-offline", join_offline),
        ("fill-in-assigned", fill_in_assigned),
        ("reveal-untitled", reveal_untitled),
        ("stranded-round", stranded_round),
    ];
    for (name, phase) in phases
        .iter()
        .copied()
        .chain([("published", published as Phase)])
        .chain(added.iter().copied())
    {
        let mut value = phase().map_err(|error| format!("{name}: {error}"))?;
        normalize(&mut value, name, &mut BTreeMap::new());
        let text = serde_json::to_string_pretty(&value).map_err(err)? + "\n";
        fs::write(out.join(format!("{name}.json")), text).map_err(err)?;
        names.push(name);
    }
    println!(
        "ui-fixtures: wrote {} fixtures to {}",
        names.len(),
        out.display()
    );
    Ok(())
}
