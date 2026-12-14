export const MERGE_BASE = "develop";

export type CheckRun = { name: string; status: string; conclusion: string | null };
export type ChecksSummary = { passed: number; failed: number; pending: number; failing: string[] };

const OK = new Set(["success", "neutral", "skipped"]);

export function summarizeChecks(runs: CheckRun[]): ChecksSummary {
  const summary: ChecksSummary = { passed: 0, failed: 0, pending: 0, failing: [] };
  for (const run of runs) {
    if (run.status !== "completed") summary.pending += 1;
    else if (OK.has(run.conclusion ?? "")) summary.passed += 1;
    else {
      summary.failed += 1;
      summary.failing.push(run.name);
    }
  }
  return summary;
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
