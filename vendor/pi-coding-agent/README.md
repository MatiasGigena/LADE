# Pinned narrow pi product-fork record

Initial compatibility baseline from the pi compatibility decision: pi **0.85.1**. Current pin, a manually
approved upgrade: pi **1.11.0**, commit `968e93846beaa5c881d32ed95dd8b7be072e323f` (tag
`v1.11.0`), Node **22.23.1**. `manifest.json` records the source archive and byte hashes of
the unmodified upstream files retained here: the coding-agent package manifest, the release
install lock (`upstream/install-lock/`, upstream's `packages/coding-agent/install-lock/`) and
the MIT notice. No historical prototype is imported. **Patch inventory: empty.** No
demonstrated SDK gap requires an upstream patch.

This is the fork's pinned provenance/patch record, not a built or conformance-tested SDK
distribution. From 1.0 pi publishes no `npm-shrinkwrap.json`: the package manifest pins its
direct dependencies exactly, and the install lock (the lockfile root upstream's installer and
updater use) pins the transitive tree; together with the commit they are authoritative, never
a floating npm install. The lockstep pi packages in that lock have their registry URL but no
integrity entry, because upstream generates the lock from its monorepo workspace before they are
published (`scripts/generate-coding-agent-install-lock.mjs`); the source commit/archive remains
necessary. Do not substitute the harness's globally installed pi.

Each future patch records path, SHA-256, rationale, regression command and upgrade
reconsideration. Keep agent-core/provider packages unchanged without demonstrated
need. Upgrades are manual coordinated changes, never independent pi self-updates.
The MIT notice here covers pi only, not the shipped bundle; `scripts/license-inventory.py` generates
the bundle's licence inventory.

## npm distribution used by the worker (WP-D)

`packages/pi-worker` installs the unpatched npm registry tarball of the pinned release. With the
empty patch inventory this tarball is the fork's runnable form; a reproducible build from the source
archive is still open and needed before the first patch. `scripts/check-pins.py` and
`packages/pi-worker/test/worker-deps.test.ts` enforce the pins recorded in `manifest.json` →
`npm_distribution`. The lock, the overrides and the single pi-ai copy are explained in
[docs/implementation/worker.md](../../docs/implementation/worker.md#dependencies).
