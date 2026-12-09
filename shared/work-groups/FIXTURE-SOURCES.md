# Pipeline consumer fixtures

The original contract-2 display goldens are pinned to pipeline revision
839cd327. They exercise labels separately from canonical membership.

The continuation triplet and updated `v2-d-semantic-labelled.json` are copied
byte for byte from AgentWorkforce/relayhistory-pipeline at
`16e0465d0145cbee0839cf4ff650eeae3fa36065` (tree
`0f783b4adcec2a80de89f6aae4e4617ecbb157f2`), under
`src/shared/work-groups/fixtures/`. Their Git blob hashes were checked before
copying:

| File | Git blob |
| --- | --- |
| v2-d-semantic-labelled.json | c5b3931e37a44d20555d82e1c7f8581d1324370f |
| v2-i-continuation-page1.json | 92a8c570a8addc1d5f28f3322d913451a5af5979 |
| v2-i-continuation-request2.json | 0838ab8d5ef1daf9cd6a97dc343a01e6b470bb3d |
| v2-i-continuation-page 2.json | 1da8296ec34ecc01026b0823f2147e83a121aa37 |

Page 1 has 50 exact groups. Its opaque cursor passes unchanged on contract 2
to page 2, which has one exact and one semantic group. Both pages belong to
one snapshot; mixing snapshots is refused. The test cursor is synthetic and
has expired; consumers must never construct, decode or send it to production.

The updated labelled fixture keeps the semantic group's generated label,
but the exact group has no own-audience model output. It therefore retains
its recorded task title and `labelFallback: pending`, with no generated
summary. It does not reuse another audience's output.

These are offline consumer fixtures at the final phase-2 source pin. They
are not a deployed pipeline pin or evidence of a live label producer. The
H3a rebase and integrated qualification are pending; feature flags, migrations
and model spending remain independently held.
