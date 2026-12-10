# Work-group labels in the desktop

The macOS and GTK consumers can display a model title and a distinct generated
summary for an existing, evidenced group. Membership, order, IDs and access still
come from the pipeline. Semantic groups remain excluded.

## Admission

The default remains contract 1 with no generated labels. Only a core configured
with `AGENT_RELAY_WORK_GROUPS_V2=1` attempts contract 2. This source change does
not set that variable or enable any server control. Deployment requires the
owner's separate model-spend and privacy admission, coordinated with pipeline
Phase 2 proposal steps A8/A9, after the backend is qualified and serves contract
2 for the admitted Beta workspaces.

The opted-in core requests contract 2 on every page. Only the exact first-page
501 `unsupported_by_backend` / `param_contract` response permits a new,
cursorless contract-1 traversal. An outage, refusal, unrelated 501, mixed
contract or later-page error never widens the read. Successful complete v2
traversals carry `negotiated_contract: 2` in the desktop answer; old and v1
answers omit it. Both apps require that marker and consistent v2 pages before
using generated labels, and the validated traversal's `labels.state` must be
`on`. An `off` traversal retains task-label fallbacks even if it contains stray
model metadata. The marker is protocol negotiation, not a substitute
for the deployment approval.

Both apps validate the canonical own-audience label metadata, workspace,
snapshot, membership counts and freshness. Missing or expired model labels
keep the declared task-label or untitled fallback. Cached labels expire without
changing members. No model is called by this consumer and it has no Reader
credential, new hosted credential, model key or spending mechanism.

## Source and validation

This paired consumer targets the Beta branch and preserves its public-core and
history dependency pins. The v2 parser and canonical fixture qualification are
already present there; fixture provenance is in
`shared/work-groups/FIXTURE-SOURCES.md`.

Run `scripts/generate-contract.sh` against the exact Beta source before
qualification. The generated bridge must agree with desktop-core. Focused
checks cover the core's configured/negotiated reader, both platform models,
label admission and expiry, workspace isolation, and the real GTK window.
Neither fixture tests nor successful negotiation prove a live producer rollout.
