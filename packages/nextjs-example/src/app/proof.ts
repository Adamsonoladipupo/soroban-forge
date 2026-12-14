// What the homepage shows for each contract in the v0.2.1 testnet proof.
// Every address, hash and transaction comes from
// docs/testnet/contracts-v0.2.1-receipt.json; proof.test.ts checks that.

export type ProofStep = {
  step: string;
  result: string;
  tx: string | null;
};

export type ContractProof = {
  key: string;
  name: string;
  contractId: string;
  wasm: string;
  wasmSha256: string;
  bytes: number;
  deployTxs: string[];
  summary: string;
  countLabel?: string;
  balances: string;
  steps: ProofStep[];
};

export const RECEIPT = "contracts-v0.2.1-receipt.json";

export const proofs: ContractProof[] = [
  {
    key: "escrow",
    name: "Escrow",
    contractId: "CBYCNDVIYDPVJ4BH24NCUISNOBVBVB4FQWAYSN6MXYP35BRR43APNAIS",
    wasm: "soroban_forge_escrow.wasm",
    wasmSha256: "d532340f0ddaeb0faaafbdab3913a48a7715ffd2bcff8b36b739195f6da401a4",
    bytes: 74769,
    deployTxs: ["b82ddee026eeeddcda310862f0d803998918bd95ba328353f75a640afc27b736"],
    countLabel: "5 escrows",
    summary: "Five escrows of 5 XLM, each settled a different way. The receipt has all 21 calls; the settling one for each escrow is below.",
    balances: "0 before the first escrow, 5 XLM while one was funded, 0 after the last",
    steps: [
      { step: "Buyer deposits and releases to the seller", result: "Paid to seller", tx: "7e1f466d5b0bb6d756203563fb87fe6fbebef45b1e56ec7d63f7d461c39f8b36" },
      { step: "Buyer disputes, arbiter rules for the seller", result: "Paid to seller", tx: "1f83e19643f63d006ec7a1178056cd4eae483c7b2e792b98aaf12fd788ce9eb2" },
      { step: "Seller disputes, arbiter rules for the buyer", result: "Refunded", tx: "313808efb28f0eac9eee7ae19f6d6c627591802665b247109888bc9f9e27fe17" },
      { step: "Seller requests release; early execution is refused; executed after the window", result: "Paid to seller", tx: "b5ab2e5abf8eeaacbd3dd677a2dce93641777c59220d919d23f038fbf1659399" },
      { step: "Seller requests release; buyer approves at once", result: "Paid to seller", tx: "d1f7575a3f06f3b96b7c439ac93652739ebb47d86212ec3720dcfee091f7beeb" },
    ],
  },
  {
    key: "vesting",
    name: "Vesting",
    contractId: "CD6WITI5QWDSD5Y35JVEQHARJUQMZJHSLHQTFKAZC4RQZ62YZMEO5WH4",
    wasm: "soroban_forge_vesting.wasm",
    wasmSha256: "5d09c04f14f36e8f7f213d3c43494d2049c9f270818aae02dc7e15a1dc32fa4c",
    bytes: 51365,
    deployTxs: ["545b4029b69b4477d91dbb32f3fdab67d336dc68b077a9da83ab208567644170", "4917bf84a9ba4eda11ae3d1e6a792a01c850ef34ba18697494e5e0e05ea9dc32"],
    summary: "One 100 XLM schedule vesting over 60 seconds with a 20 second cliff. Creating the schedule is the deposit.",
    balances: "0 → 100 XLM once the schedule was created → 0 after the final claim",
    steps: [
      { step: "Create the schedule; the funder co-signs and 100 XLM moves in the same transaction", result: "Schedule 1, 100 XLM held", tx: "f23a452d287b3dd67a3f587bffedf597ebbcf100242ffe77cc1147cd4bfc2659" },
      { step: "Claim before the cliff", result: "Paid 0", tx: "16ee3d10000e4b7af73bca0c6bffc24138a615481fdf0e228a67f958664d513f" },
      { step: "Claim after full vesting", result: "Paid 100 XLM", tx: "f315064737e3c4529f2da5c2f2722162461f5399a787b893f58e0bf5e56e6cd7" },
    ],
  },
  {
    key: "multi_sig_wallet",
    name: "Multi-sig wallet",
    contractId: "CAKJPYC3GBPWN5PS52PJSJP7CBWJ2ERRULW2ZOSTZX5KMKKU7ZYHIOV2",
    wasm: "soroban_forge_multi_sig_wallet.wasm",
    wasmSha256: "e73b7999f029f6d4236e3ec93f739074b81ea2acdd3b2dcb793c8f7508251dbf",
    bytes: 56222,
    deployTxs: ["15cb5a4e75a8c7882fe19a7e6a224c603d3f34d1c22a83b56c41d51979f9550e", "9727fd6e05a134a9a0174c23dfac56fb06f4f02a6cb7b4b181a1863007824a90"],
    summary: "Three owners, two confirmations needed. 100 XLM deposited and paid out in two withdrawals.",
    balances: "0 → 100 XLM after the deposit → 0 after both withdrawals",
    steps: [
      { step: "Initialize with 3 owners and a threshold of 2", result: "Set up", tx: "350944c46cd20825b33aeec6a71940e9ec08ca363fc05c56f6744284608d0ba9" },
      { step: "Deposit 100 XLM", result: "100 XLM held", tx: "6fc8d02d718805f0d7d21b3c685a474a1daac08811a5d73a66c3e997ad5a05c3" },
      { step: "An owner submits a 40 XLM withdrawal", result: "Withdrawal 1", tx: "54a943e02287fb8886b83777f61299e8ccf4debf8a182555a4d603c766efea4a" },
      { step: "First owner confirms", result: "1 of 2", tx: "26ef66c05ff4028ba7401b7065329b9479165716b268713608a5befcacc82691" },
      { step: "Execute with 1 of 2 confirmations", result: "Refused (#3)", tx: null },
      { step: "Second owner confirms", result: "2 of 2", tx: "ae505c718202eb8f419f2e3bafb38608b5f332ab18f6044e070928dcd984999c" },
      { step: "Execute", result: "40 XLM paid out", tx: "0877d2ac97cf204aa4c17e17247195b2e3fe5b012ddc2c54c9a77ea3c9fef6cf" },
      { step: "An owner submits a 60 XLM withdrawal", result: "Withdrawal 2", tx: "6d6616d6e9b460e78fad3cd14282ccaeb522e71adb8c1587c4c9be2e73091a5b" },
      { step: "First owner confirms", result: "1 of 2", tx: "480148e7caeddabf24bad989dbc83a765f0335bc9ac0bec319186f1f54776caf" },
      { step: "Second owner confirms", result: "2 of 2", tx: "19454cbf6f0fa45f491fd24333a815860676bcc20e0c5646ac234bd055958996" },
      { step: "Execute", result: "60 XLM paid out", tx: "1ed4a26704a32446aa0cedec8ade199c8443c17b9db974422b7569ce05f095d8" },
    ],
  },
  {
    key: "dao_governance",
    name: "DAO governance",
    contractId: "CB2CERPP2KVDRJWVUATATMEXDX4QSGYCQFE7WVZDMNWCI6UK4B2H37N7",
    wasm: "soroban_forge_dao_governance.wasm",
    wasmSha256: "a98fabcc33b5cd4f0f61935d61c7d493c6e5da7a2a457cb3ba00a2324f49be27",
    bytes: 50845,
    deployTxs: ["263344c7396bac40ad3efebd13bc1b419851f976bb8740815b23c700bd26ae89", "ef05a2ed915eb4344318784bf4608ea4ab7b777c693e9918428b02342fa42b60"],
    summary: "Three proposals, each with a 10 XLM bond: one voted down, one cancelled, one passed.",
    balances: "0 → 30 XLM with three bonds held → 10 XLM (the passed proposal's bond, held until its action runs)",
    steps: [
      { step: "Initialize; XLM balance is voting weight", result: "Set up", tx: "572afd74df121516ea268a11fe5f2ef7d5f9d7537c5b646e0014705d3b8b565e" },
      { step: "Configure a 10 XLM proposal bond and a treasury", result: "Set up", tx: "3daa9368d49aca24245862e46325f7fc21c55ea8887a59092fa87c18a019a16b" },
      { step: "Propose A", result: "10 XLM bond taken", tx: "662276b209bc10817e3d787fd821d81a38a6cbae95a492bc329aef96a1ecf0be" },
      { step: "Propose C", result: "10 XLM bond taken", tx: "6bff648dd60c7c3617bae516cad84be41de1c7761e22b19e7f905213251ab8f2" },
      { step: "Vote against A", result: "Vote recorded", tx: "912ca29a00e5650b76686221e1ca9b04b3f3e560dcd8f12e6aea86b4000e367b" },
      { step: "Vote for C", result: "Vote recorded", tx: "75a9b4a9ce0e7b85419d2b1b8995abb76a5985888acff4351da89bb9ae2b60e7" },
      { step: "Propose B with a 600 second voting delay", result: "10 XLM bond taken", tx: "bebb3d794a5897b3f0a820d0d6c12d729ce39cb7059d20778a33c0e73628279a" },
      { step: "Cancel B before voting opens", result: "Bond refunded", tx: "72f44c47bc655d5717e19b716eab143f0f522e4499084e3ae76c6707aec2b760" },
      { step: "Finalize A before its deadline", result: "Refused (#3)", tx: null },
      { step: "Finalize A", result: "Defeated; bond to the treasury", tx: "6564983d7b259f651659547bfc97a3ae669e729f3a052a5d6d66fdd56be8565e" },
      { step: "Finalize C", result: "Succeeded", tx: "d235f22a66a3ed47f5fcc01e008cc36edbf1367962e027f9b70fc31c78ff50b2" },
    ],
  },
  {
    key: "subscription_payments",
    name: "Subscription payments",
    contractId: "CDA5VN3WTDNZRMWX25SF6TD34IO6GJ7PSGFPFJC5U6AKUNTL56YSVWZQ",
    wasm: "soroban_forge_subscription_payments.wasm",
    wasmSha256: "586d9f909dc32bd1f168c54045661e0e85cb13fb01e2145823525d9591342332",
    bytes: 58036,
    deployTxs: ["c62de2cfdc5a1a0adc747afabfc2cba4a48097965f7613605e913dc1938fd585", "863c1638cf41aa857f61e9a66c755e7d38774f63c7f895d9d739f46f8ff01390"],
    summary: "Two subscriptions: one prepaid, one in pull mode where the provider charges from the subscriber's allowance.",
    balances: "0 → 20 XLM prepaid → 0 after cancelling (pull mode never holds funds)",
    steps: [
      { step: "Subscribe: 5 XLM every 30 seconds", result: "Subscription 1", tx: "b58076fb77df2edf807f75ee8cc02d2bad3930bce477718a94fdcd0e5767216f" },
      { step: "Subscriber prepays 20 XLM", result: "20 XLM held", tx: "633fbd7ead1f62a8e6f43a8dd99caf2aae672a3b94875a9226083d1d713ab0c9" },
      { step: "Charge before the period ends", result: "Takes 0", tx: "64b098df08b6220836c19fc8aa6a42815a57f4203629658a94769ddf123f26a3" },
      { step: "Provider charges period 1", result: "5 XLM paid", tx: "543ac22d59da3ac8c70312c39aea9817edc1ff7b50ed24a4ca7e1221bc71010b" },
      { step: "Subscriber pauses", result: "Paused", tx: "f5c77cb081558c96d7c9fd2f46b8f71963c1f5659977c6bbb902b79f4d2c77db" },
      { step: "Charge while paused", result: "Refused (#3)", tx: null },
      { step: "Subscriber resumes", result: "Active", tx: "1ec7985e5cdfa687b386662da61d888a41526b47e8411935b9c31645cc9be65c" },
      { step: "Provider charges period 2", result: "5 XLM paid", tx: "63a1284fd25fdeb9bc1e13014791041f390fc43ac61f75be97ba332370edd0f8" },
      { step: "Subscriber cancels", result: "10 XLM left refunded", tx: "044f7c5b62cd2b902a69927655680bec1bf8e6b7cfd3347dd443bed65b5491c2" },
      { step: "Pull mode: subscribe 2 XLM every 20 seconds, no deposit", result: "Subscription 2", tx: "85420baab964f3ef25132f69d81482a939b5dfa2a4a6a65b4d87d0200dfbd146" },
      { step: "Provider charges with no allowance", result: "Nothing moves; past due", tx: "44b8eaab86ba0f1a4daf455e1e1b060fd6a2af27f3f706f510e9488dbbdb6c17" },
      { step: "Subscriber approves the contract to pull up to 10 XLM", result: "Allowance set", tx: "8533a70e0c9ac09c6040747d411c30b3219292e5ccd4fdf6a8e6f997f519c516" },
      { step: "Provider charges alone, from the allowance", result: "2 XLM paid", tx: "d6eb34452ed8ed942cd7e5c0b348b337a61487e4197ab8f085498ac7432b5d7c" },
      { step: "Subscriber cancels", result: "Cancelled", tx: "e61e0c95066902e10fc510434965d1daf0879d68059cddd31d455d1d11d65a1b" },
    ],
  },
  {
    key: "marketplace_royalties",
    name: "Marketplace royalties",
    contractId: "CDESTXLKT5FCNHCFBMFKYT6DB4TBDOLLGCTDFBXDTQXPXIEEWEXIY3HS",
    wasm: "soroban_forge_marketplace_royalties.wasm",
    wasmSha256: "e1c566758347d0010fb7f30d59ae5cbac98a98b601ea310114835d941c5e8559",
    bytes: 40540,
    deployTxs: ["91c6c0c657ce669885bc40d641c98959c352e3fab4615652cd3991b2eb6a87a0", "f2b69179fb5aaa78cb4bb78fa4bb7a93e59b1a5b8f120d41daa5b73648a1721e"],
    summary: "A 5% royalty on one 100 XLM sale. The contract splits the payment as it passes through.",
    balances: "0 before and after: it never holds funds",
    steps: [
      { step: "Collection sets a 5% royalty", result: "Set", tx: "3f1b54d1607e4569fa4a6a82c81def9fb6b7554da382cff18801a58f7f333f0c" },
      { step: "Settle a 100 XLM sale, signed by the payer and the collection", result: "95 XLM to the seller, 5 XLM royalty", tx: "98ec48c146f5c45b49307d6715bcc2636fded0b08b6a5e4dba8167e608296ec9" },
    ],
  },
];
