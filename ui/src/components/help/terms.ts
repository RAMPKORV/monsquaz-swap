import { messages } from "../../i18n";

/** Every term that carries a definition. The keys match `messages.terms`. */
export type TermKey = keyof typeof messages.terms;

export const TERM_KEYS = Object.keys(messages.terms) as TermKey[];

export function termDefinition(key: TermKey) {
  return messages.terms[key];
}
