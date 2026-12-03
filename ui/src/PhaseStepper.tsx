import type { EventSummary } from "./types";

/**
 * D-115: the band under the top bar names the event phase as four steps.
 * D-116: Round 1 is a normal round, and people join while it is open, so the
 * classic step reads "Round 1 · joining". Queue mode has no rounds: its steps
 * are "Joining" and "Queue".
 */
export function phaseSteps(event: EventSummary): { labels: string[]; current: number } {
  // R2 S16: while the host builds the schedule, no round runs yet.
  const third = event.mode === "Queue" ? "Queue" : "Rounds";
  const labels = [
    "Setup",
    event.mode === "Queue" ? "Joining" : "Round 1 · joining",
    // R4 S1: the queue needs no schedule; the host starts it.
    event.stage === "Schedule review"
      ? event.mode === "Queue"
        ? "Start the queue"
        : `Schedule, then ${third.toLowerCase()}`
      : third,
    "Reveal",
  ];
  let current = 2;
  if (event.stage === "Setup") {
    current = 0;
  } else if (event.stage === "Join phase" || (event.stage === "Paused" && event.seedRoundOpen)) {
    current = 1;
  } else if (
    event.stage === "Reveal" ||
    event.phase === "rounds-complete" ||
    event.phase === "revealed"
  ) {
    current = 3;
  }
  return { labels, current };
}

export function PhaseStepper({ event }: { event: EventSummary | null | undefined }) {
  if (!event) {
    // No event yet: the band stays a plain line.
    return <div className="band band--flat" aria-hidden="true" />;
  }
  const { labels, current } = phaseSteps(event);
  return (
    <nav className="band phase-stepper" aria-label="Event phase">
      <ol role="list">
        {labels.map((label, index) => (
          <li
            key={label}
            className={`phase-stepper__step phase-stepper__step--${
              index < current ? "done" : index === current ? "current" : "next"
            }`}
            aria-current={index === current ? "step" : undefined}
          >
            {label}
            {index < current ? <span className="visually-hidden"> (done)</span> : null}
          </li>
        ))}
      </ol>
    </nav>
  );
}
