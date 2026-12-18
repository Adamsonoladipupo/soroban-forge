#![no_std]

//! # Soroban Forge — Marketplace Royalties contract
//!
//! Enforces creator royalty splits on secondary sales: when an NFT changes
//! hands, the sale proceeds are split between the seller and up to
//! [`MAX_ROYALTY_RECIPIENTS`] royalty recipients according to configured
//! basis-point rates. Each recipient's share is floored independently and
//! rounding dust remains with the seller; `settle_sale` moves the computed
//! split in real SEP-41 tokens.
//!
//! Flow:
//!
//! ```text
//! set_royalty(collection, recipient, bps)   -> one-recipient Active config
//! set_royalty_splits(collection, splits)    -> multi-recipient Active config
//! set_royalty_tiers(collection, tiers)      -> optional price-bracket rate table
//! clear_royalty_tiers(collection)           -> removes price-bracket tiers
//! distribute(collection, token, payer,
//!             seller, amount)               -> transfers each floored royalty
//!                                              share from `payer`, returns the
//!                                              seller net with dust
//! settle_sale(collection, token, payer,
//!             seller, amount)               -> transfers the seller net, then
//!                                              the royalty share, then commits
//!                                              the settlement totals
//! settle_sales(collection, token, payer,
//!              sales: Vec<(seller, amount)>) -> validates the whole batch
//!                                              (config, cap, every amount,
//!                                              aggregate split math) before
//!                                              any token moves, runs each
//!                                              sale's seller-then-recipient
//!                                              transfers in sale order, and
//!                                              commits the aggregate totals
//!                                              exactly once
//! ```
//!
//! Authorization model:
//! - `set_royalty` requires the collection (the contract whose config this
//!   is), and `bps` must not exceed 100% (10_000 bps).
//! - `set_royalty_tiers` and `clear_royalty_tiers` require the collection;
//!   non-empty tiers must start at minimum sale amount `1`, be strictly
//!   increasing, have `bps <= 10_000` (within any configured max cap), and
//!   stay within [`MAX_ROYALTY_TIERS`]. Passing an empty list clears tiers.
//! - `distribute` requires the collection (as `settle_sale` does) and the
//!   `payer`, whose authorization covers the nested royalty transfer to the
//!   configured recipient; it returns the seller's net after the configured
//!   royalty split, and a `Disabled` configuration settles in full by
//!   transferring nothing.
//! - `settle_sale` requires the collection (as `distribute` does) and the
//!   `payer`, whose balance funds both transfers; the payer's authorization
//!   covers the nested token invocations exactly as escrow's does.
//! - `settle_sales` has the same trust model as `settle_sale`: one
//!   collection authorization and one payer authorization cover every
//!   nested token transfer in the batch — no per-sale re-authorization.
//! - `get_royalty`, `get_royalty_splits`, `get_royalty_tiers`,
//!   `get_max_royalty_cap`, `get_settlement_summary`, `quote_sale`, and
//!   `preview_settlement` are read-only views.
//!
//! Settlement follows escrow's transfer-before-state ordering: all token
//! transfers run before any settlement state is committed, `settle_sale`
//! pays the royalty recipient last so a failed transfer can never leave it
//! partially paid, `distribute` pays only the royalty recipient (the
//! seller's net is the caller's responsibility), and token failures are
//! bucketed into `TokenTransferFailed`. Any returned error rolls the whole
//! invocation back. `settle_sales` extends that discipline to the batch:
//! every fallible step (configuration load, the [`MAX_SETTLE_SALES`] cap,
//! per-sale `amount > 0`, the per-sale split math, and the aggregate check
//! against the stored summary) runs before the first transfer, the summary
//! is written once per call, and a failure in any sale — including a later
//! sale's transfer — reverts the entire invocation, so no sale in the batch
//! is ever half-settled. Split vectors are stored in persistent storage under
//! a separate key from the legacy `Royalty` record. Legacy records without
//! that key are read as one-recipient configurations; a storage-breaking
//! upgrade must migrate those records before removing this fallback.
//! Per-token royalties remain out of scope.

#[cfg(test)]
extern crate std;

use soroban_forge_shared_utils::{bump_entry as shared_bump_entry, ForgeError};
use soroban_sdk::{
    contract, contractclient, contractevent, contractimpl, contracttype, token, Address, Env,
};

/// Maximum number of sales one `settle_sales` invocation may settle,
/// checked **before any transfer** and reported as
/// [`ForgeError::InvalidInput`].
///
/// Rationale: each sale issues up to two cross-contract token transfers, so
/// the cap bounds one transaction's worst case to
/// `2 * MAX_SETTLE_SALES` nested token invocations plus the batch's own
/// contract work. That keeps a batched settlement comfortably inside
/// Soroban's per-transaction instruction budget and ledger bandwidth
/// (host metering, entry accesses, and event size) while still covering a
/// realistic order batch or payout sweep in a single transaction. Callers
/// with larger sets simply issue several calls; each remains atomic on its
/// own.
pub const MAX_SETTLE_SALES: u32 = 20;

/// Maximum recipients in a collection royalty split.
pub const MAX_ROYALTY_RECIPIENTS: u32 = 5;

/// Maximum number of price-bracket tiers a collection may configure.
///
/// Rationale: settlement scans the tier table once per sale, including across
/// [`MAX_SETTLE_SALES`] batches. Capping the table at 16 brackets bounds
/// persistent storage size and per-transaction lookup work while covering
/// realistic tiered royalty schedules.
pub const MAX_ROYALTY_TIERS: u32 = 16;

/// One recipient and its basis-point rate in a collection split.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RoyaltyShare {
    pub recipient: Address,
    pub bps: u32,
}

/// Public interface for the Soroban Forge marketplace royalties contract.
#[contractclient(name = "SorobanForgeMarketplaceRoyaltiesClient")]
pub trait SorobanForgeMarketplaceRoyalties {
    /// Register or update the royalty recipient and basis-point rate for
    /// `collection`, replacing any multi-recipient split with one recipient.
    fn set_royalty(
        env: Env,
        collection: Address,
        recipient: Address,
        bps: u32,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Atomically replace all recipients in the collection's split.
    fn set_royalty_splits(
        env: Env,
        collection: Address,
        recipients: soroban_sdk::Vec<RoyaltyShare>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Dry run of `set_royalty_splits`: returns the error it would return for
    /// these recipients, or success, without writing anything.
    fn validate_royalty_splits(
        env: Env,
        collection: Address,
        recipients: soroban_sdk::Vec<RoyaltyShare>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Set or update the collection-wide maximum royalty rate in basis points.
    fn set_max_royalty_cap(
        env: Env,
        collection: Address,
        max_bps: u32,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the collection-wide maximum royalty rate, defaulting to 10,000 BPS.
    fn get_max_royalty_cap(env: Env, collection: Address) -> u32;

    /// Set or clear price-bracket royalty tiers `(min_amount, bps)` for
    /// `collection`.
    ///
    /// Requires the collection's authorization. Passing an empty vector clears
    /// any stored tiers and restores flat-rate behavior. A non-empty table
    /// must start at minimum sale amount `1`, have strictly increasing minimum
    /// amounts, have each `bps <= 10_000` (and within the collection's
    /// configured max royalty cap), and contain at most [`MAX_ROYALTY_TIERS`]
    /// entries.
    fn set_royalty_tiers(
        env: Env,
        collection: Address,
        tiers: soroban_sdk::Vec<(i128, u32)>,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Clear any configured price-bracket royalty tiers for `collection`,
    /// restoring flat-rate behavior. Requires the collection's authorization.
    fn clear_royalty_tiers(
        env: Env,
        collection: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Read the configured price-bracket royalty tiers for `collection`
    /// (read-only view). Returns an empty vector when no tiers are set.
    fn get_royalty_tiers(env: Env, collection: Address) -> soroban_sdk::Vec<(i128, u32)>;

    /// Read the collection's full royalty configuration in one result:
    /// royalty record, splits, tiers, max cap, and any pending rotations.
    ///
    /// Read-only: requires no authorization and performs no storage writes or
    /// TTL bumps.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no royalty configuration exists for
    ///   `collection`.
    fn get_collection_config(
        env: Env,
        collection: Address,
    ) -> Result<CollectionConfig, soroban_forge_shared_utils::ForgeError>;

    /// Distribute the royalty share of `amount` from a sale of `collection`:
    /// transfer it from `payer` to the configured recipient in `token` and
    /// return the net owed to the seller after royalties. A standalone
    /// royalty settlement for cases where the underlying sale/payment is
    /// handled outside `settle_sale` — the seller's net is not transferred
    /// here.
    fn distribute(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        seller: Address,
        amount: i128,
    ) -> Result<i128, soroban_forge_shared_utils::ForgeError>;

    /// Settle a sale of `collection` atomically: transfer the seller's net
    /// and the royalty share from `payer` in `token`, then commit the
    /// collection's cumulative settlement totals.
    fn settle_sale(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        seller: Address,
        amount: i128,
    ) -> Result<Settlement, soroban_forge_shared_utils::ForgeError>;

    /// Settle up to [`MAX_SETTLE_SALES`] sales of `collection` in a single
    /// invocation against one payer authorization.
    ///
    /// Each element of `sales` is `(seller, amount)` and settles exactly as
    /// `settle_sale` settles it, with the seller paid before the configured
    /// royalty entries and the per-sale [`Settlement`]s returned in sale order.
    ///
    /// Atomicity is all-or-nothing for the whole batch: configuration load,
    /// the cap, every `amount > 0`, and the aggregate split math (checked
    /// against the stored summary) all run **before the first transfer**,
    /// and any later failure — including a token failure in a later sale —
    /// rolls the entire invocation back through frame rollback, leaving
    /// every balance and the summary untouched. The single payer
    /// authorization covers all nested token transfers in the batch, the
    /// same trust model as `settle_sale`. The summary is committed exactly
    /// once per call with the batch's aggregate deltas.
    fn settle_sales(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        sales: soroban_sdk::Vec<(Address, i128)>,
    ) -> Result<soroban_sdk::Vec<Settlement>, soroban_forge_shared_utils::ForgeError>;

    /// Read the stored royalty configuration for `collection` (read-only view).
    /// For multi-recipient configs, this legacy view reports the first
    /// recipient and the sum of all configured basis points.
    fn get_royalty(
        env: Env,
        collection: Address,
    ) -> Result<Royalty, soroban_forge_shared_utils::ForgeError>;

    /// Read every recipient and basis-point rate configured for `collection`
    /// (read-only view), in registration order.
    ///
    /// Returns the multi-recipient split when one is stored; a legacy
    /// single-recipient configuration reads back as a one-item list holding
    /// its recipient and rate. Requires no authorization and never writes
    /// storage or extends a TTL.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no royalty configuration exists for
    ///   `collection`.
    fn get_royalty_splits(
        env: Env,
        collection: Address,
    ) -> Result<soroban_sdk::Vec<RoyaltyShare>, soroban_forge_shared_utils::ForgeError>;

    /// Read the cumulative settlement totals for `collection` (read-only
    /// view); `NotFound` until the first successful settlement.
    fn get_settlement_summary(
        env: Env,
        collection: Address,
    ) -> Result<SettlementSummary, soroban_forge_shared_utils::ForgeError>;

    /// Read the lifetime royalty earnings for `recipient` in `token`
    /// (read-only view), accumulated across every settlement. Returns zero
    /// when the recipient has never been paid in that token.
    fn get_recipient_earnings(env: Env, recipient: Address, token: Address) -> i128;

    /// Quote the exact split a settlement of `amount` for `collection`
    /// would apply (read-only view).
    ///
    /// Returns the contract's own derivation — [`SaleQuote`] carries the
    /// effective royalty rate, its share of `amount`, and the seller's net
    /// — so integrators can display "you will pay X, royalty is Y, seller
    /// receives Z" without re-implementing the basis-point math off-chain.
    /// A quote and the settlement it describes cannot disagree: the same
    /// `effective_bps` and `split` resolution the
    /// settlement entrypoints run produces the quote's numbers, rounding
    /// included.
    ///
    /// No storage mutation, no authorization, no events.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no royalty configuration for this
    ///   collection (exactly what the settlement entrypoints return).
    /// * [`ForgeError::InvalidInput`] — `amount <= 0` (mirrors
    ///   `distribute`'s and `settle_sale`'s validation).
    /// * [`ForgeError::ArithmeticOverflow`] — the split math overflowed,
    ///   as it would at settlement time.
    fn quote_sale(
        env: Env,
        collection: Address,
        amount: i128,
    ) -> Result<SaleQuote, soroban_forge_shared_utils::ForgeError>;

    /// Preview seller proceeds and each royalty payment in registration order.
    fn preview_settlement(
        env: Env,
        collection: Address,
        amount: i128,
    ) -> Result<SettlementPreview, soroban_forge_shared_utils::ForgeError>;

    /// Permissionless keeper entrypoint: extend the persistent storage TTL of a collection's royalty configuration and settlement summary.
    ///
    /// # Errors
    ///
    /// * [`ForgeError::NotFound`] — no royalty configuration for this collection.
    fn touch_ttl(
        env: Env,
        collection: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Propose a rotation of the royalty payout address for `collection`.
    ///
    /// `current` must be an existing royalty recipient for the collection.
    /// `new_recipient` must differ from `current`. Requires `current.require_auth()`.
    /// A pending rotation replaces any prior pending rotation for the same `current`.
    fn propose_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
        new_recipient: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Accept a pending rotation for `collection`.
    ///
    /// Requires the proposed `new_recipient.require_auth()`. Replaces every
    /// split entry belonging to `current` with `new_recipient`, preserving
    /// bps and ordering. Clears the pending rotation on success.
    fn accept_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Cancel a pending rotation for `collection`.
    ///
    /// Requires `current.require_auth()`. Returns `NotFound` when no rotation
    /// is pending.
    fn cancel_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
    ) -> Result<(), soroban_forge_shared_utils::ForgeError>;

    /// Return the proposed new address for a pending rotation, or `None` when
    /// no rotation is pending. No authorization required.
    fn get_pending_rotation(env: Env, collection: Address, current: Address) -> Option<Address>;
}

/// Lifecycle state of a registered royalty configuration.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum RoyaltyStatus {
    /// Active and applied to sales.
    Active,
    /// Disabled; sales settle to the seller in full.
    Disabled,
}

/// A royalty configuration for a single collection.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Royalty {
    /// Collection (NFT contract) this configuration applies to.
    pub collection: Address,
    /// Address entitled to royalty payments.
    pub recipient: Address,
    /// Royalty rate in basis points (100 bps = 1%).
    pub bps: u32,
    /// Whether the configuration is currently enforced.
    pub status: RoyaltyStatus,
}

/// The aggregate royalty amount and seller amount for one atomic settlement:
/// one `settle_sale` invocation, or one sale of a `settle_sales` batch.
/// `royalty_share` aggregates every recipient's separately floored payment.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Settlement {
    /// Total amount transferred to all configured royalty recipients.
    pub royalty_share: i128,
    /// Amount transferred to the seller.
    pub seller_net: i128,
}

/// Cumulative settlement totals for one collection.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettlementSummary {
    /// Number of sales settled so far.
    pub sales: u32,
    /// Sum of every settled sale amount.
    pub gross_volume: i128,
    /// Sum of every royalty share transferred across all recipients.
    pub royalties_paid: i128,
}

/// The split one sale of a collection would apply at settlement time, as
/// returned by [`MarketplaceRoyalties::quote_sale`]. For a split config,
/// `royalty_amount` sums the independently floored share for each recipient.
///
/// Per-sale counterpart of [`SettlementSummary`]: where the summary
/// accumulates what *was* settled, a quote derives what one settlement
/// *would* move. `royalty_amount + seller_net == gross` exactly — the
/// floor-rounding remainder stays with the seller, as in every settled
/// sale.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SaleQuote {
    /// The sale amount the quote was computed for.
    pub gross: i128,
    /// Effective royalty rate applied, in basis points. Zero for a
    /// `Disabled` configuration — matching `settle_sale`, which settles
    /// such a sale in full to the seller.
    pub royalty_bps: u32,
    /// Royalty share: `gross * royalty_bps / 10_000`, floored — the exact
    /// amount a settlement would transfer to the configured recipient.
    pub royalty_amount: i128,
    /// Seller's net: `gross - royalty_amount` — the exact amount a
    /// settlement would transfer to the seller.
    pub seller_net: i128,
}

/// Complete read-only configuration snapshot for one collection.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CollectionConfig {
    /// The stored royalty configuration record.
    pub royalty: Royalty,
    /// Every configured recipient and rate, in registration order.
    pub splits: soroban_sdk::Vec<RoyaltyShare>,
    /// Configured price-bracket tiers; empty when none are set.
    pub tiers: soroban_sdk::Vec<(i128, u32)>,
    /// Collection-wide maximum royalty rate in basis points.
    pub max_royalty_cap: u32,
    /// Pending recipient rotations as `(current, proposed)` pairs for every
    /// configured recipient with a rotation in flight.
    pub pending_rotations: soroban_sdk::Vec<(Address, Address)>,
}

/// Read-only breakdown of a sale using the currently registered split.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SettlementPreview {
    /// Sale amount before royalties.
    pub gross: i128,
    /// Recipients and their floored payments in registration order, including zero payments.
    pub recipients: soroban_sdk::Vec<(Address, i128)>,
    /// Sum of all recipient payments.
    pub royalty_amount: i128,
    /// Gross amount minus royalty payments.
    pub seller_net: i128,
    /// Aggregate-rate floored royalty minus the sum of individually floored payments.
    /// This amount is already included in seller_net.
    pub rounding_residue: i128,
}

/// Bump a persistent entry's TTL to the workspace policy's 30-day horizon
/// when it falls inside its one-day threshold — see
/// `soroban_forge_shared_utils::ttl`.
///
/// Thin wrapper over [`soroban_forge_shared_utils::bump_entry`] — the
/// canonical helper (issue #127); the policy lives there.
fn bump_entry(env: &Env, key: &DataKey) {
    shared_bump_entry(env, key);
}

/// Persistent-storage keys.
#[contracttype]
enum DataKey {
    /// The royalty configuration for `Address` collection (persistent storage).
    Royalty(Address),
    /// The cumulative settlement totals for `Address` collection (persistent storage).
    Summary(Address),
    /// Split vector. Older deployments may not have this key. Appended to
    /// preserve the encoded discriminants of the existing persistent keys.
    Splits(Address),
    /// Collection-wide maximum royalty rate in basis points.
    MaxCap(Address),
    /// Price-bracket royalty tiers `(min_amount, bps)` in strictly increasing
    /// `min_amount` order starting at `1`. Appended to preserve the encoded
    /// discriminants of the existing persistent keys.
    Tiers(Address),
    /// Pending recipient rotation for a collection and its current recipient.
    /// Stores the proposed new recipient address until accepted or cancelled.
    PendingRotation(Address, Address),
    /// Lifetime royalty earnings for `(recipient, token)` (persistent
    /// storage), appended to preserve the existing encoded discriminants.
    Earnings(Address, Address),
}

/// The deployable marketplace royalties contract.
#[contract]
pub struct MarketplaceRoyalties;

#[contractimpl]
impl MarketplaceRoyalties {
    /// Register or update a royalty configuration for `collection`.
    ///
    /// Requires the collection's authorization and `bps <= 10_000`
    /// (100%). Re-registration updates the existing configuration in place.
    /// Any pending recipient rotation for this collection is cleared.
    pub fn set_royalty(
        env: Env,
        collection: Address,
        recipient: Address,
        bps: u32,
    ) -> Result<(), ForgeError> {
        if bps > 10_000 {
            return Err(ForgeError::InvalidInput);
        }
        collection.require_auth();
        if bps > max_royalty_cap(&env, &collection) {
            return Err(ForgeError::InvalidInput);
        }

        // Load old splits before overwriting so we can clear their pending rotations.
        let old_splits: Option<soroban_sdk::Vec<RoyaltyShare>> = env
            .storage()
            .persistent()
            .get(&DataKey::Splits(collection.clone()));

        let royalty = Royalty {
            collection,
            recipient,
            bps,
            status: RoyaltyStatus::Active,
        };
        let key = DataKey::Royalty(royalty.collection.clone());
        env.storage().persistent().set(&key, &royalty);
        let mut new_splits = soroban_sdk::Vec::new(&env);
        new_splits.push_back(RoyaltyShare {
            recipient: royalty.recipient.clone(),
            bps,
        });
        env.storage()
            .persistent()
            .set(&DataKey::Splits(royalty.collection.clone()), &new_splits);
        bump_entry(&env, &DataKey::Splits(royalty.collection.clone()));
        bump_entry(&env, &key);

        // Clear any pending rotation for all previously configured recipients.
        if let Some(old) = old_splits {
            clear_pending_rotations_for_collection(&env, &royalty.collection, &old);
        }
        // Also clear for the new recipient in case it had a pending rotation.
        clear_pending_rotations_for_collection(&env, &royalty.collection, &new_splits);

        events::royalty_configured(&env, &royalty);
        Ok(())
    }

    /// Dry run of [`Self::set_royalty_splits`]: the same validation, with no
    /// authorization required and nothing written.
    pub fn validate_royalty_splits(
        env: Env,
        collection: Address,
        recipients: soroban_sdk::Vec<RoyaltyShare>,
    ) -> Result<(), ForgeError> {
        check_royalty_splits(&env, &collection, &recipients).map(|_| ())
    }

    /// Replace a collection's split atomically. Zero-rate recipients are valid.
    /// Any pending recipient rotations for this collection are cleared.
    pub fn set_royalty_splits(
        env: Env,
        collection: Address,
        recipients: soroban_sdk::Vec<RoyaltyShare>,
    ) -> Result<(), ForgeError> {
        let total = check_royalty_splits(&env, &collection, &recipients)?;
        collection.require_auth();

        // Load old splits before overwriting so we can clear their pending rotations.
        let old_splits: Option<soroban_sdk::Vec<RoyaltyShare>> = env
            .storage()
            .persistent()
            .get(&DataKey::Splits(collection.clone()));

        let first = recipients.get(0).ok_or(ForgeError::InvalidInput)?;
        let royalty = Royalty {
            collection: collection.clone(),
            recipient: first.recipient,
            bps: total,
            status: RoyaltyStatus::Active,
        };
        let key = DataKey::Royalty(collection.clone());
        env.storage().persistent().set(&key, &royalty);
        env.storage()
            .persistent()
            .set(&DataKey::Splits(collection), &recipients);
        bump_entry(&env, &DataKey::Splits(royalty.collection.clone()));
        bump_entry(&env, &key);

        // Clear pending rotations for previously configured recipients.
        if let Some(old) = old_splits {
            clear_pending_rotations_for_collection(&env, &royalty.collection, &old);
        }
        // Also clear for all recipients in the new split.
        clear_pending_rotations_for_collection(&env, &royalty.collection, &recipients);

        events::royalty_configured(&env, &royalty);
        Ok(())
    }

    /// Set or update the collection-wide maximum royalty rate in basis points.
    pub fn set_max_royalty_cap(
        env: Env,
        collection: Address,
        max_bps: u32,
    ) -> Result<(), ForgeError> {
        if max_bps > 10_000 {
            return Err(ForgeError::InvalidInput);
        }
        collection.require_auth();

        if let Some(royalty) = env
            .storage()
            .persistent()
            .get::<_, Royalty>(&DataKey::Royalty(collection.clone()))
        {
            let recipients = royalty_splits(&env, &royalty)?;
            let mut configured_bps = 0_u32;
            for recipient in recipients.iter() {
                configured_bps = configured_bps
                    .checked_add(recipient.bps)
                    .ok_or(ForgeError::InvalidInput)?;
            }
            if configured_bps > max_bps {
                return Err(ForgeError::InvalidInput);
            }
        }
        if let Some(tiers) = royalty_tiers(&env, &collection) {
            for (_, bps) in tiers.iter() {
                if bps > max_bps {
                    return Err(ForgeError::InvalidInput);
                }
            }
        }

        let key = DataKey::MaxCap(collection);
        env.storage().persistent().set(&key, &max_bps);
        bump_entry(&env, &key);
        Ok(())
    }

    /// Read the collection-wide maximum royalty rate, defaulting to 10,000 BPS.
    pub fn get_max_royalty_cap(env: Env, collection: Address) -> u32 {
        env.storage()
            .persistent()
            .get(&DataKey::MaxCap(collection))
            .unwrap_or(10_000)
    }

    /// Set or clear price-bracket royalty tiers `(min_amount, bps)` for
    /// `collection`.
    ///
    /// Requires the collection's authorization. Passing an empty vector clears
    /// any stored tiers and restores flat-rate behavior. A non-empty table
    /// must start at minimum sale amount `1`, have strictly increasing minimum
    /// amounts, have each `bps <= 10_000` (and within the collection's
    /// configured max royalty cap), and contain at most [`MAX_ROYALTY_TIERS`]
    /// entries.
    pub fn set_royalty_tiers(
        env: Env,
        collection: Address,
        tiers: soroban_sdk::Vec<(i128, u32)>,
    ) -> Result<(), ForgeError> {
        if tiers.is_empty() {
            collection.require_auth();
            env.storage()
                .persistent()
                .remove(&DataKey::Tiers(collection));
            return Ok(());
        }
        if tiers.len() > MAX_ROYALTY_TIERS {
            return Err(ForgeError::InvalidInput);
        }
        let mut prev_min: Option<i128> = None;
        for (min_amount, bps) in tiers.iter() {
            if bps > 10_000 {
                return Err(ForgeError::InvalidInput);
            }
            match prev_min {
                None => {
                    if min_amount != 1 {
                        return Err(ForgeError::InvalidInput);
                    }
                }
                Some(prev) => {
                    if min_amount <= prev {
                        return Err(ForgeError::InvalidInput);
                    }
                }
            }
            prev_min = Some(min_amount);
        }
        collection.require_auth();
        let max_cap = max_royalty_cap(&env, &collection);
        for (_, bps) in tiers.iter() {
            if bps > max_cap {
                return Err(ForgeError::InvalidInput);
            }
        }
        let key = DataKey::Tiers(collection);
        env.storage().persistent().set(&key, &tiers);
        bump_entry(&env, &key);
        Ok(())
    }

    /// Clear any configured price-bracket royalty tiers for `collection`,
    /// restoring flat-rate behavior. Requires the collection's authorization.
    pub fn clear_royalty_tiers(env: Env, collection: Address) -> Result<(), ForgeError> {
        collection.require_auth();
        env.storage()
            .persistent()
            .remove(&DataKey::Tiers(collection));
        Ok(())
    }

    /// Read the configured price-bracket royalty tiers for `collection`
    /// (read-only view). Returns an empty vector when no tiers are set.
    pub fn get_royalty_tiers(env: Env, collection: Address) -> soroban_sdk::Vec<(i128, u32)> {
        env.storage()
            .persistent()
            .get(&DataKey::Tiers(collection))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env))
    }

    /// Read the collection's full royalty configuration in one result.
    ///
    /// Matches the individual read-only getters: `royalty`, `splits`,
    /// `tiers`, `max_royalty_cap`, and every pending rotation for configured
    /// recipients. Performs no storage writes, events, or TTL bumps.
    pub fn get_collection_config(
        env: Env,
        collection: Address,
    ) -> Result<CollectionConfig, ForgeError> {
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;
        let splits = royalty_splits(&env, &royalty)?;
        let tiers = env
            .storage()
            .persistent()
            .get(&DataKey::Tiers(collection.clone()))
            .unwrap_or_else(|| soroban_sdk::Vec::new(&env));
        let max_royalty_cap: u32 = env
            .storage()
            .persistent()
            .get(&DataKey::MaxCap(collection.clone()))
            .unwrap_or(10_000);
        let mut pending_rotations = soroban_sdk::Vec::new(&env);
        for share in splits.iter() {
            let already_listed = pending_rotations
                .iter()
                .any(|(current, _)| current == share.recipient);
            if already_listed {
                continue;
            }
            if let Some(new_recipient) =
                env.storage()
                    .persistent()
                    .get::<_, Address>(&DataKey::PendingRotation(
                        collection.clone(),
                        share.recipient.clone(),
                    ))
            {
                pending_rotations.push_back((share.recipient, new_recipient));
            }
        }
        Ok(CollectionConfig {
            royalty,
            splits,
            tiers,
            max_royalty_cap,
            pending_rotations,
        })
    }

    /// Distribute the royalty share of `amount` from a sale of `collection`
    /// in `token`.
    ///
    /// Requires the collection's authorization (the payer's authorization
    /// covers the nested token transfer, exactly as `settle_sale`) and
    /// `amount > 0`. Computes the split with
    /// `split` — the same math as `settle_sale` — then transfers only the
    /// royalty share from `payer` to the configured recipient **before any
    /// settlement state is committed**. The `seller`'s net is *not*
    /// transferred here: this is a standalone royalty settlement for cases
    /// where the underlying sale/payment is handled outside `settle_sale`,
    /// so the caller is responsible for paying the seller separately. The
    /// net is still returned so the caller knows what the seller is owed.
    /// A `Disabled` or zero-bps configuration transfers nothing (share is
    /// zero) and settles in full to the seller by returning the full
    /// amount. Token failures are bucketed into
    /// [`ForgeError::TokenTransferFailed`], and any returned error rolls
    /// the whole invocation back — a failed transfer never commits totals.
    /// The contract never takes custody of tokens.
    pub fn distribute(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        seller: Address,
        amount: i128,
    ) -> Result<i128, ForgeError> {
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;
        if amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        collection.require_auth();
        payer.require_auth();

        // Every fallible computation runs before the transfer, so an
        // arithmetic failure can never strand funds mid-settlement.
        let recipients = royalty_splits(&env, &royalty)?;
        let tiers = royalty_tiers(&env, &collection);
        let (shares, royalty_share, seller_net) =
            split_recipients_for_amount(&env, amount, &royalty, &recipients, tiers.as_ref())?;
        let summary = next_summary(&env, &collection, 1, amount, royalty_share)?;
        let mut staged_earnings = soroban_sdk::Vec::new(&env);
        stage_recipient_earnings(&env, &token, &recipients, &shares, &mut staged_earnings)?;

        // Transfer-before-state (escrow pattern): the royalty recipient is
        // paid only after the split math succeeded and before any
        // accounting state is committed.
        for (index, recipient) in recipients.iter().enumerate() {
            let share = shares.get(index as u32).ok_or(ForgeError::InvalidInput)?;
            if share > 0 {
                transfer(&env, &token, &payer, &recipient.recipient, share)?;
            }
        }

        // Only after the transfer succeeded commit settlement state.
        commit_recipient_earnings(&env, &token, &staged_earnings);
        let summary_key = DataKey::Summary(collection.clone());
        let royalty_key = DataKey::Royalty(collection.clone());
        env.storage().persistent().set(&summary_key, &summary);
        bump_entry(&env, &royalty_key);
        let splits_key = DataKey::Splits(collection.clone());
        if env.storage().persistent().has(&splits_key) {
            bump_entry(&env, &splits_key);
        }
        let tiers_key = DataKey::Tiers(collection.clone());
        if env.storage().persistent().has(&tiers_key) {
            bump_entry(&env, &tiers_key);
        }
        bump_entry(&env, &summary_key);
        events::sale_settled(
            &env,
            &collection,
            &token,
            &payer,
            &seller,
            &royalty.recipient,
            amount,
            seller_net,
            royalty_share,
        );

        Ok(seller_net)
    }

    /// Settle a sale of `collection` atomically in `token`.
    ///
    /// Requires the collection's authorization (as `distribute` does)
    /// and the `payer`'s, which covers both nested token transfers. Requires
    /// `amount > 0` and a stored configuration. The split is computed with
    /// checked arithmetic, and both transfers run **before any settlement
    /// state is committed**: the seller's net first, the royalty recipient
    /// last, so a failed transfer can never leave the royalty recipient
    /// partially paid. A `Disabled` or zero-bps configuration settles the
    /// full amount to the seller in a single transfer. Token failures are
    /// bucketed into [`ForgeError::TokenTransferFailed`], and any returned
    /// error rolls the whole invocation back — including an earlier
    /// successful transfer — so retrying after a failure never double-pays.
    /// Use `settle_sales` to settle a batch of sales in one invocation.
    pub fn settle_sale(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        seller: Address,
        amount: i128,
    ) -> Result<Settlement, ForgeError> {
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;
        if amount <= 0 {
            return Err(ForgeError::InvalidInput);
        }
        collection.require_auth();
        payer.require_auth();

        // Every fallible computation runs before the first transfer, so an
        // arithmetic failure can never strand funds mid-settlement.
        let recipients = royalty_splits(&env, &royalty)?;
        let tiers = royalty_tiers(&env, &collection);
        let (shares, royalty_share, seller_net) =
            split_recipients_for_amount(&env, amount, &royalty, &recipients, tiers.as_ref())?;
        let summary = next_summary(&env, &collection, 1, amount, royalty_share)?;
        let mut staged_earnings = soroban_sdk::Vec::new(&env);
        stage_recipient_earnings(&env, &token, &recipients, &shares, &mut staged_earnings)?;

        // Transfer-before-state (escrow pattern): the seller is paid first
        // and the royalty recipient last, so the protected party is only
        // ever paid when everything before it already succeeded.
        if seller_net > 0 {
            transfer(&env, &token, &payer, &seller, seller_net)?;
        }
        for (index, recipient) in recipients.iter().enumerate() {
            let share = shares.get(index as u32).ok_or(ForgeError::InvalidInput)?;
            if share > 0 {
                transfer(&env, &token, &payer, &recipient.recipient, share)?;
            }
        }

        // Both transfers succeeded; only now commit settlement state.
        commit_recipient_earnings(&env, &token, &staged_earnings);
        let summary_key = DataKey::Summary(collection.clone());
        let royalty_key = DataKey::Royalty(collection.clone());
        env.storage().persistent().set(&summary_key, &summary);
        bump_entry(&env, &royalty_key);
        let splits_key = DataKey::Splits(collection.clone());
        if env.storage().persistent().has(&splits_key) {
            bump_entry(&env, &splits_key);
        }
        let tiers_key = DataKey::Tiers(collection.clone());
        if env.storage().persistent().has(&tiers_key) {
            bump_entry(&env, &tiers_key);
        }
        bump_entry(&env, &summary_key);
        events::sale_settled(
            &env,
            &collection,
            &token,
            &payer,
            &seller,
            &royalty.recipient,
            amount,
            seller_net,
            royalty_share,
        );

        Ok(Settlement {
            royalty_share,
            seller_net,
        })
    }

    /// Settle a batch of sales of `collection` atomically in `token`.
    ///
    /// The collection and payer each authorize once. The payer's authorization
    /// covers every nested token transfer. Each sale pays its seller, followed
    /// by nonzero royalty shares in registration order. Duplicate addresses
    /// receive each independently floored share.
    ///
    /// Missing configuration returns `NotFound`. Empty or oversized batches
    /// and non-positive amounts return `InvalidInput`. All inputs and totals
    /// are checked before transfers. A failure rolls back the whole batch.
    /// On success the summary is committed once and settlements are returned
    /// in sale order.
    pub fn settle_sales(
        env: Env,
        collection: Address,
        token: Address,
        payer: Address,
        sales: soroban_sdk::Vec<(Address, i128)>,
    ) -> Result<soroban_sdk::Vec<Settlement>, ForgeError> {
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;
        let count = sales.len();
        if count == 0 || count > MAX_SETTLE_SALES {
            return Err(ForgeError::InvalidInput);
        }
        for (_, amount) in sales.iter() {
            if amount <= 0 {
                return Err(ForgeError::InvalidInput);
            }
        }
        collection.require_auth();
        payer.require_auth();

        // Every fallible computation for the whole batch runs before the
        // first transfer: per-sale split math, the aggregate deltas, and the
        // checked add against the stored summary — so an arithmetic failure
        // anywhere in the batch can never strand funds mid-settlement.
        let recipients = royalty_splits(&env, &royalty)?;
        let tiers = royalty_tiers(&env, &collection);
        let mut settlements = soroban_sdk::Vec::new(&env);
        let mut per_sale_shares = soroban_sdk::Vec::new(&env);
        let mut staged_earnings = soroban_sdk::Vec::new(&env);
        let mut gross_volume: i128 = 0;
        let mut royalties_paid: i128 = 0;
        let emit_per_sale = count <= 10;
        for (_, amount) in sales.iter() {
            let (shares, royalty_share, seller_net) =
                split_recipients_for_amount(&env, amount, &royalty, &recipients, tiers.as_ref())?;
            stage_recipient_earnings(&env, &token, &recipients, &shares, &mut staged_earnings)?;
            gross_volume = gross_volume
                .checked_add(amount)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            royalties_paid = royalties_paid
                .checked_add(royalty_share)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            settlements.push_back(Settlement {
                royalty_share,
                seller_net,
            });
            per_sale_shares.push_back(shares);
        }
        let summary = next_summary(&env, &collection, count, gross_volume, royalties_paid)?;

        // Transfer-before-state (escrow pattern), per sale in sale order:
        // each sale pays its seller first, then the nonzero royalty shares.
        // The summary is still not committed — a failure in any sale,
        // including a later one, rolls the entire invocation back.
        for i in 0..count {
            // Both `get`s are in range by construction: `sales` has `count`
            // entries and `settlements` was built one-for-one from it.
            let (seller, amount) = sales.get(i).ok_or(ForgeError::InvalidInput)?;
            let settlement = settlements.get(i).ok_or(ForgeError::InvalidInput)?;
            if settlement.seller_net > 0 {
                transfer(&env, &token, &payer, &seller, settlement.seller_net)?;
            }
            let shares = per_sale_shares.get(i).ok_or(ForgeError::InvalidInput)?;
            for (index, recipient) in recipients.iter().enumerate() {
                let share = shares.get(index as u32).ok_or(ForgeError::InvalidInput)?;
                if share > 0 {
                    transfer(&env, &token, &payer, &recipient.recipient, share)?;
                }
            }
            if emit_per_sale {
                events::sale_settled(
                    &env,
                    &collection,
                    &token,
                    &payer,
                    &seller,
                    &royalty.recipient,
                    amount,
                    settlement.seller_net,
                    settlement.royalty_share,
                );
            }
        }

        if !emit_per_sale {
            // A full per-sale event payload for the 20-sale cap exceeds
            // Soroban's invocation event-size budget. The aggregate event
            // uses the collection as the seller sentinel and sums the
            // per-sale fields; the returned Settlement vector retains every
            // individual seller and split.
            events::sale_settled(
                &env,
                &collection,
                &token,
                &payer,
                &collection,
                &royalty.recipient,
                gross_volume,
                gross_volume - royalties_paid,
                royalties_paid,
            );
        }

        // Every transfer succeeded; only now commit settlement state, once.
        commit_recipient_earnings(&env, &token, &staged_earnings);
        let summary_key = DataKey::Summary(collection.clone());
        let royalty_key = DataKey::Royalty(collection.clone());
        env.storage().persistent().set(&summary_key, &summary);
        bump_entry(&env, &royalty_key);
        let splits_key = DataKey::Splits(collection.clone());
        if env.storage().persistent().has(&splits_key) {
            bump_entry(&env, &splits_key);
        }
        let tiers_key = DataKey::Tiers(collection);
        if env.storage().persistent().has(&tiers_key) {
            bump_entry(&env, &tiers_key);
        }
        bump_entry(&env, &summary_key);

        Ok(settlements)
    }

    /// Read the stored royalty configuration for `collection` (read-only view).
    pub fn get_royalty(env: Env, collection: Address) -> Result<Royalty, ForgeError> {
        env.storage()
            .persistent()
            .get(&DataKey::Royalty(collection))
            .ok_or(ForgeError::NotFound)
    }

    /// Read the full recipient split for `collection` (read-only view).
    ///
    /// Uses the same split resolution as settlement: `DataKey::Splits` when
    /// present, otherwise the legacy single-recipient `DataKey::Royalty`
    /// record as a one-item list. Performs no storage writes or TTL bumps.
    pub fn get_royalty_splits(
        env: Env,
        collection: Address,
    ) -> Result<soroban_sdk::Vec<RoyaltyShare>, ForgeError> {
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection))
            .ok_or(ForgeError::NotFound)?;
        royalty_splits(&env, &royalty)
    }

    /// Read the cumulative settlement totals for `collection` (read-only
    /// view). `NotFound` until the collection settles its first sale.
    pub fn get_settlement_summary(
        env: Env,
        collection: Address,
    ) -> Result<SettlementSummary, ForgeError> {
        env.storage()
            .persistent()
            .get(&DataKey::Summary(collection))
            .ok_or(ForgeError::NotFound)
    }

    /// Read the lifetime royalty earnings for `recipient` in `token`
    /// (read-only view). Returns zero before any payout in that token.
    pub fn get_recipient_earnings(env: Env, recipient: Address, token: Address) -> i128 {
        env.storage()
            .persistent()
            .get(&DataKey::Earnings(recipient, token))
            .unwrap_or(0)
    }

    /// Quote the exact split a settlement of `amount` for `collection`
    /// would apply (read-only view).
    ///
    /// Settle-parity: the quote runs the same validation order and the same
    /// split derivation as the settlement entrypoints — configuration load
    /// (`NotFound`), `amount > 0` (`InvalidInput`, mirroring
    /// `distribute`/`settle_sale`), then `effective_bps` + `split` —
    /// so the quote never succeeds where `settle_sale` would fail, and the
    /// returned numbers are the settlement's own, rounding included. A
    /// `Disabled` configuration quotes at zero bps, matching `settle_sale`'s
    /// settle-in-full behavior. No storage mutation, no authorization, no
    /// events.
    pub fn quote_sale(
        env: Env,
        collection: Address,
        amount: i128,
    ) -> Result<SaleQuote, ForgeError> {
        let (royalty, recipients) = quote_inputs(&env, collection.clone(), amount)?;
        let tiers = royalty_tiers(&env, &collection);
        let (_, royalty_amount, seller_net) =
            split_recipients_for_amount(&env, amount, &royalty, &recipients, tiers.as_ref())?;
        Ok(SaleQuote {
            gross: amount,
            royalty_bps: effective_bps_for_amount(&royalty, tiers.as_ref(), amount),
            royalty_amount,
            seller_net,
        })
    }

    /// Preview the stored split without authorization, transfers, events, or storage writes.
    /// Each payment is floored independently. The residue is the difference from flooring
    /// once at the aggregate rate and is already included in seller_net.
    pub fn preview_settlement(
        env: Env,
        collection: Address,
        amount: i128,
    ) -> Result<SettlementPreview, ForgeError> {
        let (royalty, recipients) = quote_inputs(&env, collection.clone(), amount)?;
        let tiers = royalty_tiers(&env, &collection);
        let (shares, royalty_amount, seller_net) =
            split_recipients_for_amount(&env, amount, &royalty, &recipients, tiers.as_ref())?;
        let (aggregate_royalty, _) = split(
            amount,
            effective_bps_for_amount(&royalty, tiers.as_ref(), amount),
        )?;
        let mut payments = soroban_sdk::Vec::new(&env);
        for (recipient, share) in recipients.iter().zip(shares.iter()) {
            payments.push_back((recipient.recipient, share));
        }
        Ok(SettlementPreview {
            gross: amount,
            recipients: payments,
            royalty_amount,
            seller_net,
            rounding_residue: aggregate_royalty - royalty_amount,
        })
    }

    /// Permissionless keeper: bump the royalty and summary entries' TTL without changing
    /// any state.
    ///
    /// Returns `ForgeError::NotFound` if no royalty configuration exists for `collection`.
    pub fn touch_ttl(env: Env, collection: Address) -> Result<(), ForgeError> {
        let royalty_key = DataKey::Royalty(collection.clone());
        if !env.storage().persistent().has(&royalty_key) {
            return Err(ForgeError::NotFound);
        }
        bump_entry(&env, &royalty_key);
        let splits_key = DataKey::Splits(collection.clone());
        if env.storage().persistent().has(&splits_key) {
            bump_entry(&env, &splits_key);
        }
        let cap_key = DataKey::MaxCap(collection.clone());
        if env.storage().persistent().has(&cap_key) {
            bump_entry(&env, &cap_key);
        }
        let tiers_key = DataKey::Tiers(collection.clone());
        if env.storage().persistent().has(&tiers_key) {
            bump_entry(&env, &tiers_key);
        }
        let summary_key = DataKey::Summary(collection);
        if env.storage().persistent().has(&summary_key) {
            bump_entry(&env, &summary_key);
        }
        Ok(())
    }

    /// Propose a rotation of the royalty payout address for `collection`.
    ///
    /// Requires `current.require_auth()`. The collection must be configured and
    /// `current` must be an existing royalty recipient. `new_recipient` must
    /// differ from `current`. A new proposal overwrites any prior pending
    /// rotation for the same `current` on the same collection.
    pub fn propose_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
        new_recipient: Address,
    ) -> Result<(), ForgeError> {
        // Validate the collection exists.
        let royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;

        // Reject self-rotation.
        if current == new_recipient {
            return Err(ForgeError::InvalidInput);
        }

        // Require the current recipient's authorization.
        current.require_auth();

        // Verify `current` is actually a configured recipient.
        let splits = royalty_splits(&env, &royalty)?;
        let is_recipient = splits.iter().any(|s| s.recipient == current);
        if !is_recipient {
            return Err(ForgeError::NotFound);
        }

        // Store the pending rotation.
        let key = DataKey::PendingRotation(collection.clone(), current.clone());
        env.storage().persistent().set(&key, &new_recipient);
        bump_entry(&env, &key);

        events::rotation_proposed(&env, &collection, &current, &new_recipient);
        Ok(())
    }

    /// Accept a pending rotation for `collection`.
    ///
    /// Requires the proposed `new_recipient.require_auth()`. Replaces every
    /// split entry belonging to `current` with `new_recipient`, preserving
    /// bps and ordering. Also updates the legacy `Royalty` record when
    /// `current` is its recipient. Clears the pending rotation on success.
    pub fn accept_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
    ) -> Result<(), ForgeError> {
        // Load the pending rotation.
        let pending_key = DataKey::PendingRotation(collection.clone(), current.clone());
        let new_recipient: Address = env
            .storage()
            .persistent()
            .get(&pending_key)
            .ok_or(ForgeError::NotFound)?;

        // Require the proposed new recipient's authorization.
        new_recipient.require_auth();

        // Load the existing configuration.
        let mut royalty: Royalty = env
            .storage()
            .persistent()
            .get(&DataKey::Royalty(collection.clone()))
            .ok_or(ForgeError::NotFound)?;

        // Reject if new_recipient is already a recipient (other than current).
        let splits = royalty_splits(&env, &royalty)?;
        for share in splits.iter() {
            if share.recipient == new_recipient && share.recipient != current {
                return Err(ForgeError::InvalidInput);
            }
        }

        // Replace every occurrence of `current` with `new_recipient` in the split.
        let mut new_splits = soroban_sdk::Vec::new(&env);
        for share in splits.iter() {
            if share.recipient == current {
                new_splits.push_back(RoyaltyShare {
                    recipient: new_recipient.clone(),
                    bps: share.bps,
                });
            } else {
                new_splits.push_back(share);
            }
        }

        // Update the legacy Royalty record when current is its recipient.
        if royalty.recipient == current {
            royalty.recipient = new_recipient.clone();
        }

        // Persist the updated split and legacy record.
        let royalty_key = DataKey::Royalty(collection.clone());
        let splits_key = DataKey::Splits(collection.clone());
        env.storage().persistent().set(&royalty_key, &royalty);
        env.storage().persistent().set(&splits_key, &new_splits);
        bump_entry(&env, &royalty_key);
        bump_entry(&env, &splits_key);

        // Remove the pending rotation.
        env.storage().persistent().remove(&pending_key);

        events::rotation_accepted(&env, &collection, &current, &new_recipient);
        Ok(())
    }

    /// Cancel a pending rotation for `collection`.
    ///
    /// Requires `current.require_auth()`. Returns `NotFound` when no rotation
    /// is pending for `current`.
    pub fn cancel_recipient_rotation(
        env: Env,
        collection: Address,
        current: Address,
    ) -> Result<(), ForgeError> {
        let pending_key = DataKey::PendingRotation(collection.clone(), current.clone());
        let new_recipient: Address = env
            .storage()
            .persistent()
            .get(&pending_key)
            .ok_or(ForgeError::NotFound)?;

        current.require_auth();

        env.storage().persistent().remove(&pending_key);

        events::rotation_cancelled(&env, &collection, &current, &new_recipient);
        Ok(())
    }

    /// Return the proposed new address for a pending rotation, or `None` when
    /// no rotation is pending. No authorization required.
    pub fn get_pending_rotation(
        env: Env,
        collection: Address,
        current: Address,
    ) -> Option<Address> {
        env.storage()
            .persistent()
            .get(&DataKey::PendingRotation(collection, current))
    }
}

fn quote_inputs(
    env: &Env,
    collection: Address,
    amount: i128,
) -> Result<(Royalty, soroban_sdk::Vec<RoyaltyShare>), ForgeError> {
    let royalty = env
        .storage()
        .persistent()
        .get(&DataKey::Royalty(collection))
        .ok_or(ForgeError::NotFound)?;
    if amount <= 0 {
        return Err(ForgeError::InvalidInput);
    }
    let recipients = royalty_splits(env, &royalty)?;
    Ok((royalty, recipients))
}

/// The rate actually applied to sales under `royalty`: zero once the
/// configuration is disabled, so disabled collections settle in full.
#[cfg_attr(not(test), allow(dead_code))]
fn effective_bps(royalty: &Royalty) -> u32 {
    match royalty.status {
        RoyaltyStatus::Active => royalty.bps,
        RoyaltyStatus::Disabled => 0,
    }
}

/// Load a collection's configured price-bracket tiers, if any.
fn royalty_tiers(env: &Env, collection: &Address) -> Option<soroban_sdk::Vec<(i128, u32)>> {
    let tiers: soroban_sdk::Vec<(i128, u32)> = env
        .storage()
        .persistent()
        .get(&DataKey::Tiers(collection.clone()))?;
    if tiers.is_empty() {
        None
    } else {
        Some(tiers)
    }
}

/// Select the bps of the highest tier whose minimum sale amount is `<= amount`.
fn tier_bps_for_amount(tiers: &soroban_sdk::Vec<(i128, u32)>, amount: i128) -> u32 {
    let mut selected = 0_u32;
    for (min_amount, bps) in tiers.iter() {
        if min_amount <= amount {
            selected = bps;
        } else {
            break;
        }
    }
    selected
}

/// Effective royalty rate for `amount`, accounting for status and optional tiers.
fn effective_bps_for_amount(
    royalty: &Royalty,
    tiers: Option<&soroban_sdk::Vec<(i128, u32)>>,
    amount: i128,
) -> u32 {
    match royalty.status {
        RoyaltyStatus::Disabled => 0,
        RoyaltyStatus::Active => {
            tiers.map_or(royalty.bps, |table| tier_bps_for_amount(table, amount))
        }
    }
}

/// Compute `floor(amount * tier_bps * weight / (10_000 * total_weight))`
/// without overflowing `i128`, even at `amount == i128::MAX`.
///
/// Since `tier_bps <= 10_000` and `weight <= total_weight <= 10_000`,
/// `numerator <= denominator <= 10^8`.
fn split_weighted(
    amount: i128,
    tier_bps: u32,
    weight: u32,
    total_weight: u32,
) -> Result<i128, ForgeError> {
    let numerator = i128::from(tier_bps)
        .checked_mul(i128::from(weight))
        .ok_or(ForgeError::ArithmeticOverflow)?;
    let denominator = 10_000_i128
        .checked_mul(i128::from(total_weight))
        .ok_or(ForgeError::ArithmeticOverflow)?;
    let whole = (amount / denominator)
        .checked_mul(numerator)
        .ok_or(ForgeError::ArithmeticOverflow)?;
    let rem = (amount % denominator)
        .checked_mul(numerator)
        .ok_or(ForgeError::ArithmeticOverflow)?
        / denominator;
    whole.checked_add(rem).ok_or(ForgeError::ArithmeticOverflow)
}

/// Compute per-recipient floored shares and seller net, applying optional
/// price-bracket tiers while preserving the existing split proportions.
fn split_recipients_for_amount(
    env: &Env,
    amount: i128,
    royalty: &Royalty,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
    tiers: Option<&soroban_sdk::Vec<(i128, u32)>>,
) -> Result<(soroban_sdk::Vec<i128>, i128, i128), ForgeError> {
    let Some(table) = tiers else {
        return split_recipients(env, amount, royalty, recipients);
    };
    let mut shares = soroban_sdk::Vec::new(env);
    let mut total = 0_i128;
    if royalty.status == RoyaltyStatus::Active {
        let tier_bps = tier_bps_for_amount(table, amount);
        let mut total_weight = 0_u32;
        for recipient in recipients.iter() {
            total_weight = total_weight
                .checked_add(recipient.bps)
                .ok_or(ForgeError::ArithmeticOverflow)?;
        }
        if total_weight > 0 {
            for recipient in recipients.iter() {
                let share = split_weighted(amount, tier_bps, recipient.bps, total_weight)?;
                total = total
                    .checked_add(share)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                shares.push_back(share);
            }
        } else {
            let count = recipients.len();
            if count == 0 {
                return Err(ForgeError::InvalidInput);
            }
            for _ in recipients.iter() {
                let share = split_weighted(amount, tier_bps, 1, count)?;
                total = total
                    .checked_add(share)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                shares.push_back(share);
            }
        }
    } else {
        for _ in recipients.iter() {
            shares.push_back(0_i128);
        }
    }
    let net = amount
        .checked_sub(total)
        .ok_or(ForgeError::ArithmeticOverflow)?;
    Ok((shares, total, net))
}

/// Load a collection's configured royalty ceiling, defaulting to 100%.
fn max_royalty_cap(env: &Env, collection: &Address) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::MaxCap(collection.clone()))
        .unwrap_or(10_000)
}

/// The one set of rules for a royalty split, shared by `set_royalty_splits`
/// and its dry run. Read-only. Returns the total rate in basis points.
fn check_royalty_splits(
    env: &Env,
    collection: &Address,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
) -> Result<u32, ForgeError> {
    let count = recipients.len();
    if count == 0 || count > MAX_ROYALTY_RECIPIENTS {
        return Err(ForgeError::InvalidInput);
    }
    let total = recipients
        .iter()
        .try_fold(0_u32, |sum, entry| sum.checked_add(entry.bps))
        .ok_or(ForgeError::InvalidInput)?;
    // The cap defaults to 10,000 bps and is clamped so it can never exceed it.
    if total > max_royalty_cap(env, collection).min(10_000) {
        return Err(ForgeError::InvalidInput);
    }
    Ok(total)
}

/// Clear any pending rotation records for all recipients in `splits`.
///
/// Called from `set_royalty` and `set_royalty_splits` to ensure that
/// reconfiguring a collection never leaves stale pending rotations alive.
fn clear_pending_rotations_for_collection(
    env: &Env,
    collection: &Address,
    splits: &soroban_sdk::Vec<RoyaltyShare>,
) {
    for share in splits.iter() {
        let key = DataKey::PendingRotation(collection.clone(), share.recipient.clone());
        if env.storage().persistent().has(&key) {
            env.storage().persistent().remove(&key);
        }
    }
}

/// Load the current split, falling back to the legacy single-recipient record.
fn royalty_splits(
    env: &Env,
    royalty: &Royalty,
) -> Result<soroban_sdk::Vec<RoyaltyShare>, ForgeError> {
    if let Some(splits) = env
        .storage()
        .persistent()
        .get(&DataKey::Splits(royalty.collection.clone()))
    {
        return Ok(splits);
    }
    let mut splits = soroban_sdk::Vec::new(env);
    splits.push_back(RoyaltyShare {
        recipient: royalty.recipient.clone(),
        bps: royalty.bps,
    });
    Ok(splits)
}

/// Compute per-recipient floored shares and seller net. Dust stays with seller.
fn split_recipients(
    env: &Env,
    amount: i128,
    royalty: &Royalty,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
) -> Result<(soroban_sdk::Vec<i128>, i128, i128), ForgeError> {
    let mut shares = soroban_sdk::Vec::new(env);
    let mut total = 0_i128;
    if royalty.status == RoyaltyStatus::Active {
        for recipient in recipients.iter() {
            let (share, _) = split(amount, recipient.bps)?;
            total = total
                .checked_add(share)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            shares.push_back(share);
        }
    } else {
        for _ in recipients.iter() {
            shares.push_back(0_i128);
        }
    }
    let net = amount
        .checked_sub(total)
        .ok_or(ForgeError::ArithmeticOverflow)?;
    Ok((shares, total, net))
}

/// Split `amount` into `(royalty_share, seller_net)` at `bps` using checked
/// arithmetic. The share floors (`amount * bps / 10_000`) and the remainder
/// stays with the seller, so `royalty_share + seller_net == amount` exactly.
/// Decomposing amount into quotient and remainder avoids overflowing the
/// intermediate product even for `i128::MAX`; `bps <= 10_000` ensures the
/// share never exceeds amount.
fn split(amount: i128, bps: u32) -> Result<(i128, i128), ForgeError> {
    let royalty_share =
        soroban_forge_shared_utils::math::mul_div_floor(amount, i128::from(bps), 10_000)?;
    let seller_net = amount
        .checked_sub(royalty_share)
        .ok_or(ForgeError::ArithmeticOverflow)?;
    Ok((royalty_share, seller_net))
}

/// Read the collection's current totals with a batch delta added checked,
/// returning the record **without** writing it. The delta is the aggregate
/// of a whole call: `sales` sales summing to `gross_volume` with
/// `royalties_paid` reserved for the recipient (`1`, `amount`, and
/// `royalty_share` for a single `settle_sale`). Runs before any transfer so
/// an overflow aborts the settlement while no funds moved; the caller
/// commits the returned record exactly once, after every transfer
/// succeeded.
fn next_summary(
    env: &Env,
    collection: &Address,
    sales: u32,
    gross_volume: i128,
    royalties_paid: i128,
) -> Result<SettlementSummary, ForgeError> {
    let current: Option<SettlementSummary> = env
        .storage()
        .persistent()
        .get(&DataKey::Summary(collection.clone()));
    let summary = match current {
        None => SettlementSummary {
            sales,
            gross_volume,
            royalties_paid,
        },
        Some(totals) => SettlementSummary {
            sales: totals
                .sales
                .checked_add(sales)
                .ok_or(ForgeError::ArithmeticOverflow)?,
            gross_volume: totals
                .gross_volume
                .checked_add(gross_volume)
                .ok_or(ForgeError::ArithmeticOverflow)?,
            royalties_paid: totals
                .royalties_paid
                .checked_add(royalties_paid)
                .ok_or(ForgeError::ArithmeticOverflow)?,
        },
    };
    Ok(summary)
}

/// Stage updated lifetime earnings for each positive share without writing
/// storage yet. All checked additions run before any transfer, so an overflow
/// aborts the settlement while no funds moved; the caller commits the staged
/// totals only after every transfer succeeded.
fn stage_recipient_earnings(
    env: &Env,
    token: &Address,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
    shares: &soroban_sdk::Vec<i128>,
    staged: &mut soroban_sdk::Vec<(Address, i128)>,
) -> Result<(), ForgeError> {
    for (index, recipient) in recipients.iter().enumerate() {
        let share = shares.get(index as u32).ok_or(ForgeError::InvalidInput)?;
        if share <= 0 {
            continue;
        }
        let mut position = 0_u32;
        let mut matched = false;
        while position < staged.len() {
            let (address, total) = staged.get(position).ok_or(ForgeError::ArithmeticOverflow)?;
            if address == recipient.recipient {
                let updated = total
                    .checked_add(share)
                    .ok_or(ForgeError::ArithmeticOverflow)?;
                staged.set(position, (address, updated));
                matched = true;
                break;
            }
            position += 1;
        }
        if !matched {
            let current: i128 = env
                .storage()
                .persistent()
                .get(&DataKey::Earnings(
                    recipient.recipient.clone(),
                    token.clone(),
                ))
                .unwrap_or(0);
            let updated = current
                .checked_add(share)
                .ok_or(ForgeError::ArithmeticOverflow)?;
            staged.push_back((recipient.recipient, updated));
        }
    }
    Ok(())
}

/// Persist the staged lifetime earnings totals after every transfer succeeded
/// and extend their persistent TTLs.
fn commit_recipient_earnings(
    env: &Env,
    token: &Address,
    staged: &soroban_sdk::Vec<(Address, i128)>,
) {
    for (recipient, total) in staged.iter() {
        let key = DataKey::Earnings(recipient, token.clone());
        env.storage().persistent().set(&key, &total);
        bump_entry(env, &key);
    }
}

/// Move `amount` of `token` from `from` to `to`.
///
/// Same typed-error bucketing as escrow: a client receiving
/// `Error(Contract, #N)` cannot know whether `N` came from the token or this
/// contract, so every token-side failure collapses into
/// [`ForgeError::TokenTransferFailed`] and the raw discriminant is
/// discarded; the root cause remains visible in the transaction's
/// diagnostic events. The payer's authorization on the calling entrypoint
/// covers the nested token invocation — no allowance is needed for a
/// `transfer` pull when the holder authorizes the call.
fn transfer(
    env: &Env,
    token: &Address,
    from: &Address,
    to: &Address,
    amount: i128,
) -> Result<(), ForgeError> {
    match token::TokenClient::new(env, token).try_transfer(from, to, &amount) {
        Ok(Ok(())) => Ok(()),
        // Token returned a typed error (insufficient balance, missing
        // trustline, custom token logic) or the host aborted (most commonly
        // an undeployed token address).
        _ => Err(ForgeError::TokenTransferFailed),
    }
}

/// Lifecycle events emitted by the marketplace royalties contract.
mod events {
    use super::*;

    #[contractevent]
    pub struct RoyaltyConfigured {
        #[topic]
        pub collection: Address,
        pub recipient: Address,
        pub bps: u32,
    }

    #[contractevent]
    pub struct SaleSettled {
        #[topic]
        pub collection: Address,
        pub token: Address,
        pub payer: Address,
        pub seller: Address,
        pub royalty_recipient: Address,
        pub gross_amount: i128,
        pub seller_net: i128,
        pub royalty_share: i128,
    }

    #[contractevent]
    pub struct RecipientRotationProposed {
        #[topic]
        pub collection: Address,
        pub current: Address,
        pub new_recipient: Address,
    }

    #[contractevent]
    pub struct RecipientRotationAccepted {
        #[topic]
        pub collection: Address,
        pub previous: Address,
        pub new_recipient: Address,
    }

    #[contractevent]
    pub struct RecipientRotationCancelled {
        #[topic]
        pub collection: Address,
        pub current: Address,
        pub new_recipient: Address,
    }

    pub fn royalty_configured(env: &Env, royalty: &Royalty) {
        RoyaltyConfigured {
            collection: royalty.collection.clone(),
            recipient: royalty.recipient.clone(),
            bps: royalty.bps,
        }
        .publish(env);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sale_settled(
        env: &Env,
        collection: &Address,
        token: &Address,
        payer: &Address,
        seller: &Address,
        royalty_recipient: &Address,
        gross_amount: i128,
        seller_net: i128,
        royalty_share: i128,
    ) {
        SaleSettled {
            collection: collection.clone(),
            token: token.clone(),
            payer: payer.clone(),
            seller: seller.clone(),
            royalty_recipient: royalty_recipient.clone(),
            gross_amount,
            seller_net,
            royalty_share,
        }
        .publish(env);
    }

    pub fn rotation_proposed(
        env: &Env,
        collection: &Address,
        current: &Address,
        new_recipient: &Address,
    ) {
        RecipientRotationProposed {
            collection: collection.clone(),
            current: current.clone(),
            new_recipient: new_recipient.clone(),
        }
        .publish(env);
    }

    pub fn rotation_accepted(
        env: &Env,
        collection: &Address,
        previous: &Address,
        new_recipient: &Address,
    ) {
        RecipientRotationAccepted {
            collection: collection.clone(),
            previous: previous.clone(),
            new_recipient: new_recipient.clone(),
        }
        .publish(env);
    }

    pub fn rotation_cancelled(
        env: &Env,
        collection: &Address,
        current: &Address,
        new_recipient: &Address,
    ) {
        RecipientRotationCancelled {
            collection: collection.clone(),
            current: current.clone(),
            new_recipient: new_recipient.clone(),
        }
        .publish(env);
    }
}

#[cfg(test)]
mod authz;
#[cfg(test)]
mod props;
#[cfg(test)]
mod tier_props;

#[cfg(test)]
mod indexer_fixtures;

#[cfg(test)]
mod resource_report;

#[cfg(test)]
mod model_check;

#[cfg(test)]
mod rotation;

#[cfg(test)]
mod rotation_props;

#[cfg(test)]
mod split_validation;

#[cfg(test)]
mod tests {
    use super::*;
    use soroban_forge_shared_utils::ttl::{BUMP_AMOUNT, BUMP_THRESHOLD};
    use soroban_forge_test_utils::{
        advance_ledger_to, entry_ttl, FailureBoundary, FailureSchedule, FailureToken,
        FailureTokenClient, TestAccounts,
    };
    use soroban_sdk::testutils::{Address as _, Events as _};
    use soroban_sdk::token::{Client as TokenClient, StellarAssetClient};
    use soroban_sdk::Env;

    /// Build a fresh env with mocked auths, a registered contract, a registered
    /// royalty config (500 bps = 5%), and named accounts.
    macro_rules! setup {
        () => {{
            let env = Env::default();
            env.mock_all_auths();
            let contract_id = env.register(MarketplaceRoyalties, ());
            let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
            let accounts = TestAccounts::generate(&env);
            client.set_royalty(&accounts.arbiter, &accounts.user2, &500_u32);
            (env, client, accounts)
        }};
    }

    /// Settlement variant of `setup!`: additionally registers a real SEP-41
    /// (Stellar Asset Contract) token and mints 1_000 units to the payer, so
    /// every settlement test asserts actual balance movement. Layout:
    /// `arbiter` is the collection, `user2` the royalty recipient (500 bps),
    /// `user3` the seller, and `user1` the payer.
    macro_rules! setup_settlement {
        () => {{
            let env = Env::default();
            env.mock_all_auths();

            let admin = Address::generate(&env);
            let sac = env.register_stellar_asset_contract_v2(admin);
            let token = sac.address();
            let token_admin = StellarAssetClient::new(&env, &token);
            let token_client = TokenClient::new(&env, &token);

            let contract_id = env.register(MarketplaceRoyalties, ());
            let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
            let accounts = TestAccounts::generate(&env);
            client.set_royalty(&accounts.arbiter, &accounts.user2, &500_u32);
            token_admin.mint(&accounts.user1, &1_000_i128);

            (env, token, token_client, contract_id, client, accounts)
        }};
    }

    /// Build a `settle_sales` batch from `(seller, amount)` pairs.
    fn sales_of(env: &Env, entries: &[(Address, i128)]) -> soroban_sdk::Vec<(Address, i128)> {
        let mut batch = soroban_sdk::Vec::new(env);
        for (seller, amount) in entries {
            batch.push_back((seller.clone(), *amount));
        }
        batch
    }

    #[test]
    fn set_royalty_stores_config() {
        let (_env, client, accounts) = setup!();
        let royalty = client.get_royalty(&accounts.arbiter);
        assert_eq!(royalty.recipient, accounts.user2);
        assert_eq!(royalty.bps, 500);
        assert_eq!(royalty.status, RoyaltyStatus::Active);
    }

    #[test]
    fn set_royalty_update_in_place() {
        let (_env, client, accounts) = setup!();
        client.set_royalty(&accounts.arbiter, &accounts.user3, &1_000_u32);
        let royalty = client.get_royalty(&accounts.arbiter);
        assert_eq!(royalty.recipient, accounts.user3);
        assert_eq!(royalty.bps, 1_000);
    }

    #[test]
    fn set_royalty_rejects_bps_over_100_percent() {
        let (_env, client, accounts) = setup!();
        let err = client
            .try_set_royalty(&accounts.arbiter, &accounts.user2, &10_001_u32)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
    }

    #[test]
    fn multi_recipient_settlement_keeps_rounding_dust_with_seller() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let mut splits = soroban_sdk::Vec::new(&env);
        splits.push_back(RoyaltyShare {
            recipient: accounts.user2.clone(),
            bps: 3_333,
        });
        splits.push_back(RoyaltyShare {
            recipient: accounts.user3.clone(),
            bps: 3_333,
        });
        splits.push_back(RoyaltyShare {
            recipient: accounts.arbiter.clone(),
            bps: 3_334,
        });
        splits.push_back(RoyaltyShare {
            recipient: accounts.user1.clone(),
            bps: 0,
        });
        client.set_royalty_splits(&accounts.arbiter, &splits);

        let result = client.settle_sale(
            &accounts.arbiter,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_000_i128,
        );
        assert_eq!(result.royalty_share, 999);
        assert_eq!(result.seller_net, 1);
        assert_eq!(result.royalty_share + result.seller_net, 1_000);
        assert_eq!(tc.balance(&accounts.user2), 333);
        assert_eq!(tc.balance(&accounts.user3), 334); // seller net + second royalty share
        assert_eq!(tc.balance(&accounts.arbiter), 333);
    }

    #[test]
    fn legacy_single_recipient_record_without_split_key_still_settles() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .remove(&DataKey::Splits(accounts.arbiter.clone()));
        });

        let result = client.settle_sale(
            &accounts.arbiter,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_000_i128,
        );
        assert_eq!(result.royalty_share, 50);
        assert_eq!(result.seller_net, 950);
        assert_eq!(tc.balance(&accounts.user2), 50);
        assert_eq!(tc.balance(&accounts.user3), 950);
    }

    #[test]
    fn split_configuration_rejects_total_and_recipient_limit() {
        let (_env, client, accounts) = setup!();
        let mut initial = soroban_sdk::Vec::new(&_env);
        initial.push_back(RoyaltyShare {
            recipient: accounts.user3.clone(),
            bps: 1_200,
        });
        initial.push_back(RoyaltyShare {
            recipient: accounts.user2.clone(),
            bps: 0,
        });
        client.set_royalty_splits(&accounts.arbiter, &initial);
        let mut too_much = soroban_sdk::Vec::new(&_env);
        too_much.push_back(RoyaltyShare {
            recipient: accounts.user2.clone(),
            bps: 6_000,
        });
        too_much.push_back(RoyaltyShare {
            recipient: accounts.user3.clone(),
            bps: 4_001,
        });
        assert_eq!(
            client
                .try_set_royalty_splits(&accounts.arbiter, &too_much)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
        let prior = client.get_royalty(&accounts.arbiter);
        assert_eq!(prior.bps, 1_200);
        assert_eq!(prior.recipient, accounts.user3);
        let mut too_many = soroban_sdk::Vec::new(&_env);
        for _ in 0..=MAX_ROYALTY_RECIPIENTS {
            too_many.push_back(RoyaltyShare {
                recipient: accounts.user2.clone(),
                bps: 0,
            });
        }
        assert_eq!(
            client
                .try_set_royalty_splits(&accounts.arbiter, &too_many)
                .unwrap_err()
                .unwrap(),
            ForgeError::InvalidInput
        );
    }

    #[test]
    fn distribute_pays_royalty_and_returns_net() {
        let (_env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // 1000 units sold with a 5% royalty -> 50 to the recipient, 950 net.
        let net = client.distribute(collection, &token, payer, seller, &1_000_i128);
        assert_eq!(net, 950);
        assert_eq!(tc.balance(payer), 950, "payer funds the royalty share");
        assert_eq!(tc.balance(recipient), 50);
        assert_eq!(tc.balance(seller), 0, "distribute does not pay the seller");
        // The contract settles through and never retains funds.
        assert_eq!(tc.balance(&contract_id), 0);

        // A later one-shot payout accumulates rather than replaces totals.
        let second_net = client.distribute(collection, &token, payer, seller, &500_i128);
        assert_eq!(second_net, 475);
        assert_eq!(tc.balance(payer), 925);
        assert_eq!(tc.balance(recipient), 75);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(&contract_id), 0);

        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 2);
        assert_eq!(summary.gross_volume, 1_500);
        assert_eq!(summary.royalties_paid, 75);
    }

    #[test]
    fn distribute_zero_bps_transfers_nothing() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &0_u32);

        let net = client.distribute(collection, &token, payer, seller, &1_000_i128);
        assert_eq!(net, 1_000);
        assert_eq!(tc.balance(payer), 1_000, "no transfer at zero bps");
        assert_eq!(tc.balance(recipient), 0);
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
        assert_eq!(summary.gross_volume, 1_000);
        assert_eq!(summary.royalties_paid, 0);
    }

    #[test]
    fn distribute_rounded_to_zero_skips_recipient_transfer_and_records_sale() {
        let (_env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // 1 * 500 / 10_000 floors to zero; distribute must not invoke a
        // zero-value recipient transfer, but still records the sale.
        let net = client.distribute(collection, &token, payer, seller, &1_i128);
        assert_eq!(net, 1);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(&contract_id), 0);

        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
        assert_eq!(summary.gross_volume, 1);
        assert_eq!(summary.royalties_paid, 0);
    }

    #[test]
    fn distribute_100_percent_transfers_full_amount_to_recipient() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &10_000_u32);

        let net = client.distribute(collection, &token, payer, seller, &1_000_i128);
        assert_eq!(net, 0);
        assert_eq!(tc.balance(payer), 0);
        assert_eq!(tc.balance(recipient), 1_000);
    }

    #[test]
    fn distribute_rejects_non_positive_amount() {
        let (_env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        for amount in [0_i128, -100] {
            let err = client
                .try_distribute(collection, &token, payer, seller, &amount)
                .unwrap_err()
                .unwrap();
            assert_eq!(err, ForgeError::InvalidInput);
        }
    }

    #[test]
    fn distribute_missing_config_is_not_found() {
        let (_env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        // An unregistered collection has no config.
        let err = client
            .try_distribute(&accounts.validator, &token, payer, seller, &1_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn distribute_disabled_collection_transfers_nothing() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // Same gap as the settle suite: `set_royalty` has no public
        // "disable" switch, so write the `Disabled` record directly — a
        // disabled config must distribute in full to the seller (no
        // transfer, full net returned).
        let disabled = Royalty {
            collection: collection.clone(),
            recipient: recipient.clone(),
            bps: 500,
            status: RoyaltyStatus::Disabled,
        };
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Royalty(collection.clone()), &disabled);
        });

        let net = client.distribute(collection, &token, payer, seller, &1_000_i128);
        assert_eq!(net, 1_000);
        assert_eq!(tc.balance(payer), 1_000, "disabled config moves nothing");
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            tc.balance(seller),
            0,
            "distribute leaves seller payment external"
        );
        assert_eq!(tc.balance(&contract_id), 0);
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
        assert_eq!(summary.gross_volume, 1_000);
        assert_eq!(summary.royalties_paid, 0);
    }

    #[test]
    fn distribute_insufficient_payer_balance_fails_and_commits_nothing() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // The payer holds 1_000 but the 5% royalty on a 100_000 sale is
        // 5_000 — the single transfer fails at the token.
        let err = client
            .try_distribute(collection, &token, payer, seller, &100_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound,
            "no settlement state is committed on failure"
        );
    }

    #[test]
    fn distribute_with_undeployed_token_fails_and_moves_nothing() {
        let (env, _token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        let not_a_token = Address::generate(&env);

        let err = client
            .try_distribute(collection, &not_a_token, payer, seller, &1_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn get_royalty_missing_is_not_found() {
        let (_env, client, accounts) = setup!();
        let err = client
            .try_get_royalty(&accounts.validator)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    // -------------------------------------------------------------------
    // get_royalty_splits — read-only split introspection
    // -------------------------------------------------------------------

    #[test]
    fn get_royalty_splits_returns_every_recipient_in_order() {
        let (env, client, accounts) = setup!();
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: accounts.user2.clone(),
                bps: 300,
            },
            RoyaltyShare {
                recipient: accounts.user3.clone(),
                bps: 0,
            },
            RoyaltyShare {
                recipient: accounts.validator.clone(),
                bps: 700,
            },
        ];
        client.set_royalty_splits(&accounts.arbiter, &splits);
        assert_eq!(client.get_royalty_splits(&accounts.arbiter), splits);
    }

    #[test]
    fn get_royalty_splits_reports_single_recipient_configuration() {
        let (env, client, accounts) = setup!();
        assert_eq!(
            client.get_royalty_splits(&accounts.arbiter),
            soroban_sdk::vec![
                &env,
                RoyaltyShare {
                    recipient: accounts.user2.clone(),
                    bps: 500,
                }
            ]
        );

        // `set_royalty` replaces an earlier multi-recipient split.
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: accounts.user3.clone(),
                bps: 100,
            },
            RoyaltyShare {
                recipient: accounts.validator.clone(),
                bps: 200,
            },
        ];
        client.set_royalty_splits(&accounts.arbiter, &splits);
        client.set_royalty(&accounts.arbiter, &accounts.user1, &250_u32);
        assert_eq!(
            client.get_royalty_splits(&accounts.arbiter),
            soroban_sdk::vec![
                &env,
                RoyaltyShare {
                    recipient: accounts.user1.clone(),
                    bps: 250,
                }
            ]
        );
    }

    #[test]
    fn get_royalty_splits_falls_back_to_legacy_record_without_split_key() {
        let env = Env::default();
        env.mock_all_auths();
        let contract_id = env.register(MarketplaceRoyalties, ());
        let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
        let accounts = TestAccounts::generate(&env);
        client.set_royalty(&accounts.arbiter, &accounts.user2, &500_u32);
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .remove(&DataKey::Splits(accounts.arbiter.clone()));
        });

        assert_eq!(
            client.get_royalty_splits(&accounts.arbiter),
            soroban_sdk::vec![
                &env,
                RoyaltyShare {
                    recipient: accounts.user2.clone(),
                    bps: 500,
                }
            ]
        );
    }

    #[test]
    fn get_royalty_splits_unconfigured_collection_is_not_found() {
        let (_env, client, accounts) = setup!();
        assert_eq!(
            client.try_get_royalty_splits(&accounts.validator),
            Err(Ok(ForgeError::NotFound))
        );
    }

    #[test]
    fn get_royalty_splits_on_empty_contract_is_not_found() {
        let env = Env::default();
        let contract_id = env.register(MarketplaceRoyalties, ());
        let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
        let collection = Address::generate(&env);
        assert_eq!(
            client.try_get_royalty_splits(&collection),
            Err(Ok(ForgeError::NotFound))
        );
    }

    #[test]
    fn get_royalty_splits_is_read_only() {
        let (env, client, accounts) = setup!();
        let collection = &accounts.arbiter;
        let contract_id = client.address.clone();
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: accounts.user2.clone(),
                bps: 400,
            },
            RoyaltyShare {
                recipient: accounts.user3.clone(),
                bps: 600,
            },
        ];
        client.set_royalty_splits(collection, &splits);

        // Move close enough to expiry that any bump would be observable.
        let royalty_key = DataKey::Royalty(collection.clone());
        let splits_key = DataKey::Splits(collection.clone());
        let ledger = env.ledger().sequence();
        let timestamp = env.ledger().timestamp();
        advance_ledger_to(&env, ledger + BUMP_AMOUNT - BUMP_THRESHOLD + 1, timestamp);
        let royalty_ttl = entry_ttl(&env, &contract_id, &royalty_key);
        let splits_ttl = entry_ttl(&env, &contract_id, &splits_key);
        assert!(splits_ttl < BUMP_THRESHOLD);

        env.set_auths(&[]);
        assert_eq!(client.get_royalty_splits(collection), splits);
        assert!(env.events().all().events().is_empty());
        assert_eq!(entry_ttl(&env, &contract_id, &royalty_key), royalty_ttl);
        assert_eq!(entry_ttl(&env, &contract_id, &splits_key), splits_ttl);
        env.as_contract(&contract_id, || {
            let stored: soroban_sdk::Vec<RoyaltyShare> =
                env.storage().persistent().get(&splits_key).unwrap();
            assert_eq!(stored, splits);
            assert!(!env
                .storage()
                .persistent()
                .has(&DataKey::Summary(collection.clone())));
        });
    }

    // -------------------------------------------------------------------
    // settle_sale — atomic SEP-41 settlement against a real token
    // -------------------------------------------------------------------

    #[test]
    fn settle_sale_pays_seller_and_recipient_and_records_totals() {
        let (_env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        let settled = client.settle_sale(collection, &token, payer, seller, &1_000_i128);

        // 5% of 1000 = 50 for the recipient, 950 for the seller — exact.
        assert_eq!(settled.royalty_share, 50);
        assert_eq!(settled.seller_net, 950);
        assert_eq!(settled.royalty_share + settled.seller_net, 1_000);
        assert_eq!(tc.balance(payer), 0);
        assert_eq!(tc.balance(seller), 950);
        assert_eq!(tc.balance(recipient), 50);
        // The contract settles through and never retains funds.
        assert_eq!(tc.balance(&contract_id), 0);

        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
        assert_eq!(summary.gross_volume, 1_000);
        assert_eq!(summary.royalties_paid, 50);
    }

    #[test]
    fn settle_accumulates_totals_across_sales() {
        let (env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        client.settle_sale(collection, &token, payer, seller, &1_000_i128);
        StellarAssetClient::new(&env, &token).mint(payer, &1_000_i128);
        client.settle_sale(collection, &token, payer, seller, &1_000_i128);

        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 2);
        assert_eq!(summary.gross_volume, 2_000);
        assert_eq!(summary.royalties_paid, 100);
    }

    #[test]
    fn settle_zero_bps_settles_in_full_to_seller() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &0_u32);

        let settled = client.settle_sale(collection, &token, payer, seller, &1_000_i128);

        assert_eq!(settled.royalty_share, 0);
        assert_eq!(settled.seller_net, 1_000);
        assert_eq!(tc.balance(seller), 1_000);
        assert_eq!(tc.balance(recipient), 0);
    }

    #[test]
    fn settle_disabled_config_settles_in_full_to_seller() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // `set_royalty` has no public "disable" switch (it always stores
        // `Active`), so write the `Disabled` record directly — the same gap
        // the compute-only `distribute` suite documents.
        let disabled = Royalty {
            collection: collection.clone(),
            recipient: recipient.clone(),
            bps: 500,
            status: RoyaltyStatus::Disabled,
        };
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Royalty(collection.clone()), &disabled);
        });

        let settled = client.settle_sale(collection, &token, payer, seller, &1_000_i128);

        assert_eq!(settled.royalty_share, 0);
        assert_eq!(settled.seller_net, 1_000);
        assert_eq!(tc.balance(seller), 1_000);
        assert_eq!(tc.balance(recipient), 0);
    }

    #[test]
    fn settle_100_percent_settles_in_full_to_recipient() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &10_000_u32);

        let settled = client.settle_sale(collection, &token, payer, seller, &1_000_i128);

        assert_eq!(settled.royalty_share, 1_000);
        assert_eq!(settled.seller_net, 0);
        assert_eq!(tc.balance(recipient), 1_000);
        assert_eq!(tc.balance(seller), 0);
    }

    #[test]
    fn settle_rejects_non_positive_amount() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        for amount in [0_i128, -100] {
            let err = client
                .try_settle_sale(collection, &token, payer, seller, &amount)
                .unwrap_err()
                .unwrap();
            assert_eq!(err, ForgeError::InvalidInput);
        }
        assert_eq!(tc.balance(payer), 1_000);
    }

    #[test]
    fn settle_missing_config_is_not_found() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let unregistered = &accounts.validator; // never configured

        let err = client
            .try_settle_sale(unregistered, &token, payer, seller, &1_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
    }

    #[test]
    fn near_max_split_remains_exact_and_settlement_fails_only_on_token_funds() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // Split math avoids the overflowing intermediate multiplication.
        let err = client
            .try_settle_sale(collection, &token, payer, seller, &i128::MAX)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn split_invariants_hold_at_i128_max_and_full_rate() {
        let env = Env::default();
        for bps in [0, 1, 500, 9_999, 10_000] {
            let (share, net) = split(i128::MAX, bps).unwrap();
            assert!(share >= 0 && net >= 0);
            assert_eq!(share + net, i128::MAX);
        }
        let collection = Address::generate(&env);
        let royalty = Royalty {
            collection,
            recipient: Address::generate(&env),
            bps: 10_000,
            status: RoyaltyStatus::Active,
        };
        let mut recipients = soroban_sdk::Vec::new(&env);
        recipients.push_back(RoyaltyShare {
            recipient: Address::generate(&env),
            bps: 3_333,
        });
        recipients.push_back(RoyaltyShare {
            recipient: Address::generate(&env),
            bps: 3_333,
        });
        recipients.push_back(RoyaltyShare {
            recipient: Address::generate(&env),
            bps: 3_334,
        });
        let (shares, total, net) =
            split_recipients(&env, i128::MAX, &royalty, &recipients).unwrap();
        assert!(shares.iter().all(|value| value >= 0));
        assert_eq!(total + net, i128::MAX);
        assert!(net >= 0);
    }

    #[test]
    fn settle_with_insufficient_balance_pays_nobody() {
        let (_env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // The payer holds 1_000; a 10_000 sale needs 9_500 for the seller
        // first, so the very first transfer already fails at the token.
        let err = client
            .try_settle_sale(collection, &token, payer, seller, &10_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound,
        );
    }

    #[test]
    fn settle_with_undeployed_token_fails_and_moves_nothing() {
        let (env, _token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        let not_a_token = Address::generate(&env);

        // The host aborts inside `try_transfer`; the failure is bucketed
        // exactly like escrow's undeployed-token path.
        let err = client
            .try_settle_sale(collection, &not_a_token, payer, seller, &1_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        // The real token's balances are untouched.
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn settle_sales_pays_every_sale_and_commits_the_summary_once() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let seller_c = &accounts.deployer;
        let collection = &accounts.arbiter;

        // 5% royalty. The middle sale (19) floors to a zero royalty share,
        // so a zero-share sale rides along inside a paid batch.
        let batch = sales_of(
            &env,
            &[
                (seller_a.clone(), 400),
                (seller_b.clone(), 19),
                (seller_c.clone(), 300),
            ],
        );
        let settled = client.settle_sales(collection, &token, payer, &batch);

        // Three seller transfers, two non-zero royalty transfers, and one
        // SaleSettled event per sale (including the zero-share sale).
        assert_eq!(
            env.events()
                .all()
                .filter_by_contract(&contract_id)
                .events()
                .len(),
            3,
            "one SaleSettled event per sale"
        );

        assert_eq!(settled.len(), 3);
        assert_eq!(
            settled.get(0).unwrap(),
            Settlement {
                royalty_share: 20,
                seller_net: 380
            }
        );
        assert_eq!(
            settled.get(1).unwrap(),
            Settlement {
                royalty_share: 0,
                seller_net: 19
            }
        );
        assert_eq!(
            settled.get(2).unwrap(),
            Settlement {
                royalty_share: 15,
                seller_net: 285
            }
        );
        // Per-sale conservation, exactly as `settle_sale` guarantees it.
        for (i, amount) in [400_i128, 19, 300].into_iter().enumerate() {
            let sale = settled.get(i as u32).unwrap();
            assert_eq!(sale.royalty_share + sale.seller_net, amount);
        }

        assert_eq!(tc.balance(payer), 1_000 - 719, "payer funds every sale");
        assert_eq!(tc.balance(seller_a), 380);
        assert_eq!(tc.balance(seller_b), 19, "zero-share sale pays seller only");
        assert_eq!(tc.balance(seller_c), 285);
        assert_eq!(tc.balance(recipient), 35, "20 + 0 + 15");
    }

    #[test]
    fn settle_sales_matches_single_sale_splits_and_totals() {
        let (env_a, token_a, tc_a, _contract_id_a, client_a, accounts_a) = setup_settlement!();
        let (env_b, token_b, tc_b, _contract_id_b, client_b, accounts_b) = setup_settlement!();
        StellarAssetClient::new(&env_a, &token_a).mint(&accounts_a.user1, &10_000_i128);
        StellarAssetClient::new(&env_b, &token_b).mint(&accounts_b.user1, &10_000_i128);

        // One contract/client pair settles normally...
        let amounts = [977_i128, 31, 651];
        let mut single = soroban_sdk::Vec::new(&env_a);
        for (i, amount) in amounts.iter().enumerate() {
            let seller = match i {
                0 => &accounts_a.user3,
                1 => &accounts_a.validator,
                _ => &accounts_a.deployer,
            };
            single.push_back(client_a.settle_sale(
                &accounts_a.arbiter,
                &token_a,
                &accounts_a.user1,
                seller,
                amount,
            ));
        }

        // ...and the same inputs as one batch.
        let batch = sales_of(
            &env_b,
            &[
                (accounts_b.user3.clone(), amounts[0]),
                (accounts_b.validator.clone(), amounts[1]),
                (accounts_b.deployer.clone(), amounts[2]),
            ],
        );
        let settled =
            client_b.settle_sales(&accounts_b.arbiter, &token_b, &accounts_b.user1, &batch);

        // Per-sale split math is identical for identical inputs.
        assert_eq!(settled, single);
        // So are the cumulative totals...
        assert_eq!(
            client_b.get_settlement_summary(&accounts_b.arbiter),
            client_a.get_settlement_summary(&accounts_a.arbiter),
        );
        // ...and every balance.
        for (a, b) in [
            (&accounts_a.user1, &accounts_b.user1),
            (&accounts_a.user2, &accounts_b.user2),
            (&accounts_a.user3, &accounts_b.user3),
            (&accounts_a.validator, &accounts_b.validator),
            (&accounts_a.deployer, &accounts_b.deployer),
        ] {
            assert_eq!(tc_a.balance(a), tc_b.balance(b));
        }
    }

    #[test]
    fn settle_sales_accumulates_totals_across_calls() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;

        let batch = sales_of(&env, &[(seller_a.clone(), 200), (seller_b.clone(), 100)]);
        client.settle_sales(collection, &token, payer, &batch);
        client.settle_sale(collection, &token, payer, seller_a, &400_i128);

        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 3);
        assert_eq!(summary.gross_volume, 700);
        assert_eq!(summary.royalties_paid, 35); // 10 + 5 + 20

        assert_eq!(tc.balance(payer), 1_000 - 700);
        assert_eq!(tc.balance(seller_a), 190 + 380);
        assert_eq!(tc.balance(seller_b), 95);
        assert_eq!(tc.balance(recipient), 35);
    }

    #[test]
    fn settle_sales_at_cap_settles_the_whole_batch() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;

        // Exactly `MAX_SETTLE_SALES` sales of 40: share 2, net 38 each.
        let entries: std::vec::Vec<(Address, i128)> = (0..MAX_SETTLE_SALES)
            .map(|i| {
                let seller = if i % 2 == 0 {
                    seller_a.clone()
                } else {
                    seller_b.clone()
                };
                (seller, 40_i128)
            })
            .collect();
        let batch = sales_of(&env, &entries);
        assert_eq!(batch.len(), MAX_SETTLE_SALES);

        let settled = client.settle_sales(collection, &token, payer, &batch);

        assert_eq!(settled.len(), MAX_SETTLE_SALES);
        assert_eq!(tc.balance(payer), 1_000 - 800);
        assert_eq!(tc.balance(seller_a), 10 * 38, "even-indexed sales");
        assert_eq!(tc.balance(seller_b), 10 * 38, "odd-indexed sales");
        assert_eq!(tc.balance(recipient), 40, "2 per sale");
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, MAX_SETTLE_SALES);
        assert_eq!(summary.gross_volume, 800);
        assert_eq!(summary.royalties_paid, 40);
    }

    #[test]
    fn settle_sales_over_cap_rejects_before_any_transfer() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        let entries: std::vec::Vec<(Address, i128)> = (0..=MAX_SETTLE_SALES)
            .map(|_| (seller.clone(), 10_i128))
            .collect();
        let batch = sales_of(&env, &entries);
        assert_eq!(batch.len(), MAX_SETTLE_SALES + 1);

        let err = client
            .try_settle_sales(collection, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        // The cap is checked before any token moves.
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn settle_sales_rejects_empty_batch() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let collection = &accounts.arbiter;

        let err = client
            .try_settle_sales(collection, &token, payer, &soroban_sdk::Vec::new(&env))
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::InvalidInput);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(&accounts.user2), 0);
        assert_eq!(tc.balance(&accounts.user3), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn settle_sales_rejects_non_positive_amount_mid_batch() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;

        // The first sale is valid on its own; the invalid second sale must
        // abort the batch before the first sale ever transfers.
        for bad in [0_i128, -50] {
            let batch = sales_of(&env, &[(seller_a.clone(), 100), (seller_b.clone(), bad)]);
            let err = client
                .try_settle_sales(collection, &token, payer, &batch)
                .unwrap_err()
                .unwrap();
            assert_eq!(err, ForgeError::InvalidInput);
            assert_eq!(tc.balance(payer), 1_000);
            assert_eq!(tc.balance(seller_a), 0);
            assert_eq!(tc.balance(seller_b), 0);
            assert_eq!(tc.balance(recipient), 0);
            assert_eq!(
                client
                    .try_get_settlement_summary(collection)
                    .unwrap_err()
                    .unwrap(),
                ForgeError::NotFound
            );
        }
    }

    #[test]
    fn settle_sales_missing_config_is_not_found() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let unregistered = &accounts.validator; // never configured

        let batch = sales_of(&env, &[(seller.clone(), 1_000)]);
        let err = client
            .try_settle_sales(unregistered, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
    }

    #[test]
    fn settle_sales_overflow_fails_before_any_transfer() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;

        // The first sale splits fine; the second overflows the checked
        // multiply — and neither sale may move a token.
        let batch = sales_of(
            &env,
            &[(seller_a.clone(), 500), (seller_b.clone(), i128::MAX)],
        );
        let err = client
            .try_settle_sales(collection, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::ArithmeticOverflow);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller_a), 0);
        assert_eq!(tc.balance(seller_b), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn settle_sales_aggregate_overflow_keeps_the_prior_summary() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &0_u32);

        client.settle_sale(collection, &token, payer, seller, &100_i128);

        // At 0 bps the split of `i128::MAX` is exact (share 0), so the
        // failure can only come from the aggregate check against the stored
        // summary — which must run before any transfer and leave the
        // existing totals untouched.
        let batch = sales_of(&env, &[(seller.clone(), i128::MAX)]);
        let err = client
            .try_settle_sales(collection, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::ArithmeticOverflow);
        assert_eq!(tc.balance(payer), 1_000 - 100);
        assert_eq!(tc.balance(seller), 100, "prior sale is untouched");
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
        assert_eq!(summary.gross_volume, 100);
        assert_eq!(summary.royalties_paid, 0);
    }

    #[test]
    fn settle_sales_never_leaves_the_recipient_partially_paid() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;

        // Sale 1: 400 -> 20 / 380 (both transfers succeed, payer left 620).
        // Sale 2: 630 -> 31 / 599. The seller transfer succeeds (payer left
        // 21) but the recipient's 31 does not fit — the SECOND sale fails
        // after the FIRST sale fully succeeded. Frame rollback must undo
        // everything: no sale half-settled, no summary committed.
        let batch = sales_of(&env, &[(seller_a.clone(), 400), (seller_b.clone(), 630)]);
        let events_before = env
            .events()
            .all()
            .filter_by_contract(&contract_id)
            .events()
            .len();
        let err = client
            .try_settle_sales(collection, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(
            tc.balance(recipient),
            0,
            "recipient must never be partially paid"
        );
        assert_eq!(tc.balance(payer), 1_000, "rollback restores the payer");
        assert_eq!(tc.balance(seller_a), 0, "rollback restores seller 1");
        assert_eq!(tc.balance(seller_b), 0, "rollback restores seller 2");
        assert_eq!(tc.balance(&contract_id), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound,
            "no settlement state is committed on failure"
        );
        assert_eq!(
            env.events()
                .all()
                .filter_by_contract(&contract_id)
                .events()
                .len(),
            events_before
        );
    }

    #[test]
    fn failure_token_seeded_batch_step_rolls_back_every_sale() {
        let env = Env::default();
        env.mock_all_auths();
        let token = env.register(FailureToken, ());
        let token_client = FailureTokenClient::new(&env, &token);
        let contract_id = env.register(MarketplaceRoyalties, ());
        let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &contract_id);
        let accounts = TestAccounts::generate(&env);
        client.set_royalty(&accounts.arbiter, &accounts.user2, &500_u32);
        token_client.mint(&accounts.user1, &1_000_i128);
        let schedule = FailureSchedule::seeded(1, FailureBoundary::BeforeBatchStep);
        let step = schedule.failing_step().expect("seeded step");
        token_client.set_fail_at_transfer(&step);
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        let batch = sales_of(
            &env,
            &[
                (seller.clone(), 100),
                (seller.clone(), 100),
                (seller.clone(), 100),
                (seller.clone(), 100),
            ],
        );
        let err = client
            .try_settle_sales(collection, &token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(token_client.balance(payer), 1_000);
        assert_eq!(token_client.balance(seller), 0);
        assert_eq!(token_client.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
        assert!(token_client.transfer_trace().is_empty());
        assert_eq!(
            schedule.attempt_trace(step),
            (1..=step).collect::<std::vec::Vec<u32>>()
        );
        assert!(env
            .events()
            .all()
            .filter_by_contract(&contract_id)
            .events()
            .is_empty());
    }

    #[test]
    fn settle_sales_with_undeployed_token_fails_and_moves_nothing() {
        let (env, _token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;
        let not_a_token = Address::generate(&env);

        let batch = sales_of(&env, &[(seller.clone(), 400), (seller.clone(), 600)]);
        let err = client
            .try_settle_sales(collection, &not_a_token, payer, &batch)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(tc.balance(payer), 1_000);
        assert_eq!(tc.balance(seller), 0);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(
            client
                .try_get_settlement_summary(collection)
                .unwrap_err()
                .unwrap(),
            ForgeError::NotFound
        );
    }

    #[test]
    fn batch_pays_duplicate_entries_independently_and_skips_zero_shares() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let recipient = &accounts.user2;
        let other = &accounts.deployer;
        let zero = &accounts.validator;
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: recipient.clone(),
                bps: 333
            },
            RoyaltyShare {
                recipient: other.clone(),
                bps: 500
            },
            RoyaltyShare {
                recipient: recipient.clone(),
                bps: 333
            },
            RoyaltyShare {
                recipient: zero.clone(),
                bps: 0
            },
        ];
        client.set_royalty_splits(collection, &splits);
        let batch = sales_of(&env, &[(seller.clone(), 111), (seller.clone(), 222)]);
        let settled = client.settle_sales(collection, &token, payer, &batch);
        // Each sale emits one seller transfer and three nonzero royalty transfers.
        assert_eq!(
            env.events().all().filter_by_contract(&token).events().len(),
            8
        );
        assert_eq!(
            settled.get(0).unwrap(),
            Settlement {
                royalty_share: 11,
                seller_net: 100
            }
        );
        assert_eq!(
            settled.get(1).unwrap(),
            Settlement {
                royalty_share: 25,
                seller_net: 197
            }
        );
        // The first address receives 3 + 3 + 7 + 7, with each leg floored separately.
        assert_eq!(tc.balance(recipient), 20);
        assert_eq!(tc.balance(other), 16);
        assert_eq!(tc.balance(zero), 0);
        assert_eq!(tc.balance(seller), 297);
        let royalties = tc.balance(recipient) + tc.balance(other) + tc.balance(zero);
        assert_eq!(royalties + tc.balance(seller), 1_000 - tc.balance(payer));
        assert_eq!(
            client.get_settlement_summary(collection),
            SettlementSummary {
                sales: 2,
                gross_volume: 333,
                royalties_paid: royalties,
            }
        );

        let invalid = sales_of(&env, &[(seller.clone(), 100), (seller.clone(), 0)]);
        let before = client.get_settlement_summary(collection);
        assert_eq!(
            client.try_settle_sales(collection, &token, payer, &invalid),
            Err(Ok(ForgeError::InvalidInput))
        );
        assert_eq!(client.get_settlement_summary(collection), before);
        assert_eq!(tc.balance(payer), 667);
        assert_eq!(tc.balance(seller), 297);
        assert_eq!(tc.balance(recipient), 20);
        assert_eq!(tc.balance(other), 16);
        assert_eq!(tc.balance(zero), 0);
    }

    #[test]
    fn settle_sales_zero_bps_batch_skips_the_recipient() {
        let (env, token, tc, _contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        let collection = &accounts.arbiter;
        client.set_royalty(collection, recipient, &0_u32);

        let batch = sales_of(&env, &[(seller_a.clone(), 500), (seller_b.clone(), 500)]);
        let settled = client.settle_sales(collection, &token, payer, &batch);

        for sale in settled.iter() {
            assert_eq!(sale.royalty_share, 0);
        }
        assert_eq!(tc.balance(seller_a), 500);
        assert_eq!(tc.balance(seller_b), 500);
        assert_eq!(tc.balance(recipient), 0, "recipient transfer is skipped");
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 2);
        assert_eq!(summary.gross_volume, 1_000);
        assert_eq!(summary.royalties_paid, 0);
    }

    #[test]
    fn settle_sales_disabled_config_settles_in_full_to_sellers() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        let collection = &accounts.arbiter;

        // Same gap as the single-sale test: `set_royalty` always stores
        // `Active`, so write the `Disabled` record directly.
        let disabled = Royalty {
            collection: collection.clone(),
            recipient: recipient.clone(),
            bps: 500,
            status: RoyaltyStatus::Disabled,
        };
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Royalty(collection.clone()), &disabled);
        });

        let batch = sales_of(&env, &[(seller.clone(), 600), (seller.clone(), 400)]);
        let settled = client.settle_sales(collection, &token, payer, &batch);

        assert_eq!(settled.len(), 2);
        assert_eq!(tc.balance(seller), 1_000);
        assert_eq!(tc.balance(recipient), 0);
        assert_eq!(client.get_settlement_summary(collection).royalties_paid, 0);
    }

    #[test]
    fn get_settlement_summary_missing_is_not_found() {
        let (_env, client, accounts) = setup!();
        let err = client
            .try_get_settlement_summary(&accounts.arbiter)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn touch_ttl_extends_and_keeps_state_intact() {
        let (env, token, _tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        client.settle_sale(
            collection,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_000_i128,
        );

        let key = DataKey::Summary(collection.clone());
        let ttl = entry_ttl(&env, &contract_id, &key);
        let elapsed = ttl - BUMP_THRESHOLD;
        advance_ledger_to(
            &env,
            env.ledger().sequence() + elapsed,
            env.ledger().timestamp() + u64::from(elapsed) * 5,
        );
        assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_THRESHOLD);
        client.touch_ttl(collection);
        assert_eq!(entry_ttl(&env, &contract_id, &key), BUMP_AMOUNT);
        let royalty = client.get_royalty(collection);
        assert_eq!(royalty.bps, 500);
        let summary = client.get_settlement_summary(collection);
        assert_eq!(summary.sales, 1);
    }

    #[test]
    fn touch_ttl_unknown_collection_returns_not_found() {
        let (env, client, _accounts) = setup!();
        let unknown = Address::generate(&env);
        let err = client.try_touch_ttl(&unknown).unwrap_err().unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn events_emitted_on_set_royalty_and_settle() {
        let (env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        client.set_royalty(collection, &accounts.user2, &500_u32);
        client.settle_sale(
            collection,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_000_i128,
        );

        let events = env.events().all();
        assert!(!events.events().is_empty());
    }

    #[test]
    fn settlement_preview_preserves_recipient_order_and_matches_settlement() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let first = &accounts.validator;
        let second = &accounts.user2;
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: first.clone(),
                bps: 3_333
            },
            RoyaltyShare {
                recipient: second.clone(),
                bps: 3_333
            },
        ];
        client.set_royalty_splits(collection, &splits);
        let splits_key = DataKey::Splits(collection.clone());
        let ttl_before = entry_ttl(&env, &contract_id, &splits_key);
        env.set_auths(&[]);
        let preview = client.preview_settlement(collection, &101_i128);
        assert_eq!(
            preview.recipients,
            soroban_sdk::vec![&env, (first.clone(), 33), (second.clone(), 33)]
        );
        assert_eq!(preview.rounding_residue, 1);
        assert_eq!(preview.seller_net, 35);
        assert_eq!(preview.royalty_amount, 66);
        assert_eq!(
            preview
                .recipients
                .iter()
                .map(|(_, amount)| amount)
                .sum::<i128>()
                + preview.seller_net,
            preview.gross
        );
        assert!(env.events().all().events().is_empty());
        assert_eq!(entry_ttl(&env, &contract_id, &splits_key), ttl_before);
        env.as_contract(&contract_id, || {
            let stored: soroban_sdk::Vec<RoyaltyShare> =
                env.storage().persistent().get(&splits_key).unwrap();
            assert_eq!(stored, splits);
        });
        assert_eq!(
            client.try_get_settlement_summary(collection),
            Err(Ok(ForgeError::NotFound))
        );
        assert_eq!(tc.balance(&accounts.user1), 1_000);

        env.mock_all_auths();
        let settlement =
            client.settle_sale(collection, &token, &accounts.user1, &accounts.user3, &101);
        assert_eq!(settlement.royalty_share, preview.royalty_amount);
        assert_eq!(settlement.seller_net, preview.seller_net);
        assert_eq!(tc.balance(first), 33);
        assert_eq!(tc.balance(second), 33);
    }

    #[test]
    fn settlement_preview_handles_boundaries_and_legacy_configuration() {
        let (env, _, _, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let recipient = &accounts.user2;
        client.set_royalty(collection, recipient, &0);
        let zero = client.preview_settlement(collection, &1);
        assert_eq!(zero.recipients.get(0), Some((recipient.clone(), 0)));
        assert_eq!(
            (zero.royalty_amount, zero.seller_net, zero.rounding_residue),
            (0, 1, 0)
        );

        client.set_royalty(collection, recipient, &10_000);
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .remove(&DataKey::Splits(collection.clone()))
        });
        let max = client.preview_settlement(collection, &i128::MAX);
        assert_eq!(max.recipients.get(0), Some((recipient.clone(), i128::MAX)));
        assert_eq!(
            (max.royalty_amount, max.seller_net, max.rounding_residue),
            (i128::MAX, 0, 0)
        );
        let invalid = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: recipient.clone(),
                bps: 10_001
            }
        ];
        assert_eq!(
            client.try_set_royalty_splits(collection, &invalid),
            Err(Ok(ForgeError::InvalidInput))
        );
        assert_eq!(client.preview_settlement(collection, &i128::MAX), max);
        for amount in [0, -1] {
            assert_eq!(
                client.try_preview_settlement(collection, &amount),
                Err(Ok(ForgeError::InvalidInput))
            );
        }
        assert_eq!(
            client.try_preview_settlement(&accounts.validator, &1),
            Err(Ok(ForgeError::NotFound))
        );
    }

    /// The quote is the settlement's own math: quoting a sale and then
    /// settling it returns identical numbers, floor rounding included
    /// (1,030 at 500 bps floors the 51.5 royalty share to 51).
    #[test]
    fn quote_matches_settle_sale_output_including_floor_rounding() {
        let (_env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        // The fixture mints 1,000 to the payer; the sale below is larger.
        StellarAssetClient::new(&_env, &token).mint(&accounts.user1, &2_000_i128);

        let quote = client.quote_sale(collection, &1_030_i128);
        assert_eq!(quote.gross, 1_030);
        assert_eq!(quote.royalty_bps, 500);
        assert_eq!(quote.royalty_amount, 51);
        assert_eq!(quote.seller_net, 979);
        assert_eq!(quote.royalty_amount + quote.seller_net, 1_030);

        let settlement = client.settle_sale(
            collection,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_030_i128,
        );
        assert_eq!(settlement.royalty_share, quote.royalty_amount);
        assert_eq!(settlement.seller_net, quote.seller_net);
    }

    /// Across the basis-point spectrum the quote equals the settled split
    /// exactly, and the parts always sum to the gross: zero bps, max bps,
    /// and amounts that floor a remainder onto the seller.
    #[test]
    fn quote_matches_settlement_math_across_bps_boundaries() {
        let (_env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        // Six settlements of 1,234 run below; the fixture mints only 1,000.
        StellarAssetClient::new(&_env, &token).mint(&accounts.user1, &10_000_i128);

        for bps in [0_u32, 1, 500, 4_321, 9_999, 10_000] {
            client.set_royalty(collection, &accounts.user2, &bps);
            let quote = client.quote_sale(collection, &1_234_i128);
            let (royalty_share, seller_net) =
                split(1_234, effective_bps(&client.get_royalty(collection))).unwrap();
            assert_eq!(quote.royalty_bps, bps);
            assert_eq!(quote.royalty_amount, royalty_share, "bps: {bps}");
            assert_eq!(quote.seller_net, seller_net, "bps: {bps}");
            assert_eq!(quote.royalty_amount + quote.seller_net, 1_234);

            let settlement = client.settle_sale(
                collection,
                &token,
                &accounts.user1,
                &accounts.user3,
                &1_234_i128,
            );
            assert_eq!(settlement.royalty_share, quote.royalty_amount, "bps: {bps}");
            assert_eq!(settlement.seller_net, quote.seller_net, "bps: {bps}");
        }
    }

    #[test]
    fn quote_zero_bps_quotes_the_full_amount_to_the_seller() {
        let (_env, client, accounts) = setup!();
        client.set_royalty(&accounts.arbiter, &accounts.user2, &0_u32);
        let quote = client.quote_sale(&accounts.arbiter, &1_000_i128);
        assert_eq!(quote.royalty_bps, 0);
        assert_eq!(quote.royalty_amount, 0);
        assert_eq!(quote.seller_net, 1_000);
    }

    #[test]
    fn quote_max_bps_quotes_the_full_amount_to_the_recipient() {
        let (_env, client, accounts) = setup!();
        client.set_royalty(&accounts.arbiter, &accounts.user2, &10_000_u32);
        let quote = client.quote_sale(&accounts.arbiter, &1_000_i128);
        assert_eq!(quote.royalty_bps, 10_000);
        assert_eq!(quote.royalty_amount, 1_000);
        assert_eq!(quote.seller_net, 0);
    }

    #[test]
    fn quote_unregistered_collection_returns_not_found() {
        let (env, client, _accounts) = setup!();
        let unknown = Address::generate(&env);
        let err = client
            .try_quote_sale(&unknown, &1_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::NotFound);
    }

    #[test]
    fn quote_rejects_non_positive_amount() {
        let (_env, client, accounts) = setup!();
        for amount in [0_i128, -5] {
            let err = client
                .try_quote_sale(&accounts.arbiter, &amount)
                .unwrap_err()
                .unwrap();
            assert_eq!(err, ForgeError::InvalidInput);
        }
    }

    /// Settle-parity for the disabled state: `settle_sale` settles a
    /// `Disabled` configuration in full to the seller (effective bps zero),
    /// so the quote must succeed the same way — never error where the
    /// settlement succeeds.
    #[test]
    fn quote_disabled_collection_quotes_at_zero_bps_like_settle_sale() {
        let (env, token, _tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;

        // Same gap as the settle suite: `set_royalty` has no public
        // "disable" switch, so write the `Disabled` record directly.
        let disabled = Royalty {
            collection: collection.clone(),
            recipient: accounts.user2.clone(),
            bps: 500,
            status: RoyaltyStatus::Disabled,
        };
        env.as_contract(&contract_id, || {
            env.storage()
                .persistent()
                .set(&DataKey::Royalty(collection.clone()), &disabled);
        });

        let quote = client.quote_sale(collection, &1_000_i128);
        assert_eq!(quote.royalty_bps, 0);
        assert_eq!(quote.royalty_amount, 0);
        assert_eq!(quote.seller_net, 1_000);

        let preview = client.preview_settlement(collection, &1_000_i128);
        assert_eq!(preview.recipients.get(0), Some((accounts.user2.clone(), 0)));
        assert_eq!(preview.royalty_amount, 0);
        assert_eq!(preview.seller_net, 1_000);
        assert_eq!(preview.rounding_residue, 0);

        let settlement = client.settle_sale(
            collection,
            &token,
            &accounts.user1,
            &accounts.user3,
            &1_000_i128,
        );
        assert_eq!(settlement.royalty_share, quote.royalty_amount);
        assert_eq!(settlement.seller_net, quote.seller_net);
    }

    /// A quote is a pure view: it succeeds with no authorization envelope
    /// at all, moves no balances, and emits no events.
    #[test]
    fn quote_requires_no_auth_and_writes_nothing() {
        let (env, _token, tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let recipient = &accounts.user2;

        let balances_before = (tc.balance(payer), tc.balance(seller), tc.balance(recipient));

        // Blank envelope: every `require_auth` would abort (the same
        // fixture the authz suites use) — the quote must not need one.
        env.set_auths(&[]);
        let quote = client.quote_sale(collection, &1_000_i128);
        assert_eq!(quote.royalty_amount, 50);
        assert_eq!(quote.seller_net, 950);

        assert_eq!(tc.balance(payer), balances_before.0);
        assert_eq!(tc.balance(seller), balances_before.1);
        assert_eq!(tc.balance(recipient), balances_before.2);
        assert!(env.events().all().events().is_empty());
    }

    // -------------------------------------------------------------------
    // Price-bracket royalty tiers
    // -------------------------------------------------------------------

    #[test]
    fn royalty_tiers_rejects_unsorted_duplicate_bad_start_over_bps_and_over_cap() {
        let (env, client, accounts) = setup!();
        let collection = &accounts.arbiter;

        // Valid baseline so we also verify rejected updates never overwrite.
        let valid = soroban_sdk::vec![&env, (1_i128, 800_u32), (1_000_i128, 400_u32)];
        client.set_royalty_tiers(collection, &valid);

        // Unsorted minimum amounts.
        let unsorted = soroban_sdk::vec![
            &env,
            (1_i128, 800_u32),
            (5_000_i128, 300_u32),
            (1_000_i128, 500_u32),
        ];
        assert_eq!(
            client.try_set_royalty_tiers(collection, &unsorted),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Duplicate minimum amounts (both at start and later).
        let dup_start = soroban_sdk::vec![&env, (1_i128, 800_u32), (1_i128, 400_u32)];
        assert_eq!(
            client.try_set_royalty_tiers(collection, &dup_start),
            Err(Ok(ForgeError::InvalidInput))
        );
        let dup_later = soroban_sdk::vec![
            &env,
            (1_i128, 800_u32),
            (1_000_i128, 400_u32),
            (1_000_i128, 200_u32),
        ];
        assert_eq!(
            client.try_set_royalty_tiers(collection, &dup_later),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Does not start at 1 (0, negative, or > 1).
        for bad_start in [0_i128, -5_i128, 2_i128, 100_i128] {
            let bad = soroban_sdk::vec![&env, (bad_start, 500_u32)];
            assert_eq!(
                client.try_set_royalty_tiers(collection, &bad),
                Err(Ok(ForgeError::InvalidInput))
            );
        }

        // bps > 10_000.
        let over_bps = soroban_sdk::vec![&env, (1_i128, 500_u32), (1_000_i128, 10_001_u32)];
        assert_eq!(
            client.try_set_royalty_tiers(collection, &over_bps),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Over MAX_ROYALTY_TIERS cap.
        let mut over_cap = soroban_sdk::Vec::new(&env);
        for i in 0..=MAX_ROYALTY_TIERS {
            over_cap.push_back((i128::from(i) + 1, 100_u32));
        }
        assert_eq!(
            client.try_set_royalty_tiers(collection, &over_cap),
            Err(Ok(ForgeError::InvalidInput))
        );

        // Prior valid tiers remain intact after every rejected write.
        assert_eq!(client.get_royalty_tiers(collection), valid);

        // Exactly MAX_ROYALTY_TIERS is accepted.
        let mut at_cap = soroban_sdk::Vec::new(&env);
        for i in 0..MAX_ROYALTY_TIERS {
            at_cap.push_back((i128::from(i) * 100 + 1, 1_000_u32 - i * 50));
        }
        client.set_royalty_tiers(collection, &at_cap);
        assert_eq!(client.get_royalty_tiers(collection), at_cap);
    }

    #[test]
    fn royalty_tiers_respect_collection_max_royalty_cap() {
        let (env, client, accounts) = setup!();
        let collection = &accounts.arbiter;
        client.set_max_royalty_cap(collection, &600_u32);

        let over_cap = soroban_sdk::vec![&env, (1_i128, 601_u32), (1_000_i128, 300_u32)];
        assert_eq!(
            client.try_set_royalty_tiers(collection, &over_cap),
            Err(Ok(ForgeError::InvalidInput))
        );

        let within_cap = soroban_sdk::vec![&env, (1_i128, 600_u32), (1_000_i128, 250_u32)];
        client.set_royalty_tiers(collection, &within_cap);

        // Lowering max cap below an active tier is rejected.
        assert_eq!(
            client.try_set_max_royalty_cap(collection, &599_u32),
            Err(Ok(ForgeError::InvalidInput))
        );
        assert_eq!(client.get_max_royalty_cap(collection), 600_u32);
    }

    #[test]
    fn royalty_tiers_bracket_edges_and_clearing_restore_flat_rate() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let recipient = &accounts.user2;
        let seller = &accounts.user3;
        StellarAssetClient::new(&env, &token).mint(payer, &100_000_i128);

        // Default collection has no tiers and behaves identically to flat 500 bps.
        assert!(client.get_royalty_tiers(collection).is_empty());
        let flat_quote = client.quote_sale(collection, &1_000_i128);
        assert_eq!(flat_quote.royalty_bps, 500);
        assert_eq!(flat_quote.royalty_amount, 50);

        // Configure 3 descending brackets: [1..999] -> 10%, [1000..4999] -> 5%, [5000..] -> 2%.
        let tiers = soroban_sdk::vec![
            &env,
            (1_i128, 1_000_u32),
            (1_000_i128, 500_u32),
            (5_000_i128, 200_u32),
        ];
        client.set_royalty_tiers(collection, &tiers);
        assert_eq!(client.get_royalty_tiers(collection), tiers);

        // Verify exact bracket edges: min - 1, min, min + 1.
        let cases = [
            (1_i128, 1_000_u32, 0_i128),
            (999_i128, 1_000_u32, 99_i128),
            (1_000_i128, 500_u32, 50_i128),
            (1_001_i128, 500_u32, 50_i128),
            (4_999_i128, 500_u32, 249_i128),
            (5_000_i128, 200_u32, 100_i128),
            (5_001_i128, 200_u32, 100_i128),
        ];
        for (amount, expected_bps, expected_royalty) in cases {
            let quote = client.quote_sale(collection, &amount);
            assert_eq!(quote.royalty_bps, expected_bps, "amount={amount}");
            assert_eq!(quote.royalty_amount, expected_royalty, "amount={amount}");
            assert_eq!(quote.seller_net, amount - expected_royalty);

            let preview = client.preview_settlement(collection, &amount);
            assert_eq!(preview.royalty_amount, expected_royalty);
            assert_eq!(preview.seller_net, amount - expected_royalty);
            assert_eq!(preview.rounding_residue, 0);

            let recipient_before = tc.balance(recipient);
            let seller_before = tc.balance(seller);
            let settled = client.settle_sale(collection, &token, payer, seller, &amount);
            assert_eq!(settled.royalty_share, quote.royalty_amount);
            assert_eq!(settled.seller_net, quote.seller_net);
            assert_eq!(tc.balance(recipient) - recipient_before, expected_royalty);
            assert_eq!(tc.balance(seller) - seller_before, quote.seller_net);
        }

        // `distribute` also applies the selected bracket.
        let recipient_before = tc.balance(recipient);
        let net = client.distribute(collection, &token, payer, seller, &5_000_i128);
        assert_eq!(net, 4_900);
        assert_eq!(tc.balance(recipient) - recipient_before, 100);

        // Clearing via empty vec restores flat 500 bps.
        client.set_royalty_tiers(collection, &soroban_sdk::Vec::new(&env));
        assert!(client.get_royalty_tiers(collection).is_empty());
        let restored = client.quote_sale(collection, &5_000_i128);
        assert_eq!(restored.royalty_bps, 500);
        assert_eq!(restored.royalty_amount, 250);
        assert_eq!(restored.seller_net, 4_750);

        // Re-apply and clear via `clear_royalty_tiers`, checking TTL bump first.
        client.set_royalty_tiers(collection, &tiers);
        let tiers_key = DataKey::Tiers(collection.clone());
        let ledger = env.ledger().sequence();
        let timestamp = env.ledger().timestamp();
        advance_ledger_to(&env, ledger + BUMP_AMOUNT - BUMP_THRESHOLD + 1, timestamp);
        let ttl_before = entry_ttl(&env, &contract_id, &tiers_key);
        assert!(ttl_before < BUMP_THRESHOLD);

        // `get_royalty_tiers` is strictly read-only: no auth, no events, no TTL bump.
        env.set_auths(&[]);
        assert_eq!(client.get_royalty_tiers(collection), tiers);
        assert!(env.events().all().events().is_empty());
        assert_eq!(entry_ttl(&env, &contract_id, &tiers_key), ttl_before);

        // `touch_ttl` extends the tiers entry TTL.
        client.touch_ttl(collection);
        assert_eq!(entry_ttl(&env, &contract_id, &tiers_key), BUMP_AMOUNT);

        // Clearing via `clear_royalty_tiers` removes tiers and restores flat behavior.
        env.mock_all_auths();
        client.clear_royalty_tiers(collection);
        assert!(client.get_royalty_tiers(collection).is_empty());
        let settled_after_clear =
            client.settle_sale(collection, &token, payer, seller, &5_000_i128);
        assert_eq!(settled_after_clear.royalty_share, 250);
        assert_eq!(settled_after_clear.seller_net, 4_750);
    }

    #[test]
    fn royalty_tiers_mixed_bracket_batch_with_multi_recipient_split() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let recipient_a = &accounts.user2;
        let recipient_b = &accounts.deployer;
        let seller_a = &accounts.user3;
        let seller_b = &accounts.validator;
        StellarAssetClient::new(&env, &token).mint(payer, &20_000_i128);

        // 60/40 split ratio (300 / 200 bps).
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: recipient_a.clone(),
                bps: 300,
            },
            RoyaltyShare {
                recipient: recipient_b.clone(),
                bps: 200,
            },
        ];
        client.set_royalty_splits(collection, &splits);

        // Brackets: [1..999] -> 1000 bps (10%), [1000..4999] -> 500 bps (5%), [5000..] -> 250 bps (2.5%).
        let tiers = soroban_sdk::vec![
            &env,
            (1_i128, 1_000_u32),
            (1_000_i128, 500_u32),
            (5_000_i128, 250_u32),
        ];
        client.set_royalty_tiers(collection, &tiers);

        // Batch mixes all three brackets, hitting edges 999, 1000, 4999, 5000.
        let amounts = [999_i128, 1_000_i128, 4_999_i128, 5_000_i128];
        let batch = sales_of(
            &env,
            &[
                (seller_a.clone(), amounts[0]),
                (seller_b.clone(), amounts[1]),
                (seller_a.clone(), amounts[2]),
                (seller_b.clone(), amounts[3]),
            ],
        );

        let quotes: std::vec::Vec<SaleQuote> = amounts
            .iter()
            .map(|a| client.quote_sale(collection, a))
            .collect();
        let previews: std::vec::Vec<SettlementPreview> = amounts
            .iter()
            .map(|a| client.preview_settlement(collection, a))
            .collect();

        assert_eq!(quotes[0].royalty_bps, 1_000);
        assert_eq!(quotes[1].royalty_bps, 500);
        assert_eq!(quotes[2].royalty_bps, 500);
        assert_eq!(quotes[3].royalty_bps, 250);

        // Expected per-recipient floored shares:
        // 999 @ 10% (60/40): A = floor(999*1000*300/5_000_000) = 59, B = floor(999*1000*200/5_000_000) = 39 => roy 98, net 901
        // 1000 @ 5% (60/40): A = 30, B = 20 => roy 50, net 950
        // 4999 @ 5% (60/40): A = floor(4999*500*300/5_000_000) = 149, B = floor(4999*500*200/5_000_000) = 99 => roy 248, net 4751
        // 5000 @ 2.5% (60/40): A = 75, B = 50 => roy 125, net 4875
        let settled = client.settle_sales(collection, &token, payer, &batch);
        assert_eq!(settled.len(), 4);
        for (i, amount) in amounts.iter().enumerate() {
            let s = settled.get(i as u32).unwrap();
            assert_eq!(s.royalty_share, quotes[i].royalty_amount);
            assert_eq!(s.seller_net, quotes[i].seller_net);
            assert_eq!(s.royalty_share, previews[i].royalty_amount);
            assert_eq!(s.seller_net, previews[i].seller_net);
            assert_eq!(s.royalty_share + s.seller_net, *amount);
        }

        assert_eq!(tc.balance(recipient_a), 59 + 30 + 149 + 75);
        assert_eq!(tc.balance(recipient_b), 39 + 20 + 99 + 50);
        assert_eq!(tc.balance(seller_a), 901 + 4_751);
        assert_eq!(tc.balance(seller_b), 950 + 4_875);
        assert_eq!(tc.balance(&contract_id), 0);

        let total_gross: i128 = amounts.iter().sum();
        let total_royalties = tc.balance(recipient_a) + tc.balance(recipient_b);
        assert_eq!(
            total_royalties + tc.balance(seller_a) + tc.balance(seller_b),
            total_gross
        );
        assert_eq!(
            client.get_settlement_summary(collection),
            SettlementSummary {
                sales: 4,
                gross_volume: total_gross,
                royalties_paid: total_royalties,
            }
        );

        // i128::MAX boundary stays overflow-free under tiered multi-recipient splits.
        let max_quote = client.quote_sale(collection, &i128::MAX);
        assert_eq!(max_quote.royalty_bps, 250);
        assert_eq!(max_quote.royalty_amount + max_quote.seller_net, i128::MAX);
    }

    // -------------------------------------------------------------------
    // get_collection_config — read-only full configuration view
    // -------------------------------------------------------------------

    fn assert_config_matches_getters(
        client: &SorobanForgeMarketplaceRoyaltiesClient<'_>,
        env: &Env,
        collection: &Address,
    ) -> CollectionConfig {
        let config = client.get_collection_config(collection);
        assert_eq!(config.royalty, client.get_royalty(collection));
        assert_eq!(config.splits, client.get_royalty_splits(collection));
        assert_eq!(config.tiers, client.get_royalty_tiers(collection));
        assert_eq!(
            config.max_royalty_cap,
            client.get_max_royalty_cap(collection)
        );
        let mut expected_pending = soroban_sdk::Vec::new(env);
        for share in config.splits.iter() {
            if let Some(rotation) = client.get_pending_rotation(collection, &share.recipient) {
                if !expected_pending
                    .iter()
                    .any(|(current, _)| current == share.recipient)
                {
                    expected_pending.push_back((share.recipient, rotation));
                }
            }
        }
        assert_eq!(config.pending_rotations, expected_pending);
        config
    }

    #[test]
    fn get_collection_config_matches_individual_getters_after_each_change() {
        let (env, client, accounts) = setup!();
        let collection = &accounts.arbiter;

        let initial = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(initial.splits.len(), 1);
        assert!(initial.tiers.is_empty());
        assert_eq!(initial.max_royalty_cap, 10_000);
        assert!(initial.pending_rotations.is_empty());

        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: accounts.user2.clone(),
                bps: 300,
            },
            RoyaltyShare {
                recipient: accounts.user3.clone(),
                bps: 200,
            },
        ];
        client.set_royalty_splits(collection, &splits);
        let after_splits = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(after_splits.splits, splits);

        client.set_max_royalty_cap(collection, &800_u32);
        let after_cap = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(after_cap.max_royalty_cap, 800);

        let tiers = soroban_sdk::vec![&env, (1_i128, 600_u32), (1_000_i128, 300_u32)];
        client.set_royalty_tiers(collection, &tiers);
        let after_tiers = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(after_tiers.tiers, tiers);

        client.propose_recipient_rotation(collection, &accounts.user2, &accounts.validator);
        let after_propose = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(
            after_propose.pending_rotations,
            soroban_sdk::vec![&env, (accounts.user2.clone(), accounts.validator.clone())]
        );

        client.cancel_recipient_rotation(collection, &accounts.user2);
        let after_cancel = assert_config_matches_getters(&client, &env, collection);
        assert!(after_cancel.pending_rotations.is_empty());

        client.propose_recipient_rotation(collection, &accounts.user2, &accounts.validator);
        client.accept_recipient_rotation(collection, &accounts.user2);
        let after_accept = assert_config_matches_getters(&client, &env, collection);
        assert!(after_accept.pending_rotations.is_empty());
        assert_eq!(after_accept.royalty.recipient, accounts.validator);

        client.clear_royalty_tiers(collection);
        let after_clear = assert_config_matches_getters(&client, &env, collection);
        assert!(after_clear.tiers.is_empty());

        client.set_royalty(collection, &accounts.user1, &250_u32);
        let after_single = assert_config_matches_getters(&client, &env, collection);
        assert_eq!(after_single.royalty.bps, 250);
        assert_eq!(after_single.splits.len(), 1);
    }

    #[test]
    fn get_collection_config_missing_collection_is_not_found() {
        let (env, client, accounts) = setup!();
        assert_eq!(
            client.try_get_collection_config(&accounts.validator),
            Err(Ok(ForgeError::NotFound))
        );
        let unregistered = Address::generate(&env);
        assert_eq!(
            client.try_get_collection_config(&unregistered),
            Err(Ok(ForgeError::NotFound))
        );
    }

    #[test]
    fn get_collection_config_is_read_only_and_does_not_extend_ttl() {
        let (env, client, accounts) = setup!();
        let collection = &accounts.arbiter;
        let contract_id = client.address.clone();
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: accounts.user2.clone(),
                bps: 300,
            },
            RoyaltyShare {
                recipient: accounts.user3.clone(),
                bps: 400,
            },
        ];
        client.set_royalty_splits(collection, &splits);
        client.set_max_royalty_cap(collection, &900_u32);
        let tiers = soroban_sdk::vec![&env, (1_i128, 500_u32)];
        client.set_royalty_tiers(collection, &tiers);
        client.propose_recipient_rotation(collection, &accounts.user2, &accounts.validator);

        let keys = [
            DataKey::Royalty(collection.clone()),
            DataKey::Splits(collection.clone()),
            DataKey::MaxCap(collection.clone()),
            DataKey::Tiers(collection.clone()),
            DataKey::PendingRotation(collection.clone(), accounts.user2.clone()),
        ];
        let ledger = env.ledger().sequence();
        let timestamp = env.ledger().timestamp();
        advance_ledger_to(&env, ledger + BUMP_AMOUNT - BUMP_THRESHOLD + 1, timestamp);
        let ttls_before: std::vec::Vec<u32> = keys
            .iter()
            .map(|key| entry_ttl(&env, &contract_id, key))
            .collect();
        assert!(ttls_before.iter().all(|ttl| *ttl < BUMP_THRESHOLD));

        env.set_auths(&[]);
        let config = client.get_collection_config(collection);
        assert_eq!(config.splits, splits);
        assert_eq!(config.tiers, tiers);
        assert_eq!(config.max_royalty_cap, 900);
        assert_eq!(config.pending_rotations.len(), 1);
        assert!(env.events().all().events().is_empty());
        for (key, ttl_before) in keys.iter().zip(ttls_before.iter()) {
            assert_eq!(entry_ttl(&env, &contract_id, key), *ttl_before);
        }
    }

    // -------------------------------------------------------------------
    // Lifetime royalty earnings per recipient and token
    // -------------------------------------------------------------------

    #[test]
    fn recipient_earnings_equal_sum_of_single_batch_and_distribute_payouts() {
        let (env, token, tc, contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let recipient_a = &accounts.user2;
        let recipient_b = &accounts.deployer;
        StellarAssetClient::new(&env, &token).mint(payer, &10_000_i128);
        let splits = soroban_sdk::vec![
            &env,
            RoyaltyShare {
                recipient: recipient_a.clone(),
                bps: 300,
            },
            RoyaltyShare {
                recipient: recipient_b.clone(),
                bps: 200,
            },
        ];
        client.set_royalty_splits(collection, &splits);

        assert_eq!(client.get_recipient_earnings(recipient_a, &token), 0);
        assert_eq!(client.get_recipient_earnings(recipient_b, &token), 0);

        // Single settlement: 1_000 @ 5% -> 30 / 20.
        let single = client.settle_sale(collection, &token, payer, seller, &1_000_i128);
        let mut paid_a = tc.balance(recipient_a);
        let mut paid_b = tc.balance(recipient_b);
        assert_eq!(paid_a + paid_b, single.royalty_share);
        assert_eq!(client.get_recipient_earnings(recipient_a, &token), paid_a);
        assert_eq!(client.get_recipient_earnings(recipient_b, &token), paid_b);

        // Batch settlement: two sales, 2_000 and 3_000 @ 5% -> 60/40 and 90/60.
        let batch = sales_of(
            &env,
            &[(seller.clone(), 2_000_i128), (seller.clone(), 3_000_i128)],
        );
        let settled = client.settle_sales(collection, &token, payer, &batch);
        let batch_total: i128 = settled.iter().map(|entry| entry.royalty_share).sum();
        let balance_a = tc.balance(recipient_a);
        let balance_b = tc.balance(recipient_b);
        let batch_paid_a = balance_a - paid_a;
        let batch_paid_b = balance_b - paid_b;
        assert_eq!(batch_paid_a + batch_paid_b, batch_total);
        paid_a = balance_a;
        paid_b = balance_b;
        assert_eq!(client.get_recipient_earnings(recipient_a, &token), paid_a);
        assert_eq!(client.get_recipient_earnings(recipient_b, &token), paid_b);

        // Standalone royalty distribution: 4_000 @ 5% -> 120/80.
        let net = client.distribute(collection, &token, payer, seller, &4_000_i128);
        assert_eq!(net, 3_800);
        let final_a = tc.balance(recipient_a);
        let final_b = tc.balance(recipient_b);
        assert_eq!(final_a - paid_a + final_b - paid_b, 200);
        assert_eq!(client.get_recipient_earnings(recipient_a, &token), final_a);
        assert_eq!(client.get_recipient_earnings(recipient_b, &token), final_b);
        assert!(
            final_a >= paid_a && final_b >= paid_b,
            "totals never decrease"
        );

        // Totals live under their own persistent key, separate from the summary.
        assert_eq!(
            client.get_settlement_summary(collection),
            SettlementSummary {
                sales: 4,
                gross_volume: 10_000,
                royalties_paid: final_a + final_b,
            }
        );
        env.as_contract(&contract_id, || {
            let earnings_key = DataKey::Earnings(recipient_a.clone(), token.clone());
            let summary_key = DataKey::Summary(collection.clone());
            assert!(env.storage().persistent().has(&earnings_key));
            let stored: i128 = env.storage().persistent().get(&earnings_key).unwrap();
            assert_eq!(stored, final_a);
            let summary: SettlementSummary = env.storage().persistent().get(&summary_key).unwrap();
            assert_eq!(summary.sales, 4);
        });
    }

    #[test]
    fn recipient_earnings_are_token_scoped() {
        let (env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let recipient = &accounts.user2;

        let admin = Address::generate(&env);
        let other_sac = env.register_stellar_asset_contract_v2(admin);
        let other_token = other_sac.address();

        client.settle_sale(collection, &token, payer, seller, &1_000_i128);
        assert_eq!(client.get_recipient_earnings(recipient, &token), 50);
        assert_eq!(client.get_recipient_earnings(recipient, &other_token), 0);
        assert_eq!(client.get_recipient_earnings(seller, &token), 0);
    }

    #[test]
    fn recipient_earnings_roll_back_on_failed_settlement() {
        let (_env, token, _tc, _contract_id, client, accounts) = setup_settlement!();
        let collection = &accounts.arbiter;
        let payer = &accounts.user1;
        let seller = &accounts.user3;
        let recipient = &accounts.user2;

        // Payer holds 1_000; the 5% royalty on 100_000 is 5_000, so the
        // royalty transfer fails and nothing (including earnings) is committed.
        let err = client
            .try_settle_sale(collection, &token, payer, seller, &100_000_i128)
            .unwrap_err()
            .unwrap();
        assert_eq!(err, ForgeError::TokenTransferFailed);
        assert_eq!(client.get_recipient_earnings(recipient, &token), 0);
        assert_eq!(
            client.try_get_settlement_summary(collection),
            Err(Ok(ForgeError::NotFound))
        );
    }
}
