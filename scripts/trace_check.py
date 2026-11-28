#!/usr/bin/env python3
"""Replay NDJSON engine traces against the TLA+ action rules (MSW-106).

The checker is a hand transcription of the action predicates in
`specs/tla/SwapClaim.tla`, `specs/tla/SwapSchedule.tla`, and
`specs/tla/SwapReveal.tla`. TLC checks the models. This checker checks that a
real engine trace is one legal behaviour of the same rules:

  * every implementation action is enabled in the current model state;
  * the recorded next state equals the model's next state;
  * every invariant holds after every step.

A failure prints the first divergent step, the trace line, the expected and
actual value, and a prefix replay command.

Usage:
  python3 scripts/trace_check.py specs/tla/traces/*.ndjson
  python3 scripts/trace_check.py --trace FILE --until N
  python3 scripts/trace_check.py --selftest
  python3 scripts/trace_check.py --coverage specs/tla/traces/*.ndjson
"""

from __future__ import annotations

import argparse
import copy
import json
import re
import sys
import tempfile
from dataclasses import dataclass
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
GOLDEN_DIR = ROOT / "specs" / "tla" / "traces"
DEFAULT_TRACES = sorted(GOLDEN_DIR.glob("*.ndjson"))

CLAIM_ACTIONS = {"OpenRound", "Claim", "Submit", "Expire", "SkipBefore", "SkipAfter"}
SCHEDULE_ACTIONS = {"AssignPlan", "Seal"}
REVEAL_ACTIONS = {
    "OpenRound",
    "Resolve",
    "CompletePlan",
    "VerifyCommitment",
    "HostPress",
    "Publish",
}
EXPECTED_COVERAGE = {
    "SwapClaim": CLAIM_ACTIONS,
    "SwapSchedule": SCHEDULE_ACTIONS,
    "SwapReveal": REVEAL_ACTIONS,
}


class TraceError(Exception):
    def __init__(
        self,
        step: int | None,
        line: int | None,
        reason: str,
        message: str,
        expected=None,
        actual=None,
        path: str = "",
    ):
        super().__init__(message)
        self.step = step
        self.line = line
        self.reason = reason
        self.message = message
        self.expected = expected
        self.actual = actual
        self.path = path


class NotEnabled(TraceError):
    def __init__(self, message: str):
        super().__init__(None, None, "enabled", message)


class InvariantViolation(TraceError):
    def __init__(self, name: str, message: str, expected=None, actual=None):
        super().__init__(None, None, "invariant", f"{name}: {message}", expected, actual)


@dataclass
class ReplayResult:
    trace: Path
    model: str
    steps: int


def first_diff(expected, actual, path="") -> tuple[str, object, object] | None:
    if type(expected) is not type(actual):
        return (path or "$", expected, actual)
    if isinstance(expected, dict):
        for key in sorted(set(expected) | set(actual)):
            if key not in expected:
                return (f"{path}.{key}", "<missing>", actual[key])
            if key not in actual:
                return (f"{path}.{key}", expected[key], "<missing>")
            found = first_diff(expected[key], actual[key], f"{path}.{key}")
            if found:
                return found
        return None
    if isinstance(expected, list):
        if len(expected) != len(actual):
            return (f"{path}.length", len(expected), len(actual))
        for index, (left, right) in enumerate(zip(expected, actual)):
            found = first_diff(left, right, f"{path}[{index}]")
            if found:
                return found
        return None
    if expected != actual:
        return (path or "$", expected, actual)
    return None


def require(condition, message):
    if not condition:
        raise NotEnabled(message)


def check_continuity(state, before, step):
    found = first_diff(state, before)
    if found:
        path, expected, actual = found
        raise TraceError(
            step,
            None,
            "continuity",
            f"the recorded before state does not match the model state at {path}",
            expected,
            actual,
            path,
        )


def check_next_state(predicted, after, step):
    found = first_diff(predicted, after)
    if found:
        path, expected, actual = found
        raise TraceError(
            step,
            None,
            "next-state",
            f"the recorded after state does not match the model next state at {path}",
            expected,
            actual,
            path,
        )


class ClaimModel:
    """SwapClaim.tla."""

    model = "SwapClaim"

    def __init__(self, header, mutant=None):
        self.header = header
        self.mutant = mutant
        self.participants = header["participants"]
        self.tracks = header["tracks"]
        self.owner = header["owner"]
        self.no_one = header["no_one"]
        self.claim_window = header["claim_window_secs"]
        self.max_time = 0
        require(len(self.participants) > 0, "the model needs participants")
        require(len(self.tracks) > 0, "the model needs tracks")
        require(self.no_one not in self.participants, "no_one is a participant")
        require(set(self.owner) == set(self.tracks), "owner must cover every track")
        require(
            all(person in self.participants for person in self.owner.values()),
            "every owner must be a participant",
        )
        require(self.claim_window >= 0, "the claim window must not be negative")

    def init(self):
        return {
            "phase": {
                track: {person: "idle" for person in self.participants}
                for track in self.tracks
            },
            "seen": [],
            "banned": [],
            "holder": {track: self.no_one for track in self.tracks},
            "due": {
                track: {person: 0 for person in self.participants}
                for track in self.tracks
            },
            "now": 0,
        }

    def advance(self, state, time, step):
        # Tick changes only `now`; every other model variable keeps its value.
        # An invariant that holds before the ticks still holds after them, so
        # the checker checks the Tick bound here and the invariants after the
        # next recorded action.
        if time < state["now"]:
            raise TraceError(step, None, "time", "the trace time went backwards", state["now"], time)
        while state["now"] < time:
            if state["now"] >= self.max_time:
                raise NotEnabled("Tick is not enabled at MaxTime")
            state["now"] += 1

    def apply(self, state, step):
        action = step["action"]
        params = step["params"]
        if action == "OpenRound":
            require(isinstance(params.get("offers"), list), "OpenRound needs offers")
            for offer in params["offers"]:
                self.offer(state, offer)
            return state
        track = step.get("track")
        person = params.get("participant")
        if action == "Claim":
            self.claim(state, track, person)
        elif action == "Expire":
            self.expire(state, track, person)
        elif action == "SkipBefore":
            self.skip_before(state, track, person)
        elif action == "Submit":
            self.submit(state, track, person)
        elif action == "SkipAfter":
            self.skip_after(state, track, person)
        else:
            raise NotEnabled(f"unknown SwapClaim action {action}")
        return state

    def _pair(self, state, track, person):
        require(track in self.tracks, f"unknown track {track}")
        require(person in self.participants, f"unknown participant {person}")
        return state["phase"][track][person]

    def offer(self, state, offer):
        track = offer["track"]
        person = offer["participant"]
        require(track in self.tracks, f"unknown track {track}")
        require(person in self.participants, f"unknown participant {person}")
        phase = state["phase"][track][person]
        require(phase == "idle", f"{track}/{person} is {phase}, not idle")
        require(state["holder"][track] == self.no_one, f"{track} has a holder")
        require(person != self.owner[track], f"{person} owns {track}")
        require(
            all(state["phase"][track][other] != "offered" for other in self.participants),
            f"{track} already has an open offer",
        )
        require(
            all(state["phase"][other][person] != "offered" for other in self.tracks),
            f"{person} already has an open offer",
        )
        require(
            all(state["holder"][other] != person for other in self.tracks),
            f"{person} already holds a track",
        )
        pair = [track, person]
        require(pair not in state["seen"], f"{track}/{person} is in seen")
        require(pair not in state["banned"], f"{track}/{person} is banned")
        expected_due = state["now"] + self.claim_window
        if self.mutant == "claim-window":
            expected_due += 1
        else:
            require(
                offer.get("due") == expected_due,
                f"the engine due {offer.get('due')} is not the model due {expected_due}",
            )
        state["phase"][track][person] = "offered"
        state["due"][track][person] = expected_due

    def claim(self, state, track, person):
        phase = self._pair(state, track, person)
        require(phase == "offered", f"{track}/{person} is {phase}, not offered")
        require(state["holder"][track] == self.no_one, f"{track} has a holder")
        require(
            state["now"] <= state["due"][track][person],
            f"the claim at {state['now']} is after due {state['due'][track][person]}",
        )
        state["phase"][track][person] = "claimed"
        pair = [track, person]
        if pair not in state["seen"]:
            state["seen"].append(pair)
            state["seen"].sort()
        state["holder"][track] = person

    def expire(self, state, track, person):
        phase = self._pair(state, track, person)
        require(phase == "offered", f"{track}/{person} is {phase}, not offered")
        require(
            state["now"] >= state["due"][track][person],
            f"the expiry at {state['now']} is before due {state['due'][track][person]}",
        )
        state["phase"][track][person] = "idle"
        pair = [track, person]
        if pair not in state["banned"]:
            state["banned"].append(pair)
            state["banned"].sort()

    def skip_before(self, state, track, person):
        phase = self._pair(state, track, person)
        require(phase == "offered", f"{track}/{person} is {phase}, not offered")
        state["phase"][track][person] = "idle"

    def submit(self, state, track, person):
        phase = self._pair(state, track, person)
        require(phase == "claimed", f"{track}/{person} is {phase}, not claimed")
        state["phase"][track][person] = "done"
        state["holder"][track] = self.no_one

    def skip_after(self, state, track, person):
        phase = self._pair(state, track, person)
        require(phase == "claimed", f"{track}/{person} is {phase}, not claimed")
        state["phase"][track][person] = "done"
        state["holder"][track] = self.no_one

    def check_invariants(self, state):
        for track in self.tracks:
            for person in self.participants:
                phase = state["phase"][track][person]
                if phase not in {"idle", "offered", "claimed", "done"}:
                    raise InvariantViolation("TypeOK", f"{track}/{person} has phase {phase}")
                if state["due"][track][person] < 0:
                    raise InvariantViolation("TypeOK", f"{track}/{person} has a negative due")
            if state["holder"][track] not in set(self.participants) | {self.no_one}:
                raise InvariantViolation("TypeOK", f"{track} has holder {state['holder'][track]}")
        for pair in state["seen"] + state["banned"]:
            if pair[0] not in self.tracks or pair[1] not in self.participants:
                raise InvariantViolation("TypeOK", f"the pair {pair} is outside the model")
        for pair in state["seen"]:
            track, person = pair
            if state["phase"][track][person] not in {"claimed", "done"}:
                raise InvariantViolation(
                    "NoRepeat",
                    f"seen pair {track}/{person} has phase {state['phase'][track][person]}",
                )
        for track in self.tracks:
            holder = state["holder"][track]
            if holder != self.no_one and holder == self.owner[track]:
                raise InvariantViolation("NoOwnTrack", f"{holder} holds their own track {track}")
        for pair in state["banned"]:
            track, person = pair
            if state["phase"][track][person] == "offered":
                raise InvariantViolation(
                    "NoExpiredReoffer", f"banned pair {track}/{person} is offered again"
                )
        for track in self.tracks:
            for person in self.participants:
                if state["phase"][track][person] == "offered" and person == self.owner[track]:
                    raise InvariantViolation(
                        "NoOwnOffer", f"{person} is offered their own track {track}"
                    )
        for track in self.tracks:
            count = sum(1 for person in self.participants if state["phase"][track][person] == "offered")
            if count > 1:
                raise InvariantViolation(
                    "AtMostOneOfferPerTrack", f"{track} has {count} open offers"
                )
        for person in self.participants:
            count = sum(1 for track in self.tracks if state["phase"][track][person] == "offered")
            if count > 1:
                raise InvariantViolation(
                    "AtMostOneOfferPerPerson", f"{person} has {count} open offers"
                )
        for person in self.participants:
            count = sum(
                1
                for track in self.tracks
                if state["holder"][track] == person or state["phase"][track][person] == "offered"
            )
            if count > 1:
                raise InvariantViolation(
                    "AtMostOneActivePerPerson", f"{person} has {count} active tracks"
                )


class ScheduleModel:
    """SwapSchedule.tla."""

    model = "SwapSchedule"

    def __init__(self, header, mutant=None):
        self.header = header
        self.mutant = mutant
        self.participants = header["participants"]
        self.tracks = header["tracks"]
        self.owner = header["owner"]
        self.no_one = header["no_one"]
        self.round_count = header["round_count"]
        self.group_count = header["group_count"]
        self.group_of = {person: int(group) for person, group in header["group_of"].items()}
        self.cadence = header["cadence"]
        self.fallback_phases = set(header["fallback_phases"])
        require(len(self.participants) > 0, "the model needs participants")
        require(len(self.tracks) == len(self.participants), "tracks and people must match")
        require(self.round_count >= 2, "the schedule model needs at least two rounds")
        require(
            self.round_count <= len(self.participants),
            "the schedule model needs at most one round per participant",
        )
        require(self.cadence >= 1, "the cadence must be positive")
        require(set(self.owner) == set(self.tracks), "owner must cover every track")
        require(
            sorted(self.owner.values()) == sorted(self.participants),
            "the seed round must be a bijection",
        )
        require(
            all(person in self.group_of for person in self.participants),
            "group_of must cover every participant",
        )
        require(
            all(1 <= group <= self.group_count for group in self.group_of.values()),
            "every group id must be in range",
        )

    def init(self):
        plan = {
            "1": {track: self.owner[track] for track in self.tracks},
            **{
                str(round_no): {track: self.no_one for track in self.tracks}
                for round_no in range(2, self.round_count + 1)
            },
        }
        return {"plan": plan, "next_round": 2, "sealed": False}

    def phase_of(self, round_no):
        return (round_no - 2) // self.cadence

    def target_group(self, person, round_no):
        return ((self.group_of[person] - 1 + self.phase_of(round_no)) % self.group_count) + 1

    def track_group(self, track):
        return self.group_of[self.owner[track]]

    def apply(self, state, step):
        action = step["action"]
        if action == "AssignPlan":
            require(isinstance(step["params"].get("rounds"), list), "AssignPlan needs rounds")
            for entry in step["params"]["rounds"]:
                self.assign_round(state, entry["round"], entry["assignment"])
            if self.mutant == "schedule-gap":
                state["next_round"] += 1
            return state
        if action == "Seal":
            require(
                state["next_round"] == self.round_count + 1,
                f"Seal at next_round {state['next_round']}",
            )
            require(not state["sealed"], "the plan is already sealed")
            state["sealed"] = True
            return state
        raise NotEnabled(f"unknown SwapSchedule action {action}")

    def assign_round(self, state, round_no, assignment):
        require(isinstance(round_no, int), "the round number must be an integer")
        require(
            round_no == state["next_round"],
            f"round {round_no} is out of order; the model expects {state['next_round']}",
        )
        require(state["next_round"] <= self.round_count, "the plan has every round")
        require(set(assignment) == set(self.tracks), "the round must assign every track")
        people = list(assignment.values())
        require(sorted(people) == sorted(self.participants), "the round must use each person once")
        for track in self.tracks:
            require(
                assignment[track] != self.owner[track],
                f"{assignment[track]} would receive their own track {track}",
            )
        for earlier in range(2, state["next_round"]):
            for track in self.tracks:
                require(
                    state["plan"][str(earlier)][track] != assignment[track],
                    f"{assignment[track]} saw {track} in round {earlier}",
                )
        if self.phase_of(round_no) not in self.fallback_phases:
            for track in self.tracks:
                person = assignment[track]
                require(
                    self.track_group(track) == self.target_group(person, round_no),
                    f"{person} in group {self.group_of[person]} received {track} "
                    f"from group {self.track_group(track)} in round {round_no}",
                )
        state["plan"][str(round_no)] = dict(assignment)
        state["next_round"] += 1

    def check_invariants(self, state):
        if not 2 <= state["next_round"] <= self.round_count + 1:
            raise InvariantViolation("TypeOK", f"next_round is {state['next_round']}")
        if not isinstance(state["sealed"], bool):
            raise InvariantViolation("TypeOK", "sealed is not a Boolean")
        for round_no in range(1, self.round_count + 1):
            row = state["plan"][str(round_no)]
            if set(row) != set(self.tracks):
                raise InvariantViolation("TypeOK", f"round {round_no} does not cover the tracks")
            for track, person in row.items():
                if person != self.no_one and person not in self.participants:
                    raise InvariantViolation("TypeOK", f"round {round_no} has person {person}")
        for track in self.tracks:
            if state["plan"]["1"][track] != self.owner[track]:
                raise InvariantViolation("CompleteRounds", f"round 1 does not seed {track}")
        for round_no in range(2, self.round_count + 1):
            row = state["plan"][str(round_no)]
            planned = all(person != self.no_one for person in row.values())
            if planned:
                if sorted(row.values()) != sorted(self.participants):
                    raise InvariantViolation(
                        "CompleteRounds", f"round {round_no} is not a full matching"
                    )
        for track in self.tracks:
            for person in self.participants:
                count = sum(
                    1
                    for round_no in range(2, self.round_count + 1)
                    if state["plan"][str(round_no)][track] == person
                )
                if count > 1:
                    raise InvariantViolation(
                        "NoRepeat", f"{track}/{person} appears in {count} rounds"
                    )
        for round_no in range(2, self.round_count + 1):
            for track in self.tracks:
                person = state["plan"][str(round_no)][track]
                if person != self.no_one and person == self.owner[track]:
                    raise InvariantViolation(
                        "NoOwnTrack", f"round {round_no} gives {person} their own track {track}"
                    )
        for round_no in range(2, self.round_count + 1):
            if self.phase_of(round_no) in self.fallback_phases:
                continue
            for track in self.tracks:
                person = state["plan"][str(round_no)][track]
                if person == self.no_one:
                    continue
                if self.track_group(track) != self.target_group(person, round_no):
                    raise InvariantViolation(
                        "GroupContainment",
                        f"round {round_no} breaks the group rotation for {track}/{person}",
                    )
        if state["sealed"]:
            for round_no in range(2, self.round_count + 1):
                row = state["plan"][str(round_no)]
                if any(person == self.no_one for person in row.values()):
                    raise InvariantViolation(
                        "SealedPlanComplete", f"round {round_no} is incomplete after Seal"
                    )


class RevealModel:
    """SwapReveal.tla."""

    model = "SwapReveal"

    def __init__(self, header, mutant=None):
        self.header = header
        self.mutant = mutant
        self.participants = header["participants"]
        self.tracks = header["tracks"]
        self.owner = header["owner"]
        self.no_one = header["no_one"]
        self.open_schedule = header["open_schedule"]
        require(len(self.participants) > 0, "the model needs participants")
        require(set(self.owner) == set(self.tracks), "owner must cover every track")

    def assignment_facts(self):
        return {
            (track, person)
            for track in self.tracks
            for person in self.participants
            if person != self.owner[track]
        }

    def safe_projection(self):
        if self.open_schedule:
            return self._facts(self.assignment_facts())
        return []

    def full_projection(self):
        facts = set()
        for track in self.tracks:
            facts.add(("owner", track, self.owner[track]))
            facts.add(("title", track, self.no_one))
            for person in self.participants:
                facts.add(("comments", track, person))
        facts.update(("assignment", track, person) for track, person in self.assignment_facts())
        return self._facts(facts)

    @staticmethod
    def _facts(triples):
        return [
            {"kind": kind, "track": track, "who": who}
            for kind, track, who in sorted(triples)
        ]

    def init(self):
        return {
            "event_state": "active",
            "host_action": False,
            "host_command": False,
            "host_eligible": False,
            "active": [],
            "stream_safe": True,
            "confirmed": False,
            "plan_complete": False,
            "commitment_verified": False,
            "projection": self.safe_projection(),
            "presenter": [],
        }

    def apply(self, state, step):
        action = step["action"]
        params = step["params"]
        if action == "OpenRound":
            require(isinstance(params.get("pairs"), list), "OpenRound needs pairs")
            for track, person in params["pairs"]:
                require(state["event_state"] == "active", "a claim needs an active event")
                pair = [track, person]
                require(pair not in state["active"], f"{track}/{person} is already active")
                state["active"].append(pair)
                state["active"].sort()
            return state
        if action == "Resolve":
            require(
                state["event_state"] in {"active", "paused"},
                f"Resolve in state {state['event_state']}",
            )
            track = step.get("track")
            person = params.get("participant")
            pair = [track, person]
            require(pair in state["active"], f"{track}/{person} is not active")
            state["active"].remove(pair)
            return state
        if action == "CompletePlan":
            require(state["event_state"] in {"active", "paused"}, "CompletePlan needs an open event")
            require(not state["plan_complete"], "the plan is already complete")
            state["plan_complete"] = True
            return state
        if action == "VerifyCommitment":
            require(
                state["event_state"] in {"active", "paused"},
                "VerifyCommitment needs an open event",
            )
            require(not state["commitment_verified"], "the commitment is already verified")
            state["commitment_verified"] = True
            return state
        if action == "HostPress":
            require(state["event_state"] != "revealed", "the reveal is already published")
            require(not state["host_command"], "the host command is already armed")
            require("eligible" in params, "HostPress needs the eligibility snapshot")
            require(
                isinstance(params["eligible"], bool),
                "the host eligibility snapshot must be a Boolean",
            )
            state["host_action"] = True
            state["host_command"] = True
            state["host_eligible"] = (
                not state["active"]
                and state["plan_complete"]
                and state["commitment_verified"]
            )
            require(
                params["eligible"] == state["host_eligible"],
                "the host eligibility snapshot does not match the model",
            )
            return state
        if action == "Publish":
            require(state["event_state"] in {"active", "paused"}, "Publish needs an open event")
            require("facts" in params, "Publish needs the actual reveal facts")
            require(state["host_command"], "Publish needs the one-shot host command")
            require(state["host_eligible"], "Publish needs an eligible host press")
            require(not state["active"], "Publish needs no active assignment")
            require(state["plan_complete"], "Publish needs a complete plan")
            require(state["commitment_verified"], "Publish needs a verified commitment")
            state["event_state"] = "revealed"
            state["host_command"] = False
            projection = self.full_projection()
            if self.mutant == "reveal-projection":
                projection = [fact for fact in projection if fact["kind"] != "assignment"]
            state["projection"] = projection
            self._check_actual_facts(params.get("facts", []))
            return state
        raise NotEnabled(f"unknown SwapReveal action {action}")

    def _check_actual_facts(self, facts):
        require(isinstance(facts, list), "Publish facts must be a list")
        allowed = {
            (fact["kind"], fact["track"], fact["who"]) for fact in self.full_projection()
        }
        for fact in facts:
            require(isinstance(fact, dict), "a fact must be an object")
            key = (fact.get("kind"), fact.get("track"), fact.get("who"))
            require(key in allowed, f"the reveal fact {key} is outside the model projection")

    def check_invariants(self, state):
        if state["event_state"] not in {"active", "paused", "revealed"}:
            raise InvariantViolation("TypeOK", f"event state is {state['event_state']}")
        for key in ("host_action", "host_command", "host_eligible", "stream_safe", "confirmed", "plan_complete", "commitment_verified"):
            if not isinstance(state[key], bool):
                raise InvariantViolation("TypeOK", f"{key} is not a Boolean")
        for track, person in state["active"]:
            if track not in self.tracks or person not in self.participants:
                raise InvariantViolation("TypeOK", f"the active pair {track}/{person} is invalid")
        # The model TypeOK allows any fact in AllFacts. The publish sets
        # FullProjection, which excludes an owner as an editor. The checker uses
        # the stricter FullProjection for both fields.
        allowed = {
            (fact["kind"], fact["track"], fact["who"]) for fact in self.full_projection()
        }
        for fact in state["projection"] + state["presenter"]:
            key = (fact["kind"], fact["track"], fact["who"])
            if key not in allowed:
                raise InvariantViolation("TypeOK", f"the fact {key} is outside the model")
        if state["event_state"] == "revealed" and not state["host_action"]:
            raise InvariantViolation("NoRevealBeforeHostAction", "revealed without a host action")
        if state["event_state"] == "revealed" and state["active"]:
            raise InvariantViolation(
                "NoRevealWithActiveAssignments", "revealed with an active assignment"
            )
        if state["event_state"] == "revealed" and not state["host_eligible"]:
            raise InvariantViolation(
                "NoBlockedPressPublishes", "revealed from a blocked host press"
            )
        if state["event_state"] != "revealed":
            kinds = {fact["kind"] for fact in state["projection"]}
            for kind in ("owner", "title", "comments"):
                if kind in kinds:
                    raise InvariantViolation(
                        "NoIdentityBeforeReveal", f"the projection has a {kind} fact before reveal"
                    )
            if not self.open_schedule and "assignment" in kinds:
                raise InvariantViolation(
                    "NoIdentityBeforeReveal", "the hidden projection has an assignment fact"
                )
            for fact in state["projection"]:
                if fact["kind"] == "assignment" and fact["who"] == self.owner[fact["track"]]:
                    raise InvariantViolation(
                        "NoIdentityBeforeReveal", "a seed owner is an editor assignment"
                    )
        if state["stream_safe"]:
            if state["presenter"]:
                raise InvariantViolation("StreamSafeDefault", "the presenter has facts in stream-safe")
        elif not state["confirmed"]:
            raise InvariantViolation("StreamSafeDefault", "stream-safe is off without a confirmation")
        if state["event_state"] == "revealed" and not state["plan_complete"]:
            raise InvariantViolation("PublishedImpliesPlanComplete", "published without a plan")
        if state["event_state"] == "revealed" and not state["commitment_verified"]:
            raise InvariantViolation(
                "PublishedImpliesCommitmentVerified", "published without a commitment"
            )


MODELS = {
    "SwapClaim": ClaimModel,
    "SwapSchedule": ScheduleModel,
    "SwapReveal": RevealModel,
}


def read_trace(path: Path):
    try:
        text = path.read_text()
    except OSError as error:
        raise SystemExit(f"cannot read {path}: {error}") from error
    lines = [(number, line) for number, line in enumerate(text.splitlines(), 1) if line.strip()]
    if not lines:
        raise SystemExit(f"{path}: the trace is empty")
    objects = []
    for number, line in lines:
        try:
            objects.append((number, json.loads(line)))
        except json.JSONDecodeError as error:
            raise SystemExit(f"{path}:{number}: invalid JSON: {error}") from error
    header = objects[0][1]
    if header.get("kind") != "header":
        raise SystemExit(f"{path}: the first line must be a header")
    return header, objects[1:]


def validate_header(header, path):
    for key in ("format", "model", "event", "seed", "time_origin", "no_one", "participants", "tracks", "owner"):
        if key not in header:
            raise SystemExit(f"{path}: the header is missing {key}")
    if header["format"] != 1:
        raise SystemExit(f"{path}: unsupported trace format {header['format']}")
    if header["model"] not in MODELS:
        raise SystemExit(f"{path}: unknown model {header['model']}")


def replay(path: Path, until: int | None = None, mutant: str | None = None) -> ReplayResult:
    header, lines = read_trace(path)
    validate_header(header, path)
    try:
        model = MODELS[header["model"]](header, mutant=mutant)
    except TraceError as error:
        raise TraceError(None, None, "schema", f"invalid header: {error.message}") from error
    if isinstance(model, ClaimModel):
        model.max_time = max((line[1].get("time", 0) for line in lines), default=0)
    state = model.init()
    if mutant != "ignore-invariants":
        model.check_invariants(state)
    result = ReplayResult(trace=path, model=header["model"], steps=0)
    expected_step = 1
    last_time = None
    for line_number, step in lines:
        if step.get("kind") != "step":
            raise TraceError(expected_step, line_number, "schema", "the line is not a step")
        if step.get("step") != expected_step:
            raise TraceError(
                expected_step,
                line_number,
                "schema",
                f"the step number is {step.get('step')}, expected {expected_step}",
                expected_step,
                step.get("step"),
            )
        if step.get("event") != header["event"]:
            raise TraceError(
                expected_step,
                line_number,
                "schema",
                f"the step event is {step.get('event')}, expected {header['event']}",
                header["event"],
                step.get("event"),
            )
        if not isinstance(step.get("time"), int):
            raise TraceError(expected_step, line_number, "schema", "the step time must be an integer")
        if last_time is not None and step["time"] < last_time:
            raise TraceError(
                expected_step,
                line_number,
                "time",
                f"the step time {step['time']} is before the previous time {last_time}",
                last_time,
                step["time"],
            )
        last_time = step["time"]
        for key in ("action", "actor", "params", "before", "after"):
            if key not in step:
                raise TraceError(
                    expected_step, line_number, "schema", f"the step is missing {key}"
                )
        if not isinstance(step["params"], dict):
            raise TraceError(expected_step, line_number, "schema", "params must be an object")
        if not isinstance(step["before"], dict) or not isinstance(step["after"], dict):
            raise TraceError(expected_step, line_number, "schema", "the states must be objects")
        if not isinstance(step["actor"], str) or not re.fullmatch(
            r"p\d+|host|system", step["actor"]
        ):
            raise TraceError(
                expected_step,
                line_number,
                "schema",
                f"the actor {step['actor']!r} is not an opaque id",
            )
        if "track" in step and (
            not isinstance(step["track"], str) or step["track"] not in header["tracks"]
        ):
            raise TraceError(
                expected_step, line_number, "schema", "the track is not in the header"
            )
        if "assignment" in step and (
            not isinstance(step["assignment"], str) or not step["assignment"]
        ):
            raise TraceError(
                expected_step, line_number, "schema", "the assignment id must be a string"
            )
        try:
            if isinstance(model, ClaimModel):
                model.advance(state, step["time"], expected_step)
            check_continuity(state, step["before"], expected_step)
            predicted = copy.deepcopy(state)
            model.apply(predicted, step)
            # The self-test asserts the `invariant` reason for the forged-seen
            # and forged-expiry cases. Deleting this call changes those reasons
            # to `next-state`, and `--selftest --mutant ignore-invariants`
            # fails.
            if mutant != "ignore-invariants":
                model.check_invariants(step["after"])
            check_next_state(predicted, step["after"], expected_step)
        except TraceError as error:
            if error.step is None:
                error.step = expected_step
            if error.line is None:
                error.line = line_number
            raise
        state = step["after"]
        result.steps += 1
        expected_step += 1
        if until is not None and result.steps >= until:
            break
    return result


def print_error(path: Path, error: TraceError):
    print(f"trace: {path}", file=sys.stderr)
    if error.step is not None:
        print(f"first failure: step {error.step} (line {error.line})", file=sys.stderr)
    else:
        print("first failure: before the first step", file=sys.stderr)
    print(f"reason: {error.reason}", file=sys.stderr)
    print(f"message: {error.message}", file=sys.stderr)
    if error.line is not None:
        try:
            raw = path.read_text().splitlines()[error.line - 1]
            if len(raw) > 2000:
                raw = f"{raw[:2000]} ..."
            print(f"line: {raw}", file=sys.stderr)
        except (OSError, IndexError):
            pass
    if error.expected is not None or error.actual is not None:
        print(f"expected: {json.dumps(error.expected)}", file=sys.stderr)
        print(f"actual:   {json.dumps(error.actual)}", file=sys.stderr)
    if error.step is not None:
        print(
            "replay: python3 scripts/trace_check.py "
            f"--trace {path} --until {error.step}",
            file=sys.stderr,
        )


# ---------------------------------------------------------------------------
# Self-test: corrupt traces and mutated checkers.
# ---------------------------------------------------------------------------


def clone(header, steps):
    return copy.deepcopy(header), copy.deepcopy(steps)


def renumber(steps):
    for index, step in enumerate(steps, 1):
        step["step"] = index


def find(steps, action, model=None):
    for index, step in enumerate(steps):
        if step["action"] == action:
            return index
    raise SystemExit(f"the golden trace has no {action} step")


def corrupt_wrong_action(header, steps):
    header, steps = clone(header, steps)
    index = find(steps, "Claim")
    steps[index]["action"] = "Submit"
    return header, steps, index + 1


def corrupt_wrong_order(header, steps):
    header, steps = clone(header, steps)
    submit = find(steps, "Submit")
    if submit == 0 or steps[submit - 1]["action"] != "Claim":
        raise SystemExit("the golden trace needs a Claim directly before a Submit")
    steps[submit - 1], steps[submit] = steps[submit], steps[submit - 1]
    renumber(steps)
    return header, steps, submit


def corrupt_forged_seen(header, steps):
    header, steps = clone(header, steps)
    index = find(steps, "OpenRound")
    offer = steps[index]["params"]["offers"][0]
    pair = [offer["track"], offer["participant"]]
    after = steps[index]["after"]
    if pair not in after["seen"]:
        after["seen"].append(pair)
        after["seen"].sort()
    return header, steps, index + 1


def corrupt_forged_expiry(header, steps):
    header, steps = clone(header, steps)
    index = find(steps, "Expire")
    track = steps[index]["track"]
    person = steps[index]["params"]["participant"]
    steps[index]["after"]["phase"][track][person] = "offered"
    return header, steps, index + 1


def corrupt_reveal_before_host(header, steps):
    header, steps = clone(header, steps)
    index = find(steps, "HostPress")
    previous = copy.deepcopy(steps[index - 1]["after"]) if index > 0 else None
    del steps[index]
    renumber(steps)
    publish = next(
        position for position, step in enumerate(steps) if step["action"] == "Publish"
    )
    if previous is not None:
        steps[publish]["before"] = previous
    return header, steps, publish + 1


def write_trace(directory: Path, name: str, header, steps) -> Path:
    path = directory / name
    with path.open("w") as handle:
        handle.write(json.dumps(header, separators=(",", ":")))
        handle.write("\n")
        for step in steps:
            handle.write(json.dumps(step, separators=(",", ":")))
            handle.write("\n")
    return path


def self_test(mutant: str | None = None) -> int:
    goldens = sorted(GOLDEN_DIR.glob("*.ndjson"))
    if not goldens:
        print("trace self-test: FAILED (no golden traces)", file=sys.stderr)
        return 1
    failures = 0
    for path in goldens:
        try:
            result = replay(path, mutant=mutant)
            print(f"pass: {path.name} ({result.model}, {result.steps} steps)")
        except TraceError as error:
            print_error(path, error)
            failures += 1
    if failures:
        print(f"trace self-test: FAILED ({failures} golden trace failures)", file=sys.stderr)
        return 1

    cases = [
        (
            "wrong-action",
            corrupt_wrong_action,
            "SwapClaim",
            "enabled",
            "S7QJLL/p0 is offered, not claimed",
        ),
        (
            "wrong-order",
            corrupt_wrong_order,
            "SwapClaim",
            "continuity",
            "the recorded before state does not match",
        ),
        ("forged-seen", corrupt_forged_seen, "SwapClaim", "invariant", "NoRepeat:"),
        (
            "forged-expiry",
            corrupt_forged_expiry,
            "SwapClaim",
            "invariant",
            "NoExpiredReoffer:",
        ),
        (
            "reveal-before-host",
            corrupt_reveal_before_host,
            "SwapReveal",
            "enabled",
            "Publish needs the one-shot host command",
        ),
    ]
    by_model = {}
    for path in goldens:
        header, _ = read_trace(path)
        by_model.setdefault(header["model"], path)
    corrupt_paths = {}
    with tempfile.TemporaryDirectory(prefix="trace-selftest-") as directory:
        directory = Path(directory)
        for name, mutate, model, expected_reason, expected_prefix in cases:
            path = by_model.get(model)
            if path is None:
                print(f"trace self-test: FAILED (no golden trace for {model})", file=sys.stderr)
                failures += 1
                continue
            header, lines = read_trace(path)
            steps = [step for _, step in lines]
            new_header, new_steps, expected_step = mutate(header, steps)
            corrupt = write_trace(directory, f"corrupt-{name}.ndjson", new_header, new_steps)
            corrupt_paths[name] = (corrupt, expected_step)
            try:
                replay(corrupt, mutant=mutant)
            except TraceError as error:
                if (
                    error.step == expected_step
                    and error.reason == expected_reason
                    and error.message.startswith(expected_prefix)
                ):
                    print(
                        f"pass: corrupted {name} fails at step {error.step} "
                        f"({error.reason}, {expected_prefix!r})"
                    )
                else:
                    print_error(corrupt, error)
                    print(
                        f"trace self-test: FAILED ({name} failed at step {error.step} "
                        f"with {error.reason} {error.message!r}; expected step "
                        f"{expected_step}, {expected_reason}, prefix {expected_prefix!r})",
                        file=sys.stderr,
                    )
                    failures += 1
            else:
                print(f"trace self-test: FAILED ({name} passed)", file=sys.stderr)
                failures += 1

        # Prove the invariant layer is load-bearing. With `check_invariants`
        # removed, the forged-state cases fall through to the next-state check.
        # The reason assertions above then fail. Run the normal self-test with
        # `--mutant ignore-invariants` to see that failure.
        if mutant is None and "forged-seen" in corrupt_paths:
            corrupt, expected_step = corrupt_paths["forged-seen"]
            try:
                replay(corrupt, mutant="ignore-invariants")
            except TraceError as error:
                if error.step == expected_step and error.reason == "next-state":
                    print(
                        "pass: invariant-removal mutation is caught by the reason "
                        "(next-state, expected invariant)"
                    )
                else:
                    print(
                        f"trace self-test: FAILED (invariant-removal probe gave "
                        f"{error.reason} at step {error.step}, expected next-state at "
                        f"step {expected_step})",
                        file=sys.stderr,
                    )
                    failures += 1
            else:
                print(
                    "trace self-test: FAILED (invariant-removal probe passed)",
                    file=sys.stderr,
                )
                failures += 1

    mutants = {
        "claim-window": ("SwapClaim", "next-state"),
        "schedule-gap": ("SwapSchedule", "next-state"),
        "reveal-projection": ("SwapReveal", "next-state"),
    }
    for mutant_name, (model, reason) in mutants.items():
        path = by_model.get(model)
        if path is None:
            print(f"trace self-test: FAILED (no golden trace for {model})", file=sys.stderr)
            failures += 1
            continue
        try:
            replay(path, mutant=mutant_name)
        except TraceError as error:
            if error.reason == reason:
                print(f"pass: checker mutation {mutant_name} fails at step {error.step}")
            else:
                print(
                    f"trace self-test: FAILED (mutation {mutant_name} failed with "
                    f"{error.reason}, expected {reason})",
                    file=sys.stderr,
                )
                failures += 1
        else:
            print(
                f"trace self-test: FAILED (checker mutation {mutant_name} survived)",
                file=sys.stderr,
            )
            failures += 1

    if failures:
        print(f"trace self-test: FAILED ({failures} failures)", file=sys.stderr)
        return 1
    print("trace self-test: pass")
    return 0


def coverage(paths: list[Path], require_coverage: bool) -> int:
    seen: dict[str, set[str]] = {}
    for path in paths:
        header, lines = read_trace(path)
        seen.setdefault(header["model"], set()).update(step["action"] for _, step in lines)
    print("| Model | Action | Trace |")
    print("|---|---|---|")
    missing = []
    for model in sorted(EXPECTED_COVERAGE):
        for action in sorted(EXPECTED_COVERAGE[model]):
            present = action in seen.get(model, set())
            print(f"| {model} | {action} | {'yes' if present else 'MISSING'} |")
            if not present:
                missing.append(f"{model}.{action}")
    if missing and require_coverage:
        print(f"trace coverage: FAILED (missing {', '.join(missing)})", file=sys.stderr)
        return 1
    print(f"trace coverage: {'pass' if not missing else 'incomplete'}")
    return 0


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(description="Replay NDJSON traces against the TLA+ rules.")
    parser.add_argument("traces", nargs="*", type=Path, help="NDJSON trace files")
    parser.add_argument("--trace", action="append", type=Path, default=[], help="NDJSON trace file")
    parser.add_argument("--until", type=int, default=None, help="replay at most N steps")
    parser.add_argument(
        "--mutant",
        choices=["claim-window", "schedule-gap", "reveal-projection", "ignore-invariants"],
    )
    parser.add_argument("--selftest", action="store_true")
    parser.add_argument("--coverage", action="store_true")
    parser.add_argument("--require-coverage", action="store_true")
    args = parser.parse_args(argv)

    if args.selftest:
        return self_test(args.mutant)

    paths = list(args.trace) + list(args.traces)
    if not paths:
        paths = DEFAULT_TRACES
    if not paths:
        print("trace: no trace files", file=sys.stderr)
        return 2
    if args.until is not None and len(paths) != 1:
        print("trace: --until needs one trace file", file=sys.stderr)
        return 2
    if args.coverage or args.require_coverage:
        return coverage(paths, args.require_coverage)
    failures = 0
    for path in paths:
        if not path.exists():
            print(f"trace: {path} does not exist", file=sys.stderr)
            failures += 1
            continue
        try:
            result = replay(path, until=args.until, mutant=args.mutant)
            print(f"pass: {path} ({result.model}, {result.steps} steps)")
        except TraceError as error:
            print_error(path, error)
            failures += 1
    if failures:
        print(f"trace: FAILED ({failures} trace failures)", file=sys.stderr)
        return 1
    print(f"trace: pass ({len(paths)} traces)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
