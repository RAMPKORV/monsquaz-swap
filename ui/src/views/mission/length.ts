// The live event length during the seed round.
//
// Domain: R1 is the seed round. R2..RN are exchange rounds. N seeds allow at
// most N - 1 exchange rounds, because nobody edits their own track and
// nobody edits the same track twice. A host cap above N - 1 is not a plan.

import { countOf, plural } from "../../i18n";

export type LengthSummary = {
  /** "6 seeds so far → 6 rounds" */
  headline: string;
  /** "R1 seeds · R2–R6 editing" */
  rounds: string;
  /** What each participant does. */
  detail: string;
  /** Set when the host cap is above what the seeds allow. */
  warning: string | null;
  exchangeRounds: number;
  totalRounds: number;
};

function roundLabel(round: number): string {
  return `R${String(round).padStart(2, "0")}`;
}

function exchangeSpan(exchange: number): string {
  if (exchange <= 0) {
    return `${roundLabel(1)} seeds`;
  }
  if (exchange === 1) {
    return `${roundLabel(1)} seeds · ${roundLabel(2)} editing`;
  }
  return `${roundLabel(1)} seeds · ${roundLabel(2)}–${roundLabel(exchange + 1)} editing`;
}

/**
 * Summarize the live length for the classic seed-round card. Returns null for
 * a queue event, which has no rounds.
 */
export function lengthSummary(
  seeds: number,
  cap: number | null,
  mode: "Classic" | "Queue",
  counts?: { exchangeRounds: number; totalRounds: number },
  flexible = false,
): LengthSummary | null {
  if (mode === "Queue") {
    return null;
  }
  const possible = Math.max(0, seeds - 1);
  const exchange = counts?.exchangeRounds ?? (cap === null ? possible : Math.min(cap, possible));
  const total = counts?.totalRounds ?? (seeds > 0 ? exchange + 1 : 0);
  const others = countOf(possible, "other track");
  const headline =
    seeds === 0 ? "No seeds yet" : `${countOf(seeds, "seed")} so far → ${countOf(total, "round")}`;
  let detail: string;
  if (seeds < 2) {
    detail = "Editing rounds start when two seeds are in.";
  } else if (cap !== null && cap < possible) {
    const used = Math.min(cap, possible);
    detail = `You capped editing rounds at ${cap}, so each participant edits ${flexible ? "up to " : ""}${used} of the ${others}.`;
  } else if (possible === 1) {
    detail = flexible
      ? "Each participant can edit the other track once."
      : "Each participant edits the other track once.";
  } else {
    // Flexible hands the choice to each person, so the count is a maximum.
    detail = flexible
      ? `Each participant edits up to ${Math.min(cap ?? possible, possible)} of the ${others}.`
      : `Each participant edits each of the ${others} once.`;
  }
  const warning =
    cap !== null && cap > possible
      ? `You planned ${countOf(cap, "editing round")}. ${countOf(seeds, "seed")} ${plural(seeds, "allows", "allow")} at most ${possible}. Lower the cap or wait for more seeds.`
      : null;
  return {
    headline,
    rounds: exchangeSpan(exchange),
    detail,
    warning,
    exchangeRounds: exchange,
    totalRounds: total,
  };
}
