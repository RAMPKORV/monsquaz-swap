// The live event length during the seed round.
//
// Domain: R1 is the seed round. R2..RN are exchange rounds. N seeds allow at
// most N - 1 exchange rounds, because nobody edits their own track and
// nobody edits the same track twice. A host cap above N - 1 is not a plan.

export type LengthSummary = {
  /** "6 seeds so far → 6 rounds" */
  headline: string;
  /** "R1 seeds · R2–R6 exchanges" */
  rounds: string;
  /** What each participant does. */
  detail: string;
  /** Set when the host cap is above what the seeds allow. */
  warning: string | null;
  exchangeRounds: number;
  totalRounds: number;
};

function plural(count: number, one: string, other: string): string {
  return `${count} ${count === 1 ? one : other}`;
}

function roundLabel(round: number): string {
  return `R${String(round).padStart(2, "0")}`;
}

function exchangeSpan(exchange: number): string {
  if (exchange <= 0) {
    return `${roundLabel(1)} seeds`;
  }
  if (exchange === 1) {
    return `${roundLabel(1)} seeds · ${roundLabel(2)} exchange`;
  }
  return `${roundLabel(1)} seeds · ${roundLabel(2)}–${roundLabel(exchange + 1)} exchanges`;
}

/**
 * Summarize the live length for the classic seed-round card. Returns null for
 * an async event, which has no rounds.
 */
export function lengthSummary(
  seeds: number,
  cap: number | null,
  mode: "Classic" | "Async",
): LengthSummary | null {
  if (mode === "Async") {
    return null;
  }
  const possible = Math.max(0, seeds - 1);
  const exchange = cap === null ? possible : Math.min(cap, possible);
  const total = seeds > 0 ? exchange + 1 : 0;
  const others = plural(possible, "other track", "other tracks");
  const headline =
    seeds === 0
      ? "No seeds yet"
      : `${plural(seeds, "seed", "seeds")} so far → ${plural(total, "round", "rounds")}`;
  let detail: string;
  if (seeds < 2) {
    detail = "Exchanges start when two seeds are in.";
  } else if (cap !== null && cap < possible) {
    detail = `You capped exchanges at ${cap}, so each participant edits ${cap} of the ${others}.`;
  } else if (possible === 1) {
    detail = "Each participant edits the other track once.";
  } else {
    detail = `Each participant edits each of the ${others} once.`;
  }
  const warning =
    cap !== null && cap > possible
      ? `You planned ${plural(cap, "exchange round", "exchange rounds")}. ${plural(seeds, "seed allows", "seeds allow")} at most ${possible}. Lower the cap or wait for more seeds.`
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
