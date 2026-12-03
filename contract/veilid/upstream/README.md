# Veilid 0.5.8 packaged lock

`v0.5.8.lock` is the verbatim `Cargo.lock` published in the crates.io
`veilid-core 0.5.8` archive. The package is built from upstream tag
`v0.5.8` (commit `759da70be95497cfaa2e0bb8c122b16c8cac449e`).

| Artifact | SHA-256 |
| --- | --- |
| `veilid-core-0.5.8.crate` | `9ffd7c725d8ceba0b22a8a84d12783448c0d3ec7d4ec92d7c44f6fc089da29e8` |
| Packaged `Cargo.lock` | `e092ff9661fb46fef32ca7733affecf0f4890a72e7a207e17f5935afae5d0083` |

`cargo xtask check-veilid-parity` checks versions, sources and checksums
in the resolved Veilid dependency graphs of both Rekindle workspaces.
`exceptions.toml` records copies used only outside those graphs when
their parents require a different release. A change in parents requires
review. Use `cargo xtask gen-veilid-ignores` after an intentional change to
the covered graph.
