// One count source for late seeds (MSW-207).
//
// The seed card and the publish summary read the same pending list. They also
// read it through these two lines, so the number and the grammar agree.
import { countOf, plural } from "../../i18n";

/** The seed card line. Null when no seed waits. */
export function lateSeedCard(count: number): string | null {
  if (count <= 0) {
    return null;
  }
  return `Accept or decline ${countOf(count, "late seed")} before you close the round.`;
}

/** The publish summary line. Null when no seed waits. */
export function lateSeedWait(count: number): string | null {
  if (count <= 0) {
    return null;
  }
  return `${countOf(count, "late seed")} ${plural(count, "waits", "wait")} for you. Accept or decline ${plural(count, "it", "each one")} in mission control; the reveal publishes without ${plural(count, "it", "them")}.`;
}
