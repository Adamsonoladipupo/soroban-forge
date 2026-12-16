export const MERGE_BASE = "develop";

export type CheckRun = { name: string; status: string; conclusion: string | null; html_url?: string | null };
// passed excludes skipped; pending is running + queued (anything not finished).
export type ChecksSummary = {
  total: number;
  passed: number;
  skipped: number;
  failed: number;
  running: number;
  queued: number;
  pending: number;
  failing: string[];
  failingRuns: Array<{ name: string; url: string | null }>;
};

const PASSED = new Set(["success", "neutral"]);

export function summarizeChecks(runs: CheckRun[]): ChecksSummary {
  const summary: ChecksSummary = { total: runs.length, passed: 0, skipped: 0, failed: 0, running: 0, queued: 0, pending: 0, failing: [], failingRuns: [] };
  for (const run of runs) {
    if (run.status !== "completed") {
      summary.pending += 1;
      if (run.status === "in_progress") summary.running += 1;
      else summary.queued += 1;
    } else if (PASSED.has(run.conclusion ?? "")) summary.passed += 1;
    else if (run.conclusion === "skipped") summary.skipped += 1;
    else {
      summary.failed += 1;
      summary.failing.push(run.name);
      summary.failingRuns.push({ name: run.name, url: run.html_url ?? null });
    }
  }
  return summary;
}

export type ChecksState = "waiting-approval" | "none" | "failed" | "running" | "passed";

// One word for the colour and wording of a pull request's checks.
export function checksState(checks: ChecksSummary, waitingRuns: number): ChecksState {
  if (checks.failed > 0) return "failed";
  if (checks.pending > 0) return "running";
  if (waitingRuns > 0) return "waiting-approval";
  if (checks.total === 0) return "none";
  return "passed";
}

export function checksDone(checks: ChecksSummary): number {
  return checks.total - checks.pending;
}

export type Review = { user: { login: string } | null; state: string; submitted_at?: string };

// Each reviewer's latest verdict; comments alone do not replace an earlier approval.
export function latestReviews(reviews: Review[]): Record<string, string> {
  const verdicts: Record<string, string> = {};
  for (const review of reviews) {
    const login = review.user?.login;
    if (!login || review.state === "COMMENTED" || review.state === "PENDING") continue;
    verdicts[login] = review.state;
  }
  return verdicts;
}

export type Comment = {
  issue_url: string;
  user: { login: string; type: string } | null;
  created_at: string;
  body?: string | null;
};

export type Application = { login: string; message: string; appliedAt: string };
export type Interest = { applications: Application[]; commented: string[] };

const APPLICATION_ID = "<!-- wave:application-id:";
const TEXT_START = "<!-- wave:app-text-start -->";
const TEXT_END = "<!-- wave:app-text-end -->";
const MESSAGE_LIMIT = 280;

// Drips posts each application as a comment from the applicant's own account,
// marked with an application id and the applicant's message between markers.
export function applicationMessage(body: string): string | null {
  if (!body.includes(APPLICATION_ID)) return null;
  const start = body.indexOf(TEXT_START);
  const end = body.indexOf(TEXT_END, start);
  if (start < 0 || end < 0) return "";
  const text = body
    .slice(start + TEXT_START.length, end)
    .split("\n")
    .map((line) => line.replace(/^\s*>\s?/, ""))
    .join(" ")
    .replace(/\s+/g, " ")
    .trim();
  return text.length > MESSAGE_LIMIT ? `${text.slice(0, MESSAGE_LIMIT - 1)}…` : text;
}

// Per issue: Drips applications (latest per person) and people who only commented,
// oldest first, leaving out bots and maintainers.
export function interestByIssue(comments: Comment[], maintainers: string[]): Map<number, Interest> {
  const skip = new Set(maintainers.map((login) => login.toLowerCase()));
  const byIssue = new Map<number, Interest>();
  const sorted = [...comments].sort((a, b) => a.created_at.localeCompare(b.created_at));
  for (const comment of sorted) {
    const login = comment.user?.login;
    if (!login || comment.user?.type === "Bot" || login.endsWith("[bot]") || skip.has(login.toLowerCase())) continue;
    const number = Number(comment.issue_url.split("/").pop());
    if (!Number.isInteger(number)) continue;
    const interest = byIssue.get(number) ?? { applications: [], commented: [] };
    const message = applicationMessage(comment.body ?? "");
    if (message !== null) {
      const existing = interest.applications.findIndex((application) => application.login === login);
      if (existing >= 0) interest.applications.splice(existing, 1);
      interest.applications.push({ login, message, appliedAt: comment.created_at });
      interest.commented = interest.commented.filter((name) => name !== login);
    } else if (!interest.commented.includes(login) && !interest.applications.some((application) => application.login === login)) {
      interest.commented.push(login);
    }
    byIssue.set(number, interest);
  }
  return byIssue;
}

export type MergeFacts = {
  base: string;
  draft: boolean;
  mergeableState: string;
  checks: ChecksSummary;
  approvals: number;
};

// Why GitHub would refuse a merge, in plain words; null when it should go through.
export function mergeBlocker(facts: MergeFacts): string | null {
  if (facts.base !== MERGE_BASE) return `Only pull requests into ${MERGE_BASE} can be merged here`;
  if (facts.draft) return "Still a draft";
  if (facts.checks.failed > 0) return `Failing: ${facts.checks.failing.join(", ")}`;
  if (facts.checks.pending > 0) return "Checks are still running";
  if (facts.mergeableState === "dirty") return "Has merge conflicts";
  if (facts.mergeableState === "behind") return `Behind ${MERGE_BASE}: update the branch first`;
  if (facts.approvals === 0) return "Needs an approving review";
  if (facts.mergeableState === "blocked") return "Blocked by branch protection";
  if (facts.mergeableState === "unknown") return "GitHub is still checking for conflicts; refresh in a moment";
  return null;
}

// Everyone who applied to, was assigned, or commented on an open issue, so a
// maintainer can find one person's issues without opening them one by one.
export type PersonIssues = { applied: number[]; assigned: number[]; commented: number[] };
export type Person = PersonIssues & { login: string };
type PeopleSource = { number: number; applications: Array<{ login: string }>; assignees: string[]; commented: string[] };

export function peopleIndex(issues: PeopleSource[]): Person[] {
  const people = new Map<string, Person>();
  const add = (login: string, kind: keyof PersonIssues, issue: number) => {
    const key = login.toLowerCase();
    let person = people.get(key);
    if (!person) {
      person = { login, applied: [], assigned: [], commented: [] };
      people.set(key, person);
    }
    if (!person[kind].includes(issue)) person[kind].push(issue);
  };
  for (const issue of issues) {
    for (const application of issue.applications) add(application.login, "applied", issue.number);
    for (const login of issue.assignees) add(login, "assigned", issue.number);
    for (const login of issue.commented) add(login, "commented", issue.number);
  }
  return [...people.values()]
    .map((person) => ({ ...person, applied: person.applied.sort((a, b) => a - b), assigned: person.assigned.sort((a, b) => a - b), commented: person.commented.sort((a, b) => a - b) }))
    .sort((a, b) => b.applied.length - a.applied.length || a.login.toLowerCase().localeCompare(b.login.toLowerCase()));
}

// An exact username wins; otherwise names containing the search are offered.
// A leading "@" is ignored, and case never matters, as on GitHub.
export function findPerson(people: Person[], query: string, limit = 8): { exact: Person | null; similar: Person[] } {
  const needle = query.trim().replace(/^@/, "").toLowerCase();
  if (!needle) return { exact: null, similar: [] };
  const exact = people.find((person) => person.login.toLowerCase() === needle) ?? null;
  const similar = people.filter((person) => person !== exact && person.login.toLowerCase().includes(needle)).slice(0, limit);
  return { exact, similar };
}

export function personIssueNumbers(person: Person): Set<number> {
  return new Set([...person.applied, ...person.assigned, ...person.commented]);
}
