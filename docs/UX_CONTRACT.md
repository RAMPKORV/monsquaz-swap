# The UX contract in code

This document is the owner of the D-079 contract in `ui/src/contract/`. One
section per check. Each check is a test that fails, not a review comment. The
MIT-141 pilot covers the setup, fill-in, and reveal flows.

## Field provenance

Each user-facing field declares how its value arrives. The six words are the
D-077 justifications.

| Word | Meaning | Control |
|---|---|---|
| `REMOVE` | The field does not exist. The app knows the value. | none |
| `DERIVE` | The app computes the value and shows it read-only. | read-only |
| `DEFAULT` | The app supplies a starting value. The host changes it with a choice. | a choice |
| `CARRY` | The caller carries the value from the object that was acted on. | none, or read-only |
| `PICK` | The host picks one value from a list. | a choice |
| `KEEP` | The host types the value. The app cannot know it. | free text |

The registry is `ui/src/contract/provenance.ts`. A field element names its
entry in a `data-field` attribute. The date-time control names it in `fieldId`.

`ui/src/contract/provenance.test.ts` fails when:

- a field element has no `data-field`, or its id has no entry;
- the entry names another file or another control;
- a `DERIVE`, `DEFAULT`, or `CARRY` entry renders free text;
- an entry has no field element in the code;
- a file that waits for its flow gains a field. Its count is pinned in
  `pendingFields`.

## Typed action registry

The registry is `ui/src/contract/actions.ts`. Each entry names the client
command, the view, the state it is offered in, the catalog key that says what it
changes, and whether it is irreversible.

A primary declares its entry with `actionId`. `Button` resolves the id and
throws on an unknown one, so a string dispatch fails on the screen. The first
run card resolves the guidance model action name through `guidanceActionId`.

An entry that runs no host command is a passive primary with a recorded reason:
it opens a view, closes a dialog, moves the wizard one step, or sets a local
flag.

`ui/src/contract/actions.test.ts` fails when:

- a primary renders without `actionId`, or names an unregistered id;
- an entry is registered but no view renders it;
- an entry names a command that `data/client.ts` does not export;
- an entry names a consequence key that the catalog does not resolve;
- an `actionId` expression appears in a file with no recorded reason;
- a file that waits for its flow gains a primary. Its count is pinned in
  `pendingPrimaries`.

## Step bounds

A step is one decision that the host makes. A field is not a step. A click is
not a step.

| Flow | Most steps | Steps |
|---|---|---|
| `setup-create` | 2 | Name the event, review and create. |
| `fill-in` | 2 | Review the carried target, send the offer. |
| `reveal-publish` | 2 | Check the publish list, publish. |

The bounds are `ui/src/contract/flows.ts`. The setup flow is bound to the
wizard's own `createSteps()` list, so a third create page fails. The other two
are bound to the `data-flow-step` markers in their dialogs, so a marker without
a declared step fails and a declared step without a marker fails.

`ui/src/contract/flows.test.ts` fails when a flow takes more steps than its
bound, when a marker and a declared step disagree, or when the numbers above
change without the code changing.

## Action agreement

`ui/src/contract/agreement.test.ts` drives every registered action through its
command in the demo and checks the result that the consequence key promises.

The demo does not persist two host actions: `offer-fill-in` and
`pass-fill-in`. The test drives both and checks the precondition the registry
names and the call. The visible result of those two belongs to the Playwright
census of the fill-in flow. This gap is recorded here, not hidden.

## What is not covered yet

- The primaries and fields of `People`, `Backups`, `BotSetup`, `Settings`,
  `AuditLog`, and `Planner` wait for their flows. Their counts are pinned, so an
  added field or primary fails a test until the flow joins the pilot.
- The shared widgets in `components.tsx` render a field that their caller
  declares. The scan reads the caller, not the widget.
- Accessibility stays in the Playwright and manual gate. No axe gate exists
  yet.
- Structural checks cannot measure comprehension and cognitive load. The
  owner runs one real event with the community before the release (D-119).

## Where a view had to change

- `views/Setup.tsx`, `views/MissionControl.tsx`, `views/Reveal.tsx`,
  `FillInLauncher.tsx`, and `PublishDialog.tsx` name their fields and primaries.
  No field moved and no flow changed.
- `components.tsx` gains the `actionId` and `flowStep` attributes on `Button`,
  and `ZonedDateTimeInput` forwards its `fieldId` to `data-field`.
- `views/Setup.tsx` exports `createSteps()` so the flow bound reads the wizard's
  own list.
- `views/Blocks.tsx` holds the ban dialog, the block dialog, and the Blocked
  people card (D-110). The scans read it, so People and Settings keep their
  pinned counts.
- `i18n.ts` gains the `actions` block: one sentence per action that changes
  something the copy catalog does not already name.

## Delete the checks when D-075 applies

Delete a check when a reviewer finds the same defect class while the checks
pass, when its maintenance exceeds 30 minutes per UI change, or when CI exceeds
2 minutes.
