// The host copy catalog (MSW-176, D-079).
//
// One entry per host state in the guidance model (specs/tla/SwapGuidance.tla,
// HostViews). Each entry names the message for the state and the one primary
// action: its label, the client command that runs it, and what it changes.
// A state with no primary action says so with `nextAction: null`; a waiting
// state is explicit, not an empty card.
//
// The words live in i18n.ts. This file names keys and exported client
// commands only, so `copy-agreement.test.ts` can read the catalog as data.

import type { MessageKey } from "./i18n";

export type NextActionCopy = {
  /** The action name in SwapGuidance.tla. */
  action: string;
  /** The exported command in data/client.ts that runs it. */
  command: string;
  /** Key for the button label, e.g. "Open Round {round}". */
  labelKey: MessageKey;
  /** Key for what the action changes. */
  changeKey: MessageKey;
};

export type StateCopy = {
  /** A key in HostViews: the state name in the guidance model. */
  state: string;
  /** Key for the message that names the state. */
  messageKey: MessageKey;
  /** The one primary action, or null for an explicit waiting state. */
  nextAction: NextActionCopy | null;
};

/** The host states in the order that the guidance model lists them. */
export const copyCatalog: readonly StateCopy[] = [
  {
    state: "lock",
    messageKey: "copy.lock.message",
    nextAction: {
      action: "lock_roster",
      command: "lockRoster",
      labelKey: "copy.lock.label",
      changeKey: "copy.lock.change",
    },
  },
  {
    state: "wait_seeds",
    messageKey: "copy.waitSeeds.message",
    nextAction: null,
  },
  {
    state: "start",
    messageKey: "copy.start.message",
    nextAction: {
      action: "start_event",
      command: "startEvent",
      labelKey: "copy.start.label",
      changeKey: "copy.start.change",
    },
  },
  {
    state: "open_round",
    messageKey: "copy.openRound.message",
    nextAction: {
      action: "open_round",
      command: "openRound",
      labelKey: "copy.openRound.label",
      changeKey: "copy.openRound.change",
    },
  },
  {
    state: "open_empty",
    messageKey: "copy.openEmpty.message",
    nextAction: {
      action: "open_round",
      command: "openRound",
      labelKey: "copy.openEmpty.label",
      changeKey: "copy.openEmpty.change",
    },
  },
  {
    state: "reveal_map",
    messageKey: "copy.revealMap.message",
    nextAction: {
      action: "map_channel",
      // The card opens Settings. Saving the bot channel map is the command
      // that writes the reveal channel.
      command: "saveBotSetup",
      labelKey: "copy.revealMap.label",
      changeKey: "copy.revealMap.change",
    },
  },
  {
    state: "reveal",
    messageKey: "copy.reveal.message",
    nextAction: {
      action: "reveal",
      command: "revealEvent",
      labelKey: "copy.reveal.label",
      changeKey: "copy.reveal.change",
    },
  },
  {
    state: "working",
    messageKey: "copy.working.message",
    nextAction: null,
  },
];
