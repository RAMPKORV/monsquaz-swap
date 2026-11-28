//! Deterministic NDJSON trace emission for TLA+ trace validation (MSW-106).
//!
//! The simulation harness calls this module after each real engine action. It
//! records the model variables before and after the action. The trace is
//! dev-only. It holds opaque participant ids, track codes, assignment ids, and
//! model state. It holds no names, files, paths, or URLs.
//!
//! The format is one JSON object per line. The first line is a header. Each
//! later line is one implementation action and the model step or steps that it
//! refines. `scripts/trace_check.py` replays the steps against the TLA+ action
//! predicates in `specs/tla/SwapClaim.tla`, `SwapSchedule.tla`, and
//! `SwapReveal.tla`.
//!
//! A fixed seed, clock, and roster produce a byte-identical trace.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Value, json};
use swap_core::AssignmentStatus;
use swap_db::{
    AssignmentRepo, Db, EventRepo, ParticipantRepo, PlanAssignmentRecord, PlanRepo, SeenRepo,
    TrackRepo,
};
use swap_engine::settings::ReofferAfterExpiry;
use swap_engine::{Effect, EngineError, EventSettings, RevealOutcome};
use thiserror::Error;

pub const TRACE_FORMAT: u32 = 1;
const NO_ONE: &str = "__no_one__";

#[derive(Debug, Error)]
pub enum TraceError {
    #[error(transparent)]
    Db(#[from] swap_db::DbError),
    #[error(transparent)]
    Engine(#[from] EngineError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error("trace: {0}")]
    Trace(String),
}

/// The model action that one engine call refines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TraceAction {
    Claim,
    Submit,
    SkipBefore,
    SkipAfter,
    Expire,
}

impl TraceAction {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claim => "Claim",
            Self::Submit => "Submit",
            Self::SkipBefore => "SkipBefore",
            Self::SkipAfter => "SkipAfter",
            Self::Expire => "Expire",
        }
    }

    /// True when the action removes an active assignment in the reveal model.
    fn resolves_active(self) -> bool {
        !matches!(self, Self::Claim)
    }
}

/// A deterministic map from engine user ids to opaque trace ids.
#[derive(Debug, Clone)]
pub struct ParticipantMap {
    to_opaque: BTreeMap<String, String>,
    pub opaque: Vec<String>,
}

impl ParticipantMap {
    pub fn new(mut user_ids: Vec<String>) -> Self {
        user_ids.sort();
        user_ids.dedup();
        let mut to_opaque = BTreeMap::new();
        let mut opaque = Vec::with_capacity(user_ids.len());
        for (index, user_id) in user_ids.into_iter().enumerate() {
            let id = format!("p{index}");
            to_opaque.insert(user_id, id.clone());
            opaque.push(id);
        }
        Self { to_opaque, opaque }
    }

    pub fn opaque(&self, user_id: &str) -> Result<&str, TraceError> {
        self.to_opaque
            .get(user_id)
            .map(String::as_str)
            .ok_or_else(|| TraceError::Trace(format!("unknown participant {user_id}")))
    }

    fn actor(&self, actor: &str) -> Result<String, TraceError> {
        match actor {
            "host" | "system" => Ok(actor.to_string()),
            user_id => Ok(self.opaque(user_id)?.to_string()),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
struct CommonHeader {
    kind: &'static str,
    format: u32,
    model: &'static str,
    event: String,
    seed: u64,
    time_origin: i64,
    no_one: &'static str,
    participants: Vec<String>,
    tracks: Vec<String>,
    owner: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize)]
struct ClaimHeader {
    #[serde(flatten)]
    common: CommonHeader,
    claim_window_secs: i64,
}

#[derive(Debug, Clone, Serialize)]
struct ScheduleHeader {
    #[serde(flatten)]
    common: CommonHeader,
    round_count: u32,
    group_count: u32,
    group_of: BTreeMap<String, u32>,
    cadence: u32,
    fallback_phases: Vec<u32>,
}

#[derive(Debug, Clone, Serialize)]
struct RevealHeader {
    #[serde(flatten)]
    common: CommonHeader,
    open_schedule: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ClaimState {
    pub phase: BTreeMap<String, BTreeMap<String, String>>,
    pub seen: Vec<(String, String)>,
    pub banned: Vec<(String, String)>,
    pub holder: BTreeMap<String, String>,
    pub due: BTreeMap<String, BTreeMap<String, i64>>,
    pub now: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ScheduleState {
    pub plan: BTreeMap<u32, BTreeMap<String, String>>,
    pub next_round: u32,
    pub sealed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub struct Fact {
    pub kind: String,
    pub track: String,
    pub who: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RevealState {
    pub event_state: String,
    pub host_action: bool,
    pub host_command: bool,
    pub host_eligible: bool,
    pub active: Vec<(String, String)>,
    pub stream_safe: bool,
    pub confirmed: bool,
    pub plan_complete: bool,
    pub commitment_verified: bool,
    pub projection: Vec<Fact>,
    pub presenter: Vec<Fact>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RevealFlags {
    plan_complete: bool,
    commitment_verified: bool,
    host_action: bool,
    host_command: bool,
    host_eligible: bool,
}

#[derive(Debug, Clone, Serialize)]
struct Step<S> {
    kind: &'static str,
    step: u64,
    event: String,
    time: i64,
    action: String,
    actor: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    track: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    assignment: Option<String>,
    params: Value,
    before: S,
    after: S,
}

struct TraceWriter<H, S> {
    name: String,
    header: H,
    init: S,
    steps: Vec<Step<S>>,
    next_step: u64,
}

impl<H: Serialize, S: Clone + Serialize> TraceWriter<H, S> {
    fn new(name: String, header: H, init: S) -> Self {
        Self {
            name,
            header,
            init,
            steps: Vec::new(),
            next_step: 1,
        }
    }

    fn current(&self) -> &S {
        self.steps
            .last()
            .map(|step| &step.after)
            .unwrap_or(&self.init)
    }

    #[allow(clippy::too_many_arguments)]
    fn push(
        &mut self,
        event: &str,
        time: i64,
        action: &str,
        actor: String,
        track: Option<String>,
        assignment: Option<String>,
        params: Value,
        before: S,
        after: S,
    ) {
        self.steps.push(Step {
            kind: "step",
            step: self.next_step,
            event: event.to_string(),
            time,
            action: action.to_string(),
            actor,
            track,
            assignment,
            params,
            before,
            after,
        });
        self.next_step += 1;
    }

    fn write(&self, directory: &Path) -> Result<PathBuf, TraceError> {
        let path = directory.join(format!("{}.ndjson", self.name));
        let mut text = serde_json::to_string(&self.header)?;
        text.push('\n');
        for step in &self.steps {
            text.push_str(&serde_json::to_string(step)?);
            text.push('\n');
        }
        std::fs::write(&path, text)?;
        Ok(path)
    }
}

/// The immutable facts that every model in one run shares.
///
/// `round_count` is the model `RoundCount`: the seed round plus every exchange
/// round. The engine `rounds` value is the exchange count.
#[derive(Debug, Clone)]
pub struct TraceContext {
    pub name: String,
    pub event_id: String,
    pub seed: u64,
    pub origin: i64,
    pub claim_window_secs: i64,
    pub round_count: u32,
    pub group_count: u32,
    pub group_of: BTreeMap<String, u32>,
    pub cadence: u32,
    pub fallback_phases: Vec<u32>,
    pub open_schedule: bool,
    pub participants: ParticipantMap,
    pub tracks: Vec<String>,
    pub owner: BTreeMap<String, String>,
}

impl TraceContext {
    /// Build the context from the rows that the engine wrote.
    ///
    /// The classic strict plan uses one claim window for every round. A plan
    /// with a different last-round window, a partial round, or a fallback
    /// phase is outside the checked model. Return an error instead of emitting
    /// a trace that the checker cannot replay.
    #[allow(clippy::too_many_arguments)]
    pub fn from_engine(
        db: &Db,
        event_id: &str,
        seed: u64,
        origin: i64,
        name: &str,
        rounds: u32,
        fallback: bool,
        settings: &EventSettings,
        plan: &[PlanAssignmentRecord],
    ) -> Result<Self, TraceError> {
        if rounds == 0 {
            return Err(TraceError::Trace(
                "the trace model needs one round".to_string(),
            ));
        }
        if fallback {
            return Err(TraceError::Trace(
                "a fallback phase is outside the trace scope".to_string(),
            ));
        }
        if settings.reoffer_after_expiry != ReofferAfterExpiry::Never {
            return Err(TraceError::Trace(
                "a re-offer policy other than never is outside the trace scope".to_string(),
            ));
        }
        if settings.round_window_secs != settings.final_round_window_secs {
            return Err(TraceError::Trace(
                "the trace model needs one claim window for every round".to_string(),
            ));
        }
        let participants = ParticipantRepo::list_for_event(db.conn(), event_id)?;
        let tracks = TrackRepo::list_for_event(db.conn(), event_id)?;
        if participants.is_empty() || tracks.len() != participants.len() {
            return Err(TraceError::Trace(
                "the trace model needs one track per participant".to_string(),
            ));
        }
        let map = ParticipantMap::new(
            participants
                .iter()
                .map(|participant| participant.user_id.clone())
                .collect(),
        );
        let mut track_codes: Vec<String> = tracks.iter().map(|track| track.code.clone()).collect();
        track_codes.sort();
        let mut owner = BTreeMap::new();
        for track in &tracks {
            owner.insert(track.code.clone(), map.opaque(&track.owner_id)?.to_string());
        }
        if owner.values().collect::<BTreeSet<_>>().len() != participants.len() {
            return Err(TraceError::Trace(
                "the trace model needs one seed track per participant".to_string(),
            ));
        }

        let group_count = settings.group_count.unwrap_or(1);
        if group_count != 1 {
            return Err(TraceError::Trace(
                "a grouped plan is outside the trace scope".to_string(),
            ));
        }
        let group_of: BTreeMap<String, u32> = map
            .opaque
            .iter()
            .map(|participant| (participant.clone(), 1))
            .collect();
        let cadence = swap_core::default_cadence(rounds);

        validate_plan(plan, &track_codes, &map, rounds)?;

        Ok(Self {
            name: name.to_string(),
            event_id: event_id.to_string(),
            seed,
            origin,
            claim_window_secs: settings.round_window_secs,
            round_count: rounds + 1,
            group_count,
            group_of,
            cadence,
            fallback_phases: Vec::new(),
            open_schedule: settings.schedule_visibility.as_deref() == Some("Open"),
            participants: map,
            tracks: track_codes,
            owner,
        })
    }

    fn common(&self, model: &'static str) -> CommonHeader {
        CommonHeader {
            kind: "header",
            format: TRACE_FORMAT,
            model,
            event: self.event_id.clone(),
            seed: self.seed,
            time_origin: self.origin,
            no_one: NO_ONE,
            participants: self.participants.opaque.clone(),
            tracks: self.tracks.clone(),
            owner: self.owner.clone(),
        }
    }

    fn claim_header(&self) -> ClaimHeader {
        ClaimHeader {
            common: self.common("SwapClaim"),
            claim_window_secs: self.claim_window_secs,
        }
    }

    fn schedule_header(&self) -> ScheduleHeader {
        ScheduleHeader {
            common: self.common("SwapSchedule"),
            round_count: self.round_count,
            group_count: self.group_count,
            group_of: self.group_of.clone(),
            cadence: self.cadence,
            fallback_phases: self.fallback_phases.clone(),
        }
    }

    fn reveal_header(&self) -> RevealHeader {
        RevealHeader {
            common: self.common("SwapReveal"),
            open_schedule: self.open_schedule,
        }
    }

    fn claim_init(&self) -> ClaimState {
        let mut phase = BTreeMap::new();
        let mut holder = BTreeMap::new();
        let mut due = BTreeMap::new();
        for track in &self.tracks {
            let mut by_person = BTreeMap::new();
            let mut due_by_person = BTreeMap::new();
            for participant in &self.participants.opaque {
                by_person.insert(participant.clone(), "idle".to_string());
                due_by_person.insert(participant.clone(), 0);
            }
            phase.insert(track.clone(), by_person);
            holder.insert(track.clone(), NO_ONE.to_string());
            due.insert(track.clone(), due_by_person);
        }
        ClaimState {
            phase,
            seen: Vec::new(),
            banned: Vec::new(),
            holder,
            due,
            now: 0,
        }
    }

    fn schedule_init(&self) -> ScheduleState {
        let mut plan = BTreeMap::new();
        let mut seed_round = BTreeMap::new();
        for track in &self.tracks {
            seed_round.insert(track.clone(), self.owner[track].clone());
        }
        plan.insert(1, seed_round);
        for round in 2..=self.round_count {
            let mut empty = BTreeMap::new();
            for track in &self.tracks {
                empty.insert(track.clone(), NO_ONE.to_string());
            }
            plan.insert(round, empty);
        }
        ScheduleState {
            plan,
            next_round: 2,
            sealed: false,
        }
    }

    fn reveal_init(&self) -> RevealState {
        RevealState {
            event_state: "active".to_string(),
            host_action: false,
            host_command: false,
            host_eligible: false,
            active: Vec::new(),
            stream_safe: true,
            confirmed: false,
            plan_complete: false,
            commitment_verified: false,
            projection: self.safe_projection(),
            presenter: Vec::new(),
        }
    }

    fn assignment_facts(&self) -> BTreeSet<Fact> {
        let mut facts = BTreeSet::new();
        for track in &self.tracks {
            let owner = &self.owner[track];
            for participant in &self.participants.opaque {
                if participant != owner {
                    facts.insert(Fact {
                        kind: "assignment".to_string(),
                        track: track.clone(),
                        who: participant.clone(),
                    });
                }
            }
        }
        facts
    }

    fn safe_projection(&self) -> Vec<Fact> {
        if self.open_schedule {
            self.assignment_facts().into_iter().collect()
        } else {
            Vec::new()
        }
    }

    fn full_projection(&self) -> Vec<Fact> {
        let mut facts = BTreeSet::new();
        for track in &self.tracks {
            facts.insert(Fact {
                kind: "owner".to_string(),
                track: track.clone(),
                who: self.owner[track].clone(),
            });
            facts.insert(Fact {
                kind: "title".to_string(),
                track: track.clone(),
                who: NO_ONE.to_string(),
            });
            for participant in &self.participants.opaque {
                facts.insert(Fact {
                    kind: "comments".to_string(),
                    track: track.clone(),
                    who: participant.clone(),
                });
            }
        }
        facts.extend(self.assignment_facts());
        facts.into_iter().collect()
    }
}

fn validate_plan(
    plan: &[PlanAssignmentRecord],
    tracks: &[String],
    map: &ParticipantMap,
    rounds: u32,
) -> Result<(), TraceError> {
    let mut by_round: BTreeMap<u32, BTreeSet<String>> = BTreeMap::new();
    for assignment in plan {
        if assignment.round >= rounds {
            return Err(TraceError::Trace(format!(
                "plan round {} is outside the event",
                assignment.round
            )));
        }
        let entry = by_round.entry(assignment.round + 2).or_default();
        if !entry.insert(assignment.track_code.clone()) {
            return Err(TraceError::Trace(format!(
                "plan round {} has two assignments for track {}",
                assignment.round + 2,
                assignment.track_code
            )));
        }
        map.opaque(&assignment.participant_id)?;
    }
    for round in 2..=rounds + 1 {
        let entries = by_round
            .get(&round)
            .ok_or_else(|| TraceError::Trace(format!("plan round {round} is missing")))?;
        if entries.len() != tracks.len() || tracks.iter().any(|track| !entries.contains(track)) {
            return Err(TraceError::Trace(format!(
                "plan round {round} is not complete"
            )));
        }
    }
    Ok(())
}

/// A complete set of traces from one simulation run.
#[derive(Default)]
pub struct TraceSet {
    context: Option<TraceContext>,
    claim: Option<TraceWriter<ClaimHeader, ClaimState>>,
    schedule: Option<TraceWriter<ScheduleHeader, ScheduleState>>,
    reveal: Option<TraceWriter<RevealHeader, RevealState>>,
    flags: RevealFlags,
}

impl TraceSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Start the traces and record the plan that `generate_schedule` wrote.
    pub fn begin(
        &mut self,
        context: TraceContext,
        plan: &[PlanAssignmentRecord],
        now: i64,
    ) -> Result<(), TraceError> {
        let claim_init = context.claim_init();
        let schedule_init = context.schedule_init();
        let reveal_init = context.reveal_init();
        let mut schedule_after = schedule_init.clone();
        for assignment in plan {
            let round = assignment.round + 2;
            let person = context.participants.opaque(&assignment.participant_id)?;
            let round_plan = schedule_after
                .plan
                .get_mut(&round)
                .ok_or_else(|| TraceError::Trace(format!("plan round {round} is missing")))?;
            round_plan.insert(assignment.track_code.clone(), person.to_string());
        }
        schedule_after.next_round = context.round_count + 1;

        let mut rounds = Vec::new();
        for round in 2..=context.round_count {
            let assignment = schedule_after
                .plan
                .get(&round)
                .ok_or_else(|| TraceError::Trace(format!("plan round {round} is missing")))?;
            rounds.push(json!({
                "round": round,
                "assignment": assignment,
            }));
        }

        let time = now - context.origin;
        let event = context.event_id.clone();
        let mut schedule = TraceWriter::new(
            format!("{}.schedule", context.name),
            context.schedule_header(),
            schedule_init,
        );
        schedule.push(
            &event,
            time,
            "AssignPlan",
            "host".to_string(),
            None,
            None,
            json!({ "rounds": rounds }),
            schedule.current().clone(),
            schedule_after,
        );

        let claim = TraceWriter::new(
            format!("{}.claim", context.name),
            context.claim_header(),
            claim_init,
        );
        let reveal = TraceWriter::new(
            format!("{}.reveal", context.name),
            context.reveal_header(),
            reveal_init,
        );
        self.context = Some(context);
        self.claim = Some(claim);
        self.schedule = Some(schedule);
        self.reveal = Some(reveal);
        Ok(())
    }

    pub fn write_dir(&self, directory: &Path) -> Result<Vec<PathBuf>, TraceError> {
        std::fs::create_dir_all(directory)?;
        let mut paths = Vec::new();
        if let Some(writer) = &self.claim {
            paths.push(writer.write(directory)?);
        }
        if let Some(writer) = &self.schedule {
            paths.push(writer.write(directory)?);
        }
        if let Some(writer) = &self.reveal {
            paths.push(writer.write(directory)?);
        }
        Ok(paths)
    }

    fn context_ref(&self) -> Result<&TraceContext, TraceError> {
        self.context
            .as_ref()
            .ok_or_else(|| TraceError::Trace("the trace has no header".to_string()))
    }

    /// Snapshot the claim model from the engine rows.
    pub fn claim_state(&self, db: &Db, now: i64) -> Result<ClaimState, TraceError> {
        let context = self.context_ref()?;
        let assignments = AssignmentRepo::list_for_event(db.conn(), &context.event_id)?;
        let seen = SeenRepo::list_for_event(db.conn(), &context.event_id)?;
        let mut state = context.claim_init();
        state.now = now - context.origin;
        for assignment in &assignments {
            let track = assignment.track_code.clone();
            let person = context
                .participants
                .opaque(&assignment.participant_id)?
                .to_string();
            let phase = phase_for(assignment.status);
            let current = state
                .phase
                .get(&track)
                .and_then(|row| row.get(&person))
                .cloned()
                .unwrap_or_else(|| "idle".to_string());
            if phase_rank(phase) > phase_rank(&current)
                && let Some(row) = state.phase.get_mut(&track)
            {
                row.insert(person.clone(), phase.to_string());
            }
            if let Some(due) = assignment.due_at
                && let Some(row) = state.due.get_mut(&track)
            {
                row.insert(person.clone(), due - context.origin);
            }
            if assignment.status == AssignmentStatus::Expired {
                state.banned.push((track.clone(), person.clone()));
            }
            if matches!(
                assignment.status,
                AssignmentStatus::Claimed | AssignmentStatus::Overdue
            ) && let Some(holder) = state.holder.get_mut(&track)
            {
                *holder = person;
            }
        }
        for pair in &seen {
            let track = pair.track_code.clone();
            let person = context
                .participants
                .opaque(&pair.participant_id)?
                .to_string();
            state.seen.push((track, person));
        }
        state.seen.sort();
        state.seen.dedup();
        state.banned.sort();
        state.banned.dedup();
        Ok(state)
    }

    /// Snapshot the schedule model from the engine rows.
    pub fn schedule_state(&self, db: &Db) -> Result<ScheduleState, TraceError> {
        let context = self.context_ref()?;
        let plan = PlanRepo::latest(db.conn(), &context.event_id)?
            .ok_or_else(|| TraceError::Trace("the plan is missing".to_string()))?;
        let assignments = PlanRepo::list_assignments(db.conn(), &context.event_id, plan.version)?;
        let mut state = context.schedule_init();
        for assignment in &assignments {
            let round = assignment.round + 2;
            let person = context
                .participants
                .opaque(&assignment.participant_id)?
                .to_string();
            let entry = state
                .plan
                .get_mut(&round)
                .ok_or_else(|| TraceError::Trace(format!("plan round {round} is missing")))?;
            entry.insert(assignment.track_code.clone(), person);
        }
        state.next_round = state
            .plan
            .iter()
            .find(|(_, row)| row.values().any(|person| person == NO_ONE))
            .map(|(round, _)| *round)
            .unwrap_or(context.round_count + 1);
        let event = EventRepo::get(db.conn(), &context.event_id)?
            .ok_or_else(|| TraceError::Trace("the event is missing".to_string()))?;
        state.sealed = matches!(
            event.state,
            swap_core::EventState::Active
                | swap_core::EventState::Paused
                | swap_core::EventState::Reveal
        );
        Ok(state)
    }

    /// Snapshot the reveal model from the engine rows and the trace flags.
    pub fn reveal_state(&self, db: &Db, _now: i64) -> Result<RevealState, TraceError> {
        let context = self.context_ref()?;
        let event = EventRepo::get(db.conn(), &context.event_id)?
            .ok_or_else(|| TraceError::Trace("the event is missing".to_string()))?;
        let event_state = match event.state {
            swap_core::EventState::Active => "active",
            swap_core::EventState::Paused => "paused",
            swap_core::EventState::Reveal => "revealed",
            other => {
                return Err(TraceError::Trace(format!(
                    "event state {other:?} is outside the reveal trace"
                )));
            }
        };
        let mut active = Vec::new();
        for assignment in AssignmentRepo::list_active(db.conn(), &context.event_id)? {
            active.push((
                assignment.track_code.clone(),
                context
                    .participants
                    .opaque(&assignment.participant_id)?
                    .to_string(),
            ));
        }
        active.sort();
        let projection = if event_state == "revealed" {
            context.full_projection()
        } else {
            context.safe_projection()
        };
        Ok(RevealState {
            event_state: event_state.to_string(),
            host_action: self.flags.host_action,
            host_command: self.flags.host_command,
            host_eligible: self.flags.host_eligible,
            active,
            stream_safe: true,
            confirmed: false,
            plan_complete: self.flags.plan_complete,
            commitment_verified: self.flags.commitment_verified,
            projection,
            presenter: Vec::new(),
        })
    }

    /// Record one participant action and its optional reveal resolve step.
    #[allow(clippy::too_many_arguments)]
    pub fn record_action<T>(
        &mut self,
        db: &Db,
        now: i64,
        action: TraceAction,
        actor: &str,
        track: &str,
        assignment: &str,
        call: impl FnOnce() -> Result<T, EngineError>,
    ) -> Result<T, TraceError> {
        let context = self.context_ref()?.clone();
        let claim_before = self.claim_state(db, now)?;
        let reveal_before = if action.resolves_active() {
            Some(self.reveal_state(db, now)?)
        } else {
            None
        };
        let outcome = call()?;
        let claim_after = self.claim_state(db, now)?;
        let actor_id = context.participants.actor(actor)?;
        let assignment_row = AssignmentRepo::get(db.conn(), assignment)?
            .ok_or_else(|| TraceError::Trace(format!("assignment {assignment} is missing")))?;
        let person = context
            .participants
            .opaque(&assignment_row.participant_id)?
            .to_string();
        let time = now - context.origin;
        let event = context.event_id.clone();
        let claim = self
            .claim
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the claim trace is missing".to_string()))?;
        claim.push(
            &event,
            time,
            action.name(),
            actor_id.clone(),
            Some(track.to_string()),
            Some(assignment.to_string()),
            json!({ "participant": person }),
            claim_before,
            claim_after,
        );
        if let Some(reveal_before) = reveal_before {
            let reveal_after = self.reveal_state(db, now)?;
            let reveal = self
                .reveal
                .as_mut()
                .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
            reveal.push(
                &event,
                time,
                "Resolve",
                actor_id,
                Some(track.to_string()),
                Some(assignment.to_string()),
                json!({ "participant": person }),
                reveal_before,
                reveal_after,
            );
        }
        Ok(outcome)
    }

    /// Record one open-round call as a batch of offers and active claims.
    pub fn record_open_round(
        &mut self,
        now: i64,
        effects: &[Effect],
        claim_before: ClaimState,
        claim_after: ClaimState,
        reveal_before: RevealState,
        reveal_after: RevealState,
    ) -> Result<(), TraceError> {
        let context = self.context_ref()?.clone();
        let mut offers = Vec::new();
        let mut pairs = Vec::new();
        for effect in effects {
            if let Effect::Offer {
                user_id,
                assignment_id,
                track_code,
                due_at,
                ..
            } = effect
            {
                let person = context.participants.opaque(user_id)?.to_string();
                offers.push(json!({
                    "track": track_code,
                    "participant": person,
                    "assignment": assignment_id,
                    "due": due_at - context.origin,
                }));
                pairs.push((track_code.clone(), person));
            }
        }
        offers.sort_by(|left, right| {
            left["track"]
                .as_str()
                .cmp(&right["track"].as_str())
                .then_with(|| {
                    left["participant"]
                        .as_str()
                        .cmp(&right["participant"].as_str())
                })
        });
        pairs.sort();
        let time = now - context.origin;
        let event = context.event_id.clone();
        let claim = self
            .claim
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the claim trace is missing".to_string()))?;
        claim.push(
            &event,
            time,
            "OpenRound",
            "host".to_string(),
            None,
            None,
            json!({ "offers": offers }),
            claim_before,
            claim_after,
        );
        let reveal = self
            .reveal
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
        reveal.push(
            &event,
            time,
            "OpenRound",
            "host".to_string(),
            None,
            None,
            json!({ "pairs": pairs }),
            reveal_before,
            reveal_after,
        );
        Ok(())
    }

    pub fn record_seal(&mut self, db: &Db, now: i64) -> Result<(), TraceError> {
        let context = self.context_ref()?.clone();
        let before = self
            .schedule
            .as_ref()
            .ok_or_else(|| TraceError::Trace("the schedule trace is missing".to_string()))?
            .current()
            .clone();
        let after = self.schedule_state(db)?;
        let schedule = self
            .schedule
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the schedule trace is missing".to_string()))?;
        schedule.push(
            &context.event_id,
            now - context.origin,
            "Seal",
            "host".to_string(),
            None,
            None,
            json!({}),
            before,
            after,
        );
        Ok(())
    }

    pub fn record_complete_plan(&mut self, db: &Db, now: i64) -> Result<(), TraceError> {
        let context = self.context_ref()?.clone();
        let before = self.reveal_state(db, now)?;
        self.flags.plan_complete = true;
        let after = self.reveal_state(db, now)?;
        let reveal = self
            .reveal
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
        reveal.push(
            &context.event_id,
            now - context.origin,
            "CompletePlan",
            "host".to_string(),
            None,
            None,
            json!({}),
            before,
            after,
        );
        Ok(())
    }

    pub fn record_verify_commitment(&mut self, db: &Db, now: i64) -> Result<(), TraceError> {
        let context = self.context_ref()?.clone();
        let before = self.reveal_state(db, now)?;
        self.flags.commitment_verified = true;
        let after = self.reveal_state(db, now)?;
        let reveal = self
            .reveal
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
        reveal.push(
            &context.event_id,
            now - context.origin,
            "VerifyCommitment",
            "host".to_string(),
            None,
            None,
            json!({}),
            before,
            after,
        );
        Ok(())
    }

    /// Record the host press and the publish as two model steps.
    ///
    /// The engine publishes in one call. The trace splits the call into the
    /// one-shot host command and the atomic publish, exactly as
    /// `SwapReveal.tla` models them.
    pub fn record_reveal_steps(
        &mut self,
        db: &Db,
        now: i64,
        outcome: &RevealOutcome,
    ) -> Result<(), TraceError> {
        let context = self.context_ref()?.clone();
        let before = self
            .reveal
            .as_ref()
            .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?
            .current()
            .clone();
        let mut press = before.clone();
        press.host_action = true;
        press.host_command = true;
        press.host_eligible =
            press.active.is_empty() && press.plan_complete && press.commitment_verified;
        self.flags.host_action = true;
        self.flags.host_command = true;
        self.flags.host_eligible = press.host_eligible;
        let time = now - context.origin;
        {
            let reveal = self
                .reveal
                .as_mut()
                .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
            reveal.push(
                &context.event_id,
                time,
                "HostPress",
                "host".to_string(),
                None,
                None,
                json!({ "eligible": press.host_eligible }),
                before,
                press.clone(),
            );
        }

        self.flags.host_command = false;
        let after = self.reveal_state(db, now)?;
        let facts = actual_facts(&context, outcome)?;
        let reveal = self
            .reveal
            .as_mut()
            .ok_or_else(|| TraceError::Trace("the reveal trace is missing".to_string()))?;
        reveal.push(
            &context.event_id,
            time,
            "Publish",
            "host".to_string(),
            None,
            None,
            json!({ "facts": facts }),
            press,
            after,
        );
        Ok(())
    }
}

fn phase_for(status: AssignmentStatus) -> &'static str {
    match status {
        AssignmentStatus::Offered => "offered",
        AssignmentStatus::Claimed | AssignmentStatus::Overdue => "claimed",
        AssignmentStatus::Submitted | AssignmentStatus::SkippedAfterClaim => "done",
        AssignmentStatus::SkippedBeforeClaim
        | AssignmentStatus::Expired
        | AssignmentStatus::Revoked
        | AssignmentStatus::Superseded => "idle",
    }
}

fn phase_rank(phase: &str) -> u8 {
    match phase {
        "idle" => 0,
        "offered" => 1,
        "claimed" => 2,
        "done" => 3,
        _ => 0,
    }
}

fn actual_facts(context: &TraceContext, outcome: &RevealOutcome) -> Result<Vec<Fact>, TraceError> {
    let mut facts = BTreeSet::new();
    for track in &outcome.tracks {
        facts.insert(Fact {
            kind: "owner".to_string(),
            track: track.track_code.clone(),
            who: context.participants.opaque(&track.seed_owner)?.to_string(),
        });
        if track.title.is_some() {
            facts.insert(Fact {
                kind: "title".to_string(),
                track: track.track_code.clone(),
                who: NO_ONE.to_string(),
            });
        }
        for comment in &track.comments {
            facts.insert(Fact {
                kind: "comments".to_string(),
                track: track.track_code.clone(),
                who: context
                    .participants
                    .opaque(&comment.participant_id)?
                    .to_string(),
            });
        }
        for entry in &track.entries {
            let who = context
                .participants
                .opaque(&entry.participant_id)?
                .to_string();
            if who != context.owner[&track.track_code] {
                facts.insert(Fact {
                    kind: "assignment".to_string(),
                    track: track.track_code.clone(),
                    who,
                });
            }
        }
    }
    Ok(facts.into_iter().collect())
}

/// Read the plan settings that the engine resolved.
pub fn resolved_plan_settings(db: &Db, event_id: &str) -> Result<(EventSettings, u32), TraceError> {
    let plan = PlanRepo::latest(db.conn(), event_id)?
        .ok_or_else(|| TraceError::Trace("the plan is missing".to_string()))?;
    let settings: EventSettings = serde_json::from_str(&plan.settings_json)?;
    Ok((settings, plan.rounds))
}

/// A small canary set for the trace privacy test. It is not a complete PII
/// scanner. The test also scans identity-bearing fields for numeric snowflakes.
pub const FORBIDDEN_TRACE_FRAGMENTS: [&str; 8] = [
    "Person ",
    "user-",
    "Europe/",
    "http",
    "/home/",
    ".it",
    "cdn.discordapp.com",
    "C:\\",
];
