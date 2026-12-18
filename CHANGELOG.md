# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.0.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Added
- **Royalty split dry run.** `validate_royalty_splits` returns the error
  `set_royalty_splits` would, or success, without authorization or writes (#864).
- **Admin area on the example site.** `/admin` asks for a password, then lets
  a maintainer assign issues to their Drips applicants (read from the
  application comments Drips posts, with each applicant's message), approve fork
  workflow runs, approve reviews, update branches and squash-merge pull
  requests into `develop`. GitHub's own rules still apply, and the page says
  in plain words why a merge is blocked. Assigning on GitHub this way counts
  on Drips the same as assigning by hand. It stays closed until three server
  secrets are set (see `docs/VERCEL-DEPLOYMENT.md`).

### Changed
- **Testnet runs the v0.2.1 release.** All six contracts are deployed from
  the v0.2.1 release WASMs and proven in one run
  (`docs/testnet/contracts-v0.2.1-receipt.json`); the proof script now
  covers escrow too, including the review window. The SDK's
  `networks.testnet`, the README, the example site and
  `scripts/demo-testnet.sh` point to the new addresses, and the
  unreleased-build footnotes are gone. All six WASMs were rebuilt outside CI
  and match the release assets byte for byte.

### Security
- RUSTSEC-2026-0543 (`chrono` is unmaintained) is ignored in
  `.cargo/audit.toml` and both audit workflows, with the reason recorded
  there. No crate in this workspace uses `chrono` and it is never compiled: it
  is only the optional `chrono` dependency of `serde_with`, pulled in by
  `stellar-xdr` and `soroban-ledger-snapshot`, and no patched release exists
  because every version is affected.

## [0.2.1] - 2026-12-09

Two fixes that change how callers use the contracts; read them before
upgrading. Vesting: the funder now signs schedule creation and pays in the
same call. Subscriptions: pull-mode charges need the subscriber's token
allowance instead of their signature. The other four contracts are
unchanged apart from the version number.

### Security
- **Vesting: a schedule must be paid for by its funder.** Through v0.2.0,
  `create_schedule` and `create_tranche_schedule` needed only the
  beneficiary's signature. The funder was recorded without signing and no
  tokens moved, while `claim` paid from the contract's shared balance. So
  anyone could create a schedule for themselves, name any funder, and claim
  tokens deposited for other schedules. Both calls now require the funder's
  signature and transfer the schedule's total from the funder into the
  contract before recording it, as `create_schedules_batch` already did.
  Integrations that topped up the contract separately must stop doing so:
  the creation call is now the deposit. The v0.2.0 release WASM and its
  testnet deployment keep the old behaviour; do not hold real value in
  them.

### Added
- **All six contracts deployed on testnet.** Vesting, multi-sig wallet, DAO
  governance, subscription payments and marketplace royalties are deployed
  from the v0.2.0 release WASMs and run end to end with native XLM
  (`docs/testnet/contracts-v0.2.0-receipt.json`, produced by
  `scripts/contracts-testnet-proof.mjs`). The SDK lists every address in
  `networks.testnet.contracts`; `networks.testnet.contractId` is still the
  escrow.

### Changed
- **The subscriptions page offers pull mode.** When subscribing, choose to
  prepay a balance or to be charged from your account up to a spending cap
  (a token `approve` the page sends, lasting about 30 days). A pull-mode
  subscription shows the cap left and warns when it no longer covers a
  period; the subscriber can raise or lower it.
- **Testnet subscriptions run the allowance build.** `develop@779981f`
  (WASM `d73055d7…1967`) is deployed at
  `CD3XFBRIGBMC2A3LECXSUXY5YSCKKWAK2FVQ26IV2GFD7QTHWGFO2X3B`. The proof reruns
  the prepaid flow, then pull mode: a provider charge with no allowance moves
  nothing and goes past due, and after the subscriber's `approve` the provider
  alone charges the period
  (`docs/testnet/subscription-payments-develop-779981f-receipt.json`).
  `networks.testnet.contracts.subscription`, the README and the example site
  point to it.
- **Subscriptions: pull-mode charges spend an allowance, so the provider can
  bill alone.** `charge`, `charge_catchup` and prepaid auto-topup moved the
  subscriber's tokens with `transfer`, which needs the subscriber's signature
  inside every provider charge; a provider charging alone failed and the
  subscription went past due. They now use `transfer_from` with the contract
  as spender. **Breaking:** before the first pull-mode charge (or auto-topup)
  the subscriber calls the token's `approve(subscriber, <subscription
  contract>, amount, live_until_ledger)`; co-signing charges no longer
  works. The allowance is shared by all of a subscriber's subscriptions in
  the contract for that token. Prepaid charges are unchanged. See
  `docs/contracts/subscription-payments.md`.
- **Testnet vesting runs the fixed contract.** The funder-pays vesting build
  (`develop@17f8f9e`, WASM `bfb598b9…7f58`) is deployed at
  `CDGZGADUTF7MZZBD5ST55FVEQBMA3WYLTKPAJL5Z6O5W6JPSJS5YD3ZJ` and proven end to
  end: one `create_schedule` co-signed by the funder moved 100 XLM in, a claim
  before the cliff paid 0, and the full claim emptied the contract
  (`docs/testnet/vesting-develop-17f8f9e-receipt.json`).
  `networks.testnet.contracts.vesting`, the README and the example site point
  to it. `scripts/contracts-testnet-proof.mjs` funds vesting through creation
  (no separate transfer) and takes `--only` and `--release`.
- **Example site: one plain style throughout.** The escrow demo and the issue
  board now use the home page's neutral design: one primary button style,
  no coloured backgrounds or gradient banner, a light transaction log, and
  dark mode. The board's copy is plain ("Open queue" instead of slogans).
  The home page's testnet section lists all six deployed contracts.
- **Testnet proof deployment is now the v0.2.0 release.** The escrow WASM
  attached to the v0.2.0 release (`b6cf21d1…fc53`) is deployed at
  `CAMBKWJEDXBSZ4VNA2OLSQ4GTDR7FGMXVAECJKVLI4XQ6JXDOOXHGGC5` and proven live in
  five rounds (release, both dispute outcomes, review window with early
  execution refused, buyer approval); transactions are in
  `docs/testnet/escrow-v0.2.0-receipt.json`. `networks.testnet`, the README
  proof table, the walkthrough and docs point to it. The SDK's top-level
  `Client` type now lists every escrow method (it listed only the 11 of the
  first deployment).
- **Example site redesign.** The Next.js example now opens on a plain home
  page (contracts, the testnet proof with transaction links, tooling) and the
  escrow demo moved to `/escrow`. All pages share one header and footer.

### Added
- **Stellar Wave budget panel** on the issue board. For each Wave (9, 10 and
  11 with their Drips dates; 12 until it is announced) it shows the 25,000
  point budget, the points assigned, the points remaining and how many more
  high, medium or trivial issues fit, plus each contributor's issues and
  points. An issue counts toward a Wave when it was assigned during that
  Wave, for the points of its complexity label; assigned issues without one
  are listed. It needs `GITHUB_TOKEN` and reads `/api/waves`.

### Fixed
- **Escrow demo: "Connect wallet" works again.** #685 removed the effect that
  marks the page as mounted, so the button stayed disabled on "Loading Stellar
  wallet connectors…" for everyone. The effect is back.
- The issue board (`/issues`) showed 43 closed issues instead of 408: it read
  a single page of 100 items, most of them pull requests. It now lists every
  open issue, takes the closed total from GitHub search, and says when the
  queue is empty. It also refetched in an endless loop, which exhausted
  visitors' GitHub API allowance; it now loads once, through a server route
  (`/api/issues`) cached for five minutes. An optional `GITHUB_TOKEN` raises
  the server's GitHub limit.
- `scripts/demo-testnet.sh` live mode works with the pinned stellar-cli 28:
  it passed `--output json`, which the CLI rejects, and had the seller call
  `release`, which is buyer-signed since the review-window change.

## [0.2.0] - 2026-12-07

### Added
- **Milestone-scheduled escrows.** `create_milestone_escrow(buyer, seller, arbiter, token, amounts, timeout)` stores an ordered plan of up to `MAX_MILESTONES` (20) positive amounts with an overflow-checked total. `approve_milestone(escrow_id, index)` is buyer-signed and pays exactly the next unpaid milestone (in order only), emitting `MilestoneReleased`. `get_milestones` reports each milestone's amount and status. A dispute freezes the unpaid milestones, and arbiter resolution, refunds and `refund_expired` settle only the unpaid remainder. Ad-hoc `release`, `release_partial` and `request_release` are closed for these escrows (new action-summary reason `MilestoneSchedule`). A fixed-seed proptest suite checks conservation and in-order payment, and TypeScript clients are regenerated.
- **TypeScript SDK typed event decoders.** `decodeEscrowEvent`, `decodeVestingEvent`, `decodeMultisigEvent`, `decodeSubscriptionEvent`, `decodeMarketplaceEvent` and `decodeDaoEvent` turn raw events into discriminated unions keyed by event name, return typed errors for unknown or malformed events, and are optionally wired into `createIndexer` via `decoders`. A test keeps them in sync with the ABI fixtures.

- Multi-signature wallets can confirm up to 16 transactions with one owner authorization.
- Subscriptions support mutually authorized price changes with prorated credit and a read-only catch-up quote.
- **Next.js example local demo state tools** (`packages/nextjs-example`):
  versioned JSON export, validated import, state inspection, and a confirmed
  reset flow for browser-only form state. Exports exclude chain-derived escrow
  IDs, secrets, signed transactions, wallet state, and network settings.
  Includes storage utility tests and a boundary note in the package README.
- **Marketplace settlement preview** (`preview_settlement`): returns royalty
  payments in registration order, total royalties, seller proceeds, and split
  rounding residue in a read-only query. Includes TypeScript bindings (#603).
- **JSON provenance verification** (`verify --json`): reports manifest
  artifact matches, hash mismatches, size drift, and missing artifacts (#587).
- **Deterministic test ledger progression** (`advance_ledger_to`): sets ledger
  sequence and timestamp on a test environment and rejects rewinds (#595).
- **Works with OpenZeppelin Stellar Contracts, proven on testnet**
  (`docs/OPENZEPPELIN.md`, `scripts/openzeppelin-token-proof.py`,
  `docs/testnet/openzeppelin-token-receipt.json`): a token built from
  OpenZeppelin's `fungible-pausable` example (v0.8.0) went through Forge's
  deployed escrow (release, dispute refund) and a vesting contract. While the
  token was paused, release failed with `TokenTransferFailed` and the escrow
  kept the funds; after unpause it succeeded. Every token was accounted for.
  The README now leads with the payment flows OpenZeppelin does not cover.
- **ForgeGuard scan-then-merge bot** (`.github/workflows/forgeguard.yml`,
  `scripts/forgeguard/`): scans every open pull request for supply-chain
  malware patterns without checking out or executing PR code, publishes a
  `ForgeGuard / malware-scan` status, and squash-merges a PR only once a
  maintainer has approved the current head, CI is green and the scan is
  clean. `check-repo-hygiene.sh` now also accepts a ref to check a commit
  without checking it out. See `docs/FORGEGUARD.md`.
- **Opt-in accrual / recoupment ledger for marketplace royalties** (`set_royalty`,
  `distribute`, `settle_sale`, `settle_sales`, `distribute_accrued`):
  collections can opt into accrual mode at configuration time; sales then
  credit the royalty share to a per-`(collection, token)` ledger held in
  contract custody instead of paying the recipient immediately. `distribute_accrued`
  pays the full accrued balance to the configured recipient atomically, debiting
  the ledger before the outbound transfer and rolling back on failure to
  prevent double sweeps. New read-only views `get_accrued` and
  `get_recipient_accrued` expose the ledger. The accrual flag is immutable
  once a collection has settlement history; new `ForgeError::InvalidState`
  rejects a flip, and `ForgeError::AccrualEmpty` rejects a sweep with no
  balance. Includes conservation, auth, interleave, and rollback coverage
  (issue #251).
- **DAO proposal dependency DAG** (`requires` and `conflicts_with`): proposal
  creation validates same-contract references and cycles with iterative DFS;
  permissionless dispatch waits for requirements and stops after a conflict
  executes. `get_dependencies` exposes edges, and `Proposed.data` includes
  them. This changes the `propose` client signature and stored `Proposal`
  shape; regenerate DAO client bindings and treat existing deployed records as
  requiring an explicit migration before upgrading (none is included here).
- **Opt-in prepaid subscription balances** (`deposit`, `withdraw_balance`):
  subscribers can pre-fund a subscription; provider-authorized `charge` debits
  exact period amounts from contract custody and follows the existing
  `PastDue` retry policy when funds are insufficient. Explicit and retry-limit
  cancellation refund the exact remainder. The optional `prepaid_balance`
  field distinguishes pull mode from prepaid mode, and deposits, debits, and
  refunds emit typed events. Includes conservation property coverage across
  randomized lifecycle interleavings (issue #250).
- **Read-only vesting schedule record view** (`get_schedule`):
  returns the complete stored linear `VestingSchedule` (beneficiary, token,
  total amount, start, cliff, duration, claimed, stored status) for an
  existing id, mirroring `get_tranche_schedule` and the workspace's other
  record views (`get_escrow`, `get_tx`, `get_proposal`,
  `get_subscription`). Unknown ids and tranche ids return
  `ForgeError::NotFound`; no authorization, no state change (issue #125).
- **Read-only marketplace sale quote** (`quote_sale` -> `SaleQuote`):
  returns the exact split a settlement would apply (`gross`, effective
  `royalty_bps`, `royalty_amount`, `seller_net`) so integrators display the
  contract's own basis-point math instead of a parallel off-chain
  implementation. Settle-parity by construction — the quote reuses the
  settlement paths' `effective_bps` + `split` resolution, floor rounding
  included, and `royalty_amount + seller_net == gross` exactly;
  `NotFound` for unregistered collections, `InvalidInput` for
  `amount <= 0`; a `Disabled` configuration quotes at zero bps, matching
  `settle_sale`'s settle-in-full behavior; no auth, no storage mutation,
  no events (issue #126).
- **Consolidated TTL policy in shared-utils** (`soroban_forge_shared_utils::ttl`
  + `bump_entry`): the byte-identical TTL constants (30-day `BUMP_AMOUNT`,
  one-day `BUMP_THRESHOLD` margin) and the persistent-entry bump helper
  that were copy-pasted across the settlement contracts now live in one
  place, generic over any `IntoVal<Env, Val>` storage key so future
  persistent-storage migrations can adopt it unchanged. `escrow`,
  `multi-sig-wallet`, `marketplace-royalties`, and `dao-governance` now
  delegate to it; behavior and constant values are unchanged (issue #127).
- **Atomic batch settlement** for marketplace royalties
  (`settle_sales`): settles up to `MAX_SETTLE_SALES` (20) sales of one
  collection in a single invocation against one collection + one payer
  authorization, so marketplaces can clear an order batch (or a payout
  sweep) in one transaction instead of one per sale. Per-sale split math,
  seller-then-recipient transfer order, and zero-share skips are identical
  to `settle_sale`; every validation (config, cap, per-sale `amount > 0`,
  aggregate split math checked against the stored summary) runs before the
  first transfer, the cumulative summary is committed exactly once per call
  with the batch's aggregate deltas, and any failure — including a later
  sale's transfer after earlier sales succeeded — rolls the whole
  invocation back. No new storage keys.
- **Negative-authorization test suite** for escrow
  (`crates/escrow/src/authz.rs`, 19 tests): per entrypoint, proves a wrong
  signer is rejected by the host, that an armed signature cannot be
  replayed over different arguments (create over a changed amount, deposit
  pull over a changed amount), that a dispute claim requires the claimant's
  own signature, and that a blank envelope aborts every state-changing
  call without writing state. Includes `env.auths()` assertions pinning the
  authorized-invocation tree of every payout path. Verified finding, now
  documented: contract self-authorization is implicit in the Soroban host,
  so the recorded tree for a payout is the party's entrypoint frame only —
  and a seller signature alone legitimately completes a release.
- **Reviewer walkthrough** (`docs/WALKTHROUGH.md`): step-by-step expected
  output for verifying the repo end-to-end, including the testnet receipt
  round.
- **Provenance manifest gate** (`scripts/provenance.sh` + a CI job):
  builds all six contract WASMs, records SHA-256 hashes per artifact at a
  named git revision into `provenance-manifest.json`, verifies them from a
  clean rebuild, and uploads the manifest as a CI artifact.
- **Mainnet deploy + smoke script** (`scripts/deploy-mainnet.sh`): mirrors
  the testnet demo against Pubnet — same three escrow rounds over a
  zero-value smoke asset, with an explicit cost-confirmation gate,
  best-effort XLM preflight (stroop-correct), idempotent trustlines,
  WASM-hash cross-check against the provenance manifest, and explorer
  receipts. Prepared, not yet executed: needs four pre-funded mainnet
  identities (human step). Known limitation: the installed stellar CLI
  version may disagree with the preflight invocations — the script then
  warns and continues rather than failing mid-run.

- **Randomized property suite** for the escrow contract (`props.rs`,
  proptest): P1 conservation over random terminal paths, P2 pool
  conservation under storage-tampering adversaries (`env.as_contract`),
  P3 fund safety over arbitrary call sequences checked against an
  independent state-machine mirror, including outsider-dispute
  rejection. Escrow tests 27 → 30; workspace 107. The suite's first run
  caught a bug — in the test's own conservation formula, fixed, with the
  minimal counterexample preserved in a comment.
- `docs/REJECTION-PROOFING.md` (pre-submission checklist with owners)
  and `docs/DESIGN-PARTNER-OUTREACH.md` (pilot outreach template).
- **Generated TypeScript client** for the deployed escrow contract
  (`packages/typescript-sdk`, published as `@soroban-forge/escrow-client`):
  produced by `stellar contract bindings typescript` from the testnet
  contract's ABI, with the deployed contract ID embedded and every
  method typed with doc comments from the Rust source. Replaces the
  v0.1.0 console-log placeholder SDK.
- `docs/GRANT-APPLICATION.md`: application narrative with the live
  testnet proof links, the rejection-cause resolutions, and a
  tranche-scoped ask.
- Escrow test suite grew from 16 to 27 tests, including a **conservation
  property** asserting `deposited == paid out` on every terminal path ×
  timeout combination, insufficient-balance failure ordering, dispute
  freeze coverage, and TTL-keeper behavior. Workspace total: 104 tests.
- `docs/FEATURE-STATUS.md` (per-entrypoint status matrix) and
  `docs/RESUBMISSION.md` (phased plan); `docs/KNOWN-LIMITATIONS.md`
  rewritten to the post-migration state.

- **Vesting contract** (implemented): `create_schedule`, `claim`, `claimable`,
  and `get_status` with linear release after a cliff, `require_auth`
  enforcement, checked arithmetic, and 21 in-crate `Env`-based tests covering
  the cliff/duration boundaries, no-overpay claims, overflow reporting, and
  missing-schedule errors.
- **Multi-sig wallet contract** (implemented): `initialize`, `submit`, `confirm`,
  `execute`, `get_threshold`, and `get_tx` with owner/threshold configuration,
  one-confirmation-per-owner enforcement, `require_auth` checks, and 18
  in-crate `Env`-based tests.
- **DAO governance contract** (implemented): `propose`, `vote`, `execute`, and
  `get_proposal` with voting deadlines, one-vote-per-voter enforcement,
  majority finalization, and 16 in-crate `Env`-based tests.
- **Subscription payments contract** (implemented): `subscribe`, `charge`,
  `cancel`, and `get_subscription` with period-based billing that catches up
  one period per call, and 12 in-crate `Env`-based tests.
- **Marketplace royalties contract** (implemented): `set_royalty`, `distribute`,
  and `get_royalty` with basis-point royalty splits capped at 100%, and 10
  in-crate `Env`-based tests.

### Changed
- **soroban-sdk 27.0.6 → 28.0.0 → 29.0.1.** soroban-sdk 28 requires a
  spec-shaking build, so contracts, CI and the CLI now build WASM with
  `stellar contract build` (stellar-cli 28.0.0) instead of plain
  `cargo build --target wasm32v1-none`. README and testnet proof updated for
  SDK 29. The compiler is pinned to Rust 1.96.0 in `rust-toolchain.toml` so
  checked-in WASM and generated clients are reproducible.

- **Escrow release now has a review window (breaking).** The seller asks to be
  paid with `request_release(escrow_id, amount)` (all or part, for
  milestones); the buyer can `approve_release` to pay at once or `dispute`
  during the window; when it ends anyone can `execute_release`. Baskets use
  `request_release_basket`. The window is set per escrow with
  `create_escrow_with_review` (60 s to 30 days) or defaults to 3 days. While a
  request is pending, the buyer cannot refund after the deadline
  (`ReleasePending`, a new error code 16); requests are only accepted before
  the deadline, and any payout, refund or dispute clears them.
  `release`, `release_partial`, `release_basket` and `release_partial_basket`
  are now **buyer**-signed direct payments; until now they were seller-signed,
  which let a seller pay themselves before the buyer could dispute.
  Regenerated TypeScript clients; new tests in `review_tests.rs` and property
  test P7 (random sequences over the new flow keep funds conserved).

- **Workspace migrated to soroban-sdk 27.0.6 on stable Rust** (was 21.5.1
  pinned to Rust 1.96.0). Contracts build for `wasm32v1-none` (escrow
  WASM: ~18 KB). Test registration uses `env.register(Contract, ())`.
- **Escrow contract rebuilt as the flagship primitive** (v0.1.0's was a
  state machine only):
  - Real SEP-41 token settlement — `deposit` pulls from the buyer,
    `release`/`refund`/`resolve` pay out — with **transfer-before-state
    ordering** so a failed transfer leaves storage untouched.
  - **Dispute flow implemented**: `dispute(escrow_id, claimant)` by the
    buyer or seller, `resolve(escrow_id, in_favor_of_seller)` by the
    arbiter, final. `Disputed` is now a live state, not reserved.
  - **Release is seller-confirmed** (the paid party confirms delivery);
    the v0.1.0 buyer-confirmed semantics are gone.
  - **Lifecycle events**: `EscrowCreated`, `Deposited`, `Released`,
    `Refunded`, `Disputed`, `Resolved`, `Cancelled` (escrow id as topic).
  - **Per-record persistent storage** with TTL bumps on every write and a
    permissionless `touch_ttl` keeper entrypoint; only the id counter
    remains in instance storage.
  - `create_escrow` now takes the `token` address; timeout refund
    semantics unchanged.
- Token failures are bucketed as `ForgeError::TokenTransferFailed`
  (new shared error variant, code 11) rather than forwarding opaque
  token discriminants.
- Workspace version bumped to 0.2.0 (path-dependency versions updated).

### Removed
- Internal maintainer-process docs (`docs/maintainers/`) and
  `.github/settings.yml` from the public tree; contributor-facing work remains
  tracked as labeled [issues](https://github.com/Meet-hybrid/soroban-forge/issues).

### Fixed
- **`refund_expired` refunded the full original amount, even after partial
  releases.** Because every escrow of a token is held by the same contract,
  the extra was taken from other escrows' funds. It now refunds only the
  remaining balance (regression test
  `refund_expired_returns_only_what_is_left_after_partial_releases`).

- **Security audit is clean without ignores.** `time` was updated to
  0.3.47 in the lockfile, clearing RUSTSEC-2026-0009 (an earlier note
  claimed the SDK 27 migration removed it — it did not; the advisory
  remained and CI correctly failed). The unused direct `rand` dependency
  was dropped, and the weekly audit workflow's stale ignore was removed.
  Remaining audit output is warnings only, both transitive and not
  actionable from this workspace: `paste` (unmaintained, via
  soroban-sdk) and `rand` 0.8 (unsound edge case, via
  soroban-env-host's crypto stack); warnings do not fail the gate.

### Security
- `curve25519-dalek` 5.0.0 → 5.1.0 (RUSTSEC-2026-0620) and `serde_json`
  1.0.154 → 1.0.157 (RUSTSEC-2026-0649, RUSTSEC-2026-0650).
- Two advisories are ignored, each with its reason in `.cargo/audit.toml`,
  because no fix is reachable from this workspace:
  RUSTSEC-2026-0387 (`crypto-bigint` 0.5.5 via soroban-sdk's
  `elliptic-curve` 0.13) and RUSTSEC-2026-0620 for the `curve25519-dalek`
  4.1.3 copy that soroban-sdk 29 still pulls in through `ed25519-dalek` 2.2
  (its affected AVX-512 backend only builds on nightly Rust).
- The weekly Security Audit workflow can open advisory issues again
  (`issues: write`) and no longer passes inputs `audit-check@v2` rejects.

## [0.1.0] - 2026-08-04

### Added
- Virtual Cargo workspace of nine crates with shared `workspace.package`
  metadata (version, edition, rust-version, license, repository).
- `shared-utils` crate: `ForgeError`, `StorageEntry` storage pattern, and
  shared types (`Party`, `TimeBounds`, `PaginatedResult`, `PaginationCursor`).
- `test-utils` crate: Soroban `Env` test harness (`new_env`) and mock account
  sets (`TestAccounts`).
- **Escrow contract** (implemented): `create_escrow`, `deposit`, `release`,
  `refund`, `cancel`, and `get_status` with `require_auth` authorization,
  deadline-based refunds, checked arithmetic, and 16 in-crate `Env`-based
  tests covering the full state machine and error paths.
- Public interfaces and storage types for the vesting, multi-sig-wallet,
  dao-governance, subscription-payments, and marketplace-royalties contracts
  (implementations land via the issue backlog).
- Developer CLI (`soroban-forge-cli`) with `build`, `test`, `lint`, and
  `deploy` subcommands, wired into the workspace.
- Language bindings and examples under `packages/`: TypeScript SDK, Next.js
  reference application, and deployment templates (not covered by workspace
  CI).
- Continuous integration (`.github/workflows/ci.yml`): Rustfmt, Clippy
  (`-D warnings`), Build, Test, Security Audit, and a WASM Size Check with a
  per-contract size budget; a `Release` workflow that builds WASM artifacts
  and drafts a GitHub release on `v*` tags.
- Maintainer tooling: reusable `scripts/` for label and issue creation.
- MIT OR Apache-2.0 dual license, security policy, and contribution
  guidelines.

### Changed
- Committed `Cargo.lock` for reproducible builds; all CI cargo commands use
  `--locked`.
- Replaced raw `Val` fields used under `#[contracttype]` with serializable
  `Bytes` (`StorageEntry`, `PaginatedResult`, `WalletTx`, `Proposal`).
- Corrected repository URLs and the CI badge from `teachlink` to
  `Meet-hybrid`.
- Pinned the toolchain to Rust 1.96.0 (`rust-toolchain.toml` and CI): the
  pinned soroban-sdk 21.x does not compile on newer stable toolchains.
- Main branch protection: one approving review required (repository
  administrators exempt), six required status checks, linear history.
- Dependabot updates grouped to reduce pull-request noise; risky major
  bumps (soroban-sdk, rand) intentionally ungrouped for triage.

### Fixed
- CI WASM-size check built no WASM artifacts silently; it now builds with
  `--target wasm32-unknown-unknown` and fails when no artifacts are produced.
- Escrow WASM build failure (missing `#![no_std]`).
- `audit.yml` invalid YAML and missing `checks: write` permission.
- CLI crate did not compile and was excluded from the workspace; rewired,
  clippy-clean, and smoke-tested.

### Security
- `unsafe` code is forbidden workspace-wide.
- `cargo audit` runs in CI. `RUSTSEC-2026-0009` (`time` 0.3.44) is a
  transitive dependency of the pinned soroban-sdk 21.x chain, is not
  compiled into the workspace graph, and is ignored in CI with rationale
  until the soroban-sdk 27 migration (issue #14) removes it.
