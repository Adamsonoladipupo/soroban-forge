//! TTL chaos suite for persistent subscription records.
//!
//! Drives the shared [`soroban_forge_test_utils::ttl`] harness over a
//! multi-step prepaid billing flow — subscribe, deposit, quota/usage
//! changes, charge, auto-topup configuration, `touch_ttl`, a repeat
//! subscription for the same parties (which renews the enumeration
//! indexes), and cancel — interleaving deterministic ledger advances
//! between operations.
//!
//! After every step the suite asserts that every live persistent entry
//! the flow depends on is still live: the subscription record, the
//! subscriber/provider enumeration indexes, the open period's usage
//! meter (while usage is recorded), and the auto-topup configuration
//! (once configured). Before each operation it also re-reads the
//! subscription, usage meter, and auto-topup configuration and checks
//! they are unchanged since the previous step, so an entry that expired
//! during the ledger advance — surfacing as `NotFound` or as recreated
//! default data — fails the run instead of passing silently.
//!
//! Schedules: each step advances the ledger by a seeded amount in
//! `[0, 7 * DAY_IN_LEDGERS)`. Over 40 steps the cumulative advance is
//! several times the 30-day `BUMP_AMOUNT` horizon, so entries cross the
//! bump threshold and would cross the TTL boundary if the interleaved
//! operations and `touch_ttl` calls did not renew them. Fixed seeds
//! 77 (no cancel) and 99 (cancel enabled after step 24) make both runs
//! reproducible.

extern crate alloc;
extern crate std;

use crate::{
    AutoTopup, DataKey, MetricQuota, SorobanForgeSubscriptionPaymentsClient, Subscription,
    SubscriptionPayments, SubscriptionStatus,
};
use soroban_forge_shared_utils::ForgeError;
use soroban_forge_test_utils::ttl::{
    advance_ledger, assert_no_violations, chaos_drive, entry_is_live, entry_ttl, ChaosTarget,
    StepOutcome, BUMP_AMOUNT, BUMP_THRESHOLD, DAY_IN_LEDGERS,
};
use soroban_forge_test_utils::TestAccounts;
use soroban_sdk::testutils::{Address as _, Ledger as _};
use soroban_sdk::token::StellarAssetClient;
use soroban_sdk::{Address, Env, Symbol, Vec};
use std::string::String;
use std::vec::Vec as StdVec;

const START_TIME: u64 = 1_000_000;
const PERIOD: u64 = 1_000;
const AMOUNT: i128 = 250;
const DEPOSIT: i128 = 100_000;
const USAGE_UNITS: u64 = 25;
/// Largest ledger advance inserted before a single operation: one week,
/// so no single gap can expire a freshly bumped 30-day entry on its own,
/// while the cumulative advance over a run crosses the TTL boundary
/// several times over.
const MAX_ADVANCE: u32 = 7 * DAY_IN_LEDGERS;
const STEPS: usize = 40;

/// Closed vocabulary of subscription operations for the chaos runner.
#[derive(Clone, Debug)]
enum SubscriptionOp {
    Subscribe,
    Deposit,
    SetQuotas,
    RecordUsage,
    Charge,
    ConfigureAutoTopup,
    TouchTtl,
    SubscribeAgain,
    Cancel,
}

impl core::fmt::Display for SubscriptionOp {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            SubscriptionOp::Subscribe => write!(f, "subscribe"),
            SubscriptionOp::Deposit => write!(f, "deposit"),
            SubscriptionOp::SetQuotas => write!(f, "set_quotas"),
            SubscriptionOp::RecordUsage => write!(f, "record_usage"),
            SubscriptionOp::Charge => write!(f, "charge"),
            SubscriptionOp::ConfigureAutoTopup => write!(f, "configure_auto_topup"),
            SubscriptionOp::TouchTtl => write!(f, "touch_ttl"),
            SubscriptionOp::SubscribeAgain => write!(f, "subscribe_again"),
            SubscriptionOp::Cancel => write!(f, "cancel"),
        }
    }
}

struct SubscriptionTarget<'a> {
    env: &'a Env,
    client: SorobanForgeSubscriptionPaymentsClient<'a>,
    token: Address,
    accounts: TestAccounts,
    subscription_id: Option<u64>,
    deposited: bool,
    quotas_set: bool,
    /// Units recorded in the open period, or `None` when no meter is live.
    usage_units: Option<u64>,
    auto_topup_configured: bool,
    cancelled: bool,
    allow_cancel: bool,
    ops_done: usize,
    /// Subscription record as of the end of the previous step. Compared
    /// before the next operation so expiry during the intervening ledger
    /// advance is caught as `NotFound` or changed/default data.
    snapshot: Option<Subscription>,
}

impl<'a> SubscriptionTarget<'a> {
    fn setup(env: &'a Env, allow_cancel: bool) -> Self {
        env.mock_all_auths_allowing_non_root_auth();
        env.ledger().set_timestamp(START_TIME);

        let admin = Address::generate(env);
        let sac = env.register_stellar_asset_contract_v2(admin);
        let token = sac.address();
        let accounts = TestAccounts::generate(env);
        StellarAssetClient::new(env, &token).mint(&accounts.user1, &10_000_000_i128);

        let contract_id = env.register(SubscriptionPayments, ());
        let client = SorobanForgeSubscriptionPaymentsClient::new(env, &contract_id);

        Self {
            env,
            client,
            token,
            accounts,
            subscription_id: None,
            deposited: false,
            quotas_set: false,
            usage_units: None,
            auto_topup_configured: false,
            cancelled: false,
            allow_cancel,
            ops_done: 0,
            snapshot: None,
        }
    }

    fn metric(&self) -> Symbol {
        Symbol::new(self.env, "api_calls")
    }

    fn quotas(&self) -> Vec<MetricQuota> {
        let mut quotas = Vec::new(self.env);
        quotas.push_back(MetricQuota {
            metric: self.metric(),
            included_units: 10,
            overage_price: 5,
            bucket_units: 10,
            max_overage_units: None,
        });
        quotas
    }

    fn auto_topup(&self) -> AutoTopup {
        // A zero trigger threshold with a well-funded prepaid balance means
        // the top-up never pulls during `charge`; the configuration entry
        // itself is what this suite keeps live.
        AutoTopup {
            trigger_threshold: 0,
            topup_amount: 1_000,
        }
    }

    fn subscribe(&self) -> u64 {
        self.client.subscribe(
            &self.accounts.user1,
            &self.accounts.validator,
            &self.token,
            &AMOUNT,
            &PERIOD,
        )
    }

    /// Verify the state left by the previous step survived the ledger
    /// advance that preceded this operation, unchanged.
    fn check_unchanged(&self, id: u64) -> Result<(), String> {
        let Some(snapshot) = &self.snapshot else {
            return Ok(());
        };
        let current = self
            .client
            .try_get_subscription(&id)
            .map_err(|err| match err {
                Ok(ForgeError::NotFound) => {
                    std::format!("subscription {id} returned NotFound after ledger advance")
                }
                Ok(other) => std::format!("subscription {id} read failed: {other:?}"),
                Err(_) => std::format!("subscription {id} read invoke error"),
            })?
            .map_err(|_| std::format!("subscription {id} read conversion error"))?;
        if current != *snapshot {
            return Err(std::format!(
                "subscription {id} changed across ledger advance: {snapshot:?} -> {current:?}"
            ));
        }
        if let Some(units) = self.usage_units {
            let record = self.client.get_usage(&id, &self.metric());
            if record.units != units {
                return Err(std::format!(
                    "usage meter for subscription {id} returned {} units after ledger \
                     advance, expected {units} (expired meter recreated as default?)",
                    record.units
                ));
            }
        }
        if self.auto_topup_configured && self.client.get_auto_topup(&id) != Some(self.auto_topup())
        {
            return Err(std::format!(
                "auto-topup configuration for subscription {id} missing or changed \
                 after ledger advance"
            ));
        }
        Ok(())
    }

    fn refresh_snapshot(&mut self, id: u64) {
        self.snapshot = self
            .client
            .try_get_subscription(&id)
            .ok()
            .and_then(Result::ok);
    }
}

impl<'a> ChaosTarget for SubscriptionTarget<'a> {
    type Op = SubscriptionOp;

    fn contract_address(&self) -> Address {
        self.client.address.clone()
    }

    fn enabled_ops(&self) -> StdVec<Self::Op> {
        if self.subscription_id.is_none() {
            return alloc::vec![SubscriptionOp::Subscribe];
        }
        if !self.deposited {
            // Prepaid custody first, so charges never depend on a token
            // allowance whose own expiry would mask the TTL behaviour
            // under test.
            return alloc::vec![SubscriptionOp::Deposit];
        }
        if self.cancelled {
            return alloc::vec![];
        }
        // Charge and TouchTtl are listed twice to weight the schedule
        // toward the operations that renew the subscription record.
        let mut ops = alloc::vec![
            SubscriptionOp::Deposit,
            SubscriptionOp::Charge,
            SubscriptionOp::Charge,
            SubscriptionOp::TouchTtl,
            SubscriptionOp::TouchTtl,
            SubscriptionOp::SubscribeAgain,
        ];
        if self.usage_units.is_none() {
            // Quotas cannot change while usage is recorded in the open
            // period.
            ops.push(SubscriptionOp::SetQuotas);
        }
        if self.quotas_set {
            ops.push(SubscriptionOp::RecordUsage);
        }
        ops.push(SubscriptionOp::ConfigureAutoTopup);
        if self.allow_cancel && self.ops_done >= 24 {
            ops.push(SubscriptionOp::Cancel);
        }
        ops
    }

    fn apply_op(&mut self, _env: &Env, op: &SubscriptionOp) -> StepOutcome {
        self.ops_done += 1;
        let Some(id) = self.subscription_id else {
            // Only Subscribe is enabled before creation.
            let id = self.subscribe();
            self.subscription_id = Some(id);
            self.refresh_snapshot(id);
            return StepOutcome::Ok;
        };

        if let Err(description) = self.check_unchanged(id) {
            return StepOutcome::Violation { description };
        }

        let outcome = match op {
            SubscriptionOp::Subscribe => StepOutcome::ExpectedFailure {
                reason: "subscription already created".into(),
            },
            SubscriptionOp::Deposit => {
                classify_result("deposit", self.client.try_deposit(&id, &DEPOSIT))
            }
            SubscriptionOp::SetQuotas => {
                let outcome = classify_result(
                    "set_quotas",
                    self.client.try_set_quotas(&id, &self.quotas()),
                );
                if outcome == StepOutcome::Ok {
                    self.quotas_set = true;
                }
                outcome
            }
            SubscriptionOp::RecordUsage => {
                let outcome = classify_result(
                    "record_usage",
                    self.client
                        .try_record_usage(&id, &self.metric(), &USAGE_UNITS),
                );
                if outcome == StepOutcome::Ok {
                    self.usage_units = Some(self.usage_units.unwrap_or(0) + USAGE_UNITS);
                }
                outcome
            }
            SubscriptionOp::Charge => {
                // Make the open period due. Ledger-sequence advances do not
                // move the timestamp, so billing time is advanced here, by
                // exactly one period from the last charge.
                if let Some(snapshot) = &self.snapshot {
                    let due = snapshot.last_charged + PERIOD;
                    if self.env.ledger().timestamp() < due {
                        self.env.ledger().set_timestamp(due);
                    }
                }
                let outcome = classify_result("charge", self.client.try_charge(&id));
                if outcome == StepOutcome::Ok {
                    // A successful charge closes the period and drops the
                    // usage meter.
                    self.usage_units = None;
                }
                outcome
            }
            SubscriptionOp::ConfigureAutoTopup => {
                let topup = self.auto_topup();
                let outcome = classify_result(
                    "configure_auto_topup",
                    self.client.try_configure_auto_topup(
                        &id,
                        &topup.trigger_threshold,
                        &topup.topup_amount,
                    ),
                );
                if outcome == StepOutcome::Ok {
                    self.auto_topup_configured = true;
                }
                outcome
            }
            SubscriptionOp::TouchTtl => {
                classify_result("touch_ttl", self.client.try_touch_ttl(&id))
            }
            SubscriptionOp::SubscribeAgain => {
                // A repeat subscription for the same parties appends to and
                // renews both enumeration indexes.
                self.subscribe();
                StepOutcome::Ok
            }
            SubscriptionOp::Cancel => {
                let outcome = classify_result("cancel", self.client.try_cancel(&id));
                if outcome == StepOutcome::Ok {
                    self.cancelled = true;
                }
                outcome
            }
        };

        if matches!(op, SubscriptionOp::Deposit) && outcome == StepOutcome::Ok {
            self.deposited = true;
        }
        self.refresh_snapshot(id);
        outcome
    }

    fn check_invariants(&self, _env: &Env) -> Option<String> {
        let id = self.subscription_id?;
        let contract = &self.client.address;
        let mut keys: StdVec<(String, DataKey)> = alloc::vec![
            (
                std::format!("Subscription({id})"),
                DataKey::Subscription(id),
            ),
            (
                "SubscriberSubscriptions(subscriber)".into(),
                DataKey::SubscriberSubscriptions(self.accounts.user1.clone()),
            ),
            (
                "ProviderSubscriptions(provider)".into(),
                DataKey::ProviderSubscriptions(self.accounts.validator.clone()),
            ),
        ];
        if self.usage_units.is_some() {
            keys.push((
                std::format!("Usage({id}, api_calls)"),
                DataKey::Usage(id, self.metric()),
            ));
        }
        if self.auto_topup_configured {
            keys.push((std::format!("AutoTopup({id})"), DataKey::AutoTopup(id)));
        }
        for (label, key) in &keys {
            if !entry_is_live(self.env, contract, key) {
                return Some(std::format!(
                    "persistent entry {label} is not live after {} ops",
                    self.ops_done
                ));
            }
        }
        None
    }
}

fn classify_result<T, E>(
    context: &str,
    res: Result<Result<T, E>, Result<ForgeError, soroban_sdk::InvokeError>>,
) -> StepOutcome {
    match res {
        Ok(Ok(_)) => StepOutcome::Ok,
        Ok(Err(_)) => StepOutcome::Violation {
            description: std::format!("{context}: conversion error"),
        },
        Err(Ok(ForgeError::NotFound)) => StepOutcome::Violation {
            description: std::format!("{context}: record returned NotFound during legitimate flow"),
        },
        Err(Ok(err)) => StepOutcome::ExpectedFailure {
            reason: std::format!("{context}: {err:?}"),
        },
        Err(Err(_)) => StepOutcome::Violation {
            description: std::format!("{context}: invoke error"),
        },
    }
}

/// Seeded schedule (seed 77, 40 steps, advances in `[0, 7 days)`): the
/// cumulative ledger advance is several times the 30-day TTL horizon, and
/// no live persistent entry expires or returns default data.
#[test]
fn subscription_no_notfound_over_seeded_ledger_gaps() {
    let env = Env::default();
    let mut target = SubscriptionTarget::setup(&env, false);
    let trace = chaos_drive(&env, &mut target, 77, STEPS, MAX_ADVANCE);
    assert_no_violations(&trace);
    let total_advance: u32 = trace.steps.iter().map(|step| step.ledger_advance).sum();
    assert!(
        total_advance > BUMP_AMOUNT,
        "schedule must cross the 30-day TTL boundary, advanced {total_advance}"
    );
}

/// Seeded schedule (seed 99) with cancel enabled after step 24: the same
/// invariants hold through cancellation, which refunds the prepaid
/// balance and leaves the cancelled record readable.
#[test]
fn subscription_no_notfound_over_seeded_ledger_gaps_with_cancel() {
    let env = Env::default();
    let mut target = SubscriptionTarget::setup(&env, true);
    let trace = chaos_drive(&env, &mut target, 99, STEPS, MAX_ADVANCE);
    assert_no_violations(&trace);
    assert!(
        target.cancelled,
        "seed 99 schedule must reach cancel; trace:\n{trace}"
    );
    let id = target.subscription_id.expect("subscription created");
    assert_eq!(
        target.client.get_subscription(&id).status,
        SubscriptionStatus::Cancelled
    );
}

/// Regression: `touch_ttl` and a billing operation each extend a
/// near-expiry subscription record back to the full horizon before the
/// ledger passes its TTL, and the record then survives to the last live
/// ledger and still charges.
#[test]
fn touch_ttl_and_charge_extend_near_expiry_subscription() {
    let env = Env::default();
    let mut target = SubscriptionTarget::setup(&env, false);
    for op in [
        SubscriptionOp::Subscribe,
        SubscriptionOp::Deposit,
        SubscriptionOp::SetQuotas,
        SubscriptionOp::RecordUsage,
        SubscriptionOp::ConfigureAutoTopup,
    ] {
        assert_eq!(target.apply_op(&env, &op), StepOutcome::Ok, "op {op}");
    }
    let id = target.subscription_id.expect("subscription created");
    let contract = target.client.address.clone();
    let key = DataKey::Subscription(id);
    assert_eq!(entry_ttl(&env, &contract, &key), BUMP_AMOUNT);

    // Cross the bump threshold: one day of TTL remains, minus one ledger.
    advance_ledger(&env, BUMP_THRESHOLD + 1);
    assert_eq!(entry_ttl(&env, &contract, &key), DAY_IN_LEDGERS - 1);

    // Permissionless touch restores the full horizon without changing
    // business state.
    let before = target.client.get_subscription(&id);
    target.client.touch_ttl(&id);
    assert_eq!(entry_ttl(&env, &contract, &key), BUMP_AMOUNT);
    assert_eq!(target.client.get_subscription(&id), before);

    // Renew the supporting entries too, then run every entry down to its
    // last live ledger.
    for op in [
        SubscriptionOp::RecordUsage,
        SubscriptionOp::ConfigureAutoTopup,
        SubscriptionOp::SubscribeAgain,
    ] {
        assert_eq!(target.apply_op(&env, &op), StepOutcome::Ok, "op {op}");
    }
    advance_ledger(&env, BUMP_AMOUNT - 1);
    assert_eq!(entry_ttl(&env, &contract, &key), 1);
    assert!(entry_is_live(&env, &contract, &key));

    // A charge at the edge of expiry succeeds (50 recorded units bill
    // 250 + 4 * 5 = 270) and extends the record again.
    assert_eq!(
        target.apply_op(&env, &SubscriptionOp::Charge),
        StepOutcome::Ok
    );
    assert_eq!(entry_ttl(&env, &contract, &key), BUMP_AMOUNT);
    assert_eq!(target.client.get_usage(&id, &target.metric()).units, 0);
}

/// Regression: a prepaid top-up (`deposit`) extends a near-expiry record
/// before the ledger passes its TTL.
#[test]
fn deposit_extends_near_expiry_subscription() {
    let env = Env::default();
    let mut target = SubscriptionTarget::setup(&env, false);
    for op in [SubscriptionOp::Subscribe, SubscriptionOp::Deposit] {
        assert_eq!(target.apply_op(&env, &op), StepOutcome::Ok, "op {op}");
    }
    let id = target.subscription_id.expect("subscription created");
    let contract = target.client.address.clone();
    let key = DataKey::Subscription(id);

    advance_ledger(&env, BUMP_THRESHOLD + 1);
    assert_eq!(entry_ttl(&env, &contract, &key), DAY_IN_LEDGERS - 1);

    assert_eq!(
        target.apply_op(&env, &SubscriptionOp::Deposit),
        StepOutcome::Ok
    );
    assert_eq!(entry_ttl(&env, &contract, &key), BUMP_AMOUNT);
    assert_eq!(
        target.client.get_subscription(&id).prepaid_balance,
        Some(2 * DEPOSIT)
    );
}
