# Veilid lockfile reference

`v0.5.8.lock` is the unmodified Cargo.lock from the public Veilid
[v0.5.8 tag](https://gitlab.com/veilid/veilid/-/tree/v0.5.8), commit
`759da70be95497cfaa2e0bb8c122b16c8cac449e`.

Its SHA-256 is
`2ac4641266b9de6e1946037c7bda6f6487981eafa68eb2d1ec6666c1c1760aaa`.

`cargo xtask check-veilid-parity` verifies the reference digest, compares
the workspace and contract locks with the tagged package versions, and
verifies that the Veilid crates come from crates.io. The standard
`cargo xtask check` and PR guardrails run the same check.

Rekindle uses the published Veilid crates without source changes. Shared
dependency versions follow this lock, with reviewed replacements for
upstream security fixes and yanked releases. The parity command rejects the
superseded versions for the entries in `SECURITY_PINS`. The original lock
stays available to review each replacement when updating Veilid.

`cargo deny` still applies the normal advisory and yank policy. The parity
pins cannot suppress an advisory.
