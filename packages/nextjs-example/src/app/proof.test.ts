import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

import { proofs, RECEIPT } from "./proof.ts";

type ReceiptContract = {
  contract_id: string;
  wasm: string;
  wasm_sha256: string;
  deploy_txs: string[];
  steps: { tx?: string; refused?: string }[];
};

const receipt = JSON.parse(
  readFileSync(new URL(`../../../../docs/testnet/${RECEIPT}`, import.meta.url), "utf8"),
) as { contracts: Record<string, ReceiptContract> };

test("the homepage proof covers every contract in the receipt", () => {
  assert.deepEqual(
    proofs.map((proof) => proof.key).sort(),
    Object.keys(receipt.contracts).sort(),
  );
});

for (const proof of proofs) {
  test(`${proof.name}: address, WASM and transactions match the receipt`, () => {
    const recorded = receipt.contracts[proof.key];
    assert.ok(recorded, `${proof.key} is missing from the receipt`);
    assert.equal(proof.contractId, recorded.contract_id);
    assert.equal(proof.wasm, recorded.wasm);
    assert.equal(proof.wasmSha256, recorded.wasm_sha256);
    assert.deepEqual(proof.deployTxs, recorded.deploy_txs);

    const recordedTxs = new Set(recorded.steps.map((step) => step.tx).filter(Boolean));
    for (const step of proof.steps) {
      if (step.tx) assert.ok(recordedTxs.has(step.tx), `${step.step}: ${step.tx} is not in the receipt`);
      else assert.match(step.result, /^Refused/, `${step.step} has no transaction but is not a refusal`);
    }
    const refusals = recorded.steps.filter((step) => step.refused).length;
    assert.equal(proof.steps.filter((step) => step.tx === null).length, proof.key === "escrow" ? 0 : refusals);
  });
}
