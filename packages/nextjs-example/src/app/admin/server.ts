import { cookies } from "next/headers";
import {
  LoginLimiter,
  SESSION_COOKIE,
  isSameOrigin,
  isValidSession,
} from "./session";
import {
  interestByIssue,
  latestReviews,
  mergeBlocker,
  summarizeChecks,
  type Application,
  type CheckRun,
  type Comment,
  type Review,
} from "./logic";

export const REPO = "Meet-hybrid/soroban-forge";
const OWNER = REPO.split("/")[0];
const GITHUB = "https://api.github.com";

export const limiter = new LoginLimiter();

export function nowSeconds(): number {
  return Math.floor(Date.now() / 1000);
}

export type AdminConfig = { passwordHash: string; sessionSecret: string; token: string };

// All three must be set in the server's environment, or the admin area stays closed.
export function adminConfig(): AdminConfig | null {
  const passwordHash = process.env.ADMIN_PASSWORD_HASH ?? "";
  const sessionSecret = process.env.ADMIN_SESSION_SECRET ?? "";
  const token = process.env.GITHUB_ADMIN_TOKEN ?? "";
  if (!passwordHash.startsWith("scrypt:") || sessionSecret.length < 32 || !token) return null;
  return { passwordHash, sessionSecret, token };
}

export async function isSignedIn(): Promise<boolean> {
  const config = adminConfig();
  if (!config) return false;
  const store = await cookies();
  return isValidSession(store.get(SESSION_COOKIE)?.value, config.sessionSecret, nowSeconds());
}

export function clientKey(request: Request): string {
  return request.headers.get("x-forwarded-for")?.split(",")[0].trim() || "local";
}

// Every admin API route starts with this. Changes also need a request from this site.
export async function guard(request: Request, { write }: { write: boolean }): Promise<Response | null> {
  if (!adminConfig()) return Response.json({ error: "The admin area is not set up on this server" }, { status: 503 });
  if (write && !isSameOrigin(request.headers.get("origin"), request.headers.get("host"))) {
    return Response.json({ error: "Request refused" }, { status: 403 });
  }
  if (!(await isSignedIn())) return Response.json({ error: "Sign in again" }, { status: 401 });
  return null;
}

export class GitHubError extends Error {
  constructor(readonly status: number, message: string) {
    super(message);
  }
}

export async function github<T>(path: string, init: { method?: string; body?: unknown } = {}): Promise<T> {
  const config = adminConfig();
  if (!config) throw new GitHubError(503, "The admin area is not set up on this server");
  const response = await fetch(`${GITHUB}${path}`, {
    method: init.method ?? "GET",
    headers: {
      Accept: "application/vnd.github+json",
      Authorization: `Bearer ${config.token}`,
      "X-GitHub-Api-Version": "2022-11-28",
      ...(init.body === undefined ? {} : { "Content-Type": "application/json" }),
    },
    body: init.body === undefined ? undefined : JSON.stringify(init.body),
    cache: "no-store",
  });
  if (response.status === 204) return undefined as T;
  const data = await response.json().catch(() => ({}));
  if (!response.ok) throw new GitHubError(response.status, (data as { message?: string }).message ?? `GitHub returned ${response.status}`);
  return data as T;
}

export function errorResponse(error: unknown): Response {
  if (error instanceof GitHubError) return Response.json({ error: `GitHub: ${error.message}` }, { status: error.status >= 500 ? 502 : error.status });
  return Response.json({ error: "Something went wrong" }, { status: 500 });
}

let tokenLogin: string | null = null;
async function maintainers(): Promise<string[]> {
  tokenLogin ??= (await github<{ login: string }>("/user")).login;
  return [OWNER, tokenLogin];
}

type RawIssue = {
  number: number;
  title: string;
  html_url: string;
  updated_at: string;
  comments: number;
  assignees: Array<{ login: string }>;
  labels: Array<{ name: string }>;
  pull_request?: unknown;
};

export type AdminIssue = {
  number: number;
  title: string;
  url: string;
  updatedAt: string;
  labels: string[];
  assignees: string[];
  applications: Application[];
  commented: string[];
};

export async function loadIssues(): Promise<AdminIssue[]> {
  const issues: RawIssue[] = [];
  for (let page = 1; page <= 5; page++) {
    const batch = await github<RawIssue[]>(`/repos/${REPO}/issues?state=open&per_page=100&page=${page}`);
    issues.push(...batch.filter((issue) => !issue.pull_request));
    if (batch.length < 100) break;
  }
  const comments: Comment[] = [];
  const withComments = issues.filter((issue) => issue.comments > 0);
  for (let start = 0; start < withComments.length; start += 10) {
    const batch = await Promise.all(
      withComments.slice(start, start + 10).map(async (issue) => {
        const all: Comment[] = [];
        for (let page = 1; page <= Math.min(5, Math.ceil(issue.comments / 100)); page++) {
          all.push(...(await github<Comment[]>(`/repos/${REPO}/issues/${issue.number}/comments?per_page=100&page=${page}`)));
        }
        return all;
      })
    );
    comments.push(...batch.flat());
  }
  const interest = interestByIssue(comments, await maintainers());
  return issues.map((issue) => ({
    number: issue.number,
    title: issue.title,
    url: issue.html_url,
    updatedAt: issue.updated_at,
    labels: issue.labels.map(({ name }) => name),
    assignees: issue.assignees.map(({ login }) => login),
    applications: interest.get(issue.number)?.applications ?? [],
    commented: interest.get(issue.number)?.commented ?? [],
  }));
}

type RawPull = {
  number: number;
  title: string;
  html_url: string;
  draft: boolean;
  user: { login: string } | null;
  base: { ref: string };
  head: { sha: string; ref: string };
  updated_at: string;
};

type RawRun = { id: number; name: string; head_sha: string; head_branch: string; html_url: string; created_at: string; actor: { login: string } | null };

export type WaitingRun = { id: number; name: string; branch: string; url: string; createdAt: string; actor: string | null; pull: number | null };

export type AdminPull = {
  number: number;
  title: string;
  url: string;
  author: string | null;
  base: string;
  branch: string;
  headSha: string;
  draft: boolean;
  updatedAt: string;
  mergeableState: string;
  checks: ReturnType<typeof summarizeChecks>;
  reviews: Record<string, string>;
  waitingRuns: number[];
  blocker: string | null;
};

export async function loadWaitingRuns(): Promise<RawRun[]> {
  const data = await github<{ workflow_runs: RawRun[] }>(`/repos/${REPO}/actions/runs?status=action_required&per_page=100`);
  return data.workflow_runs;
}

export async function loadPulls(): Promise<{ pulls: AdminPull[]; runs: WaitingRun[] }> {
  const [list, waiting] = await Promise.all([
    github<RawPull[]>(`/repos/${REPO}/pulls?state=open&per_page=100`),
    loadWaitingRuns(),
  ]);
  const pulls = await Promise.all(
    list.map(async (pull) => {
      const [detail, reviews, checks] = await Promise.all([
        github<{ mergeable_state: string }>(`/repos/${REPO}/pulls/${pull.number}`),
        github<Review[]>(`/repos/${REPO}/pulls/${pull.number}/reviews?per_page=100`),
        github<{ check_runs: CheckRun[] }>(`/repos/${REPO}/commits/${pull.head.sha}/check-runs?per_page=100`),
      ]);
      const verdicts = latestReviews(reviews);
      const summary = summarizeChecks(checks.check_runs);
      return {
        number: pull.number,
        title: pull.title,
        url: pull.html_url,
        author: pull.user?.login ?? null,
        base: pull.base.ref,
        branch: pull.head.ref,
        headSha: pull.head.sha,
        draft: pull.draft,
        updatedAt: pull.updated_at,
        mergeableState: detail.mergeable_state,
        checks: summary,
        reviews: verdicts,
        waitingRuns: waiting.filter((run) => run.head_sha === pull.head.sha).map((run) => run.id),
        blocker: mergeBlocker({
          base: pull.base.ref,
          draft: pull.draft,
          mergeableState: detail.mergeable_state,
          checks: summary,
          approvals: Object.values(verdicts).filter((state) => state === "APPROVED").length,
        }),
      } satisfies AdminPull;
    })
  );
  const runs = waiting.map((run) => ({
    id: run.id,
    name: run.name,
    branch: run.head_branch,
    url: run.html_url,
    createdAt: run.created_at,
    actor: run.actor?.login ?? null,
    pull: list.find((pull) => pull.head.sha === run.head_sha)?.number ?? null,
  }));
  return { pulls, runs };
}
