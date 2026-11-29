//! Rust port of the verified flat certificate verifier (MSW-107).
//!
//! `check_flat_certificate` is a line-by-line transcription of the Verus
//! function of the same name in `verus/flat_plan_check.rs`, without the proof
//! annotations. Verus proves that the Verus function returns `true` only for
//! `cert_ok`. `verus/conformance.sh` compares this port and the Verus build on
//! the certificate corpus. Keep the two functions in the same order.

use crate::{HallCertificate, MAX_ASSIGNMENTS, MAX_PEOPLE, MAX_ROUNDS, MAX_TRACKS, PlanInput};

/// The total number of assignments in the flat model.
pub const MAX_TOTAL: usize = MAX_ROUNDS * MAX_ASSIGNMENTS;

/// The flat plan of the verified core: one assignment list and round slices.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FlatPlan {
    pub active_people: [u16; MAX_PEOPLE],
    pub active_people_len: usize,
    pub active_tracks: [u16; MAX_TRACKS],
    pub active_tracks_len: usize,
    pub owners: [u16; MAX_TRACKS],
    pub round_starts: [usize; MAX_ROUNDS],
    pub round_lens: [usize; MAX_ROUNDS],
    pub rounds_len: usize,
    pub participants: [u16; MAX_TOTAL],
    pub tracks: [u16; MAX_TOTAL],
    pub assignments_len: usize,
}

/// Flatten a round plan. The caller checks the round capacity first.
pub fn flatten(input: &PlanInput) -> FlatPlan {
    let mut flat = FlatPlan {
        active_people: input.active_people,
        active_people_len: input.active_people_len,
        active_tracks: input.active_tracks,
        active_tracks_len: input.active_tracks_len,
        owners: input.owners,
        round_starts: [0; MAX_ROUNDS],
        round_lens: [0; MAX_ROUNDS],
        rounds_len: input.rounds_len.min(MAX_ROUNDS),
        participants: [0; MAX_TOTAL],
        tracks: [0; MAX_TOTAL],
        assignments_len: 0,
    };
    let mut position = 0;
    for round in 0..flat.rounds_len {
        let len = input.rounds[round].len.min(MAX_ASSIGNMENTS);
        flat.round_starts[round] = position;
        flat.round_lens[round] = len;
        for assignment in &input.rounds[round].assignments[..len] {
            flat.participants[position] = assignment.participant;
            flat.tracks[position] = assignment.track;
            position += 1;
        }
    }
    flat.assignments_len = position;
    flat
}

fn capacity_ok(input: &FlatPlan) -> bool {
    if input.active_people_len > MAX_PEOPLE
        || input.active_tracks_len > MAX_TRACKS
        || input.rounds_len > MAX_ROUNDS
        || input.assignments_len > MAX_TOTAL
    {
        return false;
    }
    for r in 0..input.rounds_len {
        let start = input.round_starts[r];
        let len = input.round_lens[r];
        if start >= MAX_TOTAL || len > MAX_ASSIGNMENTS || start + len > input.assignments_len {
            return false;
        }
        if r == 0 {
            if start != 0 {
                return false;
            }
        } else if start != input.round_starts[r - 1] + input.round_lens[r - 1] {
            return false;
        }
    }
    if input.rounds_len > 0 {
        let last = input.rounds_len - 1;
        input.round_starts[last] + input.round_lens[last] == input.assignments_len
    } else {
        input.assignments_len == 0
    }
}

fn people_in_range(input: &FlatPlan) -> bool {
    input.active_people[..input.active_people_len]
        .iter()
        .all(|&p| (p as usize) < MAX_PEOPLE)
}

fn tracks_in_range(input: &FlatPlan) -> bool {
    input.active_tracks[..input.active_tracks_len]
        .iter()
        .all(|&t| (t as usize) < MAX_TRACKS)
}

fn distinct(values: &[u16]) -> bool {
    let mut seen: Vec<u16> = Vec::new();
    for &value in values {
        if seen.contains(&value) {
            return false;
        }
        seen.push(value);
    }
    true
}

fn contains_person(input: &FlatPlan, p: u16) -> bool {
    input.active_people[..input.active_people_len].contains(&p)
}

fn contains_track(input: &FlatPlan, t: u16) -> bool {
    input.active_tracks[..input.active_tracks_len].contains(&t)
}

fn seen_before_pos(input: &FlatPlan, pos: usize, p: u16, t: u16) -> bool {
    (0..pos).any(|i| input.participants[i] == p && input.tracks[i] == t)
}

fn cert_has_neighbor(cert: &HallCertificate, p: u16) -> bool {
    cert.neighbors[..cert.neighbors_len].contains(&p)
}

/// The port of the verified `check_flat_certificate`.
pub fn check_flat_certificate(input: &FlatPlan, cert: &HallCertificate) -> bool {
    if !capacity_ok(input) {
        return false;
    }
    if cert.tracks_len > MAX_TRACKS
        || cert.neighbors_len > MAX_PEOPLE
        || cert.round > input.rounds_len
    {
        return false;
    }
    if !people_in_range(input) || !tracks_in_range(input) {
        return false;
    }
    if cert.tracks_len == 0 {
        return false;
    }
    if !distinct(&cert.tracks[..cert.tracks_len])
        || !distinct(&cert.neighbors[..cert.neighbors_len])
    {
        return false;
    }
    for &t in &cert.tracks[..cert.tracks_len] {
        if t as usize >= MAX_TRACKS || !contains_track(input, t) {
            return false;
        }
    }
    for &p in &cert.neighbors[..cert.neighbors_len] {
        if p as usize >= MAX_PEOPLE || !contains_person(input, p) {
            return false;
        }
    }
    // The seen history ends where the certificate round starts.
    let start = if cert.round < input.rounds_len {
        input.round_starts[cert.round]
    } else {
        input.assignments_len
    };
    for &t in &cert.tracks[..cert.tracks_len] {
        let owner = input.owners[t as usize];
        for &p in &input.active_people[..input.active_people_len] {
            if p != owner && !seen_before_pos(input, start, p, t) && !cert_has_neighbor(cert, p) {
                return false;
            }
        }
    }
    cert.neighbors_len < cert.tracks_len
}
