import test from "node:test";
import assert from "node:assert/strict";

import {
  LOCK_SECONDS,
  LoginLimiter,
  MAX_FAILURES,
  SESSION_SECONDS,
  createSession,
  hashPassword,
  isSameOrigin,
  isValidSession,
  verifyPassword,
} from "./session.ts";
import { applicationMessage, checksDone, checksState, findPerson, interestByIssue, latestReviews, mergeBlocker, peopleIndex, personIssueNumbers, summarizeChecks, type MergeFacts } from "./logic.ts";

const SECRET = "a".repeat(40);
const NOW = 1_800_000_000;

test("a password matches only its own hash", () => {
  const stored = hashPassword("correct horse battery staple");
  assert.match(stored, /^scrypt:[\w-]+:[\w-]+$/);
  assert.equal(verifyPassword("correct horse battery staple", stored), true);
  assert.equal(verifyPassword("correct horse battery stapl", stored), false);
  assert.equal(verifyPassword("anything", "plain-text-password"), false);
  assert.equal(verifyPassword("anything", "scrypt:short:short"), false);
});

test("a session lasts twelve hours and cannot be forged", () => {
  const session = createSession(SECRET, NOW);
  assert.equal(isValidSession(session, SECRET, NOW + 60), true);
  assert.equal(isValidSession(session, SECRET, NOW + SESSION_SECONDS), false);
  assert.equal(isValidSession(session, "b".repeat(40), NOW + 60), false);
  const [, signature] = session.split(".");
  assert.equal(isValidSession(`${NOW + 10 * SESSION_SECONDS}.${signature}`, SECRET, NOW + 60), false);
  assert.equal(isValidSession(undefined, SECRET, NOW), false);
  assert.equal(isValidSession("garbage", SECRET, NOW), false);
});

test("changes are only accepted from the site's own pages", () => {
  assert.equal(isSameOrigin("https://forge.example", "forge.example"), true);
  assert.equal(isSameOrigin("http://localhost:3000", "localhost:3000"), true);
  assert.equal(isSameOrigin("https://evil.example", "forge.example"), false);
  assert.equal(isSameOrigin(null, "forge.example"), false);
  assert.equal(isSameOrigin("not a url", "forge.example"), false);
});

test("five wrong passwords lock that visitor out for fifteen minutes", () => {
  const limiter = new LoginLimiter();
  for (let i = 0; i < MAX_FAILURES - 1; i++) limiter.failed("1.2.3.4", NOW);
  assert.equal(limiter.secondsLocked("1.2.3.4", NOW), 0);
  limiter.failed("1.2.3.4", NOW);
  assert.equal(limiter.secondsLocked("1.2.3.4", NOW), LOCK_SECONDS);
  assert.equal(limiter.secondsLocked("5.6.7.8", NOW), 0);
  assert.equal(limiter.secondsLocked("1.2.3.4", NOW + LOCK_SECONDS), 0);
  limiter.failed("1.2.3.4", NOW + LOCK_SECONDS);
  assert.equal(limiter.secondsLocked("1.2.3.4", NOW + LOCK_SECONDS), 0, "the count starts again after a lock");
  limiter.succeeded("1.2.3.4");
  assert.equal(limiter.secondsLocked("1.2.3.4", NOW), 0);
});

test("checks are counted as passed, skipped, failed, running or queued", () => {
  const summary = summarizeChecks([
    { name: "build", status: "completed", conclusion: "success" },
    { name: "notes", status: "completed", conclusion: "neutral" },
    { name: "docs", status: "completed", conclusion: "skipped" },
    { name: "lint", status: "completed", conclusion: "failure", html_url: "https://github.com/x/runs/1" },
    { name: "audit", status: "completed", conclusion: "timed_out" },
    { name: "test", status: "in_progress", conclusion: null },
    { name: "wasm", status: "queued", conclusion: null },
    { name: "e2e", status: "waiting", conclusion: null },
  ]);
  assert.deepEqual(summary, {
    total: 8,
    passed: 2,
    skipped: 1,
    failed: 2,
    running: 1,
    queued: 2,
    pending: 3,
    failing: ["lint", "audit"],
    failingRuns: [
      { name: "lint", url: "https://github.com/x/runs/1" },
      { name: "audit", url: null },
    ],
  });
  assert.equal(checksDone(summary), 5);
});

test("a pull request's checks read as failed, running, waiting for approval, none or passed", () => {
  const none = summarizeChecks([]);
  const passed = summarizeChecks([{ name: "build", status: "completed", conclusion: "success" }]);
  const running = summarizeChecks([{ name: "build", status: "queued", conclusion: null }]);
  const failed = summarizeChecks([
    { name: "build", status: "completed", conclusion: "failure" },
    { name: "test", status: "in_progress", conclusion: null },
  ]);
  assert.equal(checksState(failed, 0), "failed");
  assert.equal(checksState(running, 0), "running");
  assert.equal(checksState(none, 2), "waiting-approval");
  assert.equal(checksState(passed, 1), "waiting-approval");
  assert.equal(checksState(none, 0), "none");
  assert.equal(checksState(passed, 0), "passed");
});

test("a reviewer's latest verdict wins, and comments do not undo an approval", () => {
  const verdicts = latestReviews([
    { user: { login: "ana" }, state: "CHANGES_REQUESTED" },
    { user: { login: "ana" }, state: "APPROVED" },
    { user: { login: "ana" }, state: "COMMENTED" },
    { user: { login: "ben" }, state: "COMMENTED" },
    { user: null, state: "APPROVED" },
  ]);
  assert.deepEqual(verdicts, { ana: "APPROVED" });
});

const APPLY = (text: string) =>
  `@x has applied to work on this issue as part of the **Stellar Wave Program**'s 11th wave.\n\n<!-- wave:application-id:271b04ea-9f06 -->\n<!-- wave:app-text-start -->\n> ${text}\n<!-- wave:app-text-end -->\n\nYou can see the application on Drips.`;

test("a Drips application comment yields the applicant's message", () => {
  assert.equal(applicationMessage(APPLY("Hello maintainer,\n> I can fix this")), "Hello maintainer, I can fix this");
  assert.equal(applicationMessage("I would like to work on this"), null);
  assert.equal(applicationMessage("<!-- wave:application-id:1 --> no text markers"), "");
  assert.equal(applicationMessage(APPLY("a".repeat(400)))?.length, 280);
});

test("applications and plain comments are listed per issue, without bots or maintainers", () => {
  const comment = (issue: number, login: string, at: string, body: string, type = "User") => ({
    issue_url: `https://api.github.com/repos/o/r/issues/${issue}`,
    user: { login, type },
    created_at: at,
    body,
  });
  const interest = interestByIssue(
    [
      comment(7, "zoe", "2026-12-03T00:00:00Z", APPLY("Second try")),
      comment(7, "amy", "2026-12-01T00:00:00Z", APPLY("Can I take this?")),
      comment(7, "zoe", "2026-12-02T00:00:00Z", "any update?"),
      comment(7, "zoe", "2026-12-01T12:00:00Z", APPLY("First try")),
      comment(7, "max", "2026-12-02T00:00:00Z", "please assign me"),
      comment(7, "Meet-hybrid", "2026-12-02T00:00:00Z", "Thanks all"),
      comment(7, "drips-wave[bot]", "2026-12-04T00:00:00Z", "Congratulations, @amy!", "Bot"),
      comment(9, "dependabot[bot]", "2026-12-02T00:00:00Z", "bump"),
    ],
    ["meet-hybrid"]
  );
  assert.deepEqual(interest.get(7), {
    applications: [
      { login: "amy", message: "Can I take this?", appliedAt: "2026-12-01T00:00:00Z" },
      { login: "zoe", message: "Second try", appliedAt: "2026-12-03T00:00:00Z" },
    ],
    commented: ["max"],
  });
  assert.equal(interest.has(9), false);
});

test("merging is refused with a plain reason until GitHub would accept it", () => {
  const ready: MergeFacts = {
    base: "develop",
    draft: false,
    mergeableState: "clean",
    checks: summarizeChecks([{ name: "build", status: "completed", conclusion: "success" }]),
    approvals: 1,
  };
  assert.equal(mergeBlocker(ready), null);
  assert.match(mergeBlocker({ ...ready, base: "main" }) ?? "", /Only pull requests into develop/);
  assert.equal(mergeBlocker({ ...ready, draft: true }), "Still a draft");
  assert.equal(mergeBlocker({ ...ready, checks: summarizeChecks([{ name: "lint", status: "completed", conclusion: "failure" }]) }), "Failing: lint");
  assert.equal(mergeBlocker({ ...ready, checks: summarizeChecks([{ name: "test", status: "in_progress", conclusion: null }]) }), "Checks are still running");
  assert.equal(mergeBlocker({ ...ready, mergeableState: "dirty" }), "Has merge conflicts");
  assert.match(mergeBlocker({ ...ready, mergeableState: "behind" }) ?? "", /update the branch/);
  assert.equal(mergeBlocker({ ...ready, approvals: 0 }), "Needs an approving review");
  assert.equal(mergeBlocker({ ...ready, mergeableState: "blocked" }), "Blocked by branch protection");
});

const applied = (...logins: string[]) => logins.map((login) => ({ login }));
const SEARCH_ISSUES = [
  { number: 12, applications: applied("alice", "bob"), assignees: [], commented: [] },
  { number: 3, applications: applied("Alice"), assignees: ["alice"], commented: [] },
  { number: 7, applications: applied("alice", "malice"), assignees: [], commented: ["bob"] },
  { number: 9, applications: applied("alice"), assignees: [], commented: ["alice"] },
  { number: 20, applications: [], assignees: ["carol"], commented: [] },
];

test("one person's issues are gathered across all open issues, ignoring case", () => {
  const people = peopleIndex(SEARCH_ISSUES);
  const alice = people.find((person) => person.login.toLowerCase() === "alice");
  assert.deepEqual(alice && { applied: alice.applied, assigned: alice.assigned, commented: alice.commented }, {
    applied: [3, 7, 9, 12],
    assigned: [3],
    commented: [9],
  });
  assert.deepEqual(alice && [...personIssueNumbers(alice)].sort((a, b) => a - b), [3, 7, 9, 12]);
  assert.equal(people.filter((person) => person.login.toLowerCase() === "alice").length, 1);
});

test("people are listed by how many issues they applied to, then by name", () => {
  const people = peopleIndex(SEARCH_ISSUES);
  assert.deepEqual(people.map((person) => [person.login, person.applied.length]), [
    ["alice", 4],
    ["bob", 1],
    ["malice", 1],
    ["carol", 0],
  ]);
});

test("an exact username wins over names that only contain it", () => {
  const people = peopleIndex(SEARCH_ISSUES);
  const found = findPerson(people, "  @ALICE ");
  assert.equal(found.exact?.login, "alice");
  assert.deepEqual(found.similar.map((person) => person.login), ["malice"]);
});

test("a partial name suggests people but picks no one", () => {
  const people = peopleIndex(SEARCH_ISSUES);
  const found = findPerson(people, "lic");
  assert.equal(found.exact, null);
  assert.deepEqual(found.similar.map((person) => person.login), ["alice", "malice"]);
  assert.deepEqual(findPerson(people, "   "), { exact: null, similar: [] });
  assert.deepEqual(findPerson(people, "nobody"), { exact: null, similar: [] });
  assert.equal(findPerson(people, "a", 1).similar.length, 1);
});
