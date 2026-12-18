//! Fill-ins for a stranded classic track: the eligible people, the host
//! appointment, and the due time of a fill-in offer.

use std::collections::{HashMap, HashSet};

use swap_core::{
    AssignmentStatus, EventState, Membership, Readiness, Role, RoundStatus, TrackState,
};
use swap_db::{
    AssignmentRecord, AssignmentRepo, AuditRepo, Connection, Db, ExpiredPairRepo,
    ParticipantRecord, ParticipantRepo, PlanRepo, RoundRepo, SeenRepo, TrackRecord, TrackRepo,
};

use crate::delivery::enqueue_effect;
use crate::effects::Effect;
use crate::engine::{
    EngineError, begin, commit, insert_offer, load_event, move_track, parse_settings,
    require_open_event, require_state,
};
use crate::ids::assignment_id;

/// D-050 tiers. Tier 1 is a dedicated fill-in. Tier 2 is a seeded
/// participant who takes an extra turn when no tier-1 person is eligible.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum FillInTier {
    Volunteer,
    ExtraTurn,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillInCandidate {
    pub tier: FillInTier,
    /// Submitted edits so far, in all roles.
    pub edits: usize,
    pub participant_id: String,
    pub display_name: String,
    pub seen: usize,
    pub cap: u32,
}

/// One person who cannot take the slot now, with the reason. The host sees
/// the full roster so an empty candidate list has an explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillInIneligible {
    pub participant_id: String,
    pub display_name: String,
    pub seen: usize,
    pub cap: u32,
    pub edits: usize,
    pub reason: &'static str,
}

/// Every active person for one stranded slot: who can take it, in rank order,
/// and who cannot, with the reason. `passable` says whether the host can pass
/// the track unchanged from here (MSW-243), so the review offers no dead end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillInReview {
    pub candidates: Vec<FillInCandidate>,
    pub ineligible: Vec<FillInIneligible>,
    pub passable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FillInOutcome {
    pub assignment_id: String,
    pub track_code: String,
    pub due_at: i64,
}

/// One stranded slot: a track in one classic round, with the facts that
/// decide who can take it (D-050).
pub(crate) struct Slot {
    event_id: String,
    track: TrackRecord,
    /// The seeded participants that the current plan gives this track in
    /// any round.
    planned: HashSet<String>,
    /// The people who submitted their own planned turn in this round.
    finished_turn: HashSet<String>,
    /// The people who already took a tier-2 fill-in turn in this round
    /// (D-063). A pre-claim skip does not count.
    extra_turn_taken: HashSet<String>,
    active: HashSet<String>,
    edits: HashMap<String, usize>,
}

impl Slot {
    pub(crate) fn load(
        conn: &Connection,
        event_id: &str,
        track_code: &str,
        index: u32,
    ) -> Result<Self, EngineError> {
        let track = TrackRepo::get(conn, event_id, track_code)?
            .ok_or_else(|| EngineError::TrackNotFound(track_code.to_string()))?;
        let planned = match PlanRepo::latest(conn, event_id)? {
            Some(plan) => PlanRepo::list_assignments(conn, event_id, plan.version)?
                .into_iter()
                .filter(|row| row.track_code == track_code)
                .map(|row| row.participant_id)
                .collect(),
            None => HashSet::new(),
        };
        let assignments = AssignmentRepo::list_for_event(conn, event_id)?;
        let mut finished_turn = HashSet::new();
        let mut extra_turn_taken = HashSet::new();
        let mut active = HashSet::new();
        let mut edits: HashMap<String, usize> = HashMap::new();
        for assignment in &assignments {
            let in_round = assignment.round == index;
            let fill_in = in_round && is_fill_in_turn(event_id, assignment);
            match assignment.status {
                AssignmentStatus::Submitted => {
                    *edits.entry(assignment.participant_id.clone()).or_default() += 1;
                    if in_round {
                        if fill_in {
                            extra_turn_taken.insert(assignment.participant_id.clone());
                        } else {
                            finished_turn.insert(assignment.participant_id.clone());
                        }
                    }
                }
                AssignmentStatus::Claimed => {
                    active.insert(assignment.participant_id.clone());
                    if fill_in {
                        extra_turn_taken.insert(assignment.participant_id.clone());
                    }
                }
                AssignmentStatus::SkippedAfterClaim if fill_in => {
                    extra_turn_taken.insert(assignment.participant_id.clone());
                }
                AssignmentStatus::Offered | AssignmentStatus::Overdue => {
                    active.insert(assignment.participant_id.clone());
                }
                _ => {}
            }
        }
        Ok(Self {
            event_id: event_id.to_string(),
            track,
            planned,
            finished_turn,
            extra_turn_taken,
            active,
            edits,
        })
    }

    /// The tier of one person for this slot, or the reason why the person
    /// cannot take it. Both tiers need an active, ready person with no active
    /// assignment, who does not own the track and has never seen it. The bool
    /// is true when the pair comes back through the re-offer setting.
    fn tier(
        &self,
        conn: &Connection,
        participant: &ParticipantRecord,
    ) -> Result<Result<(FillInTier, bool), &'static str>, EngineError> {
        let user_id = participant.user_id.as_str();
        if participant.membership != Membership::Active {
            return Ok(Err("the person is not active"));
        }
        if participant.readiness != Readiness::Ready {
            return Ok(Err("the person is not ready"));
        }
        if crate::blocks::is_blocked(conn, &self.event_id, user_id)? {
            return Ok(Err("the person is on the block list"));
        }
        if self.active.contains(user_id) {
            return Ok(Err("the person already holds a track"));
        }
        if crate::links::owns_track(conn, &self.event_id, &self.track.code, user_id)? {
            return Ok(Err("the person owns the track"));
        }
        if crate::links::has_seen(conn, &self.event_id, &self.track.code, user_id)? {
            return Ok(Err("the person has seen the track"));
        }
        // D-118: an expired pair returns only as a last resort; `review`
        // drops it while anyone else is eligible.
        let reoffer =
            ExpiredPairRepo::get(conn, &self.event_id, &self.track.code, user_id)?.is_some();
        match participant.role {
            Role::FillIn => {
                let seen = SeenRepo::list_for_participant(conn, &self.event_id, user_id)?.len();
                if participant.max_handoffs > 0 && seen as u32 >= participant.max_handoffs {
                    return Ok(Err("the person reached the claim cap"));
                }
                Ok(Ok((FillInTier::Volunteer, reoffer)))
            }
            Role::Participant => {
                // An extra turn does not count toward the claim cap.
                if !self.finished_turn.contains(user_id) {
                    return Ok(Err(
                        "the person did not submit their own turn in this round",
                    ));
                }
                if self.extra_turn_taken.contains(user_id) {
                    return Ok(Err("the person already took a fill-in turn in this round"));
                }
                if self.planned.contains(user_id) {
                    return Ok(Err("the plan gives the person this track"));
                }
                Ok(Ok((FillInTier::ExtraTurn, reoffer)))
            }
        }
    }

    /// Every eligible person in rank order across both tiers. The chain uses
    /// this list so it can fall from tier 1 to tier 2 inside one offer budget
    /// (D-064). Inside a tier: a person who stepped in first (D-123), fewest
    /// expired offers (D-117), fewest edits, then a stable hash. Under the
    /// last-resort rule, an expired pair shows only when no person without an
    /// expired pair is eligible.
    pub(crate) fn ranked(&self, conn: &Connection) -> Result<Vec<FillInCandidate>, EngineError> {
        Ok(self.review(conn)?.candidates)
    }

    /// Every person with the eligibility verdict. Eligible people are ranked
    /// across both tiers. Ineligible people are alphabetical for a stable list.
    pub(crate) fn review(&self, conn: &Connection) -> Result<FillInReview, EngineError> {
        let mut candidates = Vec::new();
        let mut ineligible = Vec::new();
        for participant in ParticipantRepo::list_for_event(conn, &self.event_id)? {
            let seen =
                SeenRepo::list_for_participant(conn, &self.event_id, &participant.user_id)?.len();
            let edits = self.edits.get(&participant.user_id).copied().unwrap_or(0);
            match self.tier(conn, &participant)? {
                Ok((tier, reoffer)) => candidates.push((
                    FillInCandidate {
                        tier,
                        edits,
                        participant_id: participant.user_id,
                        display_name: participant.display_name,
                        seen,
                        cap: participant.max_handoffs,
                    },
                    reoffer,
                )),
                Err(reason) => ineligible.push(FillInIneligible {
                    edits,
                    participant_id: participant.user_id,
                    display_name: participant.display_name,
                    seen,
                    cap: participant.max_handoffs,
                    reason,
                }),
            }
        }
        if candidates.iter().any(|(_, reoffer)| !reoffer) {
            candidates.retain(|(_, reoffer)| !reoffer);
        }
        // D-123: a person who pressed Step in ranks first inside the tier.
        let stepped_in: HashSet<String> = candidates
            .iter()
            .map(|(candidate, _)| candidate.participant_id.clone())
            .filter(|id| ParticipantRepo::step_in(conn, &self.event_id, id).unwrap_or(false))
            .collect();
        // D-117: an expired offer only lowers the person in this ranking.
        let expiries: HashMap<String, u32> =
            swap_db::ExpiryStateRepo::list_for_event(conn, &self.event_id)?
                .into_iter()
                .map(|state| (state.participant_id, state.expiries))
                .collect();
        candidates.sort_by_cached_key(|(candidate, _)| {
            (
                candidate.tier,
                !stepped_in.contains(&candidate.participant_id),
                expiries
                    .get(&candidate.participant_id)
                    .copied()
                    .unwrap_or(0),
                candidate.edits,
                swap_files::sha256_hex(
                    format!(
                        "fill-in-rank:{}:{}:{}",
                        self.event_id, self.track.code, candidate.participant_id
                    )
                    .as_bytes(),
                ),
            )
        });
        ineligible.sort_by(|left, right| {
            left.display_name
                .cmp(&right.display_name)
                .then_with(|| left.participant_id.cmp(&right.participant_id))
        });
        Ok(FillInReview {
            candidates: candidates
                .into_iter()
                .map(|(candidate, _)| candidate)
                .collect(),
            ineligible,
            passable: false,
        })
    }

    /// The eligible people in rank order. Tier 2 shows only when no tier-1
    /// person is eligible.
    pub(crate) fn candidates(
        &self,
        conn: &Connection,
    ) -> Result<Vec<FillInCandidate>, EngineError> {
        let mut candidates = self.ranked(conn)?;
        let best = candidates.iter().map(|candidate| candidate.tier).min();
        candidates.retain(|candidate| Some(candidate.tier) == best);
        Ok(candidates)
    }
}

/// A planned turn has the id `assignment_id(event, round, track)`. Any other
/// assignment is a fill-in turn.
pub(crate) fn is_fill_in_turn(event_id: &str, assignment: &AssignmentRecord) -> bool {
    assignment.id != assignment_id(event_id, assignment.round, &assignment.track_code)
}

pub(crate) fn open_round_deadline(
    conn: &Connection,
    event_id: &str,
    round_no: u32,
) -> Result<i64, EngineError> {
    // A queue has no exchange-round rows. The fill-in deadline follows the
    // edit window, and 0 lets the default due time do that.
    if swap_db::EventRepo::get(conn, event_id)?.is_some_and(|event| {
        parse_settings(&event).is_ok_and(|settings| settings.mode == crate::settings::Mode::Queue)
    }) {
        return Ok(0);
    }
    let round = RoundRepo::get(conn, event_id, round_no)?
        .ok_or(EngineError::RoundNotOpen { round: round_no })?;
    if round.status != RoundStatus::Open {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    round
        .deadline_at
        .ok_or(EngineError::RoundDeadlineMissing { round: round_no })
}

/// The default fill-in due time: the later of the round deadline and the
/// fill-in window from now.
pub(crate) fn default_due_at(round_deadline: i64, fill_in_window_secs: i64, now: i64) -> i64 {
    round_deadline.max(now + fill_in_window_secs)
}

/// True when no active person can take this stranded track in this round.
/// The next round and the reveal use it to pass such a turn unchanged
/// (MSW-253): the host gets no dead end for a track that nobody can take.
pub(crate) fn no_fill_in_candidates(
    conn: &Connection,
    event_id: &str,
    track_code: &str,
    index: u32,
) -> Result<bool, EngineError> {
    Ok(Slot::load(conn, event_id, track_code, index)?
        .candidates(conn)?
        .is_empty())
}

/// List the people who can take a stranded track in an open round, in rank
/// order (D-050).
pub fn fill_in_candidates(
    db: &Db,
    event_id: &str,
    track_code: &str,
    round_no: u32,
    _now: i64,
) -> Result<Vec<FillInCandidate>, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "fill-in candidates")?;
    if round_no < 2 {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    open_round_deadline(db.conn(), event_id, round_no)?;
    Slot::load(db.conn(), event_id, track_code, round_no - 2)?.candidates(db.conn())
}

/// List every person with the eligibility verdict for one stranded track in an
/// open round. The host sees why an empty candidate list is empty, and whether
/// the track can be passed unchanged instead.
pub fn fill_in_review(
    db: &Db,
    event_id: &str,
    track_code: &str,
    round_no: u32,
    _now: i64,
) -> Result<FillInReview, EngineError> {
    let event = load_event(db, event_id)?;
    require_open_event(&event, "fill-in review")?;
    if round_no < 2 {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    open_round_deadline(db.conn(), event_id, round_no)?;
    let mut review =
        Slot::load(db.conn(), event_id, track_code, round_no - 2)?.review(db.conn())?;
    review.passable =
        crate::fill_in_chain::passable(db.conn(), event_id, track_code, round_no - 2)?;
    Ok(review)
}

/// True when the host can pass one cell unchanged now, so the host UI offers
/// no action that cannot succeed (MSW-243).
pub fn fill_in_passable(
    db: &Db,
    event_id: &str,
    track_code: &str,
    round_no: u32,
) -> Result<bool, EngineError> {
    let event = load_event(db, event_id)?;
    if !matches!(event.state, EventState::Active | EventState::Paused) || round_no < 2 {
        return Ok(false);
    }
    if open_round_deadline(db.conn(), event_id, round_no).is_err() {
        return Ok(false);
    }
    crate::fill_in_chain::passable(db.conn(), event_id, track_code, round_no - 2)
}

/// True when the host can appoint a fill-in for one cell now. It mirrors the
/// gates in `assign_fill_in` without loading the candidates, so the planner
/// can show or hide the cell action without a speculative offer.
pub fn fill_in_available(
    db: &Db,
    event_id: &str,
    track_code: &str,
    round_no: u32,
) -> Result<bool, EngineError> {
    let event = load_event(db, event_id)?;
    // D-125: a pause freezes manual fill-in appointment. Automatic offers
    // are frozen too, so no offer starts during the pause.
    if event.state != EventState::Active || round_no < 2 {
        return Ok(false);
    }
    if open_round_deadline(db.conn(), event_id, round_no).is_err() {
        return Ok(false);
    }
    if AssignmentRepo::list_active(db.conn(), event_id)?
        .iter()
        .any(|assignment| assignment.track_code == track_code)
    {
        return Ok(false);
    }
    Ok(ensure_stranded(db.conn(), event_id, track_code, round_no - 2).is_ok())
}

/// Assign a stranded track to one eligible person in an open round. The host
/// can set the due time; the default is the later of the round deadline and
/// the fill-in window from now. A due time in the past is refused.
pub fn assign_fill_in(
    db: &Db,
    event_id: &str,
    track_code: &str,
    round_no: u32,
    user_id: &str,
    due_at: Option<i64>,
    now: i64,
) -> Result<FillInOutcome, EngineError> {
    let event = load_event(db, event_id)?;
    require_state(&event, EventState::Active, "fill-in assignment", "active")?;
    let settings = parse_settings(&event)?;
    if round_no < 2 {
        return Err(EngineError::RoundNotOpen { round: round_no });
    }
    if due_at.is_some_and(|due_at| due_at <= now) {
        return Err(EngineError::FillInDueInPast);
    }
    if due_at.is_some_and(|due_at| due_at > now + MAX_FILL_IN_DUE_SECS) {
        return Err(EngineError::FillInDueTooFar);
    }
    let transaction = begin(db)?;
    let deadline = open_round_deadline(&transaction, event_id, round_no)?;
    let due_at =
        due_at.unwrap_or_else(|| default_due_at(deadline, settings.fill_in_window_secs, now));
    if AssignmentRepo::list_active(&transaction, event_id)?
        .iter()
        .any(|assignment| assignment.track_code == track_code)
    {
        return Err(EngineError::FillInNotEligible(
            "the track already has a person editing it".to_string(),
        ));
    }
    ensure_stranded(&transaction, event_id, track_code, round_no - 2)?;
    let participant = ParticipantRepo::get(&transaction, event_id, user_id)?
        .ok_or_else(|| EngineError::ParticipantNotFound(user_id.to_string()))?;
    let slot = Slot::load(&transaction, event_id, track_code, round_no - 2)?;
    slot.tier(&transaction, &participant)?
        .map_err(|reason| EngineError::FillInNotEligible(reason.to_string()))?;
    if !slot
        .candidates(&transaction)?
        .iter()
        .any(|candidate| candidate.participant_id == user_id)
    {
        return Err(EngineError::FillInNotEligible(
            "a dedicated fill-in is eligible for the track".to_string(),
        ));
    }
    let index = round_no - 2;
    crate::fill_in_chain::host_took_over(&transaction, event_id, track_code, index, now)?;
    let id = offer_fill_in(
        &transaction,
        event_id,
        track_code,
        index,
        user_id,
        due_at,
        due_at,
        "Host",
        now,
    )?;
    commit(transaction)?;
    Ok(FillInOutcome {
        assignment_id: id,
        track_code: track_code.to_string(),
        due_at,
    })
}

/// The longest due time that the host can set for a fill-in, in seconds. It
/// matches the longest fill-in window (14 days).
pub const MAX_FILL_IN_DUE_SECS: i64 = 14 * 24 * 60 * 60;

/// Refuse a fill-in for a cell that is not stranded. The planned holder must
/// have skipped, expired, or never received the cell, and the track must not
/// already have a submitted turn in the round (MSW-084).
pub(crate) fn ensure_stranded(
    conn: &Connection,
    event_id: &str,
    track_code: &str,
    index: u32,
) -> Result<(), EngineError> {
    let rows: Vec<AssignmentRecord> = AssignmentRepo::list_for_event(conn, event_id)?
        .into_iter()
        .filter(|assignment| assignment.round == index && assignment.track_code == track_code)
        .collect();
    if rows
        .iter()
        .any(|assignment| assignment.status == AssignmentStatus::Submitted)
    {
        return Err(EngineError::FillInNotEligible(
            "the track already has a submitted turn in this round".to_string(),
        ));
    }
    let planned_holder = match PlanRepo::latest(conn, event_id)? {
        Some(plan) => PlanRepo::list_assignments(conn, event_id, plan.version)?
            .into_iter()
            .find(|row| row.round == index && row.track_code == track_code)
            .map(|row| row.participant_id),
        None => None,
    };
    let Some(holder) = planned_holder else {
        return Ok(());
    };
    if rows.is_empty() {
        // The planned turn became a gap: the person left before the round.
        return Ok(());
    }
    let latest = rows
        .iter()
        .filter(|assignment| assignment.participant_id == holder)
        .max_by_key(|assignment| (assignment.offered_at, assignment.created_at));
    match latest.map(|assignment| assignment.status) {
        Some(AssignmentStatus::SkippedBeforeClaim)
        | Some(AssignmentStatus::SkippedAfterClaim)
        | Some(AssignmentStatus::Expired)
        | Some(AssignmentStatus::Revoked)
        | Some(AssignmentStatus::Superseded) => Ok(()),
        Some(_) => Err(EngineError::FillInNotEligible(
            "the planned turn already has a person".to_string(),
        )),
        None => Ok(()),
    }
}

/// Insert one fill-in offer and queue its DM in the caller's transaction.
/// The caller checks eligibility first; the offer guard refuses a seen pair.
/// `due_at` is the edit due time and `claim_deadline_at` is the last instant
/// when the person can claim (D-069). The caller passes the same value when
/// the host sets the due time.
#[allow(clippy::too_many_arguments)]
pub(crate) fn offer_fill_in(
    conn: &Connection,
    event_id: &str,
    track_code: &str,
    index: u32,
    user_id: &str,
    due_at: i64,
    claim_deadline_at: i64,
    actor: &str,
    now: i64,
) -> Result<String, EngineError> {
    let id = format!(
        "{}-{}",
        assignment_id(event_id, index, track_code),
        &swap_files::sha256_hex(format!("fill-in:{event_id}:{user_id}:{now}").as_bytes())[..8]
    );
    insert_offer(
        conn,
        &AssignmentRecord {
            id: id.clone(),
            event_id: event_id.to_string(),
            track_code: track_code.to_string(),
            participant_id: user_id.to_string(),
            round: index,
            status: AssignmentStatus::Offered,
            offered_at: now,
            claimed_at: None,
            due_at: Some(due_at),
            submitted_at: None,
            created_at: now,
            updated_at: now,
            extension_secs: 0,
            claim_deadline_at: Some(claim_deadline_at),
            late_by_host: false,
        },
    )?;
    move_track(conn, event_id, track_code, TrackState::Offered)?;
    let effect = Effect::Offer {
        user_id: user_id.to_string(),
        event_id: event_id.to_string(),
        assignment_id: id.clone(),
        track_code: track_code.to_string(),
        due_at: claim_deadline_at,
        claim_window_secs: (claim_deadline_at - now).max(1),
    };
    enqueue_effect(conn, event_id, &effect, now)?;
    AuditRepo::insert(
        conn,
        event_id,
        now,
        actor,
        "Fill-in offered",
        Some(track_code),
        &serde_json::json!({
            "round": index + 2,
            "participantId": user_id,
            "dueAt": due_at,
        })
        .to_string(),
    )?;
    Ok(id)
}

/// One active fill-in offer or turn. The next classic round waits on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingFillIn {
    pub assignment_id: String,
    pub track_code: String,
    pub round_no: u32,
    pub participant_id: String,
    pub status: AssignmentStatus,
    pub due_at: Option<i64>,
}

/// A planned classic offer has the id `assignment_id(event, round, track)`.
/// Every other active assignment in a classic round is a fill-in.
pub fn waiting_fill_ins(
    conn: &Connection,
    event_id: &str,
) -> Result<Vec<WaitingFillIn>, EngineError> {
    Ok(AssignmentRepo::list_active(conn, event_id)?
        .into_iter()
        .filter(|assignment| is_fill_in_turn(event_id, assignment))
        .map(|assignment| WaitingFillIn {
            round_no: assignment.round + 2,
            assignment_id: assignment.id,
            track_code: assignment.track_code,
            participant_id: assignment.participant_id,
            status: assignment.status,
            due_at: assignment.due_at,
        })
        .collect())
}

/// Turn the Step in opt-in on or off for one person (D-123) and return the
/// new state. A person who stepped in ranks first for fill-ins inside the
/// tier; pressing again undoes it. Only a person in the event can step in.
pub fn toggle_step_in(
    db: &Db,
    event_id: &str,
    user_id: &str,
    now: i64,
) -> Result<bool, EngineError> {
    let transaction = begin(db)?;
    let in_event = ParticipantRepo::get(&transaction, event_id, user_id)?
        .is_some_and(|person| !matches!(person.membership, Membership::Left | Membership::Removed));
    if !in_event {
        return Err(EngineError::ParticipantNotFound(user_id.to_string()));
    }
    let next = !ParticipantRepo::step_in(&transaction, event_id, user_id)?;
    if !ParticipantRepo::set_step_in(&transaction, event_id, user_id, next)? {
        return Err(EngineError::ParticipantNotFound(user_id.to_string()));
    }
    AuditRepo::insert(
        &transaction,
        event_id,
        now,
        "Participant",
        if next { "Stepped in" } else { "Step in undone" },
        None,
        &serde_json::json!({ "participantId": user_id }).to_string(),
    )?;
    commit(transaction)?;
    Ok(next)
}
