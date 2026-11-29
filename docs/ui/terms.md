# Host terms

One term per concept. The copy gate fails on a banned synonym in host copy.

| Concept | Use | Do not use |
|---|---|---|
| The most tracks one person claims | Claim cap | Claims target, Claims per participant, Edit limit, max handoffs |
| Two tracks that edit each other | Pair | pairing |

Only unambiguous synonyms are gated. Words whose meaning depends on the sentence
(for example "wave" for the handoff cycle against "release" for the daily
dispatch) stay a review judgement, because a regex cannot tell them apart.

Rules:

- The mode name appears only when the consequence differs. Async has seed intake
  and waves; classic has a seed round and rounds.
- Fix a banned term in the copy catalog, not at the call site.
- An exception needs a reason and an expiry in `docs/ui/terms-allow.json`.
