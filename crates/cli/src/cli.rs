use clap::Args;
use clap::Subcommand;
use clap::ValueEnum;
use std::path::PathBuf;

#[derive(Args, Debug, Clone)]
pub struct BuildArgs {
    /// Crate to build; builds the whole workspace when omitted.
    #[arg(short, long)]
    pub package: Option<String>,
    #[arg(short, long, default_value_t = false)]
    pub release: bool,
    #[arg(short, long, default_value_t = false)]
    pub all_targets: bool,
    /// Build release WASM for the contract crates with `stellar contract build` (stellar-cli v25.2.0+), as CI does.
    #[arg(long, default_value_t = false)]
    pub wasm: bool,
    /// Check built WASM artifacts against the 150,000-byte contract budget (implies --wasm).
    #[arg(long, default_value_t = false)]
    pub check_size: bool,
}
#[derive(Args, Debug, Clone)]
pub struct LintArgs {
    #[arg(short, long, default_value_t = false)]
    pub fix: bool,
}

#[derive(Args, Debug, Clone)]
pub struct TestArgs {
    /// Crate to test; tests the whole workspace when omitted.
    #[arg(short, long)]
    pub package: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct DeployArgs {
    pub wasm: String,
    #[arg(short, long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    #[arg(short, long)]
    pub source: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct DeployCheckArgs {
    /// Deployment manifest emitted by `scripts/deploy-testnet.sh`.
    #[arg(long, default_value = "artifacts/testnet-deployment-manifest.json")]
    pub manifest: PathBuf,
    /// Contract key to check; repeat or comma-separate to select several.
    #[arg(long, value_delimiter = ',')]
    pub contract: Vec<String>,
    /// Network override; defaults to the manifest network, then `testnet`.
    #[arg(long)]
    pub network: Option<String>,
    /// Public source account for the simulation-only read check.
    ///
    /// The all-zero account is used by default; `--send no` never signs, so
    /// no secret key is involved.
    #[arg(
        long = "source-account",
        default_value = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"
    )]
    pub source: String,
    /// Emit a machine-readable JSON summary.
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct NewArgs {
    /// Contract name (alphanumeric, hyphens, or underscores).
    pub name: String,
    /// Destination directory path for the new contract.
    #[arg(short, long)]
    pub path: Option<std::path::PathBuf>,
}

#[derive(Args, Debug, Clone)]
pub struct ScaffoldValidateArgs {
    /// Path to a scaffolded contract directory; defaults to the current directory.
    #[arg(value_name = "PATH", default_value = ".")]
    pub path: PathBuf,
}

#[derive(Args, Debug, Clone)]
pub struct VerifyArgs {
    /// Path to a local WASM artifact to verify against a deterministic rebuild.
    #[arg(long)]
    pub wasm: Option<String>,
    /// Expected SHA-256 of the rebuilt artifact (hex, lowercase).
    #[arg(long)]
    pub expected: Option<String>,
    /// Provenance manifest to validate; defaults to `provenance-manifest.json`.
    #[arg(long, default_value = "provenance-manifest.json")]
    pub manifest: String,
    /// Print a JSON summary of manifest verification to stdout.
    #[arg(long, conflicts_with_all = ["wasm", "expected"])]
    pub json: bool,
    /// Crate to rebuild; inferred from the WASM file name when omitted.
    #[arg(short, long)]
    pub package: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct InvokeArgs {
    /// Contract address or alias
    #[arg(long)]
    pub contract: String,
    /// Function name to invoke
    #[arg(long)]
    pub function: String,
    /// Function arguments (key=value format)
    #[arg(long = "arg", action = clap::ArgAction::Append)]
    pub args: Vec<String>,
    /// Network name to use
    #[arg(long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Source account
    #[arg(long)]
    pub source: Option<String>,
}

#[derive(Args, Debug, Clone)]
pub struct KeysArgs {
    #[command(subcommand)]
    pub command: KeysCommand,
}

#[derive(Subcommand, Debug, Clone)]
pub enum KeysCommand {
    /// Generate a random Ed25519 keypair.
    Generate {
        /// Emit credentials as machine-readable JSON.
        #[arg(long)]
        json: bool,
    },
    /// Decode and inspect a Stellar public key, contract id, or secret seed.
    Inspect {
        /// A G..., C..., or S... StrKey.
        address_or_key: String,
    },
}

#[derive(Args, Debug, Clone)]
pub struct ProfileArgs {
    /// Contract address or alias.
    #[arg(long)]
    pub contract: String,
    /// Function name to simulate.
    #[arg(long)]
    pub function: String,
    /// Function arguments (key=value format).
    #[arg(long = "arg", action = clap::ArgAction::Append)]
    pub args: Vec<String>,
    /// Network name to use.
    #[arg(long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Source account used for simulation when the network requires one.
    #[arg(long)]
    pub source: Option<String>,
    /// Emit a machine-readable JSON report.
    #[arg(long)]
    pub json: bool,
    /// Maximum allowed CPU instructions.
    #[arg(long, default_value_t = 100_000_000)]
    pub max_instructions: u64,
    /// Maximum allowed metered memory bytes.
    #[arg(long, default_value_t = 40_000_000)]
    pub max_memory_bytes: u64,
    /// Maximum allowed ledger read entries.
    #[arg(long, default_value_t = 200)]
    pub max_read_entries: u64,
    /// Maximum allowed ledger write entries.
    #[arg(long, default_value_t = 100)]
    pub max_write_entries: u64,
}

#[derive(Args, Debug, Clone)]
pub struct EventsArgs {
    /// Contract address or alias
    #[arg(long)]
    pub contract: String,
    /// Starting ledger number
    #[arg(long)]
    pub since: Option<u64>,
    /// Event type filter
    #[arg(long = "type")]
    pub event_type: Option<String>,
    /// Event topic name filter
    #[arg(long)]
    pub topic: Option<String>,
    /// Network name to use
    #[arg(long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Follow new events continuously (alias: --follow)
    #[arg(long, alias = "follow")]
    pub stream: bool,
    /// Output format
    #[arg(long, value_enum, default_value = "pretty")]
    pub format: EventsFormat,
    /// Emit one JSON object per event (deprecated; use --format jsonl)
    #[arg(long)]
    pub jsonl: bool,
}

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum EventsFormat {
    #[default]
    Pretty,
    Jsonl,
}

#[derive(Args, Debug, Clone)]
pub struct InspectArgs {
    /// Contract address or alias to inspect on-chain. Optional when using the local dry-run check.
    pub contract: Option<String>,
    /// Specific DataKey entries to inspect (comma-separated).
    #[arg(long, value_delimiter = ',')]
    pub keys: Vec<String>,
    /// Output as JSON for programmatic use.
    #[arg(long, default_value_t = false)]
    pub json: bool,
    /// Network name to use.
    #[arg(long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Source account.
    #[arg(long)]
    pub source: Option<String>,
    /// Local WASM artifact to inspect without network access or signing.
    #[arg(long, value_name = "PATH")]
    pub wasm: Option<std::path::PathBuf>,
    /// Expected SHA-256 for a dry-run artifact comparison.
    #[arg(long)]
    pub expected: Option<String>,
    /// Perform a credential-free local dry-run artifact inspection.
    #[arg(long, default_value_t = false)]
    pub dry_run: bool,
}

#[derive(Args, Debug, Clone)]
pub struct DoctorArgs {
    /// Optional WASM artifact to validate as a regular, non-empty file.
    #[arg(long, value_name = "PATH")]
    pub wasm: Option<PathBuf>,
    /// Emit machine-readable JSON diagnostics.
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct CompareArgs {
    /// Baseline/local WASM artifact.
    pub old: PathBuf,
    /// Candidate/new WASM artifact.
    pub new: PathBuf,
    /// Emit a machine-readable JSON report.
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct StorageDiffArgs {
    /// Source WASM artifact (the currently deployed contract).
    #[arg(long, value_name = "PATH")]
    pub source: PathBuf,
    /// Target WASM artifact (the proposed replacement contract).
    #[arg(long, value_name = "PATH")]
    pub target: PathBuf,
    /// Emit a machine-readable JSON report; diagnostics go to stderr.
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug, Clone, Default)]
pub struct ValidatePlanArgs {
    #[arg(
        value_name = "PLAN_PATH",
        help = "Path to a transaction-plan JSON or TOML file"
    )]
    pub file: Option<PathBuf>,
    #[arg(
        short = 'f',
        long,
        value_name = "PATH",
        help = "Path to a transaction-plan JSON or TOML file"
    )]
    pub plan: Option<PathBuf>,
    #[arg(long, help = "Expected target network used to detect mismatches")]
    pub expected_network: Option<String>,
    #[arg(long, help = "Network override for the plan being validated")]
    pub network: Option<String>,
    #[arg(long, help = "Contract strkey or workspace alias override")]
    pub contract: Option<String>,
    #[arg(
        long,
        visible_alias = "function",
        help = "Contract method name override"
    )]
    pub method: Option<String>,
    #[arg(long, help = "Source account override")]
    pub source: Option<String>,
    #[arg(
        long = "arg",
        action = clap::ArgAction::Append,
        help = "Typed argument as name=type:value"
    )]
    pub args: Vec<String>,
    #[arg(long, help = "Emit a machine-readable JSON validation report")]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct SimulateArgs {
    /// Contract address or alias
    #[arg(long)]
    pub contract: String,
    /// Function name to invoke
    #[arg(long)]
    pub function: String,
    /// Function arguments (key=value format)
    #[arg(long = "arg", action = clap::ArgAction::Append)]
    pub args: Vec<String>,
    /// Network to use
    #[arg(long, default_value = "testnet")]
    pub network: String,
    /// Source account
    #[arg(long)]
    pub source: Option<String>,
    /// Output as JSON
    #[arg(long, default_value_t = false)]
    pub json: bool,
}

#[derive(Args, Debug, Clone)]
pub struct RoyaltiesArgs {
    #[command(subcommand)]
    pub command: RoyaltiesCommand,
}

#[derive(Subcommand, Debug, Clone)]
pub enum RoyaltiesCommand {
    /// Print the payout breakdown for a sale using the collection's configuration.
    Quote(RoyaltiesQuoteArgs),
}

#[derive(Args, Debug, Clone)]
pub struct RoyaltiesQuoteArgs {
    /// Collection contract address or alias.
    #[arg(long)]
    pub collection: String,
    /// Sale amount in token base units.
    #[arg(long)]
    pub amount: i128,
    /// Network name to use.
    #[arg(long)]
    pub network: Option<String>,
    #[arg(long)]
    pub network_profile: Option<String>,
    #[arg(long)]
    pub rpc_url: Option<String>,
    #[arg(long)]
    pub network_passphrase: Option<String>,
    /// Public source account used for read-only simulation; no keys are needed.
    #[arg(
        long = "source-account",
        default_value = "GAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAWHF"
    )]
    pub source_account: String,
}

#[derive(Args, Debug, Clone)]
pub struct TtlAuditArgs {
    /// Contract address (Stellar strkey, starts with C).
    #[arg(long)]
    pub contract: String,
    /// Network profile (`testnet`, `mainnet`, `futurenet`) or a full Soroban
    /// RPC URL (e.g. `http://localhost:8000`).
    #[arg(long, default_value = "testnet")]
    pub network: String,
    /// JSON key-spec file listing additional persistent `LedgerKey` entries to
    /// audit.  Each element must be `{ "xdr": "<base64 LedgerKey XDR>" }`;
    /// the optional `"label"` field sets the display name in reports.
    #[arg(long, value_name = "FILE")]
    pub keys: Option<PathBuf>,
    /// Minimum number of ledgers that must remain before an entry is flagged.
    /// Defaults to 120 960 (≈ 1 week at 5 s/ledger).
    #[arg(long, value_name = "LEDGERS")]
    pub threshold: Option<u32>,
    /// Output format: `table` (default) or `json`.
    #[arg(long, value_name = "FORMAT", value_parser = ["table", "json"])]
    pub format: Option<String>,
    /// Write an extend-TTL plan compatible with the `plan` subcommand to this
    /// path.  The plan contains one `extend_ttl` call per entry that is below
    /// the threshold.
    #[arg(long, value_name = "FILE")]
    pub plan: Option<PathBuf>,
    /// Source account used in the generated extend-TTL plan.  Has no effect
    /// unless `--plan` is also set.
    #[arg(long)]
    pub source: Option<String>,
}
