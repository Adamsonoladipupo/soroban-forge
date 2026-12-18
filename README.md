# Soroban Forge

[![License](https://img.shields.io/badge/License-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![CI](https://github.com/Meet-hybrid/soroban-forge/actions/workflows/ci.yml/badge.svg?branch=develop)](https://github.com/Meet-hybrid/soroban-forge/actions/workflows/ci.yml?query=branch%3Adevelop)
[![Rust](https://img.shields.io/badge/Rust-1.96.0-orange)](rust-toolchain.toml)
[![soroban-sdk](https://img.shields.io/badge/soroban--sdk-30.0.0-654FF0)](Cargo.toml)

**Soroban Forge** is the payment layer for Stellar smart contracts: **escrow,
vesting, subscriptions and royalty settlement** that move real SEP-41 tokens,
plus a DAO with proposal bonds, a multi-sig wallet with withdrawal limits, a
developer CLI and TypeScript bindings.

It works with any SEP-41 token, including tokens built with
[OpenZeppelin Stellar Contracts](https://github.com/OpenZeppelin/stellar-contracts):
use OpenZeppelin for the token and its access control, and Forge for the money
flows on top. That combination has been
[run on testnet](docs/OPENZEPPELIN.md#testnet-proof): escrow, a paused token,
a dispute and vesting, with every token accounted for. See
[Soroban Forge and OpenZeppelin](docs/OPENZEPPELIN.md).

## Proof at a glance

All six contracts from the **v0.2.1 release are deployed and run end to end on
Stellar testnet**, each from the release asset whose SHA-256 is in the
release's `provenance-manifest.json`. Every step below was executed live on
2026-12-09 with native XLM through the generated TypeScript clients, and every
transaction is in
[docs/testnet/contracts-v0.2.1-receipt.json](docs/testnet/contracts-v0.2.1-receipt.json);
rerun it with [scripts/contracts-testnet-proof.mjs](scripts/contracts-testnet-proof.mjs).
Check that all six deployed contracts match the release byte for byte with
`bash scripts/verify-testnet-deployments.sh` (read-only, no keys), and see the
[walkthrough](docs/WALKTHROUGH.md) for each step with expected output.

| Artifact        | Value                                                                                         |
| --------------- | --------------------------------------------------------------------------------------------- |
| Network         | Stellar Testnet (`Test SDF Network ; September 2015`)                                         |
| Escrow contract | `CBYCNDVIYDPVJ4BH24NCUISNOBVBVB4FQWAYSN6MXYP35BRR43APNAIS`                                    |
| WASM sha256     | `d532340f0ddaeb0faaafbdab3913a48a7715ffd2bcff8b36b739195f6da401a4`                            |
| Built from      | [v0.2.1 release](https://github.com/Meet-hybrid/soroban-forge/releases/tag/v0.2.1) asset · commit `645c9d2` · soroban-sdk 29.0.1 · rustc 1.96.0 · 74,769 bytes |
| Deployed        | [deploy](https://stellar.expert/explorer/testnet/tx/b82ddee026eeeddcda310862f0d803998918bd95ba328353f75a640afc27b736) |
| Token           | native XLM (SAC `CDLZFC3S…CYSC`), 5 XLM per escrow                                             |

| Round | Flow                                                                         | Result |
| ----- | ---------------------------------------------------------------------------- | ------ |
| A     | create → deposit → release (buyer pays the seller)                           | Completed · [release](https://stellar.expert/explorer/testnet/tx/7e1f466d5b0bb6d756203563fb87fe6fbebef45b1e56ec7d63f7d461c39f8b36) |
| B     | create → deposit → dispute (buyer) → release refused (`#3`) → arbiter resolves for the seller | Completed · [resolve](https://stellar.expert/explorer/testnet/tx/1f83e19643f63d006ec7a1178056cd4eae483c7b2e792b98aaf12fd788ce9eb2) |
| C     | create → deposit → dispute (seller) → arbiter resolves for the buyer         | Refunded · [resolve](https://stellar.expert/explorer/testnet/tx/313808efb28f0eac9eee7ae19f6d6c627591802665b247109888bc9f9e27fe17) |
| D     | 60 s review window: seller requests → execute refused early (`#7`, `DeadlineReached`) → executed after the window | Completed · [execute](https://stellar.expert/explorer/testnet/tx/b5ab2e5abf8eeaacbd3dd677a2dce93641777c59220d919d23f038fbf1659399) |
| E     | 60 s review window: seller requests → buyer approves at once                 | Completed · [approve](https://stellar.expert/explorer/testnet/tx/d1f7575a3f06f3b96b7c439ac93652739ebb47d86212ec3720dcfee091f7beeb) |

The contract held 0 before the first round, 5 XLM while an escrow was funded,
and **0 after all five**: everything deposited was paid out or refunded,
matching the in-repo conservation property test.

### The other five contracts

| Contract | Address | What ran | Contract balance |
| --- | --- | --- | --- |
| Vesting | [`CD6WITI5…MEO5WH4`](https://stellar.expert/explorer/testnet/contract/CD6WITI5QWDSD5Y35JVEQHARJUQMZJHSLHQTFKAZC4RQZ62YZMEO5WH4) | Creating the schedule is the deposit: the funder co-signs and 100 XLM moves in the same transaction [tx](https://stellar.expert/explorer/testnet/tx/f23a452d287b3dd67a3f587bffedf597ebbcf100242ffe77cc1147cd4bfc2659); a claim before the 20 s cliff pays 0; after 60 s the beneficiary claims all 100 [tx](https://stellar.expert/explorer/testnet/tx/f315064737e3c4529f2da5c2f2722162461f5399a787b893f58e0bf5e56e6cd7) | 0 → 100 → 0 |
| Multi-sig wallet | [`CAKJPYC3…ZYHIOV2`](https://stellar.expert/explorer/testnet/contract/CAKJPYC3GBPWN5PS52PJSJP7CBWJ2ERRULW2ZOSTZX5KMKKU7ZYHIOV2) | 3 owners, threshold 2: executing with 1 confirmation is refused (`#3`); with 2, 40 XLM [tx](https://stellar.expert/explorer/testnet/tx/0877d2ac97cf204aa4c17e17247195b2e3fe5b012ddc2c54c9a77ea3c9fef6cf) and then 60 XLM [tx](https://stellar.expert/explorer/testnet/tx/1ed4a26704a32446aa0cedec8ade199c8443c17b9db974422b7569ce05f095d8) are paid out | 100 → 0 |
| DAO governance | [`CB2CERPP…B2H37N7`](https://stellar.expert/explorer/testnet/contract/CB2CERPP2KVDRJWVUATATMEXDX4QSGYCQFE7WVZDMNWCI6UK4B2H37N7) | 10 XLM bonds: A is voted down and its bond goes to the treasury [tx](https://stellar.expert/explorer/testnet/tx/6564983d7b259f651659547bfc97a3ae669e729f3a052a5d6d66fdd56be8565e); B is cancelled before voting and refunded [tx](https://stellar.expert/explorer/testnet/tx/72f44c47bc655d5717e19b716eab143f0f522e4499084e3ae76c6707aec2b760); C passes [tx](https://stellar.expert/explorer/testnet/tx/d235f22a66a3ed47f5fcc01e008cc36edbf1367962e027f9b70fc31c78ff50b2) | 30 → 10 (C's bond, held until its action runs) |
| Subscription payments | [`CDA5VN3W…6YSVWZQ`](https://stellar.expert/explorer/testnet/contract/CDA5VN3WTDNZRMWX25SF6TD34IO6GJ7PSGFPFJC5U6AKUNTL56YSVWZQ) | 20 XLM prepaid; a charge before the period pays 0; two 5 XLM charges [tx](https://stellar.expert/explorer/testnet/tx/63a1284fd25fdeb9bc1e13014791041f390fc43ac61f75be97ba332370edd0f8); a charge while paused is refused (`#3`); cancel refunds the 10 XLM left [tx](https://stellar.expert/explorer/testnet/tx/044f7c5b62cd2b902a69927655680bec1bf8e6b7cfd3347dd443bed65b5491c2). Pull mode, no deposit: the provider's charge with no allowance moves nothing [tx](https://stellar.expert/explorer/testnet/tx/44b8eaab86ba0f1a4daf455e1e1b060fd6a2af27f3f706f510e9488dbbdb6c17); after the subscriber's `approve` [tx](https://stellar.expert/explorer/testnet/tx/8533a70e0c9ac09c6040747d411c30b3219292e5ccd4fdf6a8e6f997f519c516), the provider alone charges 2 XLM [tx](https://stellar.expert/explorer/testnet/tx/d6eb34452ed8ed942cd7e5c0b348b337a61487e4197ab8f085498ac7432b5d7c) | 20 → 0 |
| Marketplace royalties | [`CDESTXLK…EWEXIY3HS`](https://stellar.expert/explorer/testnet/contract/CDESTXLKT5FCNHCFBMFKYT6DB4TBDOLLGCTDFBXDTQXPXIEEWEXIY3HS) | 5% royalty; a 100 XLM sale signed by payer and collection pays the seller exactly 95 and the recipient exactly 5 [tx](https://stellar.expert/explorer/testnet/tx/98ec48c146f5c45b49307d6715bcc2636fded0b08b6a5e4dba8167e608296ec9) | never holds funds |

### Release artifacts for all six

Each contract runs the WASM attached to the
[v0.2.1 release](https://github.com/Meet-hybrid/soroban-forge/releases/tag/v0.2.1)
(commit `645c9d2`, soroban-sdk 29.0.1, rustc 1.96.0). The hashes are also in
[docs/testnet/contracts-v0.2.1.sha256](docs/testnet/contracts-v0.2.1.sha256),
which the check below reads.

| Contract | WASM SHA-256 | Bytes | Deployed |
| --- | --- | --- | --- |
| Escrow | `d532340f0ddaeb0faaafbdab3913a48a7715ffd2bcff8b36b739195f6da401a4` | 74,769 | [b82ddee0](https://stellar.expert/explorer/testnet/tx/b82ddee026eeeddcda310862f0d803998918bd95ba328353f75a640afc27b736) |
| Vesting | `5d09c04f14f36e8f7f213d3c43494d2049c9f270818aae02dc7e15a1dc32fa4c` | 51,365 | [545b4029](https://stellar.expert/explorer/testnet/tx/545b4029b69b4477d91dbb32f3fdab67d336dc68b077a9da83ab208567644170) · [4917bf84](https://stellar.expert/explorer/testnet/tx/4917bf84a9ba4eda11ae3d1e6a792a01c850ef34ba18697494e5e0e05ea9dc32) |
| Multi-sig wallet | `e73b7999f029f6d4236e3ec93f739074b81ea2acdd3b2dcb793c8f7508251dbf` | 56,222 | [15cb5a4e](https://stellar.expert/explorer/testnet/tx/15cb5a4e75a8c7882fe19a7e6a224c603d3f34d1c22a83b56c41d51979f9550e) · [9727fd6e](https://stellar.expert/explorer/testnet/tx/9727fd6e05a134a9a0174c23dfac56fb06f4f02a6cb7b4b181a1863007824a90) |
| DAO governance | `a98fabcc33b5cd4f0f61935d61c7d493c6e5da7a2a457cb3ba00a2324f49be27` | 50,845 | [263344c7](https://stellar.expert/explorer/testnet/tx/263344c7396bac40ad3efebd13bc1b419851f976bb8740815b23c700bd26ae89) · [ef05a2ed](https://stellar.expert/explorer/testnet/tx/ef05a2ed915eb4344318784bf4608ea4ab7b777c693e9918428b02342fa42b60) |
| Subscription payments | `586d9f909dc32bd1f168c54045661e0e85cb13fb01e2145823525d9591342332` | 58,036 | [c62de2cf](https://stellar.expert/explorer/testnet/tx/c62de2cfdc5a1a0adc747afabfc2cba4a48097965f7613605e913dc1938fd585) · [863c1638](https://stellar.expert/explorer/testnet/tx/863c1638cf41aa857f61e9a66c755e7d38774f63c7f895d9d739f46f8ff01390) |
| Marketplace royalties | `e1c566758347d0010fb7f30d59ae5cbac98a98b601ea310114835d941c5e8559` | 40,540 | [91c6c0c6](https://stellar.expert/explorer/testnet/tx/91c6c0c657ce669885bc40d641c98959c352e3fab4615652cd3991b2eb6a87a0) · [f2b69179](https://stellar.expert/explorer/testnet/tx/f2b69179fb5aaa78cb4bb78fa4bb7a93e59b1a5b8f120d41daa5b73648a1721e) |

The homepage's testnet proof section lists every step of each run, with a
link to each transaction.

**Do not use the v0.2.0 vesting or subscription contracts.** v0.2.0 vesting
(`CBUEGEOJ…BB4AP4`, and the original release WASM) lets anyone create an
unfunded schedule and claim other schedules' deposits; v0.2.1 fixes it (#822).
In v0.2.0 subscriptions a pull-mode charge needs the subscriber's signature, so
a provider cannot bill alone (#826). Earlier proofs stay in `docs/testnet/` for
the record.

DAO proposal C passed but its action was not run: executing a passed proposal
calls `execute(Bytes)` on a target contract, and none of the six contracts is
such a target, so C's bond stays held. Error `#3` is `InvalidInput`.

### Verify the deployed contracts

[scripts/verify-testnet-deployments.sh](scripts/verify-testnet-deployments.sh)
fetches the WASM deployed at each of the six proof addresses and compares its
SHA-256 with the release hash recorded in
[docs/testnet/contracts-v0.2.1.sha256](docs/testnet/contracts-v0.2.1.sha256).
It needs the [Stellar CLI](https://developers.stellar.org/docs/tools/cli) and
network access, but no keys or funds:

```bash
bash scripts/verify-testnet-deployments.sh
# ok        soroban_forge_escrow.wasm  CBYCNDVI…APNAIS  (74769 bytes)
# ...
# all 6 deployed contracts match the recorded release hashes
```

For escrow there is also a scripted smoke flow.
[scripts/demo-testnet.sh](scripts/demo-testnet.sh) fetches the WASM deployed at
the escrow address and checks its SHA-256 against
[docs/testnet/escrow-wasm.sha256](docs/testnet/escrow-wasm.sha256). It needs the
[Stellar CLI](https://developers.stellar.org/docs/tools/cli) and network access,
but no keys or funds, and writes a machine-readable receipt:

```bash
bash scripts/demo-testnet.sh --verify-deployed --receipt artifacts/escrow-smoke-receipt.json
# verified sha256: d532340f…01a4 (74769 bytes)
```

`--dry-run` needs nothing at all, but only prints the planned flow and writes a
template receipt; it verifies nothing.

For a live `create_escrow → deposit → release` check, provide existing Stellar
CLI identities and explicit `ESCROW_ID` and `TOKEN_ID` values (a token other
than XLM, so transaction fees don't affect the balance checks). The live flow
first runs the same deployed-WASM check, then asserts `Completed`, verifies
successful transaction receipts contain the expected lifecycle events, checks
buyer/seller/contract conservation, and records transaction hashes in the JSON
receipt. It never creates, funds, prints, or commits keys. See the
[reviewer walkthrough](docs/WALKTHROUGH.md) for the complete command.

### Reproduce the deployed artifact

The deployed bytes are the `soroban_forge_escrow.wasm` attached to the
[v0.2.1 release](https://github.com/Meet-hybrid/soroban-forge/releases/tag/v0.2.1),
built by `release.yml` from the tagged commit and recorded in the release's
`provenance-manifest.json`:

```bash
gh release download v0.2.1 -R Meet-hybrid/soroban-forge -p soroban_forge_escrow.wasm
sha256sum soroban_forge_escrow.wasm
# d532340f0ddaeb0faaafbdab3913a48a7715ffd2bcff8b36b739195f6da401a4
```

To rebuild it from source, check out `v0.2.1` and run the same build as the
release workflow (`stellar contract build --locked --profile release --optimize=false`
with stellar-cli 28.0.0 and the pinned rustc 1.96.0). Built that way on a
separate Linux machine, all six v0.2.1 WASMs came out byte-for-byte identical
to the release assets.

To compare any local artifact without network access, use the CLI:
`soroban-forge inspect --dry-run --wasm <path> --expected <sha256>`.

The previous proof deployment (`CC227UDF…BZHSB`, built from `34c7f06` with
soroban-sdk 27) is still on testnet and is the one used by the
[OpenZeppelin token proof](docs/OPENZEPPELIN.md); it predates review windows.

> Honest notes: testnet only (no mainnet deployment); the smoke harness uses
> caller-provided CLI identities and never manages private keys; two-auth
> escrow creation was deliberately **rejected as a design** — a live
> `TxBadAuth` on every standard signing path during this demo motivated the
> buyer-only creation flow. See [docs/KNOWN-LIMITATIONS.md](docs/KNOWN-LIMITATIONS.md).

The goal is simple: stop rewriting the same contracts for every project. Pick a
well-documented foundation, audit it for your use case, and ship.

> **Status:** Under active development. The contracts are **not independently
> audited**; do your own security review before production use. All six
> contracts settle real SEP-41 tokens, and **escrow is the flagship**, verified
> by a conservation property test and the live testnet run above. See the
> [Feature Status Matrix](docs/FEATURE-STATUS.md) and
> [Known Limitations](docs/KNOWN-LIMITATIONS.md) for exactly what is and is not
> done.

## Contracts

| Contract                  | Description                                                                                                                                                                                                                                   | Status                                                      |
| ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| **Escrow**                | Three-party escrow for real SEP-41 tokens: `create` → `deposit` → `release_partial` / `release` / `refund` / `dispute` → `resolve` / `cancel`; partial-release accounting, arbiter dispute flow, lifecycle events, persistent storage and TTL | ✅ **Flagship** · conservation property verified |
| **Vesting**               | Time-locked token release with cliff and linear release (`create_schedule → claim / claimable`) — `claim` settles through a real SEP-41 transfer                                                                                              | ✅ Settlement                                    |
| **Multi-Sig Wallet**      | Multi-owner wallet with threshold-gated opaque and typed calls, optional transaction expiry, withdrawals with rolling limits, and owner/threshold governance; transaction records in persistent storage with TTL                              | ✅ State machine                                 |
| **DAO Governance**        | On-chain proposals with weighted voting and deadlines; SEP-41 bonds are pulled at `propose` and refunded or forfeited at terminal transitions; approved actions dispatch on-chain; proposer cooldown limits concurrent proposals              | ✅ **Bond settlement**                           |
| **Subscription Payments** | Recurring billing with provider opt-in (`subscribe` / `subscribe_on_behalf_of` → `charge` / `pause` / `resume` / `cancel`) — `charge` executes a real subscriber → provider SEP-41 transfer with past-due retry and auto-cancel               | ✅ Settlement                                    |
| **Marketplace Royalties** | Configurable royalty splits with real SEP-41 settlement: `settle_sale` pays the seller and recipient, and `settle_sales` atomically batches up to 20 sales                                                                                    | ✅ Settlement                                               |

Implementation work is tracked as scoped, labeled
[issues](https://github.com/Meet-hybrid/soroban-forge/issues).

The Next.js example can be deployed to Vercel directly from this repository;
see the [Vercel deployment guide](docs/VERCEL-DEPLOYMENT.md). The local SDK
is built as part of the deployment, so npm publication is optional.

## Architecture

```mermaid
flowchart LR
    subgraph Contracts["Contract crates"]
        escrow[escrow]
        vesting[vesting]
        multisig[multi-sig-wallet]
        dao[dao-governance]
        subs[subscription-payments]
        royalties[marketplace-royalties]
    end

    shared[shared-utils<br/>errors · types · storage patterns]
    testutils[test-utils<br/>Env harness · mock accounts]
    sdk[soroban-sdk 30.0.0 / macros 30.0.0]
    cli[cli<br/>21 developer subcommands:<br/>build · lint · test · deploy · deploy-check · new · scaffold-validate<br/>verify · invoke · keys · profile · decode-failure · events · inspect<br/>doctor · validate-plan · compare · storage-diff · simulate · ttl-audit · royalties]
    ts[typescript-sdk]
    net[(Stellar network)]

    Contracts --> shared
    Contracts --> testutils
    shared --> sdk
    Contracts --> sdk
    cli --> Contracts
    ts --> Contracts
    Contracts --> net
```

The workspace is a virtual Cargo workspace: each contract is its own crate so
it can be deployed and upgraded independently, while `shared-utils` and
`test-utils` keep error handling, storage patterns, and test harnesses DRY.

### Escrow lifecycle

```mermaid
stateDiagram-v2
    [*] --> Pending: create_escrow
    Pending --> Funded: deposit
    Funded --> Funded: release_partial (partial)
    Funded --> Completed: release_partial (final) / release
    Funded --> Refunded: refund (remaining balance)
    Pending --> Cancelled: cancel
    Funded --> Disputed: dispute (remaining frozen)
    Disputed --> Completed: resolve (seller wins)
    Disputed --> Refunded: resolve (buyer wins)
```

## Repository layout

```
soroban-forge/
├── crates/                   # Rust smart contracts and libraries
│   ├── shared-utils/         # ForgeError, storage patterns, shared types
│   ├── test-utils/           # Soroban Env test harness and mock accounts
│   ├── cli/                  # Developer CLI (see "Use the developer CLI")
│   ├── composition-tests/    # Cross-contract tests
│   ├── escrow/
│   ├── vesting/
│   ├── multi-sig-wallet/
│   ├── dao-governance/
│   ├── subscription-payments/
│   └── marketplace-royalties/
├── packages/                 # Language bindings and example apps
│   ├── typescript-sdk/       # @soroban-forge/escrow-client (generated from the deployed escrow ABI)
│   ├── vesting-client/       # @soroban-forge/vesting-client (generated)
│   ├── multi-sig-wallet-client/  # @soroban-forge/multi-sig-wallet-client (generated)
│   ├── subscription-payments-client/  # @soroban-forge/subscription-payments-client (generated)
│   ├── marketplace-royalties-client/  # @soroban-forge/marketplace-royalties-client (generated)
│   ├── dao-governance-client/  # @soroban-forge/dao-governance-client (generated)
│   ├── nextjs-example/       # Next.js testnet escrow demo (Freighter wallet)
│   └── deployment-templates/ # Docker and deployment templates
├── indexer/                  # Contract event schema and fixtures for indexers
├── docs/                     # Architecture, tutorials, best practices
├── templates/                # Contract scaffolding templates
└── scripts/                  # Testnet verification, client generation, maintainer tooling
```

Tests live inside each contract crate as Soroban `Env`-based test modules and
run through `cargo test --workspace`.

## Quick Start

### 1. Prerequisites

The workspace pins **Rust 1.96.0** in `rust-toolchain.toml` (rustup installs it
and the `wasm32v1-none` target on first use). soroban-sdk 30 contracts must be
built to WASM with the **Stellar CLI v30.1.0 or newer** (the version pinned by
CI); plain `cargo build --target wasm32v1-none` is rejected.

```bash
cargo install --locked stellar-cli       # or see developers.stellar.org/docs/tools/cli
stellar --version                        # 30.1.0 or newer
```

### 2. Clone and verify

```bash
git clone https://github.com/Meet-hybrid/soroban-forge.git
cd soroban-forge

cargo build --workspace --all-targets --locked   # compile everything
cargo test --workspace --all-targets --locked    # run the contract test suite
make lint                                        # fmt + clippy gates
```

### 3. Build a contract to WASM

```bash
stellar contract build --locked --package soroban-forge-escrow
# → target/wasm32v1-none/release/soroban_forge_escrow.wasm
```

### 4. Use the developer CLI

```bash
cargo run -p soroban-forge-cli -- --help
cargo run -p soroban-forge-cli -- build --release
cargo run -p soroban-forge-cli -- test --package soroban-forge-escrow
cargo run -p soroban-forge-cli -- scaffold-validate crates/my-contract
cargo run -p soroban-forge-cli -- doctor        # check your toolchain and environment

# Contract interaction
cargo run -p soroban-forge-cli -- invoke --contract <CONTRACT_ID> --function balance --network testnet
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --since <LEDGER> --network testnet

# Validate a transaction plan offline (text or --json report)
cargo run -p soroban-forge-cli -- validate-plan --plan crates/cli/fixtures/plans/valid-create-escrow.json --expected-network testnet
# Same validation command via its alias, plan
cargo run -p soroban-forge-cli -- plan crates/cli/fixtures/plans/valid-create-escrow.json --expected-network testnet --json
# Stream events in JSONL format for machine processing
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --jsonl
# Compare two local WASM contract interfaces
cargo run -p soroban-forge-cli -- compare old.wasm new.wasm --json
# Compare storage-relevant schemas for upgrade/migration risk
cargo run -p soroban-forge-cli -- storage-diff --source old.wasm --target new.wasm --json
# Follow live events, optionally filtering to a decoded topic name
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --stream --topic Transfer
# Emit one decoded event object per line for machine processing
cargo run -p soroban-forge-cli -- events --contract <CONTRACT_ID> --network testnet --format jsonl

# Check deployed contracts from a deployment manifest (alias: smoke)
cargo run -p soroban-forge-cli -- deploy-check --manifest artifacts/testnet-deployment-manifest.json --json
# Generate or inspect Stellar keys
cargo run -p soroban-forge-cli -- keys generate --json
cargo run -p soroban-forge-cli -- keys inspect GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF
# Profile simulated resource usage against budgets
cargo run -p soroban-forge-cli -- profile --contract <CONTRACT_ID> --function balance --network testnet --json
# Simulate a contract invocation without submitting a transaction
cargo run -p soroban-forge-cli -- simulate --contract <CONTRACT_ID> --function balance --network testnet --json
# Audit contract storage TTL and optionally write an extend-TTL plan
cargo run -p soroban-forge-cli -- ttl-audit --contract <CONTRACT_ID> --network testnet --threshold 50000 --format json
# Quote the payout breakdown for a marketplace-royalties sale
cargo run -p soroban-forge-cli -- royalties quote --collection <CONTRACT_ID> --amount 1000000 --network testnet
```

Commands: `build`, `lint`, `test`, `deploy`, `deploy-check` (alias: `smoke`),
`new`, `scaffold-validate`, `verify`, `invoke`, `keys`, `profile`,
`decode-failure`, `events`, `inspect`, `doctor`, `validate-plan` (alias: `plan`),
`compare`, `storage-diff`, `simulate`, `ttl-audit` and `royalties`. Run any
of them with `--help` for options. See [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)
for `validate-plan`/`plan` validation and network profiles,
[docs/cli/ttl-audit.md](docs/cli/ttl-audit.md) for `ttl-audit`, and
[docs/tutorials/deploying-to-testnet.md](docs/tutorials/deploying-to-testnet.md)
for `deploy-check`/`smoke` manifests.

### 5. Deploy to testnet

```bash
stellar contract deploy \
  --wasm target/wasm32v1-none/release/soroban_forge_escrow.wasm \
  --source-account <YOUR_KEYPAIR_NAME> \
  --network testnet
```

Then exercise the deployed contract with `stellar contract invoke` — e.g.
`create_escrow(buyer, seller, arbiter, token, amount, timeout)`, then
`deposit` (moves real tokens), `release`, `refund`, `dispute` + `resolve`,
or `cancel` per the lifecycle above.

## Development

```bash
make build         # cargo build --workspace --all-targets
make test          # cargo test --workspace --all-targets
make format        # cargo fmt --all
make lint          # cargo clippy --workspace --all-targets -- -D warnings
make audit         # cargo audit (requires cargo-audit)
make doc           # open rustdoc
```

### Regenerate the TypeScript clients

The six `packages/*-client` directories are generated bindings produced from
each contract's WASM. Regenerate them all from a clean local build with:

```bash
bash scripts/generate-clients.sh
```

This builds every contract for `wasm32v1-none` and runs the pinned Stellar
CLI's `stellar contract bindings typescript --wasm` for each one, wiping and
rewriting each package directory. Then build the packages:

```bash
(cd packages/typescript-sdk && npm install && npm run build)
(cd packages/nextjs-example && npm install && npm run build)
```

CI (`.github/workflows/ci.yml`) enforces: **Repo Hygiene · Rustfmt · Clippy
(-D warnings) · Build · Test · Security Audit · Dependency Policy · WASM Size
Check · Scaffold Check · TypeScript SDK · Provenance Manifest**, with `--locked`
for reproducible builds and a per-contract WASM size budget.

## Documentation

- [Getting Started](docs/tutorials/getting-started.md)
- [Writing Your First Contract](docs/tutorials/writing-your-first-contract.md)
- [Architecture](docs/architecture/architecture.md)
- [Contract Overview](docs/contracts/index.md)
- [Feature Status Matrix](docs/FEATURE-STATUS.md)
- [Known Limitations](docs/KNOWN-LIMITATIONS.md)
- [Storage Patterns](docs/architecture/storage-patterns.md)
- [Smart Contract Security](docs/best-practices/smart-contract-security.md)
- [Testing Strategy](docs/best-practices/testing-strategy.md)

## Contributing

We welcome contributions! Please read [CONTRIBUTING.md](CONTRIBUTING.md) for
our code of conduct and contribution process. Contributor-facing work is
scoped as labeled [issues](https://github.com/Meet-hybrid/soroban-forge/issues).

Contributions are **fork-first**: fork the repository, work on a branch in your
fork, and open a pull request against **`develop`** (the default branch). Each
issue lists its acceptance criteria and verification commands.

Once a maintainer approves the latest commit and CI is green,
[ForgeGuard](docs/FORGEGUARD.md) squash-merges the pull request automatically.
Approve only when the PR is ready to land, or add the `forgeguard:hold` label.

## Security

Please read [SECURITY.md](SECURITY.md) for how to report vulnerabilities.

## License

Licensed under either of

- [Apache License, Version 2.0](LICENSE-Apache)
- [MIT license](LICENSE-MIT)

at your option.

## Acknowledgments

Built for the Stellar developer community.
