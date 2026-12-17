// Points per Stellar Wave, worked out from GitHub: an issue counts toward a
// Wave when it was assigned during that Wave, for the points of its
// complexity label. Assignment history is only available in bulk through
// GitHub's GraphQL API, which needs GITHUB_TOKEN (read-only, public repos).

import { COMPLEXITY_POINTS, WAVES, WAVE_BUDGET_POINTS } from "../../issues/waves";
import { campaignTotals, mergedByWave, type MergedCampaign, type MergedWave, type PullInput } from "../../issues/merged";

const OWNER = "Meet-hybrid";
const NAME = "soroban-forge";
const CACHE_SECONDS = 600;

const QUERY = `query($cursor: String) {
  repository(owner: "${OWNER}", name: "${NAME}") {
    issues(first: 100, after: $cursor) {
      pageInfo { hasNextPage endCursor }
      nodes {
        number title url state
        labels(first: 20) { nodes { name } }
        timelineItems(first: 30, itemTypes: [ASSIGNED_EVENT]) {
          nodes { ... on AssignedEvent { createdAt assignee { ... on User { login } } } }
        }
      }
    }
  }
}`;

type Node = {
  number: number;
  title: string;
  url: string;
  state: "OPEN" | "CLOSED";
  labels: { nodes: Array<{ name: string }> };
  timelineItems: { nodes: Array<{ createdAt?: string; assignee?: { login?: string } | null } | null> };
};

export type WaveIssue = {
  number: number;
  title: string;
  url: string;
  closed: boolean;
  assignee: string;
  assignedAt: string;
  points: number;
};

export type WaveReport = {
  number: number;
  start: string | null;
  end: string | null;
  issues: WaveIssue[];
  unlabelled: WaveIssue[];
  // Open Stellar Wave issues nobody holds yet, set aside for a Wave that has not ended.
  planned: Array<Omit<WaveIssue, "assignee" | "assignedAt">>;
};

// Maintainers' own pull requests are left out of the merged totals.
const MAINTAINERS = [OWNER];

const PULLS_QUERY = `query($cursor: String) {
  repository(owner: "${OWNER}", name: "${NAME}") {
    pullRequests(states: MERGED, first: 100, after: $cursor, orderBy: { field: UPDATED_AT, direction: DESC }) {
      pageInfo { hasNextPage endCursor }
      nodes {
        number title url mergedAt updatedAt
        author { login __typename }
        closingIssuesReferences(first: 10) { nodes { number title url labels(first: 20) { nodes { name } } } }
      }
    }
  }
}`;

type PullNode = {
  number: number;
  title: string;
  url: string;
  mergedAt: string;
  updatedAt: string;
  author: { login: string; __typename: string } | null;
  closingIssuesReferences: { nodes: Array<{ number: number; title: string; url: string; labels: { nodes: Array<{ name: string }> } }> };
};

async function graphql<T>(token: string, query: string, cursor: string | null): Promise<T> {
  const response: Response = await fetch("https://api.github.com/graphql", {
    method: "POST",
    headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
    body: JSON.stringify({ query, variables: { cursor } }),
    next: { revalidate: CACHE_SECONDS },
  });
  if (!response.ok) throw new Error(`GitHub returned ${response.status}`);
  const body = (await response.json()) as { errors?: Array<{ message: string }>; data: T };
  if (body.errors?.length) throw new Error(body.errors[0].message);
  return body.data;
}

// Newest first by last update; a pull request is never merged after its last
// update, so paging stops once updates are older than the first Wave.
async function fetchMergedPulls(token: string): Promise<PullInput[]> {
  const firstStart = Math.min(...WAVES.flatMap((wave) => (wave.start ? [Date.parse(wave.start)] : [])));
  const all: PullInput[] = [];
  let cursor: string | null = null;
  for (let page = 0; page < 20; page++) {
    const data: { repository: { pullRequests: { pageInfo: { hasNextPage: boolean; endCursor: string | null }; nodes: PullNode[] } } } =
      await graphql(token, PULLS_QUERY, cursor);
    const { nodes, pageInfo } = data.repository.pullRequests;
    for (const node of nodes) {
      all.push({
        number: node.number,
        title: node.title,
        url: node.url,
        mergedAt: node.mergedAt,
        author: node.author?.login ?? null,
        authorIsBot: node.author?.__typename === "Bot",
        issues: node.closingIssuesReferences.nodes.map((issue) => ({
          number: issue.number,
          title: issue.title,
          url: issue.url,
          points: wavePoints({ labels: issue.labels }),
        })),
      });
    }
    const oldest = nodes.at(-1);
    if (!pageInfo.hasNextPage || !oldest || Date.parse(oldest.updatedAt) < firstStart) break;
    cursor = pageInfo.endCursor;
  }
  return all;
}

async function fetchIssues(token: string): Promise<Node[]> {
  const all: Node[] = [];
  let cursor: string | null = null;
  for (let page = 0; page < 20; page++) {
    const response: Response = await fetch("https://api.github.com/graphql", {
      method: "POST",
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json" },
      body: JSON.stringify({ query: QUERY, variables: { cursor } }),
      next: { revalidate: CACHE_SECONDS },
    });
    if (!response.ok) throw new Error(`GitHub returned ${response.status}`);
    const body = (await response.json()) as {
      errors?: Array<{ message: string }>;
      data: { repository: { issues: { pageInfo: { hasNextPage: boolean; endCursor: string | null }; nodes: Node[] } } };
    };
    if (body.errors?.length) throw new Error(body.errors[0].message);
    const issues = body.data.repository.issues;
    all.push(...issues.nodes);
    if (!issues.pageInfo.hasNextPage) break;
    cursor = issues.pageInfo.endCursor;
  }
  return all;
}

function pointsOf(node: Pick<Node, "labels">) {
  return Math.max(0, ...node.labels.nodes.map((label) => COMPLEXITY_POINTS[label.name] ?? 0));
}

const isWave = (node: Pick<Node, "labels">) => node.labels.nodes.some((label) => label.name.toLowerCase() === "stellar wave");

// Every Wave issue here is high, so a Stellar Wave label alone counts as high.
function wavePoints(node: Pick<Node, "labels">) {
  return pointsOf(node) || (isWave(node) ? COMPLEXITY_POINTS["complexity: high"] : 0);
}

function report(nodes: Node[], now: number): WaveReport[] {
  return WAVES.map((wave) => {
    const issues: WaveIssue[] = [];
    const unlabelled: WaveIssue[] = [];
    if (wave.start && wave.end) {
      const start = Date.parse(wave.start);
      const end = Date.parse(wave.end);
      for (const node of nodes) {
        // The last assignment inside the Wave decides who holds the issue.
        const inWave = node.timelineItems.nodes.filter(
          (event) => event?.createdAt && event.assignee?.login &&
            Date.parse(event.createdAt) >= start && Date.parse(event.createdAt) < end
        );
        const last = inWave.at(-1);
        if (!last?.createdAt || !last.assignee?.login) continue;
        const points = wavePoints(node);
        const issue = {
          number: node.number,
          title: node.title,
          url: node.url,
          closed: node.state === "CLOSED",
          assignee: last.assignee.login,
          assignedAt: last.createdAt,
          points,
        };
        (points > 0 ? issues : unlabelled).push(issue);
      }
    }
    const counted = new Set([...issues, ...unlabelled].map((issue) => issue.number));
    const open = !wave.end || Date.parse(wave.end) > now;
    const planned = open
      ? nodes
          .filter((node) => node.state === "OPEN" && !counted.has(node.number) && isWave(node))
          .map((node) => ({ number: node.number, title: node.title, url: node.url, closed: false, points: wavePoints(node) }))
      : [];
    return { ...wave, issues, unlabelled, planned };
  });
}

export async function GET() {
  const token = process.env.GITHUB_TOKEN;
  if (!token) {
    return Response.json(
      { error: "The Wave budget needs GITHUB_TOKEN set on the server (read-only access to public repositories)." },
      { status: 503 }
    );
  }
  try {
    // Merged totals are extra: if they fail, the budget still loads and the panel says why.
    const [nodes, pulls] = await Promise.all([
      fetchIssues(token),
      fetchMergedPulls(token).catch((cause: unknown) => (cause instanceof Error ? cause : new Error(String(cause)))),
    ]);
    const waves = report(nodes, Date.now());
    let merged: MergedWave[] | null = null;
    let campaign: MergedCampaign | null = null;
    let mergedError: string | null = null;
    if (pulls instanceof Error) mergedError = pulls.message;
    else {
      merged = mergedByWave(pulls, WAVES, MAINTAINERS);
      campaign = campaignTotals(merged);
    }
    return Response.json(
      { budget: WAVE_BUDGET_POINTS, complexityPoints: COMPLEXITY_POINTS, waves, merged, campaign, mergedError, fetchedAt: new Date().toISOString() },
      { headers: { "Cache-Control": `public, s-maxage=${CACHE_SECONDS}, stale-while-revalidate=1200` } }
    );
  } catch (cause) {
    return Response.json({ error: cause instanceof Error ? cause.message : "GitHub request failed" }, { status: 502 });
  }
}
