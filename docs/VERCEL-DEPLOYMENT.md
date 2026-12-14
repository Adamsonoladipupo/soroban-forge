# Vercel deployment

Soroban Forge's Next.js example can be deployed to Vercel without publishing
the TypeScript SDK to npm. The repository-level `vercel.json` installs and
builds the local SDK first, then builds the app, so the SDK remains a private
workspace package.

> [!WARNING]
> **Testnet-Only & Unaudited Demonstration**
> The deployed example application is strictly intended for experimentation on
> **Stellar Testnet**. The smart contracts, client bindings, and example UI are
> **unaudited**. It must **not** be deployed or used with mainnet credentials,
> mainnet RPC endpoints, or real assets. Mainnet support is explicitly out of scope.

## Dashboard setup

1. Import the `Meet-hybrid/soroban-forge` repository into Vercel.
2. Leave **Root Directory** set to the repository root (`./`).
3. Keep the Next.js framework preset. The repository `vercel.json` supplies
   the install, build, and output settings.
4. Deploy.

The app supports two execution modes:
- **Demo / Local Mode**: Fully simulated in-memory contract execution for testing
  UI and escrow state transitions without a browser wallet or network latency.
- **Live Testnet Mode**: Connects to the deployed Stellar Testnet escrow contract
  (`CBYCNDVIYDPVJ4BH24NCUISNOBVBVB4FQWAYSN6MXYP35BRR43APNAIS`) using Freighter
  or any Stellar Wallets Kit connector.

The escrow demo needs no secrets. The issue board uses `GITHUB_TOKEN`, a
fine-grained token with read-only access to public repositories:

- `/api/issues` works without it, because it caches GitHub's answer for five
  minutes; the token only raises its rate limit.
- `/api/waves` (the Stellar Wave budget panel) needs it: assignment history
  is only available in bulk through GitHub's GraphQL API, which requires a
  token. Without it the panel says so and the rest of the board still works.

Wave dates live in `packages/nextjs-example/src/app/issues/waves.ts`. When
Drips announces a Wave, add its start and end there.

## Admin area

`/admin` lets a maintainer assign issues, approve fork workflow runs, approve
pull requests, update branches and squash-merge into `develop`. It is closed
until all three of these are set in Vercel (Project → Settings → Environment
Variables, Production only):

| Variable | What it is |
| --- | --- |
| `ADMIN_PASSWORD_HASH` | The admin password, hashed. Never the password itself. |
| `ADMIN_SESSION_SECRET` | Signs the login cookie. Changing it signs everyone out. |
| `GITHUB_ADMIN_TOKEN` | A fine-grained token that acts on GitHub as its owner. |

Make the first two on your own machine; the password is typed, not passed on
the command line:

```sh
node packages/nextjs-example/scripts/hash-admin-password.mjs
```

Make the token at GitHub → Settings → Developer settings → Fine-grained
tokens, with **Only select repositories: soroban-forge** and these repository
permissions: Actions (read and write), Contents (read and write), Issues
(read and write), Pull requests (read and write). Metadata (read) is added
automatically. Give it an expiry and renew it.

How it is protected:

- The password is checked on the server against the hash; the page and the
  token never reach the browser.
- Five wrong passwords lock that visitor out for fifteen minutes. The count is
  kept per server instance, so the slow password hash does most of the work:
  use 16 or more characters.
- A signed, HTTP-only, same-site cookie keeps you signed in for twelve hours.
- Every change must come from the site's own pages, so another site cannot
  make a signed-in browser act.
- Merges go only into `develop`, and only for the exact commit you saw; if new
  commits arrive, the merge is refused until you refresh.

Anyone with the password can merge into `develop`. If it leaks, change
`ADMIN_PASSWORD_HASH` and `ADMIN_SESSION_SECRET` and revoke the token.

Drips: each application made in the Drips app is posted on the issue as a
comment from the applicant, with hidden `wave:application-id` markers. The
admin page reads those, so it lists real applications with each applicant's
message, and shows people who only commented separately. Assigning there is
the same as assigning on GitHub, which Drips counts; assign before the pull
request is merged.

## Execution modes and state indicators

Visitors can distinguish simulated actions from live on-chain operations:

1. **Environment Indicators**:
   - The UI top bar displays an active mode badge (`DEMO / LOCAL` vs `LIVE / TESTNET`).
   - Each action card, input form, and participant listing displays a contextual
     badge indicating whether the target is in-memory local state or live contract RPC.
   - Activity log entries are explicitly tagged `[DEMO]` or `[LIVE]`.

2. **Transaction Lifecycle States**:
   - Every transaction transitions through distinguishable stages:
     - `1. Simulate`: Verifies contract preconditions and parameter validation.
     - `2. Sign`: Requests authorization (simulated key in Demo mode; browser wallet in Live mode).
     - `3. Submit`: Submits transaction envelope (in-memory commit or Stellar Testnet RPC broadcast).
     - `4. Status`: Shows a distinguishable `Confirmed` (with transaction hash and explorer link)
       or `Failed` card (with actionable error messages).

3. **Prerequisites for Live Transactions**:
   - The UI features a real-time prerequisites checklist for live transactions:
     - Browser wallet connector initialized.
     - Compatible wallet installed (Freighter, xBull, Albedo, Bitget).
     - Network configured to **Stellar Testnet** (`Test SDF Network ; September 2015`).
     - Funded account with testnet XLM (one-click Friendbot button provided).

## Why npm publication is optional

The SDK is currently consumed by the example app through the local
`file:../typescript-sdk` dependency. That is sufficient for the Vercel build
because the repository root is the build context.

Publishing `@soroban-forge/escrow-client` to npm is a separate distribution
step. It is only needed if external developers should install the SDK directly
with:

```bash
npm install @soroban-forge/escrow-client
```

Deploying the app does not modify GitHub issues, labels, comments, or project
history.
