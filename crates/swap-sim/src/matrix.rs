//! The deterministic endgame simulation matrix (MSW-129, phase 1).
//!
//! One case creates a real event in an in-memory database, joins real seed
//! bytes through the deterministic passthrough preparer, and drives the real
//! `swap-engine` commands against a virtual clock. Every case runs twice with
//! the same seed. The report holds the outcome, the seed, the shape, and every
//! invariant violation. The matrix never reads the wall clock.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use swap_core::{AssignmentStatus, EventState, Membership, Readiness};
use swap_db::{
    AssignmentRecord, AssignmentRepo, Db, DbError, EventRepo, HostDecisionRepo, ParticipantRepo,
    PlanAssignmentRecord, RoundRepo, SeenRepo, TrackRepo,
};
use swap_discord::FakeDiscord;
use swap_engine::{
    DeliveryWorker, Effect, EngineError, EventSettings, FillInFlow, JoinRequest, LeaveActor, Mode,
    PassthroughPreparer, SubmitRequest, answer_restore, async_coverage, claim,
    create_event_with_secret, dispatch_async_release, expire_offer, fill_in_candidates,
    generate_schedule, join_with_seed, leave_event, lock_roster, open_round, open_seed_round,
    request_restore, reveal_with_channel, set_track_title, skip, start_async_event, start_event,
    submit, tick_deadlines, verify_commitment,
};
use swap_files::BlobStore;
use thiserror::Error;

/// 2023-11-14 12:00:00 UTC. Noon keeps the reminder ladder inside one local
/// day for the `Europe/Stockholm` and `Asia/Tokyo` test zones.
pub const MATRIX_BASE_TIME: i64 = 1_699_963_200;
/// A fixed event secret makes track codes and the plan reproducible.
pub const MATRIX_SECRET: &str = "000102030405060708090a0b0c0d0e0f";

const HOUR: i64 = 3_600;
const DAY: i64 = 86_400;
const TICK_LIMIT: usize = 100_000;

/// The shapes that phase 1 covers. Incident tools are phase 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    ClassicStrict,
    ClassicFlexible,
    ClassicStrictGroups,
    ClassicFlexibleGroups,
    ClassicStrictCapped,
    ClassicFlexibleCap,
    ClassicFlexibleAway,
    ClassicReminders,
    ClassicChurn,
    ClassicAutoChain,
    AsyncWaves,
    AsyncClaimWindow,
}

impl Shape {
    pub const ALL: [Shape; 12] = [
        Shape::ClassicStrict,
        Shape::ClassicFlexible,
        Shape::ClassicStrictGroups,
        Shape::ClassicFlexibleGroups,
        Shape::ClassicStrictCapped,
        Shape::ClassicFlexibleCap,
        Shape::ClassicFlexibleAway,
        Shape::ClassicReminders,
        Shape::ClassicChurn,
        Shape::ClassicAutoChain,
        Shape::AsyncWaves,
        Shape::AsyncClaimWindow,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Shape::ClassicStrict => "classic_strict",
            Shape::ClassicFlexible => "classic_flexible",
            Shape::ClassicStrictGroups => "classic_strict_groups",
            Shape::ClassicFlexibleGroups => "classic_flexible_groups",
            Shape::ClassicStrictCapped => "classic_strict_capped",
            Shape::ClassicFlexibleCap => "classic_flexible_cap",
            Shape::ClassicFlexibleAway => "classic_flexible_away",
            Shape::ClassicReminders => "classic_reminders",
            Shape::ClassicChurn => "classic_churn",
            Shape::ClassicAutoChain => "classic_auto_chain",
            Shape::AsyncWaves => "async_waves",
            Shape::AsyncClaimWindow => "async_claim_window",
        }
    }

    pub fn short_name(self) -> &'static str {
        match self {
            Shape::ClassicStrict => "strict",
            Shape::ClassicFlexible => "flex",
            Shape::ClassicStrictGroups => "strict-grp",
            Shape::ClassicFlexibleGroups => "flex-grp",
            Shape::ClassicStrictCapped => "strict-cap",
            Shape::ClassicFlexibleCap => "flex-cap",
            Shape::ClassicFlexibleAway => "flex-away",
            Shape::ClassicReminders => "reminders",
            Shape::ClassicChurn => "churn",
            Shape::ClassicAutoChain => "auto-chain",
            Shape::AsyncWaves => "async",
            Shape::AsyncClaimWindow => "async-window",
        }
    }

    pub fn is_async(self) -> bool {
        matches!(self, Shape::AsyncWaves | Shape::AsyncClaimWindow)
    }

    pub fn min_participants(self) -> usize {
        match self {
            // The churn shape needs a fill-in turn, a gap round, and a restore
            // round. Five people give four exchange rounds.
            Shape::ClassicChurn => 5,
            Shape::ClassicAutoChain => 2,
            _ => 2,
        }
    }
}

/// One cell of the matrix.
#[derive(Debug, Clone)]
pub struct CaseSpec {
    pub shape: Shape,
    pub participants: usize,
    pub seed: u64,
}

impl CaseSpec {
    pub fn label(&self) -> String {
        format!("{}-{}", self.shape.name(), self.participants)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseStatus {
    Pass,
    Fail,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Violation {
    pub invariant: String,
    pub phase: String,
    pub at: i64,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliveryCounts {
    pub total: usize,
    pub pending: usize,
    pub sent: usize,
    pub cancelled: usize,
    pub failed: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CaseReport {
    pub shape: String,
    pub participants: usize,
    pub seed: u64,
    pub status: CaseStatus,
    pub determinism: bool,
    pub rounds: u32,
    pub assignments: usize,
    pub offers: usize,
    pub seen_pairs: usize,
    pub revealed_tracks: usize,
    pub deliveries: DeliveryCounts,
    pub violations: Vec<Violation>,
    pub duration_ms: u64,
    pub error: Option<String>,
}

impl CaseReport {
    pub fn passed(&self) -> bool {
        self.status == CaseStatus::Pass
    }
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct MatrixSummary {
    pub cases: usize,
    pub passed: usize,
    pub failed: usize,
    pub errors: usize,
    pub determinism_failures: usize,
    pub runtime_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatrixReport {
    pub phase: u8,
    pub base_time: i64,
    pub sizes: Vec<usize>,
    pub shapes: Vec<String>,
    pub cases: Vec<CaseReport>,
    pub summary: MatrixSummary,
}

impl MatrixReport {
    pub fn all_passed(&self) -> bool {
        self.summary.failed == 0
            && self.summary.errors == 0
            && self.summary.determinism_failures == 0
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|error| format!("{{\"error\":{error}}}"))
    }

    /// The committed human summary. STE: short sentences, active voice.
    pub fn to_markdown(&self) -> String {
        let mut text = String::new();
        let _ = writeln!(text, "# Endgame simulation matrix — phase 1");
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "> GENERATED FILE — run `cargo run -p swap-sim --bin endgame-matrix -- --full --doc docs/generated/ENDGAME_MATRIX.md`."
        );
        let _ = writeln!(text);
        let _ = writeln!(text, "## Scope");
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "Phase 1 covers the deterministic event matrix. It runs the real engine against an in-memory database and a virtual clock."
        );
        let _ = writeln!(
            text,
            "The matrix uses sizes 2, 3, 5, 8, 12, 20, and 40. Each cell runs twice with the same seed."
        );
        let _ = writeln!(
            text,
            "Phase 1 does not cover the incident tools. Phase 2 adds holes, rewind, outage, pause, round-length change, remove/alt link, co-host, host import, backups, and single-writer takeover."
        );
        let _ = writeln!(text);
        let _ = writeln!(text, "## Matrix");
        let _ = writeln!(text);
        let _ = write!(text, "| Size |");
        for shape in &self.shapes {
            let _ = write!(text, " {} |", short_shape_name(shape));
        }
        let _ = writeln!(text);
        let _ = write!(text, "|---|");
        for _ in &self.shapes {
            let _ = write!(text, "---|");
        }
        let _ = writeln!(text);
        for size in &self.sizes {
            let _ = write!(text, "| {size} |");
            for shape in &self.shapes {
                let cell = self
                    .cases
                    .iter()
                    .find(|case| case.participants == *size && case.shape == *shape);
                match cell {
                    None => {
                        let _ = write!(text, " n/a |");
                    }
                    Some(case) if case.passed() => {
                        let _ = write!(text, " pass |");
                    }
                    Some(_case) => {
                        let _ = write!(text, " fail |");
                    }
                }
            }
            let _ = writeln!(text);
        }
        let _ = writeln!(text);
        let _ = writeln!(text, "## Cases");
        let _ = writeln!(text);
        let _ = writeln!(text, "| Shape | Size | Seed | Result | Violations |");
        let _ = writeln!(text, "|---|---|---|---|---|");
        for case in &self.cases {
            let result = match case.status {
                CaseStatus::Pass => "pass",
                CaseStatus::Fail => "fail",
                CaseStatus::Error => "error",
            };
            let _ = writeln!(
                text,
                "| {} | {} | `0x{:016X}` | {result} | {} |",
                case.shape,
                case.participants,
                case.seed,
                case.violations.len()
            );
        }
        let _ = writeln!(text);
        let _ = writeln!(text, "## Assertions");
        let _ = writeln!(text);
        for line in [
            "No repeat ever: a seen pair never appears in a later offer.",
            "No own track: no assignment gives a person their seed.",
            "Plan policy: every active person has the turns that the strict, flexible, capped, or away rule requires.",
            "Plan coverage: every planned turn has an assignment row, or a gap that a leave explains.",
            "Custody: at most one active track per person and one active person per track.",
            "Reveal: only the host action reveals, no active assignment remains, and every track has a title or the host fallback.",
            "Anonymity: no pre-reveal message names a person, a seed owner, a title, or a comment.",
            "Outbox: every delivery is terminal or sent once; a second drain sends nothing.",
            "Deadlines: round deadlines and offer due times match the settings; quiet hours suppress a reminder.",
            "No silent auto-advance: a worker tick and an async release never change the event state or open a round.",
        ] {
            let _ = writeln!(text, "- {line}");
        }
        let _ = writeln!(text);
        let _ = writeln!(text, "## Seeds");
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "Each cell uses one seed: `0x5EED000000000000 ^ ((shape index + 1) << 32) ^ size`. Each seed runs twice and the outcome digest must match."
        );
        let _ = writeln!(text);
        let _ = writeln!(text, "## Result");
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "Cases: {}. Passed: {}. Failed: {}. Harness errors: {}. Determinism failures: {}. Runtime: {} ms.",
            self.summary.cases,
            self.summary.passed,
            self.summary.failed,
            self.summary.errors,
            self.summary.determinism_failures,
            self.summary.runtime_ms
        );
        let _ = writeln!(text);
        let _ = writeln!(text, "## Product defects fixed");
        let _ = writeln!(text);
        let _ = writeln!(
            text,
            "- The fill-in decision alert now reaches the host. The alert key was not the open decision id, so the worker dropped the alert as stale. The `classic_auto_chain` cells exposed the defect."
        );
        let _ = writeln!(
            text,
            "- A fully capped flexible event now opens a round with zero offers. The last rounds of a capped plan can have no cells. The `classic_flexible_cap` cells exposed the defect."
        );
        let _ = writeln!(text);
        if self.cases.iter().all(CaseReport::passed) {
            let _ = writeln!(text, "Zero invariant violations.");
        } else {
            let _ = writeln!(text, "## Violations");
            let _ = writeln!(text);
            for case in self.cases.iter().filter(|case| !case.passed()) {
                let _ = writeln!(
                    text,
                    "### {} (size {}, seed {})",
                    case.shape, case.participants, case.seed
                );
                if let Some(error) = &case.error {
                    let _ = writeln!(text, "- engine error: {error}");
                }
                for violation in &case.violations {
                    let _ = writeln!(
                        text,
                        "- {} at {} ({}): {}",
                        violation.invariant, violation.at, violation.phase, violation.detail
                    );
                }
                let _ = writeln!(text);
            }
        }
        text
    }
}

fn short_shape_name(shape: &str) -> String {
    match shape {
        "classic_strict" => "strict".to_string(),
        "classic_flexible" => "flex".to_string(),
        "classic_strict_groups" => "strict-grp".to_string(),
        "classic_flexible_groups" => "flex-grp".to_string(),
        "classic_strict_capped" => "strict-cap".to_string(),
        "classic_flexible_cap" => "flex-cap".to_string(),
        "classic_flexible_away" => "flex-away".to_string(),
        "classic_reminders" => "reminders".to_string(),
        "classic_churn" => "churn".to_string(),
        "classic_auto_chain" => "auto-chain".to_string(),
        "async_waves" => "async".to_string(),
        "async_claim_window" => "async-window".to_string(),
        other => other.to_string(),
    }
}

#[derive(Debug, Clone)]
pub struct MatrixConfig {
    pub sizes: Vec<usize>,
    pub shapes: Vec<Shape>,
}

impl MatrixConfig {
    pub fn smoke() -> Self {
        Self {
            sizes: vec![2, 3, 5, 8],
            shapes: Shape::ALL.to_vec(),
        }
    }

    pub fn full() -> Self {
        Self {
            sizes: vec![2, 3, 5, 8, 12, 20, 40],
            shapes: Shape::ALL.to_vec(),
        }
    }
}

/// One seed per cell. The shape index and the size keep the cells apart.
pub fn case_seed(shape: Shape, participants: usize) -> u64 {
    let index = Shape::ALL
        .iter()
        .position(|candidate| *candidate == shape)
        .unwrap_or(0) as u64
        + 1;
    0x5EED_0000_0000_0000 ^ (index << 32) ^ participants as u64
}

pub fn run_matrix(config: &MatrixConfig) -> MatrixReport {
    let started = Instant::now();
    let mut cases = Vec::new();
    for size in &config.sizes {
        for shape in &config.shapes {
            if *size < shape.min_participants() {
                continue;
            }
            let spec = CaseSpec {
                shape: *shape,
                participants: *size,
                seed: case_seed(*shape, *size),
            };
            cases.push(run_case(&spec));
        }
    }
    let mut summary = MatrixSummary {
        cases: cases.len(),
        ..MatrixSummary::default()
    };
    for case in &cases {
        match case.status {
            CaseStatus::Pass => summary.passed += 1,
            CaseStatus::Fail => summary.failed += 1,
            CaseStatus::Error => summary.errors += 1,
        }
        if !case.determinism {
            summary.determinism_failures += 1;
        }
    }
    summary.runtime_ms = started.elapsed().as_millis() as u64;
    MatrixReport {
        phase: 1,
        base_time: MATRIX_BASE_TIME,
        sizes: config.sizes.clone(),
        shapes: config
            .shapes
            .iter()
            .map(|shape| shape.name().to_string())
            .collect(),
        cases,
        summary,
    }
}

struct CaseOutcome {
    report: CaseReport,
    digest: String,
}

/// Run one cell twice and require the same outcome.
pub fn run_case(spec: &CaseSpec) -> CaseReport {
    let first = run_case_once(spec);
    let second = run_case_once(spec);
    let mut report = first.report;
    report.determinism = first.digest == second.digest;
    if !report.determinism {
        report.violations.push(Violation {
            invariant: "determinism.same_outcome".to_string(),
            phase: "determinism".to_string(),
            at: MATRIX_BASE_TIME,
            detail: "the same seed produced two different outcomes".to_string(),
        });
        report.status = CaseStatus::Fail;
    }
    report
}

fn run_case_once(spec: &CaseSpec) -> CaseOutcome {
    let started = Instant::now();
    let mut runner = match CaseRunner::new(spec) {
        Ok(runner) => runner,
        Err(error) => {
            return CaseOutcome {
                report: CaseReport {
                    shape: spec.shape.name().to_string(),
                    participants: spec.participants,
                    seed: spec.seed,
                    status: CaseStatus::Error,
                    determinism: false,
                    rounds: 0,
                    assignments: 0,
                    offers: 0,
                    seen_pairs: 0,
                    revealed_tracks: 0,
                    deliveries: DeliveryCounts::default(),
                    violations: vec![Violation {
                        invariant: "runtime.setup".to_string(),
                        phase: "setup".to_string(),
                        at: MATRIX_BASE_TIME,
                        detail: error.to_string(),
                    }],
                    duration_ms: started.elapsed().as_millis() as u64,
                    error: Some(error.to_string()),
                },
                digest: format!("setup-error:{error}"),
            };
        }
    };
    let error = runner.run().err().map(|error| error.to_string());
    if let Some(message) = &error {
        runner.push(
            "runtime.engine_error",
            "run",
            format!("the engine returned an error: {message}"),
        );
    }
    let report = runner.finish(error, started.elapsed().as_millis() as u64);
    let digest = runner.digest();
    CaseOutcome { report, digest }
}

#[derive(Debug, Error)]
enum CaseError {
    #[error("{phase}: {message}")]
    Step {
        phase: &'static str,
        message: String,
    },
    #[error(transparent)]
    Db(#[from] DbError),
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
    #[error(transparent)]
    Store(#[from] swap_files::StoreError),
    #[error(transparent)]
    Delivery(#[from] swap_engine::DeliveryError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Reliable,
    ClaimThenSkip,
    SkipBeforeClaim,
    Expire,
    Slow,
}

#[derive(Clone)]
struct Person {
    user_id: String,
    display_name: String,
    index: usize,
    max_handoffs: u32,
}

struct CaseRunner<'a> {
    spec: &'a CaseSpec,
    db: Arc<Mutex<Db>>,
    store: BlobStore,
    _directory: tempfile::TempDir,
    settings: EventSettings,
    event_id: String,
    now: i64,
    people: Vec<Person>,
    owner_by_track: BTreeMap<String, String>,
    track_codes: BTreeSet<String>,
    plan: Vec<PlanAssignmentRecord>,
    plan_rounds: u32,
    plan_version: u32,
    round_open_at: Vec<i64>,
    round_deadline_at: Vec<i64>,
    violations: Vec<Violation>,
    offers: Vec<(String, i64)>,
    offer_ids: HashSet<String>,
    seen: HashSet<(String, String)>,
    claim_calls: usize,
    file_effects: usize,
    fill_in_turns: usize,
    leave_windows: Vec<(String, i64, Option<i64>)>,
    rng: SplitMix64,
    churn_track: Option<String>,
    churn_holder: Option<String>,
    chain_track: Option<String>,
    chain_holder: Option<String>,
    revealed: bool,
    revealed_tracks: usize,
    delivery_sends: usize,
    redacted_until_reveal: bool,
    last_fake: Option<FakeDiscord>,
}

impl<'a> CaseRunner<'a> {
    fn new(spec: &'a CaseSpec) -> Result<Self, CaseError> {
        let directory = tempfile::tempdir()?;
        let store = BlobStore::new(directory.path().join("blobs"));
        let db = Db::open_in_memory()?;
        let settings = settings_for(spec.shape, spec.participants);
        let mut runner = Self {
            spec,
            db: Arc::new(Mutex::new(db)),
            store,
            _directory: directory,
            settings,
            event_id: "matrix-event".to_string(),
            now: MATRIX_BASE_TIME,
            people: Vec::new(),
            owner_by_track: BTreeMap::new(),
            track_codes: BTreeSet::new(),
            plan: Vec::new(),
            plan_rounds: 0,
            plan_version: 0,
            round_open_at: Vec::new(),
            round_deadline_at: Vec::new(),
            violations: Vec::new(),
            offers: Vec::new(),
            offer_ids: HashSet::new(),
            seen: HashSet::new(),
            claim_calls: 0,
            file_effects: 0,
            fill_in_turns: 0,
            leave_windows: Vec::new(),
            rng: SplitMix64::new(spec.seed),
            churn_track: None,
            churn_holder: None,
            chain_track: None,
            chain_holder: None,
            revealed: false,
            revealed_tracks: 0,
            delivery_sends: 0,
            redacted_until_reveal: true,
            last_fake: None,
        };
        runner.setup()?;
        Ok(runner)
    }

    fn db(&self) -> MutexGuard<'_, Db> {
        self.db
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn step<T>(&self, phase: &'static str, result: Result<T, EngineError>) -> Result<T, CaseError> {
        result.map_err(|error| CaseError::Step {
            phase,
            message: error.to_string(),
        })
    }

    fn push(&mut self, invariant: &str, phase: &str, detail: String) {
        self.violations.push(Violation {
            invariant: invariant.to_string(),
            phase: phase.to_string(),
            at: self.now,
            detail,
        });
    }

    fn person_index(&self, user_id: &str) -> usize {
        self.people
            .iter()
            .find(|person| person.user_id == user_id)
            .map(|person| person.index)
            .unwrap_or(0)
    }

    fn setup(&mut self) -> Result<(), CaseError> {
        let event_id = self.event_id.clone();
        let settings = self.settings.clone();
        let secret = format!("{MATRIX_SECRET}{:0>16}", self.spec.seed);
        {
            let db = self.db();
            self.step(
                "create event",
                create_event_with_secret(
                    &db,
                    &event_id,
                    "Matrix event",
                    self.spec.seed,
                    &settings,
                    Some(&secret),
                    self.now,
                ),
            )?;
        }
        let pack = self.store.store(b"IMPMmatrix-pack")?;
        {
            let db = self.db();
            swap_db::PackRepo::insert(
                db.conn(),
                &swap_db::PackRecord {
                    id: "matrix-pack".to_string(),
                    event_id: event_id.clone(),
                    filename: "pack.zip".to_string(),
                    sha256: pack.sha256.clone(),
                    size: pack.size,
                    storage_path: pack.relative_path.clone(),
                    created_at: self.now,
                    locked_at: None,
                },
            )?;
        }
        {
            let db = self.db();
            self.step(
                "open seed round",
                open_seed_round(&db, &event_id, self.now + 7 * DAY, Some("signup"), self.now),
            )?;
        }
        for index in 0..self.spec.participants {
            let user_id = format!("user-{index:02}");
            let display_name = format!("{}#{index}#", display_word(index));
            let timezone = if index % 2 == 0 {
                "Europe/Stockholm"
            } else {
                "Asia/Tokyo"
            };
            let max_handoffs = self.max_handoffs_for(index);
            self.people.push(Person {
                user_id: user_id.clone(),
                display_name: display_name.clone(),
                index,
                max_handoffs,
            });
            let bytes = seed_bytes(self.spec.seed, index);
            let joined = {
                let db = self.db();
                self.step(
                    "join",
                    join_with_seed(
                        &db,
                        &self.store,
                        &PassthroughPreparer,
                        &JoinRequest {
                            event_id: &event_id,
                            user_id: &user_id,
                            display_name: &display_name,
                            timezone,
                            max_handoffs,
                            filename: "seed.it",
                            bytes: &bytes,
                        },
                        self.now + 100 + index as i64,
                    ),
                )?
            };
            self.record_effects("join", &joined.effects);
        }
        self.now += 1_000;
        let locked = {
            let db = self.db();
            self.step("lock roster", lock_roster(&db, &event_id, self.now))?
        };
        self.expect(locked.active == self.spec.participants, "roster lock")?;
        self.expect(locked.fill_ins == 0, "roster lock")?;
        if self.spec.shape == Shape::ClassicFlexibleAway {
            self.add_away_range()?;
        }
        if self.spec.shape.is_async() {
            {
                let db = self.db();
                self.step(
                    "start async event",
                    start_async_event(&db, &event_id, self.now + 1),
                )?;
            }
            self.now += 2;
        } else {
            let schedule = {
                let db = self.db();
                self.step(
                    "generate schedule",
                    generate_schedule(&db, &event_id, self.now + 1),
                )?
            };
            self.plan = schedule.assignments;
            self.plan_rounds = schedule.rounds;
            self.plan_version = schedule.version;
            let verified = {
                let db = self.db();
                self.step("verify commitment", verify_commitment(&db, &event_id))?
            };
            self.expect(verified.verified, "commitment")?;
            self.build_round_times();
            self.now += 2;
            {
                let db = self.db();
                self.step("start event", start_event(&db, &event_id, self.now))?;
            }
            self.now += 1;
        }
        self.refresh_roster()?;
        self.check_plan_policy()?;
        self.check_state("setup", EventState::Active)?;
        self.check_active("setup")?;
        self.check_participant_view("setup")?;
        Ok(())
    }

    fn setup_was_async(&self) -> bool {
        self.spec.shape.is_async()
    }

    fn max_handoffs_for(&self, _index: usize) -> u32 {
        match self.spec.shape {
            // Every person has the same cap. A cap below the plan leaves
            // empty rounds. The event must still open them and reveal.
            Shape::ClassicFlexibleCap => self.exchange_rounds().clamp(1, 2),
            Shape::ClassicStrict
            | Shape::ClassicStrictGroups
            | Shape::ClassicStrictCapped
            | Shape::ClassicReminders
            | Shape::ClassicChurn
            | Shape::ClassicAutoChain => self.exchange_rounds(),
            Shape::ClassicFlexible
            | Shape::ClassicFlexibleGroups
            | Shape::ClassicFlexibleAway
            | Shape::AsyncWaves
            | Shape::AsyncClaimWindow => 0,
        }
    }

    fn exchange_rounds(&self) -> u32 {
        let max = self.spec.participants.saturating_sub(1) as u32;
        match self.spec.shape {
            Shape::ClassicStrictCapped => max.min(3),
            Shape::ClassicChurn => 4.min(max),
            Shape::ClassicAutoChain | Shape::ClassicReminders => max.min(2),
            Shape::AsyncWaves | Shape::AsyncClaimWindow => 0,
            _ => max,
        }
    }

    fn add_away_range(&mut self) -> Result<(), CaseError> {
        let rounds = self.exchange_rounds();
        let index = if rounds >= 2 { 1 } else { 0 };
        let start = self.now + 1 + i64::from(index) * self.settings.round_window_secs;
        let end = start + self.settings.round_window_secs;
        let user_id = self.people.get(1).map(|person| person.user_id.clone());
        let Some(user_id) = user_id else {
            return Ok(());
        };
        let db = self.db();
        self.step(
            "away range",
            swap_engine::add_availability(
                &db,
                &self.event_id,
                &user_id,
                start,
                end,
                None,
                self.now,
            ),
        )?;
        Ok(())
    }

    fn build_round_times(&mut self) {
        let mut open = self.now + 10;
        self.round_open_at.clear();
        self.round_deadline_at.clear();
        for round in 0..self.plan_rounds {
            let window = if round + 1 == self.plan_rounds {
                self.settings.final_round_window_secs
            } else {
                self.settings.round_window_secs
            };
            self.round_open_at.push(open);
            self.round_deadline_at.push(open + window);
            open += window + 1;
        }
    }

    fn refresh_roster(&mut self) -> Result<(), CaseError> {
        let tracks = {
            let db = self.db();
            TrackRepo::list_for_event(db.conn(), &self.event_id)?
        };
        self.owner_by_track = tracks
            .iter()
            .map(|track| (track.code.clone(), track.owner_id.clone()))
            .collect();
        self.track_codes = tracks.iter().map(|track| track.code.clone()).collect();
        Ok(())
    }

    fn run(&mut self) -> Result<(), CaseError> {
        if self.setup_was_async() {
            self.run_async()
        } else {
            self.run_classic()
        }
    }

    fn run_classic(&mut self) -> Result<(), CaseError> {
        self.pick_churn_targets()?;
        self.probe_unfinished_reveal()?;
        for round in 0..self.plan_rounds {
            self.now = self.round_open_at[round as usize];
            if self.spec.shape == Shape::ClassicChurn && round == 2 {
                self.leave_before_round(round)?;
            }
            if self.spec.shape == Shape::ClassicChurn && round == 3 {
                self.restore_before_round()?;
            }
            let opened = {
                let db = self.db();
                self.step(
                    "open round",
                    open_round(&db, &self.event_id, round, self.now),
                )?
            };
            self.record_effects("open round", &opened.effects);
            self.check_state("open round", EventState::Active)?;
            self.check_round_deadline(round)?;
            if self.spec.shape == Shape::ClassicStrict && round == 0 {
                self.probe_active_reveal()?;
            }
            self.run_round(round)?;
            self.check_active(&format!("round {round}"))?;
            self.now = self.round_deadline_at[round as usize] + 1;
            let deadline = self.now;
            let _report = {
                let db = self.db();
                self.step("deadline tick", tick_deadlines(&db, deadline))?
            };
            self.check_state("deadline tick", EventState::Active)?;
            self.check_active(&format!("round {round} deadline"))?;
            self.refresh_roster()?;
        }
        self.finish_classic()
    }

    fn pick_churn_targets(&mut self) -> Result<(), CaseError> {
        let plan = self.plan.clone();
        if self.spec.shape == Shape::ClassicAutoChain {
            if let Some(row) = plan.iter().find(|row| row.round == 0) {
                self.chain_track = Some(row.track_code.clone());
                self.chain_holder = Some(row.participant_id.clone());
            }
            return Ok(());
        }
        if self.spec.shape != Shape::ClassicChurn {
            return Ok(());
        }
        let mut by_round: BTreeMap<u32, Vec<&PlanAssignmentRecord>> = BTreeMap::new();
        for row in &plan {
            by_round.entry(row.round).or_default().push(row);
        }
        let Some(round_one) = by_round.get(&1) else {
            return Ok(());
        };
        for row in round_one {
            if !self.owner_by_track.contains_key(&row.track_code) {
                continue;
            }
            if self.plan.iter().any(|other| {
                other.round == 2
                    && other.participant_id == row.participant_id
                    && other.track_code != row.track_code
            }) {
                self.churn_track = Some(row.track_code.clone());
                self.churn_holder = Some(row.participant_id.clone());
                break;
            }
        }
        if self.churn_track.is_none()
            && let Some(row) = round_one.first()
        {
            self.churn_track = Some(row.track_code.clone());
            self.churn_holder = Some(row.participant_id.clone());
        }
        Ok(())
    }

    fn run_round(&mut self, round: u32) -> Result<(), CaseError> {
        let active = self.active_assignments()?;
        let mut special: Option<AssignmentRecord> = None;
        let mut ordered: Vec<AssignmentRecord> = active;
        ordered.sort_by(|left, right| {
            left.participant_id
                .cmp(&right.participant_id)
                .then_with(|| left.track_code.cmp(&right.track_code))
        });
        let mut others = Vec::new();
        for assignment in ordered {
            let is_special = match self.spec.shape {
                Shape::ClassicChurn if round == 1 => {
                    self.churn_holder.as_deref() == Some(assignment.participant_id.as_str())
                }
                Shape::ClassicAutoChain if round == 0 => {
                    self.chain_holder.as_deref() == Some(assignment.participant_id.as_str())
                }
                _ => false,
            };
            if is_special {
                special = Some(assignment);
            } else {
                others.push(assignment);
            }
        }

        let mut deferred: Vec<AssignmentRecord> = Vec::new();
        for assignment in others {
            let action = self.action_for(&assignment, round);
            match action {
                Action::Reliable => {
                    self.claim_and_submit(&assignment)?;
                }
                Action::ClaimThenSkip => {
                    self.claim_and_skip(&assignment)?;
                }
                Action::SkipBeforeClaim => {
                    self.skip_offer(&assignment)?;
                }
                Action::Expire => deferred.push(assignment),
                Action::Slow => {
                    self.claim_only(&assignment)?;
                }
            }
        }
        if self.spec.shape == Shape::ClassicReminders {
            self.run_reminder_ladder(round)?;
        }

        if let Some(assignment) = special {
            match self.spec.shape {
                Shape::ClassicChurn => {
                    self.claim_and_skip(&assignment)?;
                    self.appoint_fill_in(round + 2)?;
                }
                Shape::ClassicAutoChain => {
                    self.claim_and_skip(&assignment)?;
                    self.drive_auto_chain(round)?;
                }
                _ => {}
            }
        }

        for assignment in deferred {
            if assignment.status == AssignmentStatus::Offered {
                let due = assignment
                    .claim_deadline_at
                    .or(assignment.due_at)
                    .unwrap_or(self.now + self.settings.round_window_secs);
                let db = self.db();
                self.step(
                    "expire offer",
                    expire_offer(&db, &self.event_id, &assignment.id, due.max(self.now)),
                )?;
            }
        }
        Ok(())
    }

    fn action_for(&mut self, assignment: &AssignmentRecord, round: u32) -> Action {
        let index = self.person_index(&assignment.participant_id);
        match self.spec.shape {
            Shape::ClassicReminders => Action::Slow,
            Shape::ClassicChurn | Shape::ClassicAutoChain => Action::Reliable,
            _ => {
                if round == 0 && index == self.rng.next_range(self.people.len()) {
                    Action::Expire
                } else if (index + round as usize) % 11 == 3 {
                    Action::ClaimThenSkip
                } else if (index + round as usize) % 13 == 5 {
                    Action::SkipBeforeClaim
                } else {
                    Action::Reliable
                }
            }
        }
    }

    fn run_reminder_ladder(&mut self, round: u32) -> Result<(), CaseError> {
        let open = self.round_open_at[round as usize];
        let deadline = self.round_deadline_at[round as usize];
        let span = deadline - open;
        // The final round uses the 48-hour window. At 50 percent the UTC time
        // is 12:16 for the final round and 00:16 for a regular round. The
        // local hour decides the quiet gate.
        let final_round = round + 1 == self.plan_rounds;
        let (first_at_50, second_at_50) = if final_round {
            (true, true)
        } else {
            (false, true)
        };
        let (first_at_80, second_at_80) = if final_round {
            (false, true)
        } else {
            (true, true)
        };
        self.now = open + span / 2;
        let quiet_before = self.prompt_counts()?;
        {
            let db = self.db();
            self.step("reminder tick", tick_deadlines(&db, self.now))?;
        }
        self.check_state("reminder tick", EventState::Active)?;
        let quiet_after = self.prompt_counts()?;
        let first = self.people.first().map(|person| person.user_id.clone());
        let second = self.people.get(1).map(|person| person.user_id.clone());
        self.expect_quiet(
            "50 percent",
            &quiet_before,
            &quiet_after,
            first.as_deref(),
            first_at_50,
        )?;
        self.expect_quiet(
            "50 percent",
            &quiet_before,
            &quiet_after,
            second.as_deref(),
            second_at_50,
        )?;
        // 80 percent: the local hour decides the quiet gate again.
        self.now = open + span * 8 / 10;
        let before = self.prompt_counts()?;
        {
            let db = self.db();
            self.step("reminder tick", tick_deadlines(&db, self.now))?;
        }
        let after = self.prompt_counts()?;
        self.expect_quiet("80 percent", &before, &after, first.as_deref(), first_at_80)?;
        self.expect_quiet(
            "80 percent",
            &before,
            &after,
            second.as_deref(),
            second_at_80,
        )?;
        // Submit before the shared deadline. A classic submission after the
        // due time is refused.
        self.now = deadline - 60;
        let active = self.active_assignments()?;
        for assignment in active {
            self.submit_assignment(&assignment)?;
        }
        Ok(())
    }

    fn prompt_counts(&self) -> Result<HashMap<String, usize>, CaseError> {
        let db = self.db();
        let mut statement = db.conn().prepare(
            "SELECT recipient_id, COUNT(*) FROM deliveries
             WHERE event_id = ?1 AND kind = 'prompt' AND status = 'pending'
             GROUP BY recipient_id",
        )?;
        let rows = statement.query_map(rusqlite::params![self.event_id], |row| {
            Ok((row.get::<_, Option<String>>(0)?, row.get::<_, i64>(1)?))
        })?;
        let mut counts = HashMap::new();
        for row in rows {
            let (user, count) = row?;
            if let Some(user) = user {
                counts.insert(user, count as usize);
            }
        }
        Ok(counts)
    }

    fn expect_quiet(
        &mut self,
        phase: &str,
        before: &HashMap<String, usize>,
        after: &HashMap<String, usize>,
        user_id: Option<&str>,
        expected: bool,
    ) -> Result<(), CaseError> {
        let Some(user_id) = user_id else {
            return Ok(());
        };
        let before_count = before.get(user_id).copied().unwrap_or(0);
        let after_count = after.get(user_id).copied().unwrap_or(0);
        let got = after_count > before_count;
        if got != expected {
            self.push(
                "deadlines.quiet_hours",
                phase,
                format!("{user_id} got a reminder={got}, expected {expected} (local time rule)"),
            );
        }
        Ok(())
    }

    fn claim_only(&mut self, assignment: &AssignmentRecord) -> Result<(), CaseError> {
        let db = self.db();
        let claimed = self.step(
            "claim",
            claim(
                &db,
                &self.store,
                &self.event_id,
                &assignment.id,
                &assignment.participant_id,
                self.now + 10,
            ),
        )?;
        drop(db);
        self.claim_calls += 1;
        self.record_effects("claim", &claimed.effects);
        self.check_pair(&assignment.track_code, &assignment.participant_id, "claim")?;
        Ok(())
    }

    fn claim_and_submit(&mut self, assignment: &AssignmentRecord) -> Result<(), CaseError> {
        self.claim_only(assignment)?;
        self.submit_assignment(assignment)?;
        Ok(())
    }

    fn claim_and_skip(&mut self, assignment: &AssignmentRecord) -> Result<(), CaseError> {
        self.claim_only(assignment)?;
        self.now += 10;
        let skipped = {
            let db = self.db();
            self.step(
                "skip after claim",
                skip(&db, &self.event_id, &assignment.participant_id, self.now),
            )?
        };
        self.record_effects("skip after claim", &skipped.effects);
        self.expect(
            skipped.status == AssignmentStatus::SkippedAfterClaim,
            "skip after claim",
        )?;
        Ok(())
    }

    fn skip_offer(&mut self, assignment: &AssignmentRecord) -> Result<(), CaseError> {
        let skipped = {
            let db = self.db();
            self.step(
                "skip before claim",
                skip(&db, &self.event_id, &assignment.participant_id, self.now),
            )?
        };
        self.record_effects("skip before claim", &skipped.effects);
        self.expect(
            skipped.status == AssignmentStatus::SkippedBeforeClaim,
            "skip before claim",
        )?;
        Ok(())
    }

    fn submit_assignment(&mut self, assignment: &AssignmentRecord) -> Result<(), CaseError> {
        let bytes = seed_bytes(
            self.spec.seed ^ u64::from(assignment.round + 1),
            self.person_index(&assignment.participant_id) + assignment.round as usize * 100,
        );
        let submitted = {
            let db = self.db();
            self.step(
                "submit",
                submit(
                    &db,
                    &self.store,
                    &PassthroughPreparer,
                    &SubmitRequest {
                        event_id: &self.event_id,
                        user_id: &assignment.participant_id,
                        filename: "edit.it",
                        bytes: &bytes,
                    },
                    self.now + 20,
                ),
            )?
        };
        self.record_effects("submit", &submitted.effects);
        Ok(())
    }

    fn appoint_fill_in(&mut self, round_no: u32) -> Result<(), CaseError> {
        let Some(track_code) = self.churn_track.clone() else {
            return Ok(());
        };
        let candidates = {
            let db = self.db();
            self.step(
                "fill-in candidates",
                fill_in_candidates(&db, &self.event_id, &track_code, round_no),
            )?
        };
        if candidates.is_empty() {
            // A small roster can have no eligible person. A host decision
            // opens for the stranded slot. The matrix still passes.
            return Ok(());
        }
        for candidate in &candidates {
            let owner = self.owner_by_track.get(&track_code).cloned();
            if owner.as_deref() == Some(candidate.participant_id.as_str()) {
                self.push(
                    "fill_in.no_own_track",
                    "fill-in candidates",
                    format!("{} owns {track_code}", candidate.participant_id),
                );
            }
            if self
                .seen
                .contains(&(track_code.clone(), candidate.participant_id.clone()))
            {
                self.push(
                    "fill_in.no_repeat",
                    "fill-in candidates",
                    format!("{} has already seen {track_code}", candidate.participant_id),
                );
            }
        }
        let chosen = candidates[0].participant_id.clone();
        let outcome = {
            let db = self.db();
            self.step(
                "appoint fill-in",
                swap_engine::assign_fill_in(
                    &db,
                    &self.event_id,
                    &track_code,
                    round_no,
                    &chosen,
                    None,
                    self.now,
                ),
            )?
        };
        let assignment = {
            let db = self.db();
            self.step(
                "fill-in assignment",
                AssignmentRepo::get(db.conn(), &outcome.assignment_id)
                    .map_err(EngineError::Db)
                    .and_then(|record| {
                        record.ok_or(EngineError::AssignmentNotFound(
                            outcome.assignment_id.clone(),
                        ))
                    }),
            )?
        };
        self.record_effects(
            "fill-in offer",
            &[Effect::Offer {
                user_id: chosen.clone(),
                event_id: self.event_id.clone(),
                assignment_id: assignment.id.clone(),
                track_code: assignment.track_code.clone(),
                due_at: assignment.due_at.unwrap_or(outcome.due_at),
                claim_window_secs: self.settings.fill_in_claim_window_secs,
            }],
        );
        self.claim_only(&assignment)?;
        self.submit_assignment(&assignment)?;
        self.fill_in_turns += 1;
        self.expect(assignment.participant_id == chosen, "fill-in appoint")?;
        Ok(())
    }

    fn drive_auto_chain(&mut self, round: u32) -> Result<(), CaseError> {
        let active = self.active_assignments()?;
        let offer = active
            .iter()
            .find(|assignment| assignment.round == round)
            .cloned();
        let Some(offer) = offer else {
            // No eligible person. The chain opens a host decision.
            let decisions = {
                let db = self.db();
                HostDecisionRepo::list_open(db.conn(), &self.event_id)?
            };
            if decisions.is_empty() {
                self.push(
                    "fill_in.chain_decision",
                    "auto chain",
                    "the chain ended without an offer or a host decision".to_string(),
                );
            }
            self.check_fill_in_alert()?;
            return Ok(());
        };
        self.chain_track = Some(offer.track_code.clone());
        self.record_effects(
            "chain offer",
            &[Effect::Offer {
                user_id: offer.participant_id.clone(),
                event_id: self.event_id.clone(),
                assignment_id: offer.id.clone(),
                track_code: offer.track_code.clone(),
                due_at: offer.due_at.unwrap_or(self.now),
                claim_window_secs: self.settings.fill_in_claim_window_secs,
            }],
        );
        self.claim_only(&offer)?;
        let assignment = {
            let db = self.db();
            self.step(
                "chain assignment",
                AssignmentRepo::get(db.conn(), &offer.id)
                    .map_err(EngineError::Db)
                    .and_then(|record| {
                        record.ok_or(EngineError::AssignmentNotFound(offer.id.clone()))
                    }),
            )?
        };
        let due = assignment.due_at.unwrap_or(0);
        // The chain edit window starts at the claim. The claim happens at
        // `now + 10` in this harness.
        let expected = self.now + 10 + self.settings.fill_in_window_secs;
        if due != expected {
            self.push(
                "fill_in.chain_edit_window",
                "auto chain",
                format!("the chain edit due is {due}, expected {expected}"),
            );
        }
        self.submit_assignment(&assignment)?;
        self.fill_in_turns += 1;
        Ok(())
    }

    fn leave_before_round(&mut self, _round: u32) -> Result<(), CaseError> {
        let Some((_, user_id)) = self
            .people
            .iter()
            .enumerate()
            .filter(|(_, person)| {
                self.plan_round_contains(&person.user_id, 2)
                    && Some(&person.user_id) != self.churn_holder.as_ref()
            })
            .map(|(index, person)| (index, person.user_id.clone()))
            .next()
        else {
            return Ok(());
        };
        let pending_before = self.pending_for(&user_id)?;
        let outcome = {
            let db = self.db();
            self.step(
                "leave",
                leave_event(
                    &db,
                    &self.event_id,
                    &user_id,
                    LeaveActor::Participant,
                    self.now,
                ),
            )?
        };
        if pending_before > 0 && outcome.cancelled_deliveries == 0 {
            self.push(
                "delivery.leave_cancel",
                "leave",
                format!(
                    "{user_id} had {pending_before} pending deliveries and the leave cancelled none"
                ),
            );
        }
        self.leave_windows.push((user_id.clone(), self.now, None));
        self.check_state("leave", EventState::Active)?;
        self.check_no_dm_to_leaver(&user_id, "leave")?;
        Ok(())
    }

    fn restore_before_round(&mut self) -> Result<(), CaseError> {
        let now = self.now;
        let Some(user_id) = self
            .leave_windows
            .iter_mut()
            .find(|(_, _, restored_at)| restored_at.is_none())
            .map(|(user_id, _, restored_at)| {
                *restored_at = Some(now);
                user_id.clone()
            })
        else {
            return Ok(());
        };
        {
            let db = self.db();
            self.step(
                "request restore",
                request_restore(&db, &self.event_id, &user_id, self.now),
            )?;
        }
        let answer = {
            let db = self.db();
            self.step(
                "answer restore",
                answer_restore(&db, &self.event_id, &user_id, true, self.now + 1),
            )?
        };
        self.expect(answer == swap_engine::RestoreAnswer::Restored, "restore")?;
        let membership = {
            let db = self.db();
            ParticipantRepo::get(db.conn(), &self.event_id, &user_id)?
                .map(|participant| participant.membership)
        };
        self.expect(membership == Some(Membership::Active), "restore")?;
        Ok(())
    }

    fn plan_round_contains(&self, user_id: &str, round: u32) -> bool {
        self.plan
            .iter()
            .any(|row| row.round == round && row.participant_id == user_id)
    }

    fn check_fill_in_alert(&mut self) -> Result<(), CaseError> {
        let db = self.db();
        let open = HostDecisionRepo::list_open(db.conn(), &self.event_id)?;
        drop(db);
        if open.is_empty() {
            return Ok(());
        }
        // Drain now, while the decision is open, so the host alert must send.
        self.drain_outbox("fill-in alert")?;
        let content = self.fake().is_some_and(|fake| {
            fake.channel_messages()
                .into_iter()
                .any(|message| message.message.content.contains("fill-in decision"))
        });
        if !content {
            self.push(
                "delivery.host_alert",
                "fill-in alert",
                "the host did not receive the fill-in decision alert".to_string(),
            );
        }
        Ok(())
    }

    fn run_async(&mut self) -> Result<(), CaseError> {
        let first_midnight = (MATRIX_BASE_TIME / DAY + 1) * DAY;
        let claim_window = self.settings.claim_window_secs;
        let days = 3;
        for day in 0..days {
            let wave_one = first_midnight + day * DAY + 30 * 60;
            self.now = wave_one;
            let outcome = {
                let db = self.db();
                self.step(
                    "async release one",
                    dispatch_async_release(&db, &self.event_id, self.now),
                )?
            };
            self.record_effects("async release one", &outcome.effects);
            self.check_state("async release one", EventState::Active)?;
            self.resolve_async_offers(day)?;

            let wave_two = first_midnight + day * DAY + 2 * HOUR + 10 * 60;
            self.now = wave_two;
            let outcome = {
                let db = self.db();
                self.step(
                    "async release two",
                    dispatch_async_release(&db, &self.event_id, self.now),
                )?
            };
            self.record_effects("async release two", &outcome.effects);
            self.check_state("async release two", EventState::Active)?;
            self.resolve_async_offers(day)?;

            // Mid-window: a claim reminder exists for an offered row.
            self.now = wave_one + claim_window / 2;
            if self.now < wave_two {
                self.now = wave_two;
            }
            let _ = {
                let db = self.db();
                self.step("async reminder tick", tick_deadlines(&db, self.now))?
            };
            self.check_state("async reminder tick", EventState::Active)?;

            self.now = wave_one + claim_window + 60;
            let _ = {
                let db = self.db();
                self.step("async expiry tick", tick_deadlines(&db, self.now))?
            };
            self.check_state("async expiry tick", EventState::Active)?;
            self.check_active(&format!("day {day}"))?;
        }
        // Resolve any offer that outlived the scripted days.
        for _ in 0..4 {
            let active = self.active_assignments()?;
            if active.is_empty() {
                break;
            }
            let due = active
                .iter()
                .filter_map(|assignment| assignment.claim_deadline_at.or(assignment.due_at))
                .max()
                .unwrap_or(self.now);
            self.now = due.max(self.now) + 1;
            let _ = {
                let db = self.db();
                self.step("async final tick", tick_deadlines(&db, self.now))?
            };
        }
        self.check_active("async end")?;
        self.finish_async()
    }

    fn resolve_async_offers(&mut self, _day: i64) -> Result<(), CaseError> {
        let active = self.active_assignments()?;
        let mut ordered = active;
        ordered.sort_by(|left, right| {
            left.participant_id
                .cmp(&right.participant_id)
                .then_with(|| left.track_code.cmp(&right.track_code))
        });
        for assignment in ordered {
            if assignment.status != AssignmentStatus::Offered {
                continue;
            }
            // Only the offer that this wave created. An older offer waits for
            // the expiry tick, so the queue must re-offer that track.
            if assignment.offered_at != self.now {
                continue;
            }
            let index = self.person_index(&assignment.participant_id);
            // One in three people never claims. Their offer expires and the
            // track must reach another person.
            if index % 3 == 2 {
                continue;
            }
            self.claim_only(&assignment)?;
            self.submit_assignment(&assignment)?;
        }
        Ok(())
    }

    fn finish_async(&mut self) -> Result<(), CaseError> {
        let coverage = {
            let db = self.db();
            self.step("async coverage", async_coverage(&db, &self.event_id))?
        };
        self.expect(coverage.tracks == self.spec.participants, "async coverage")?;
        self.expect(
            coverage.participants == self.spec.participants,
            "async coverage",
        )?;
        let seen = self.seen.len();
        self.expect(coverage.exposed_pairs == seen, "async coverage")?;
        let target = self.settings.async_claims_per_participant.unwrap_or(0) as usize;
        self.expect(
            coverage.target_handoffs == self.spec.participants * target,
            "async coverage",
        )?;
        // Every ready person with a gap must have a reported reason.
        let db = self.db();
        let participants = ParticipantRepo::list_for_event(db.conn(), &self.event_id)?;
        drop(db);
        for participant in &participants {
            let seen_for = self
                .seen
                .iter()
                .filter(|(_, user)| user == &participant.user_id)
                .count();
            if seen_for >= target {
                continue;
            }
            if participant.readiness == Readiness::Paused {
                continue;
            }
            let explained = coverage.gaps.iter().any(|gap| {
                gap.participant_id == participant.user_id
                    && matches!(
                        gap.reason.as_str(),
                        "expired" | "skipped before claim" | "handoff cap" | "not offered"
                    )
            });
            if !explained {
                self.push(
                    "async.coverage_gap",
                    "async coverage",
                    format!("{} has no reported gap", participant.user_id),
                );
            }
        }
        self.finish_reveal()
    }

    fn finish_classic(&mut self) -> Result<(), CaseError> {
        self.check_fill_in_coverage()?;
        self.check_plan_coverage()?;
        self.check_seen_rule()?;
        self.finish_reveal()
    }

    fn check_fill_in_coverage(&mut self) -> Result<(), CaseError> {
        // A full-exposure plan has no tier-2 candidate. The larger cells must
        // still exercise the fill-in path, or the shape is not doing its job.
        let expected = match self.spec.shape {
            Shape::ClassicChurn => self.spec.participants >= 8,
            Shape::ClassicAutoChain => self.spec.participants >= 5,
            _ => false,
        };
        if expected && self.fill_in_turns == 0 {
            self.push(
                "matrix.fill_in_coverage",
                "finish",
                "the shape expected a fill-in turn but none happened".to_string(),
            );
        }
        Ok(())
    }

    fn probe_unfinished_reveal(&mut self) -> Result<(), CaseError> {
        let result = {
            let db = self.db();
            reveal_with_channel(&db, &self.event_id, None, self.now)
        };
        match result {
            Err(EngineError::PlanNotFinished { .. }) => {}
            other => self.push(
                "reveal.host_action_only",
                "reveal probe",
                format!("an unfinished plan did not block the reveal: {other:?}"),
            ),
        }
        Ok(())
    }

    fn probe_active_reveal(&mut self) -> Result<(), CaseError> {
        let active = self.active_assignments()?;
        if active.is_empty() {
            self.push(
                "reveal.no_active_assignments",
                "reveal probe",
                "round one opened without an active offer".to_string(),
            );
            return Ok(());
        }
        let result = {
            let db = self.db();
            reveal_with_channel(&db, &self.event_id, None, self.now)
        };
        match result {
            Err(EngineError::PendingAssignments { .. }) => {}
            other => self.push(
                "reveal.no_active_assignments",
                "reveal probe",
                format!("an active offer did not block the reveal: {other:?}"),
            ),
        }
        Ok(())
    }

    fn finish_reveal(&mut self) -> Result<(), CaseError> {
        // A title for every other track. The rest use the host fallback (the
        // opaque code) in the reveal message.
        let titles: Vec<(String, String)> = self
            .track_codes
            .iter()
            .enumerate()
            .filter(|(index, _)| index % 2 == 0)
            .map(|(_, code)| (code.clone(), format!("Title-{code}")))
            .collect();
        for (code, title) in &titles {
            let db = self.db();
            self.step(
                "set title",
                set_track_title(&db, &self.event_id, code, title, "host", self.now),
            )?;
        }
        self.drain_outbox("pre-reveal")?;

        let revealed = {
            let db = self.db();
            self.step(
                "reveal",
                reveal_with_channel(&db, &self.event_id, Some("reveal-channel"), self.now + 1),
            )?
        };
        self.revealed = true;
        self.revealed_tracks = revealed.tracks.len();
        self.record_effects("reveal", &revealed.effects);
        self.check_state("reveal", EventState::Reveal)?;
        self.expect(
            revealed.tracks.len() == self.track_codes.len(),
            "reveal tracks",
        )?;
        self.check_reveal_titles(&revealed, &titles)?;
        self.check_reveal_credits(&revealed)?;
        self.drain_outbox("reveal")?;

        let db = self.db();
        let second = reveal_with_channel(&db, &self.event_id, None, self.now + 2);
        drop(db);
        match second {
            Err(EngineError::WrongEventState { .. }) => {}
            other => self.push(
                "reveal.idempotent",
                "reveal",
                format!("a second reveal did not fail: {other:?}"),
            ),
        }
        self.check_delivery_terminal()?;
        Ok(())
    }

    fn check_reveal_titles(
        &mut self,
        revealed: &swap_engine::RevealOutcome,
        titles: &[(String, String)],
    ) -> Result<(), CaseError> {
        let content = revealed
            .effects
            .iter()
            .filter_map(|effect| match effect {
                Effect::Channel { content, .. } => Some(content.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n");
        if content.is_empty() {
            self.push(
                "reveal.channel_message",
                "reveal",
                "the reveal channel got no message".to_string(),
            );
            return Ok(());
        }
        for track in &revealed.tracks {
            let titled = titles.iter().any(|(code, title)| {
                code == &track.track_code && Some(title) == track.title.as_ref()
            });
            let shown = if titled {
                track.title.clone().unwrap_or_default()
            } else {
                track.track_code.clone()
            };
            if !content.contains(&shown) {
                self.push(
                    "reveal.title_or_fallback",
                    "reveal",
                    format!("{} is missing a title or fallback", track.track_code),
                );
            }
            if !content.contains(&track.seed_owner_name) {
                self.push(
                    "reveal.seed_owner",
                    "reveal",
                    format!("{} is missing its seed owner", track.track_code),
                );
            }
        }
        Ok(())
    }

    fn check_reveal_credits(
        &mut self,
        revealed: &swap_engine::RevealOutcome,
    ) -> Result<(), CaseError> {
        let db = self.db();
        let assignments = AssignmentRepo::list_for_event(db.conn(), &self.event_id)?;
        drop(db);
        for assignment in &assignments {
            let expected = matches!(
                assignment.status,
                AssignmentStatus::Submitted
                    | AssignmentStatus::SkippedAfterClaim
                    | AssignmentStatus::SkippedBeforeClaim
            );
            if !expected {
                continue;
            }
            let found = revealed.tracks.iter().any(|track| {
                track.track_code == assignment.track_code
                    && track.entries.iter().any(|entry| {
                        entry.participant_id == assignment.participant_id
                            && entry.round == assignment.round
                    })
            });
            if !found {
                self.push(
                    "reveal.credit_complete",
                    "reveal",
                    format!(
                        "{} on {} has no credit",
                        assignment.participant_id, assignment.track_code
                    ),
                );
            }
        }
        for track in &revealed.tracks {
            if track
                .entries
                .iter()
                .all(|entry| entry.status != AssignmentStatus::Submitted)
            {
                // A track with no submission is allowed, but the seed file
                // must still exist. The reveal track carries the seed owner.
                if track.seed_owner_name.is_empty() {
                    self.push(
                        "reveal.seed_owner",
                        "reveal",
                        format!("{} has no seed owner name", track.track_code),
                    );
                }
            }
        }
        Ok(())
    }

    fn drain_outbox(&mut self, phase: &str) -> Result<(), CaseError> {
        let pending_before = self.delivery_counts()?.pending;
        let fake = FakeDiscord::new();
        let worker = DeliveryWorker::new(Arc::clone(&self.db), self.store.clone())
            .with_alert_channel("host-alerts");
        let runtime = tokio::runtime::Builder::new_current_thread().build()?;
        let report = runtime.block_on(worker.drain(&fake, self.now, TICK_LIMIT))?;
        if report.failed != 0 || report.retried != 0 {
            self.push(
                "delivery.terminal_safety",
                phase,
                format!("drain failed={} retried={}", report.failed, report.retried),
            );
        }
        if report.sent != pending_before {
            self.push(
                "delivery.no_duplicate",
                phase,
                format!(
                    "drain sent {} rows for {pending_before} pending rows",
                    report.sent
                ),
            );
        }
        self.delivery_sends += report.sent;
        if !self.revealed {
            self.audit_fake(&fake, phase)?;
        }
        // A second drain must send nothing.
        let second = runtime.block_on(worker.drain(&FakeDiscord::new(), self.now, TICK_LIMIT))?;
        if second.sent != 0 {
            self.push(
                "delivery.no_duplicate",
                phase,
                format!("a second drain sent {} rows", second.sent),
            );
        }
        self.last_fake = Some(fake);
        Ok(())
    }

    fn fake(&self) -> Option<&FakeDiscord> {
        self.last_fake.as_ref()
    }

    fn audit_fake(&mut self, fake: &FakeDiscord, phase: &str) -> Result<(), CaseError> {
        let names: Vec<String> = self
            .people
            .iter()
            .flat_map(|person| [person.display_name.clone(), person.user_id.clone()])
            .collect();
        let mut texts = Vec::new();
        for dm in fake.sent_dms() {
            texts.push(dm.message.content);
        }
        for message in fake.channel_messages() {
            texts.push(message.message.content);
        }
        for file in fake.sent_files() {
            texts.push(file.file.filename);
            texts.push(file.file.caption);
        }
        for file in fake.channel_files() {
            texts.push(file.file.filename);
            texts.push(file.file.caption);
        }
        for text in &texts {
            for name in &names {
                if text.contains(name) {
                    self.push(
                        "anonymity.pre_reveal_outbound",
                        phase,
                        format!("a pre-reveal message contains {name}"),
                    );
                }
            }
        }
        Ok(())
    }

    fn check_delivery_terminal(&mut self) -> Result<(), CaseError> {
        if self.file_effects != self.claim_calls {
            self.push(
                "effects.one_file_per_claim",
                "final",
                format!(
                    "{} file effects for {} claims",
                    self.file_effects, self.claim_calls
                ),
            );
        }
        let counts = self.delivery_counts()?;
        if counts.pending != 0 {
            self.push(
                "delivery.terminal_safety",
                "final",
                format!("{} rows are still pending", counts.pending),
            );
        }
        if counts.failed != 0 {
            self.push(
                "delivery.terminal_safety",
                "final",
                format!("{} rows failed", counts.failed),
            );
        }
        if counts.sent != self.delivery_sends {
            self.push(
                "delivery.no_duplicate",
                "final",
                format!(
                    "{} sent rows but {} transport sends",
                    counts.sent, self.delivery_sends
                ),
            );
        }
        let rows = {
            let db = self.db();
            let mut statement = db.conn().prepare(
                "SELECT id, status, sent_at, attempts FROM deliveries WHERE event_id = ?1",
            )?;
            statement
                .query_map(rusqlite::params![self.event_id], |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<i64>>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        let mut ids = HashSet::new();
        for (id, status, sent_at, attempts) in rows {
            if !ids.insert(id.clone()) {
                self.push(
                    "delivery.terminal_safety",
                    "final",
                    format!("duplicate delivery id {id}"),
                );
            }
            if attempts < 0 {
                self.push(
                    "delivery.terminal_safety",
                    "final",
                    format!("negative attempts on {id}"),
                );
            }
            match status.as_str() {
                "sent" if sent_at.is_none() => self.push(
                    "delivery.terminal_safety",
                    "final",
                    format!("sent row {id} has no sent_at"),
                ),
                "cancelled" | "failed" if sent_at.is_some() => self.push(
                    "delivery.terminal_safety",
                    "final",
                    format!("{status} row {id} has a sent_at"),
                ),
                "pending" => self.push(
                    "delivery.terminal_safety",
                    "final",
                    format!("pending row {id}"),
                ),
                _ => {}
            }
        }
        Ok(())
    }

    fn delivery_counts(&self) -> Result<DeliveryCounts, CaseError> {
        let db = self.db();
        let mut counts = DeliveryCounts::default();
        let mut statement = db.conn().prepare(
            "SELECT status, COUNT(*) FROM deliveries WHERE event_id = ?1 GROUP BY status",
        )?;
        let rows = statement.query_map(rusqlite::params![self.event_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (status, count) = row?;
            let count = count as usize;
            counts.total += count;
            match status.as_str() {
                "pending" => counts.pending += count,
                "sent" => counts.sent += count,
                "cancelled" => counts.cancelled += count,
                "failed" => counts.failed += count,
                _ => {}
            }
        }
        Ok(counts)
    }

    fn pending_for(&self, user_id: &str) -> Result<usize, CaseError> {
        let db = self.db();
        let count: i64 = db.conn().query_row(
            "SELECT COUNT(*) FROM deliveries WHERE event_id = ?1 AND recipient_id = ?2 AND status = 'pending'",
            rusqlite::params![self.event_id, user_id],
            |row| row.get(0),
        )?;
        Ok(count as usize)
    }

    fn check_no_dm_to_leaver(&mut self, user_id: &str, phase: &str) -> Result<(), CaseError> {
        let kinds = {
            let db = self.db();
            let mut statement = db.conn().prepare(
                "SELECT kind FROM deliveries WHERE event_id = ?1 AND recipient_id = ?2 AND status = 'pending'",
            )?;
            statement
                .query_map(rusqlite::params![self.event_id, user_id], |row| {
                    row.get::<_, String>(0)
                })?
                .collect::<Result<Vec<_>, _>>()?
        };
        for kind in kinds {
            if kind != "restore" {
                self.push(
                    "delivery.no_dm_to_leaver",
                    phase,
                    format!("a pending {kind} delivery targets {user_id}"),
                );
            }
        }
        Ok(())
    }

    fn check_round_deadline(&mut self, round: u32) -> Result<(), CaseError> {
        let db = self.db();
        let row = RoundRepo::get(db.conn(), &self.event_id, round + 2)?;
        let assignments = AssignmentRepo::list_for_event(db.conn(), &self.event_id)?;
        drop(db);
        let expected = self.round_deadline_at[round as usize];
        match row {
            Some(row) if row.deadline_at == Some(expected) => {}
            other => self.push(
                "deadlines.round_window",
                "round open",
                format!("round {round} deadline {other:?}, expected {expected}"),
            ),
        }
        for assignment in assignments.iter().filter(|assignment| {
            assignment.round == round && assignment.status != AssignmentStatus::Expired
        }) {
            let is_planned = assignment.id
                == swap_engine::assignment_id(&self.event_id, round, &assignment.track_code);
            if is_planned && assignment.due_at != Some(expected) {
                self.push(
                    "deadlines.offer_due",
                    "round open",
                    format!(
                        "{} due {:?}, expected {expected}",
                        assignment.id, assignment.due_at
                    ),
                );
            }
        }
        Ok(())
    }

    fn check_plan_policy(&mut self) -> Result<(), CaseError> {
        if self.spec.shape.is_async() {
            return Ok(());
        }
        let rounds = self.plan_rounds;
        let people = self.people.len();
        self.expect(self.plan.len() <= people * rounds as usize, "plan size")?;
        let mut pairs = HashSet::new();
        for row in self.plan.clone() {
            let owner = self.owner_by_track.get(&row.track_code).cloned();
            if owner.as_deref() == Some(row.participant_id.as_str()) {
                self.push(
                    "scheduler.no_own_track",
                    "plan",
                    format!("{} owns {}", row.participant_id, row.track_code),
                );
            }
            if !pairs.insert((row.track_code.clone(), row.participant_id.clone())) {
                self.push(
                    "scheduler.no_repeat_pair",
                    "plan",
                    format!("{} and {} appear twice", row.track_code, row.participant_id),
                );
            }
        }
        for round in 0..rounds {
            let rows: Vec<&PlanAssignmentRecord> =
                self.plan.iter().filter(|row| row.round == round).collect();
            let people_set: HashSet<&str> =
                rows.iter().map(|row| row.participant_id.as_str()).collect();
            let tracks_set: HashSet<&str> =
                rows.iter().map(|row| row.track_code.as_str()).collect();
            if people_set.len() != rows.len() || tracks_set.len() != rows.len() {
                self.push(
                    "scheduler.round_shape",
                    "plan",
                    format!("round {round} repeats a person or a track"),
                );
            }
        }
        let expected = self.expected_turns();
        for person in self.people.clone() {
            let actual = self
                .plan
                .iter()
                .filter(|row| row.participant_id == person.user_id)
                .count();
            let wanted = expected.get(&person.user_id).copied().unwrap_or(0);
            if actual != wanted {
                self.push(
                    "scheduler.plan_policy",
                    "plan",
                    format!(
                        "{} has {actual} planned turns, the policy requires {wanted}",
                        person.user_id
                    ),
                );
            }
        }
        Ok(())
    }

    fn expected_turns(&self) -> HashMap<String, usize> {
        let rounds = self.plan_rounds as usize;
        let mut expected = HashMap::new();
        for person in &self.people {
            let cap = match self.spec.shape {
                Shape::ClassicFlexibleCap => person.max_handoffs as usize,
                _ => rounds,
            };
            let mut turns = cap.min(rounds);
            if self.spec.shape == Shape::ClassicFlexibleAway && person.index == 1 {
                // The shape adds one away range for one round.
                turns = turns.saturating_sub(1);
            }
            expected.insert(person.user_id.clone(), turns);
        }
        expected
    }

    fn check_plan_coverage(&mut self) -> Result<(), CaseError> {
        if self.spec.shape.is_async() {
            return Ok(());
        }
        let db = self.db();
        let assignments = AssignmentRepo::list_for_event(db.conn(), &self.event_id)?;
        drop(db);
        let actual: HashSet<(u32, String, String)> = assignments
            .iter()
            .map(|assignment| {
                (
                    assignment.round,
                    assignment.track_code.clone(),
                    assignment.participant_id.clone(),
                )
            })
            .collect();
        for row in self.plan.clone() {
            if actual.contains(&(
                row.round,
                row.track_code.clone(),
                row.participant_id.clone(),
            )) {
                continue;
            }
            if self.was_left_at(&row.participant_id, self.round_open_at[row.round as usize]) {
                continue;
            }
            self.push(
                "assignment.planned_row_executed",
                "plan coverage",
                format!(
                    "round {} track {} for {} has no assignment row",
                    row.round, row.track_code, row.participant_id
                ),
            );
        }
        Ok(())
    }

    fn was_left_at(&self, user_id: &str, at: i64) -> bool {
        self.leave_windows.iter().any(|(user, left, restored)| {
            user == user_id && *left <= at && restored.is_none_or(|restored| at < restored)
        })
    }

    fn check_seen_rule(&mut self) -> Result<(), CaseError> {
        let db = self.db();
        let assignments = AssignmentRepo::list_for_event(db.conn(), &self.event_id)?;
        let seen = SeenRepo::list_for_event(db.conn(), &self.event_id)?;
        drop(db);
        for assignment in &assignments {
            let should_see = matches!(
                assignment.status,
                AssignmentStatus::Claimed
                    | AssignmentStatus::Submitted
                    | AssignmentStatus::SkippedAfterClaim
                    | AssignmentStatus::Overdue
            );
            let has = self.seen.contains(&(
                assignment.track_code.clone(),
                assignment.participant_id.clone(),
            ));
            if should_see && !has {
                self.push(
                    "seen.claim_rule",
                    "seen",
                    format!(
                        "{} on {} is {:?} but not seen",
                        assignment.participant_id, assignment.track_code, assignment.status
                    ),
                );
            }
            if should_see
                && !seen.iter().any(|pair| {
                    pair.track_code == assignment.track_code
                        && pair.participant_id == assignment.participant_id
                })
            {
                self.push(
                    "seen.claim_rule",
                    "seen",
                    format!(
                        "{} on {} has no seen row",
                        assignment.participant_id, assignment.track_code
                    ),
                );
            }
        }
        let distinct: HashSet<(String, String)> = assignments
            .iter()
            .filter(|assignment| {
                matches!(
                    assignment.status,
                    AssignmentStatus::Claimed
                        | AssignmentStatus::Submitted
                        | AssignmentStatus::SkippedAfterClaim
                        | AssignmentStatus::Overdue
                )
            })
            .map(|assignment| {
                (
                    assignment.track_code.clone(),
                    assignment.participant_id.clone(),
                )
            })
            .collect();
        if seen.len() != distinct.len() {
            self.push(
                "seen.claim_rule",
                "seen",
                format!("{} seen rows for {} seen pairs", seen.len(), distinct.len()),
            );
        }
        Ok(())
    }

    fn active_assignments(&self) -> Result<Vec<AssignmentRecord>, CaseError> {
        let db = self.db();
        Ok(AssignmentRepo::list_active(db.conn(), &self.event_id)?)
    }

    fn check_active(&mut self, phase: &str) -> Result<(), CaseError> {
        let active = self.active_assignments()?;
        let mut tracks = HashSet::new();
        let mut people = HashSet::new();
        for assignment in &active {
            if !tracks.insert(assignment.track_code.clone()) {
                self.push(
                    "assignment.one_active",
                    phase,
                    format!("track {} has two active holders", assignment.track_code),
                );
            }
            if !people.insert(assignment.participant_id.clone()) {
                self.push(
                    "assignment.one_active",
                    phase,
                    format!("{} holds two active tracks", assignment.participant_id),
                );
            }
            let owner = self.owner_by_track.get(&assignment.track_code).cloned();
            if owner.as_deref() == Some(assignment.participant_id.as_str()) {
                self.push(
                    "scheduler.no_own_track",
                    phase,
                    format!(
                        "{} owns active track {}",
                        assignment.participant_id, assignment.track_code
                    ),
                );
            }
            if assignment.status == AssignmentStatus::Offered
                && self.seen.contains(&(
                    assignment.track_code.clone(),
                    assignment.participant_id.clone(),
                ))
            {
                self.push(
                    "seen.no_repeat",
                    phase,
                    format!(
                        "{} has seen {} and got a new offer",
                        assignment.participant_id, assignment.track_code
                    ),
                );
            }
        }
        Ok(())
    }

    fn check_pair(
        &mut self,
        track_code: &str,
        user_id: &str,
        phase: &str,
    ) -> Result<(), CaseError> {
        let pair = (track_code.to_string(), user_id.to_string());
        if self.seen.contains(&pair) {
            self.push(
                "seen.no_repeat",
                phase,
                format!("{user_id} has already seen {track_code}"),
            );
        }
        self.seen.insert(pair);
        Ok(())
    }

    fn check_state(&mut self, phase: &str, expected: EventState) -> Result<(), CaseError> {
        let db = self.db();
        let state = EventRepo::get(db.conn(), &self.event_id)?
            .map(|event| event.state)
            .unwrap_or(EventState::Draft);
        drop(db);
        if state != expected {
            self.push(
                "state.no_silent_advance",
                phase,
                format!("state is {state:?}, expected {expected:?}"),
            );
        }
        if !self.revealed && state == EventState::Reveal {
            self.push(
                "reveal.host_action_only",
                phase,
                "the event revealed without the host action".to_string(),
            );
        }
        Ok(())
    }

    fn check_participant_view(&mut self, phase: &str) -> Result<(), CaseError> {
        let Some(person) = self.people.first() else {
            return Ok(());
        };
        let db = self.db();
        let view = self.step(
            "participant view",
            swap_engine::participant_schedule(&db, &self.event_id, &person.user_id, self.now),
        )?;
        drop(db);
        if view.open || view.full.is_some() {
            self.push(
                "anonymity.participant_view",
                phase,
                "the default schedule exposes the full matrix".to_string(),
            );
        }
        for turn in &view.own {
            if !self.track_codes.contains(&turn.track_code) {
                self.push(
                    "anonymity.participant_view",
                    phase,
                    format!("{} is not an opaque track code", turn.track_code),
                );
            }
        }
        Ok(())
    }

    fn expect(&mut self, condition: bool, phase: &str) -> Result<(), CaseError> {
        if !condition {
            self.push(
                "runtime.expectation",
                phase,
                "an expectation failed".to_string(),
            );
        }
        Ok(())
    }

    fn record_effects(&mut self, phase: &str, effects: &[Effect]) {
        for effect in effects {
            match effect {
                Effect::Offer {
                    track_code,
                    assignment_id,
                    due_at,
                    ..
                } => {
                    if !self.offer_ids.insert(assignment_id.clone()) {
                        self.push(
                            "effects.duplicate_offer",
                            phase,
                            format!("{assignment_id} was offered twice"),
                        );
                    }
                    self.offers.push((assignment_id.clone(), *due_at));
                    if !self.track_codes.contains(track_code) {
                        self.push(
                            "anonymity.opaque_track",
                            phase,
                            format!("offer {track_code} is not an event track"),
                        );
                    }
                }
                Effect::TrackFile {
                    track_code,
                    filename,
                    ..
                } => {
                    self.file_effects += 1;
                    if filename != &format!("{track_code}.it") {
                        self.push(
                            "anonymity.opaque_filename",
                            phase,
                            format!("{filename} does not hide {track_code}"),
                        );
                    }
                }
                Effect::Dm { content, .. }
                | Effect::Prompt { content, .. }
                | Effect::Channel { content, .. }
                | Effect::HostAlert { content, .. } => {
                    if !self.revealed {
                        self.audit_text(content, phase);
                    }
                }
            }
        }
    }

    fn audit_text(&mut self, text: &str, phase: &str) {
        if !self.redacted_until_reveal {
            return;
        }
        let names: Vec<(String, String)> = self
            .people
            .iter()
            .map(|person| (person.display_name.clone(), person.user_id.clone()))
            .collect();
        for (display_name, user_id) in names {
            if text.contains(&display_name) || text.contains(&user_id) {
                self.push(
                    "anonymity.pre_reveal_outbound",
                    phase,
                    format!("a pre-reveal message contains {display_name}"),
                );
            }
        }
    }

    fn finish(&mut self, error: Option<String>, duration_ms: u64) -> CaseReport {
        let deliveries = self.delivery_counts().unwrap_or_default();
        let assignments = {
            let db = self.db();
            AssignmentRepo::list_for_event(db.conn(), &self.event_id)
                .map(|rows| rows.len())
                .unwrap_or(0)
        };
        let seen_pairs = {
            let db = self.db();
            SeenRepo::list_for_event(db.conn(), &self.event_id)
                .map(|rows| rows.len())
                .unwrap_or(0)
        };
        let offers = self.offers.len();
        let status = if error.is_some() {
            CaseStatus::Error
        } else if self.violations.is_empty() {
            CaseStatus::Pass
        } else {
            CaseStatus::Fail
        };
        let mut violations = std::mem::take(&mut self.violations);
        if let Some(message) = &error {
            violations.insert(
                0,
                Violation {
                    invariant: "runtime.engine_error".to_string(),
                    phase: "run".to_string(),
                    at: self.now,
                    detail: message.clone(),
                },
            );
        }
        CaseReport {
            shape: self.spec.shape.name().to_string(),
            participants: self.spec.participants,
            seed: self.spec.seed,
            status,
            determinism: true,
            rounds: self.plan_rounds,
            assignments,
            offers,
            seen_pairs,
            revealed_tracks: self.revealed_tracks,
            deliveries,
            violations,
            duration_ms,
            error,
        }
    }

    fn digest(&self) -> String {
        let deliveries = self.delivery_counts().unwrap_or_default();
        let db = self.db();
        let mut text = String::new();
        let state = EventRepo::get(db.conn(), &self.event_id)
            .ok()
            .flatten()
            .map(|event| event.state);
        let _ = writeln!(text, "state={state:?}");
        let _ = writeln!(text, "rounds={}", self.plan_rounds);
        let mut plan: Vec<&PlanAssignmentRecord> = self.plan.iter().collect();
        plan.sort_by_key(|row| {
            (
                row.round,
                row.track_code.clone(),
                row.participant_id.clone(),
            )
        });
        for row in plan {
            let _ = writeln!(
                text,
                "plan:{}:{}:{}",
                row.round, row.track_code, row.participant_id
            );
        }
        let mut assignments =
            AssignmentRepo::list_for_event(db.conn(), &self.event_id).unwrap_or_default();
        assignments.sort_by_key(|row| {
            (
                row.round,
                row.track_code.clone(),
                row.participant_id.clone(),
                row.id.clone(),
            )
        });
        for row in &assignments {
            let _ = writeln!(
                text,
                "assignment:{}:{}:{}:{:?}",
                row.round, row.track_code, row.participant_id, row.status
            );
        }
        let mut seen = SeenRepo::list_for_event(db.conn(), &self.event_id).unwrap_or_default();
        seen.sort_by_key(|row| (row.track_code.clone(), row.participant_id.clone()));
        for row in &seen {
            let _ = writeln!(text, "seen:{}:{}", row.track_code, row.participant_id);
        }
        let mut offers = self.offers.clone();
        offers.sort();
        for (id, due) in offers {
            let _ = writeln!(text, "offer:{id}:{due}");
        }
        let _ = writeln!(text, "deliveries:{deliveries:?}");
        for violation in &self.violations {
            let _ = writeln!(
                text,
                "violation:{}:{}:{}",
                violation.invariant, violation.phase, violation.detail
            );
        }
        text
    }
}

#[derive(Clone)]
struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut value = self.state;
        value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        value ^ (value >> 31)
    }

    fn next_range(&mut self, length: usize) -> usize {
        if length == 0 {
            0
        } else {
            (self.next_u64() % length as u64) as usize
        }
    }
}

fn seed_bytes(seed: u64, salt: usize) -> Vec<u8> {
    let mut bytes = vec![0u8; 64];
    bytes[..4].copy_from_slice(b"IMPM");
    let mixed = seed
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(salt as u64);
    for (index, byte) in bytes[4..].iter_mut().enumerate() {
        *byte = (mixed.rotate_left(index as u32 % 63) & 0xFF) as u8;
    }
    bytes
}

fn display_word(index: usize) -> &'static str {
    const WORDS: [&str; 16] = [
        "Aster", "Birch", "Cedar", "Dune", "Ember", "Fern", "Gale", "Harbor", "Iris", "Juniper",
        "Kestrel", "Lark", "Moss", "North", "Opal", "Pine",
    ];
    WORDS[index % WORDS.len()]
}

fn settings_for(shape: Shape, participants: usize) -> EventSettings {
    let max_rounds = participants.saturating_sub(1) as u32;
    let rounds = match shape {
        Shape::ClassicStrictCapped => max_rounds.min(3),
        Shape::ClassicChurn => max_rounds.min(4),
        Shape::ClassicAutoChain | Shape::ClassicReminders => max_rounds.min(2),
        Shape::AsyncWaves | Shape::AsyncClaimWindow => max_rounds,
        _ => max_rounds,
    };
    let mut settings = EventSettings {
        rounds: Some(rounds),
        round_window_secs: DAY,
        final_round_window_secs: 2 * DAY,
        claim_window_secs: DAY,
        handoff_policy: Some("Strict".to_string()),
        group_mode: Some("Single group".to_string()),
        fill_in_claim_window_secs: 6 * HOUR,
        fill_in_window_secs: 24 * HOUR,
        ..EventSettings::default()
    };
    match shape {
        Shape::ClassicFlexible | Shape::ClassicFlexibleAway => {
            settings.handoff_policy = Some("Flexible".to_string());
        }
        Shape::ClassicFlexibleCap => {
            settings.handoff_policy = Some("Flexible".to_string());
        }
        Shape::ClassicStrictGroups | Shape::ClassicFlexibleGroups => {
            let count = if participants >= 4 {
                (participants / 5).clamp(2, 4) as u32
            } else {
                1
            };
            settings.group_mode = Some("Manual".to_string());
            settings.group_count = Some(count);
            settings.group_size = Some(participants.div_ceil(count as usize) as u32);
        }
        Shape::ClassicAutoChain => {
            settings.fill_in_flow = FillInFlow::AutoChain;
        }
        Shape::AsyncWaves | Shape::AsyncClaimWindow => {
            settings.mode = Mode::Async;
            settings.rounds = None;
            settings.group_mode = None;
            settings.handoff_policy = Some("Flexible".to_string());
            settings.async_expected_songs = Some(participants as u32);
            settings.async_claims_per_participant = Some(if participants <= 2 { 1 } else { 2 });
            settings.async_release_time = Some("00:00".to_string());
            settings.async_wave_offset_secs = 2 * HOUR;
            settings.async_late_seeds = Some(false);
            settings.claim_window_secs = if shape == Shape::AsyncClaimWindow {
                24 * HOUR
            } else {
                12 * HOUR
            };
            settings.round_window_secs = DAY;
        }
        _ => {}
    }
    settings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_seed_per_cell_is_stable_and_distinct() {
        let seed = case_seed(Shape::ClassicStrict, 5);
        assert_eq!(seed, case_seed(Shape::ClassicStrict, 5));
        assert_ne!(seed, case_seed(Shape::ClassicFlexible, 5));
        assert_ne!(seed, case_seed(Shape::ClassicStrict, 8));
    }

    #[test]
    fn a_case_runs_the_real_engine() {
        let report = run_matrix(&MatrixConfig {
            sizes: vec![3],
            shapes: vec![Shape::ClassicStrict, Shape::AsyncWaves],
        });
        assert_eq!(report.summary.cases, 2);
        assert!(report.all_passed(), "{:#?}", report.cases);
    }

    #[test]
    fn the_report_is_machine_readable_and_human_readable() {
        let report = run_matrix(&MatrixConfig {
            sizes: vec![3],
            shapes: vec![Shape::ClassicStrict],
        });
        let json = report.to_json();
        let decoded: MatrixReport = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.summary.cases, 1);
        let markdown = report.to_markdown();
        assert!(markdown.contains("| Size |"));
        assert!(markdown.contains("Zero invariant violations"));
    }
}
