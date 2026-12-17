import test from "node:test";
import assert from "node:assert/strict";

import { campaignTotals, isContributorPull, mergedByWave, type PullInput } from "./merged.ts";

const WAVES = [
  { number: 11, start: "2026-11-18T14:00:00Z", end: "2026-11-25T14:00:00Z" },
  { number: 12, start: "2026-12-16T14:00:00Z", end: "2026-12-23T14:00:00Z" },
  { number: 13, start: null, end: null },
];
const MAINTAINERS = ["Meet-hybrid"];

const issue = (number: number, points: number) => ({ number, title: `Issue ${number}`, url: `https://github.com/x/issues/${number}`, points });
const pull = (number: number, author: string | null, mergedAt: string, issues = [issue(number + 1000, 200)], authorIsBot = false): PullInput => ({
  number,
  title: `PR ${number}`,
  url: `https://github.com/x/pull/${number}`,
  mergedAt,
  author,
  authorIsBot,
  issues,
});

const PULLS = [
  pull(1, "alice", "2026-12-16T15:00:00Z"),
  pull(2, "Alice", "2026-12-18T09:00:00Z", [issue(10, 200), issue(11, 150)]),
  pull(3, "bob", "2026-12-20T09:00:00Z", []),
  pull(4, "Meet-hybrid", "2026-12-17T09:00:00Z"),
  pull(5, "dependabot[bot]", "2026-12-17T10:00:00Z", [], true),
  pull(6, "renovate", "2026-12-17T11:00:00Z", [], true),
  pull(7, null, "2026-12-17T12:00:00Z"),
  pull(8, "carol", "2026-12-16T13:59:59Z"),
  pull(9, "carol", "2026-12-23T14:00:00Z"),
  pull(10, "carol", "2026-11-20T10:00:00Z", [issue(20, 100)]),
];

test("only contributors' pull requests count, never bots or maintainers", () => {
  assert.equal(isContributorPull(pull(1, "alice", "2026-12-17T00:00:00Z"), MAINTAINERS), true);
  assert.equal(isContributorPull(pull(1, "MEET-HYBRID", "2026-12-17T00:00:00Z"), MAINTAINERS), false);
  assert.equal(isContributorPull(pull(1, "dependabot[bot]", "2026-12-17T00:00:00Z"), MAINTAINERS), false);
  assert.equal(isContributorPull(pull(1, "github-actions", "2026-12-17T00:00:00Z", [], true), MAINTAINERS), false);
  assert.equal(isContributorPull(pull(1, null, "2026-12-17T00:00:00Z"), MAINTAINERS), false);
});

test("a pull request belongs to the Wave it was merged in, start inclusive and end exclusive", () => {
  const [eleven, twelve, thirteen] = mergedByWave(PULLS, WAVES, MAINTAINERS);
  assert.deepEqual(twelve.pulls.map((p) => p.number), [3, 2, 1]);
  assert.deepEqual(eleven.pulls.map((p) => p.number), [10]);
  assert.deepEqual(thirteen, { number: 13, pulls: [], points: 0, contributors: [], unlinked: 0 });
});

test("points come from the issues each pull request closed", () => {
  const twelve = mergedByWave(PULLS, WAVES, MAINTAINERS)[1];
  assert.deepEqual(twelve.pulls.map((p) => [p.number, p.points]), [[3, 0], [2, 350], [1, 200]]);
  assert.equal(twelve.points, 550);
  assert.equal(twelve.unlinked, 1);
});

test("contributors are merged across name case and ranked by points", () => {
  const twelve = mergedByWave(PULLS, WAVES, MAINTAINERS)[1];
  assert.deepEqual(twelve.contributors, [
    { login: "Alice", pulls: 2, points: 550 },
    { login: "bob", pulls: 1, points: 0 },
  ]);
});

test("the campaign adds up every Wave and counts each person once", () => {
  const more = [...PULLS, pull(11, "alice", "2026-11-21T10:00:00Z", [issue(30, 150)])];
  assert.deepEqual(campaignTotals(mergedByWave(more, WAVES, MAINTAINERS)), { pulls: 5, points: 800, contributors: 3 });
  assert.deepEqual(campaignTotals([]), { pulls: 0, points: 0, contributors: 0 });
});
