# Dependency Policy

Soroban Forge enforces dependency policy with
[cargo-deny](https://embarkstudios.github.io/cargo-deny/) for licenses,
sources, and bans. This document replaces the earlier migration plan with the
final implemented policy.

## Pinned cargo-deny version

CI and local development use **cargo-deny 0.20.2**, installed with:

```bash
cargo install --locked cargo-deny --version 0.20.2
```

Version 0.20.2 is the stable release targeted by the migration plan and
supports the configuration schema used by this repository:

- `[licenses]` with `include-dev`, `allow`, and per-crate `exceptions`
  entries using the `crate` field.
- The existing `[sources]` and `[bans]` fields documented in `deny.toml`.
- Advisories remain delegated to the separate `cargo audit` CI job.

The version is pinned consistently in `.github/workflows/ci.yml`, the header
comment in `deny.toml`, and this document. Do not use an unpinned
`cargo install cargo-deny`.

## Why the license check was temporarily removed

The previous `[licenses]` section was removed because its fields did not parse
against the installed cargo-deny 0.20.2 schema, and CI installed cargo-deny
without a version pin. That left only source and ban checks in the
`dependency-policy` CI job. The license policy below has been validated
directly against the pinned 0.20.2 schema and restored in `deny.toml`.

## License policy

`deny.toml` uses an explicit permissive allowlist. Any license identifier or
SPDX expression that is not satisfied by an allowed identifier or a documented
per-crate exception is rejected.

### Allowed licenses

The global `[licenses].allow` list is:

- `MIT`
- `Apache-2.0`
- `Apache-2.0 WITH LLVM-exception`
- `BSD-2-Clause`
- `BSD-3-Clause`
- `ISC`
- `Unicode-3.0`
- `CC0-1.0`

`include-dev = true` is enabled so license checks also cover dev-dependency
edges for workspace crates.

SPDX `OR` expressions are accepted when at least one branch is allowed. For
example, `MIT OR Apache-2.0` is accepted, while an expression containing
`LGPL-2.1-or-later` alongside allowed alternatives is accepted only through its
allowed alternative, not by allowing LGPL. SPDX `AND` expressions require every
term to be allowed (for example, `unicode-ident` requires `Unicode-3.0` in
addition to `MIT OR Apache-2.0`).

### Disallowed licenses

Copyleft and source-available license families are not allowed, including:

- `GPL` (all versions)
- `AGPL` (all versions)
- `SSPL`
- `LGPL` and other copyleft identifiers

These licenses are denied by omission from the allowlist. Do not add wildcard,
blanket, or broad license allowances to make a check pass.

## Per-crate exceptions

Use `[licenses].exceptions` only when a transitive dependency uses a license
that cannot be reasonably added to the global allowlist. The cargo-deny 0.20.2
schema uses `crate` (not `name`):

```toml
[licenses]
exceptions = [
    # Reason: <why this crate needs this license and why no allowed
    # alternative is available>
    { crate = "crate-name", allow = ["SPDX-License-Identifier"] },
]
```

Every exception must have a comment in `deny.toml` documenting:

1. The crate and the license being allowed.
2. Why the crate is in the dependency tree.
3. Why the license is acceptable and why a globally allowed alternative is not
   available.
4. Confirmation that the license is not a prohibited copyleft license.

Current exceptions:

- `webpki-root-certs` and `webpki-roots` are allowed
  `CDLA-Permissive-2.0`. This is a permissive data license (not copyleft) used
  for Mozilla CA root certificate bundles. Both crates are transitive
  dependencies of `ureq` used by the CLI and publish this license with no
  permissive alternative.

Do not introduce blanket exceptions merely to make CI pass. New exceptions
must be justified and reviewed like any other policy change.

## Running checks locally

Install the exact pinned version, then run the same checks as CI:

```bash
cargo install --locked cargo-deny --version 0.20.2
cargo deny --version   # expect: cargo-deny 0.20.2

python3 scripts/ci/lint-workflows.py
cargo deny check licenses
cargo deny check sources
cargo deny check bans
cargo deny check licenses sources bans
```

The `dependency-policy` CI job installs cargo-deny 0.20.2 with the same
`cargo install --locked cargo-deny --version 0.20.2` command and runs the
license, sources, and bans checks as separate steps. The combined command above
must also pass locally before opening or updating a pull request.

## Changing the policy

- Keep existing source and ban policies intact unless the change is separately
  reviewed.
- Validate any `deny.toml` change against the pinned cargo-deny version before
  committing.
- If the cargo-deny version is updated, update it in CI, `deny.toml`, and this
  document together and rerun all checks.
- Do not update application dependencies or `Cargo.lock` as part of a
  dependency-policy-only change.
