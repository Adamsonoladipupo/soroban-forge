//! `validate_royalty_splits` must agree with `set_royalty_splits` and write
//! nothing (issue #864).

use crate::{MarketplaceRoyalties, RoyaltyShare, SorobanForgeMarketplaceRoyaltiesClient};
use proptest::prelude::*;
use proptest::test_runner::RngSeed;
use soroban_forge_shared_utils::ForgeError;
use soroban_sdk::testutils::{Address as _, Events as _};
use soroban_sdk::{Address, Env};

fn setup() -> (
    Env,
    SorobanForgeMarketplaceRoyaltiesClient<'static>,
    Address,
) {
    let env = Env::default();
    env.mock_all_auths();
    let id = env.register(MarketplaceRoyalties, ());
    let client = SorobanForgeMarketplaceRoyaltiesClient::new(&env, &id);
    let collection = Address::generate(&env);
    (env, client, collection)
}

fn splits(env: &Env, rates: &[u32]) -> soroban_sdk::Vec<RoyaltyShare> {
    let mut out = soroban_sdk::Vec::new(env);
    for &bps in rates {
        out.push_back(RoyaltyShare {
            recipient: Address::generate(env),
            bps,
        });
    }
    out
}

fn validate(
    client: &SorobanForgeMarketplaceRoyaltiesClient,
    collection: &Address,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
) -> Result<(), ForgeError> {
    client
        .try_validate_royalty_splits(collection, recipients)
        .map(|ok| ok.unwrap())
        .map_err(|err| err.unwrap())
}

fn set(
    client: &SorobanForgeMarketplaceRoyaltiesClient,
    collection: &Address,
    recipients: &soroban_sdk::Vec<RoyaltyShare>,
) -> Result<(), ForgeError> {
    client
        .try_set_royalty_splits(collection, recipients)
        .map(|ok| ok.unwrap())
        .map_err(|err| err.unwrap())
}

#[test]
fn rejects_each_invalid_shape() {
    let (env, client, collection) = setup();
    let invalid: [&[u32]; 4] = [&[], &[0; 6], &[6_000, 4_001], &[u32::MAX, 1]];
    for rates in invalid {
        assert_eq!(
            validate(&client, &collection, &splits(&env, rates)),
            Err(ForgeError::InvalidInput),
            "{rates:?}"
        );
    }
}

#[test]
fn honours_the_collection_cap() {
    let (env, client, collection) = setup();
    client.set_max_royalty_cap(&collection, &500);
    assert_eq!(
        validate(&client, &collection, &splits(&env, &[500])),
        Ok(())
    );
    assert_eq!(
        validate(&client, &collection, &splits(&env, &[500, 1])),
        Err(ForgeError::InvalidInput)
    );
}

#[test]
fn writes_nothing_and_needs_no_authorization() {
    let (env, client, collection) = setup();
    client.set_royalty_splits(&collection, &splits(&env, &[100]));
    let before = client.get_royalty_splits(&collection);
    env.set_auths(&[]);

    assert_eq!(
        validate(&client, &collection, &splits(&env, &[900])),
        Ok(())
    );

    assert!(env.auths().is_empty());
    assert!(env.events().all().events().is_empty());
    assert_eq!(client.get_royalty_splits(&collection), before);
}

/// Rates weighted toward the boundaries, so both outcomes are generated often.
fn rate() -> impl Strategy<Value = u32> {
    prop_oneof![
        4 => 0_u32..=2_500,
        1 => Just(5_000),
        1 => Just(10_000),
        1 => Just(10_001),
        1 => Just(u32::MAX),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: 256,
        rng_seed: RngSeed::Fixed(864),
        ..ProptestConfig::default()
    })]

    #[test]
    fn prop_validator_and_setter_agree(
        rates in proptest::collection::vec(rate(), 0..=7),
        cap in proptest::option::of(0_u32..=10_000),
    ) {
        let (env, client, collection) = setup();
        if let Some(cap) = cap {
            client.set_max_royalty_cap(&collection, &cap);
        }
        let recipients = splits(&env, &rates);

        let predicted = validate(&client, &collection, &recipients);
        prop_assert!(client.try_get_royalty(&collection).is_err(), "validator wrote");

        prop_assert_eq!(predicted, set(&client, &collection, &recipients));
    }
}
