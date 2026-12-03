# Host terms

One term per concept. The copy gate fails on a banned synonym in host copy.

| Concept | Use | Do not use |
|---|---|---|
| The most tracks one person claims (queue) | Claim cap | Claims target, Claims per participant, Edit limit, max handoffs, handoff cap, handoff budget |
| Two tracks that edit each other | Pair | pairing |
| A fill-in offer of any flow | an offer | chain or list offer |
| Tracks one person worked on (People column) | Tracks | Handoffs |
| Which computer runs the bot (Settings row) | Bot runs on | bot lock |
| Read where the bot runs again | Check again | Check bot lock |
| The phase where people join and seed | Join | signup phase |
| The end of the Join phase (D-122) | Close Round 1 (rounds), Close joining (queue) | ~roster locks, signups close |
| The group of participants (was roster) | participants | ~roster, ~the people |
| A turn with no person | empty spot | ~empty cell |
| A track that no person can take | no one can take it | ~stranded |
| One queue handoff cycle | batch | ~wave |
| The person who has the track now | the person editing it | ~holder, ~holds |
| A person who joined | person, participant | Signups without |
| Hours to claim an offer | claim window | claim period, claim deadline |
| Hours to edit after a claim | edit window | edit period, submit window, edit deadline |
| The one instant a single offer is due | due time | due date |
| The instant a round closes | round deadline | round due time |
| The claim reminder failure | The claim reminder must be before the end of the claim window. | Set the claim reminder |
| A file size | MB | MiB |
| The private thread the bot opens when a direct message fails | Private thread if a direct message fails | Private-thread fallback |

Review terms. These stay a review judgement because the banned word is also
a domain word or a DTO value:

- Field label for the rounds after the seed round: "Editing rounds", not
  "Exchange rounds (R2..RN)". "Exchange round" stays the domain term.
- "Hole" and "gap" stay the names of the DTO value and the cell status, so only
  the phrase "empty cell" is gated. User-facing copy says "empty spot".
- Planner status chip: "Locked", not "Committed". `Committed` stays the DTO value.
- Settings row for the computer that runs the bot: "Bot runs on", not "Bot lock".
- Bot state in the top-bar pill only. The round shows in Mission control.
- Mode choice labels are "Rounds" and "Queue". `Classic` and `Queue` are the
  DTO values, and the mode name appears only when the consequence differs.
  Event facts and phase lines use the same two labels.
- The bot asks each person how many tracks they want to edit (D-117). "Claim
  cap" stays the queue host term; rounds host copy says "tracks to edit"
  (R3 #11).
- A host screen names a track by its owner: "Mira's track" (D-122). "Seed"
  names only the Round 1 file. Hide names shows "a track".
- The value the host pastes is a "bot key". Discord calls it a token, so one
  help line says "Discord calls this a token." and the step quotes Discord's
  own "Reset Token" button. No other interface copy uses "token" (the gate
  rule is `token-word` in `scripts/copy-lint.mjs`).

Only unambiguous synonyms are gated. Words whose meaning depends on the sentence
(for example "release" for the daily dispatch against "batch" for one handoff
cycle) stay a review judgement, because a regex cannot tell them apart.

Copy consistency rules:

- One setup failure keeps one sentence. The field and the disabled button show
  the same sentence. Do not write a second sentence for the same failure.
- A host clock time uses the 24-hour form: "18:00". Do not write "6:00 PM".
- A setup step number is "1", "2", or "3". Do not use "01", "02", or "03".
- The editing-rounds field prefills the derived count and labels it
  "from N tracks" when the event has seeded tracks. Otherwise its help says
  "Leave empty" and the input hint does too. Do not use "Automatic" for that
  default.

Rules:

- A term with a leading `~` fails only in copy: a quoted string or JSX text.
  Code identifiers, DTO names, and the glossary history keep the word (D-099).

- The mode name appears only when the consequence differs. Both modes call the
  signup "joining" (D-115). Classic keeps "Round 1" as a normal round (D-116);
  queue mode has no rounds and calls its intake "joining".
- Queue host copy says queue, batch, and release. It never says round. Classic
  host copy keeps round numbers (R01..RN). MSW-204.
- Fix a banned term in the copy catalog, not at the call site.
- An exception needs a reason and an expiry in `docs/ui/terms-allow.json`.
