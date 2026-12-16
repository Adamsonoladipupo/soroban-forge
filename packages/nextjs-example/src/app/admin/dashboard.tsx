"use client";

import { useCallback, useEffect, useMemo, useState } from "react";
import { useRouter } from "next/navigation";
import type { AdminIssue, AdminPull, WaitingRun } from "./server";
import { checksDone, checksState, findPerson, peopleIndex, personIssueNumbers, type ChecksSummary, type Person } from "./logic";

const CHECKS_REFRESH_MS = 30_000;

const REPO_URL = "https://github.com/Meet-hybrid/soroban-forge";
const DRIPS_URL = "https://www.drips.network/wave/stellar";

type Tab = "issues" | "pulls" | "runs";
type IssueFilter = "applied" | "assigned" | "all";
type Notice = { kind: "ok" | "error"; text: string } | null;

async function call(path: string, method: string, body?: unknown): Promise<{ ok: boolean; data: Record<string, unknown> }> {
  const response = await fetch(path, {
    method,
    headers: body === undefined ? undefined : { "Content-Type": "application/json" },
    body: body === undefined ? undefined : JSON.stringify(body),
  }).catch(() => null);
  if (!response) return { ok: false, data: { error: "Could not reach the server" } };
  const data = (await response.json().catch(() => ({}))) as Record<string, unknown>;
  return { ok: response.ok, data };
}

function isWave(issue: AdminIssue) {
  return issue.labels.some((label) => label.toLowerCase().includes("wave"));
}

function ago(iso: string) {
  const days = Math.floor((Date.now() - new Date(iso).getTime()) / 86_400_000);
  return days <= 0 ? "today" : days === 1 ? "yesterday" : `${days} days ago`;
}

export default function Dashboard() {
  const router = useRouter();
  const [tab, setTab] = useState<Tab>("issues");
  const [issues, setIssues] = useState<AdminIssue[] | null>(null);
  const [pulls, setPulls] = useState<AdminPull[] | null>(null);
  const [runs, setRuns] = useState<WaitingRun[] | null>(null);
  const [filter, setFilter] = useState<IssueFilter>("applied");
  const [query, setQuery] = useState("");
  const [busy, setBusy] = useState<string | null>(null);
  const [notice, setNotice] = useState<Notice>(null);

  const signedOut = useCallback(() => router.refresh(), [router]);

  const loadIssues = useCallback(async () => {
    const { ok, data } = await call("/api/admin/issues", "GET");
    if (!ok) {
      if (data.error === "Sign in again") return signedOut();
      setNotice({ kind: "error", text: String(data.error) });
      return;
    }
    setIssues(data.issues as AdminIssue[]);
  }, [signedOut]);

  const loadPulls = useCallback(async () => {
    const { ok, data } = await call("/api/admin/pulls", "GET");
    if (!ok) {
      if (data.error === "Sign in again") return signedOut();
      setNotice({ kind: "error", text: String(data.error) });
      return;
    }
    setPulls(data.pulls as AdminPull[]);
    setRuns(data.runs as WaitingRun[]);
  }, [signedOut]);

  useEffect(() => {
    void loadIssues();
    void loadPulls();
  }, [loadIssues, loadPulls]);

  // While any pull request still has checks running, refresh every 30 seconds
  // so progress can be watched without pressing Refresh. Paused in a hidden tab.
  const checksRunning = (pulls ?? []).some((pull) => pull.checks.pending > 0);
  useEffect(() => {
    if (!checksRunning) return;
    const timer = window.setInterval(() => {
      if (document.visibilityState === "visible") void loadPulls();
    }, CHECKS_REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [checksRunning, loadPulls]);

  async function act(key: string, path: string, method: string, body: unknown, success: string, reload: () => Promise<void>) {
    setBusy(key);
    setNotice(null);
    const { ok, data } = await call(path, method, body);
    setBusy(null);
    if (!ok && data.error === "Sign in again") return signedOut();
    setNotice(ok ? { kind: "ok", text: success } : { kind: "error", text: String(data.error ?? "Failed") });
    await reload();
  }

  const assign = (issue: AdminIssue, login: string) =>
    act(`assign-${issue.number}-${login}`, `/api/admin/issues/${issue.number}/assignees`, "POST", { login }, `Assigned #${issue.number} to ${login}`, loadIssues);
  const unassign = (issue: AdminIssue, login: string) =>
    act(`unassign-${issue.number}-${login}`, `/api/admin/issues/${issue.number}/assignees`, "DELETE", { login }, `Removed ${login} from #${issue.number}`, loadIssues);
  const approveRun = (id: number) =>
    act(`run-${id}`, `/api/admin/runs/${id}/approve`, "POST", undefined, "Workflow approved; checks will start shortly", loadPulls);
  const approvePull = (pull: AdminPull) =>
    act(`approve-${pull.number}`, `/api/admin/pulls/${pull.number}/approve`, "POST", undefined, `Approved #${pull.number}`, loadPulls);
  const updateBranch = (pull: AdminPull) =>
    act(`update-${pull.number}`, `/api/admin/pulls/${pull.number}/update-branch`, "POST", undefined, `Updating #${pull.number} with ${pull.base}; checks will run again`, loadPulls);
  const merge = (pull: AdminPull) => {
    if (!window.confirm(`Squash-merge #${pull.number} "${pull.title}" into ${pull.base}?`)) return;
    void act(`merge-${pull.number}`, `/api/admin/pulls/${pull.number}/merge`, "POST", { sha: pull.headSha }, `Merged #${pull.number}`, async () => {
      await Promise.all([loadPulls(), loadIssues()]);
    });
  };

  async function signOut() {
    await call("/api/admin/logout", "POST");
    signedOut();
  }

  const people = useMemo(() => peopleIndex(issues ?? []), [issues]);
  const match = useMemo(() => findPerson(people, query), [people, query]);
  const person = match.exact;

  const shownIssues = useMemo(() => {
    // Searching an exact username shows all of that person's issues, whatever the tab.
    if (person) {
      const numbers = personIssueNumbers(person);
      return (issues ?? []).filter((issue) => numbers.has(issue.number));
    }
    const needle = query.trim().replace(/^@/, "").toLowerCase();
    return (issues ?? [])
      .filter((issue) => {
        if (filter === "applied") return issue.applications.length > 0 && issue.assignees.length === 0;
        if (filter === "assigned") return issue.assignees.length > 0;
        return true;
      })
      .filter((issue) => !needle || `${issue.number} ${issue.title} ${issue.applications.map((application) => application.login).join(" ")} ${issue.commented.join(" ")} ${issue.assignees.join(" ")}`.toLowerCase().includes(needle));
  }, [issues, filter, query, person]);

  const counts = {
    applied: (issues ?? []).filter((issue) => issue.applications.length > 0 && issue.assignees.length === 0).length,
    assigned: (issues ?? []).filter((issue) => issue.assignees.length > 0).length,
    all: issues?.length ?? 0,
  };

  return (
    <main className="site-container app-page admin">
      <div className="admin-top">
        <div>
          <h1 className="page-title">Admin</h1>
          <p className="page-sub">Assign issues, approve workflows and merge pull requests. Everything here is done on GitHub as the token&apos;s owner.</p>
        </div>
        <div className="admin-top-actions">
          <button className="btn btn-sm" onClick={() => { void loadIssues(); void loadPulls(); }}>Refresh</button>
          <button className="btn btn-sm" onClick={signOut}>Sign out</button>
        </div>
      </div>

      <div className="issue-tabs admin-tabs" role="tablist">
        <button className={`btn issue-tab ${tab === "issues" ? "selected" : ""}`} onClick={() => setTab("issues")}>Issues<span>{issues?.length ?? "…"}</span></button>
        <button className={`btn issue-tab ${tab === "pulls" ? "selected" : ""}`} onClick={() => setTab("pulls")}>Pull requests<span>{pulls?.length ?? "…"}</span></button>
        <button className={`btn issue-tab ${tab === "runs" ? "selected" : ""}`} onClick={() => setTab("runs")}>Waiting workflows<span>{runs?.length ?? "…"}</span></button>
      </div>

      {notice && <p className={notice.kind === "ok" ? "admin-ok" : "issue-error"} role="status">{notice.text}</p>}

      {tab === "issues" && (
        <section>
          <p className="admin-note">
            Applications from the <a href={DRIPS_URL} target="_blank" rel="noreferrer">Drips app</a> appear here with the applicant&apos;s message. Assigning is the same
            as assigning on GitHub, which Drips counts. Assign before the pull request is merged, or the points may not count.
          </p>
          <div className="issue-controls admin-controls">
            <div className="issue-tabs">
              {([["applied", "Applied, not assigned"], ["assigned", "Assigned"], ["all", "All open"]] as Array<[IssueFilter, string]>).map(([key, label]) => (
                <button key={key} className={`btn issue-tab ${filter === key ? "selected" : ""}`} onClick={() => setFilter(key)}>{label}<span>{counts[key]}</span></button>
              ))}
            </div>
            <div className="admin-search">
              <input className="issue-search" type="search" placeholder="Search a username, number or title" aria-label="Search issues" value={query} onChange={(event) => setQuery(event.target.value)} />
              {query && <button className="btn btn-sm" onClick={() => setQuery("")}>Clear</button>}
            </div>
          </div>
          {person && <PersonSummary person={person} />}
          {match.similar.length > 0 && (
            <div className="admin-people admin-suggest">
              <span className="admin-label">{person ? "Similar names" : "Did you mean"}</span>
              {match.similar.map((other) => <PersonChip key={other.login} person={other} onPick={setQuery} />)}
            </div>
          )}
          {!query.trim() && issues !== null && <Applicants people={people} onPick={setQuery} />}
          {issues === null ? <div className="issue-loading">Loading issues…</div> : shownIssues.length === 0 ? <div className="issue-empty">Nothing here.</div> : (
            <div className="admin-list">
              {shownIssues.map((issue) => (
                <IssueRow key={issue.number} issue={issue} focus={person?.login ?? null} busy={busy} onAssign={assign} onUnassign={unassign} />
              ))}
            </div>
          )}
        </section>
      )}

      {tab === "pulls" && (
        <section>
          <p className="admin-note">Only pull requests into <code>develop</code> can be merged here. Releases to <code>main</code> stay manual.</p>
          {pulls === null ? <div className="issue-loading">Loading pull requests…</div> : pulls.length === 0 ? <div className="issue-empty">No open pull requests.</div> : (
            <div className="admin-list">
              {pulls.map((pull) => (
                <div className="issue-card admin-row" key={pull.number}>
                  <div className="admin-row-main">
                    <a className="issue-title" href={pull.url} target="_blank" rel="noreferrer"><span className="issue-number">#{pull.number}</span> {pull.title}</a>
                    <div className="admin-meta">
                      {pull.author ?? "unknown"} · {pull.branch} → {pull.base} · updated {ago(pull.updatedAt)}
                      {pull.draft && <span className="issue-pill">draft</span>}
                    </div>
                    <ChecksProgress checks={pull.checks} waitingRuns={pull.waitingRuns.length} />
                    <div className="admin-meta">
                      Reviews: {Object.keys(pull.reviews).length ? Object.entries(pull.reviews).map(([login, state]) => `${login} ${state.toLowerCase().replace("_", " ")}`).join(", ") : "none"}
                    </div>
                    {pull.blocker && <div className="admin-meta admin-blocker">{pull.blocker}</div>}
                  </div>
                  <div className="admin-actions">
                    {pull.waitingRuns.length > 0 && (
                      <button className="btn btn-sm" disabled={busy !== null} onClick={() => pull.waitingRuns.forEach((id) => void approveRun(id))}>Approve workflows ({pull.waitingRuns.length})</button>
                    )}
                    {pull.mergeableState === "behind" && <button className="btn btn-sm" disabled={busy !== null} onClick={() => void updateBranch(pull)}>Update branch</button>}
                    {!Object.values(pull.reviews).includes("APPROVED") && <button className="btn btn-sm" disabled={busy !== null} onClick={() => void approvePull(pull)}>Approve</button>}
                    <button className="btn btn-sm btn-primary" disabled={busy !== null || pull.blocker !== null} title={pull.blocker ?? "Squash-merge"} onClick={() => merge(pull)}>
                      {busy === `merge-${pull.number}` ? "Merging…" : "Merge"}
                    </button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      )}

      {tab === "runs" && (
        <section>
          <p className="admin-note">Workflow runs from forks wait here until a maintainer approves them. Read the pull request&apos;s changes first: approved runs execute its code.</p>
          {runs === null ? <div className="issue-loading">Loading workflows…</div> : runs.length === 0 ? <div className="issue-empty">No workflows waiting.</div> : (
            <div className="admin-list">
              {runs.map((run) => (
                <div className="issue-card admin-row" key={run.id}>
                  <div className="admin-row-main">
                    <a className="issue-title" href={run.url} target="_blank" rel="noreferrer">{run.name}</a>
                    <div className="admin-meta">
                      {run.pull ? <a href={`${REPO_URL}/pull/${run.pull}`} target="_blank" rel="noreferrer">#{run.pull}</a> : <>{run.branch} (no open pull request)</>} · {run.actor ?? "unknown"} · {ago(run.createdAt)}
                    </div>
                  </div>
                  <div className="admin-actions">
                    <button className="btn btn-sm btn-primary" disabled={busy !== null} onClick={() => void approveRun(run.id)}>{busy === `run-${run.id}` ? "Approving…" : "Approve"}</button>
                  </div>
                </div>
              ))}
            </div>
          )}
        </section>
      )}
    </main>
  );
}

function ChecksProgress({ checks, waitingRuns }: { checks: ChecksSummary; waitingRuns: number }) {
  const state = checksState(checks, waitingRuns);
  const done = checksDone(checks);
  const parts = [
    `${checks.passed} passed`,
    checks.skipped ? `${checks.skipped} skipped` : "",
    checks.failed ? `${checks.failed} failed` : "",
    checks.running ? `${checks.running} running` : "",
    checks.queued ? `${checks.queued} queued` : "",
  ].filter(Boolean);
  const width = (count: number) => `${checks.total ? (count / checks.total) * 100 : 0}%`;
  return (
    <div className={`admin-checks admin-checks-${state}`}>
      {checks.total > 0 && (
        <div className="admin-checks-bar" role="progressbar" aria-label="Checks finished" aria-valuemin={0} aria-valuemax={checks.total} aria-valuenow={done}>
          <span className="seg-passed" style={{ width: width(checks.passed) }} />
          <span className="seg-skipped" style={{ width: width(checks.skipped) }} />
          <span className="seg-failed" style={{ width: width(checks.failed) }} />
        </div>
      )}
      <div className="admin-meta">
        {checks.total > 0 ? <><strong>Checks {done} of {checks.total} done</strong> · {parts.join(" · ")}</> : <strong>No checks yet</strong>}
        {state === "waiting-approval" && <span className="admin-bad"> · {checks.total ? "more checks" : "checks"} haven&apos;t started: approve workflows first</span>}
        {state === "running" && <span> · refreshing every 30 s</span>}
      </div>
      {checks.failingRuns.length > 0 && (
        <div className="admin-meta admin-bad">
          Failed:{" "}
          {checks.failingRuns.map((run, index) => (
            <span key={`${run.name}-${index}`}>
              {index > 0 && ", "}
              {run.url ? <a href={run.url} target="_blank" rel="noreferrer">{run.name}</a> : run.name}
            </span>
          ))}
        </div>
      )}
    </div>
  );
}

function PersonChip({ person, onPick }: { person: Person; onPick: (login: string) => void }) {
  return (
    <button className="btn btn-sm admin-chip" onClick={() => onPick(person.login)}>
      {person.login}<span>{person.applied.length}</span>
    </button>
  );
}

function PersonSummary({ person }: { person: Person }) {
  const list = (numbers: number[]) => numbers.map((number) => `#${number}`).join(", ");
  return (
    <div className="admin-person-summary" role="status">
      <a href={`https://github.com/${person.login}`} target="_blank" rel="noreferrer"><strong>{person.login}</strong></a>
      <span>Applied to {person.applied.length}{person.applied.length ? ` (${list(person.applied)})` : ""}</span>
      <span>Assigned {person.assigned.length}{person.assigned.length ? ` (${list(person.assigned)})` : ""}</span>
      {person.commented.length > 0 && <span>Commented on {person.commented.length} ({list(person.commented)})</span>}
    </div>
  );
}

const APPLICANTS_SHOWN = 30;

function Applicants({ people, onPick }: { people: Person[]; onPick: (login: string) => void }) {
  const [showAll, setShowAll] = useState(false);
  const applicants = people.filter((person) => person.applied.length > 0);
  if (applicants.length === 0) return null;
  const shown = showAll ? applicants : applicants.slice(0, APPLICANTS_SHOWN);
  return (
    <div className="admin-people admin-suggest">
      <span className="admin-label">Applicants ({applicants.length})</span>
      {shown.map((person) => <PersonChip key={person.login} person={person} onPick={onPick} />)}
      {applicants.length > shown.length && <button className="btn btn-sm issue-tab" onClick={() => setShowAll(true)}>show all</button>}
    </div>
  );
}

function IssueRow({ issue, focus, busy, onAssign, onUnassign }: {
  issue: AdminIssue;
  focus: string | null;
  busy: string | null;
  onAssign: (issue: AdminIssue, login: string) => Promise<void>;
  onUnassign: (issue: AdminIssue, login: string) => Promise<void>;
}) {
  const [other, setOther] = useState("");
  const [showAll, setShowAll] = useState(false);
  const isFocus = (login: string) => focus !== null && login.toLowerCase() === focus.toLowerCase();
  // The searched person's application comes first, so it is never hidden behind "show all".
  const applications = issue.applications
    .filter((application) => !issue.assignees.includes(application.login))
    .sort((a, b) => Number(isFocus(b.login)) - Number(isFocus(a.login)));
  const shown = showAll ? applications : applications.slice(0, 6);
  const assignButton = (login: string) => (
    <button className="btn btn-sm" disabled={busy !== null} onClick={() => void onAssign(issue, login)}>
      {busy === `assign-${issue.number}-${login}` ? "Assigning…" : "Assign"}
    </button>
  );
  return (
    <div className="issue-card admin-row">
      <div className="admin-row-main">
        <a className="issue-title" href={issue.url} target="_blank" rel="noreferrer"><span className="issue-number">#{issue.number}</span> {issue.title}</a>
        <div className="admin-meta">
          {isWave(issue) ? <span className="issue-pill wave">Stellar Wave</span> : <span className="issue-pill">no Wave label</span>} updated {ago(issue.updatedAt)}
        </div>
        <div className="admin-people">
          <span className="admin-label">Assigned</span>
          {issue.assignees.length === 0 && <span className="admin-meta">nobody</span>}
          {issue.assignees.map((login) => (
            <span className={`admin-person${isFocus(login) ? " admin-focus" : ""}`} key={login}>
              <a href={`https://github.com/${login}`} target="_blank" rel="noreferrer">{login}</a>
              <button className="admin-x" aria-label={`Unassign ${login}`} disabled={busy !== null} onClick={() => void onUnassign(issue, login)}>×</button>
            </span>
          ))}
        </div>
        <div className="admin-label">Applied on Drips ({applications.length})</div>
        {applications.length === 0 && <span className="admin-meta">No applications yet.</span>}
        {shown.length > 0 && (
          <div className="admin-applications">
            {shown.map((application) => (
              <div className={`admin-application${isFocus(application.login) ? " admin-focus" : ""}`} key={application.login}>
                <div>
                  <a href={`https://github.com/${application.login}`} target="_blank" rel="noreferrer"><strong>{application.login}</strong></a>
                  <span className="admin-meta"> · {ago(application.appliedAt)}</span>
                  {application.message && <p>{application.message}</p>}
                </div>
                {assignButton(application.login)}
              </div>
            ))}
            {applications.length > shown.length && (
              <button className="btn btn-sm issue-tab" onClick={() => setShowAll(true)}>show all {applications.length}</button>
            )}
          </div>
        )}
        {issue.commented.length > 0 && (
          <div className="admin-meta">Commented without a Drips application: {issue.commented.join(", ")}</div>
        )}
      </div>
      <form className="admin-actions" onSubmit={(event) => { event.preventDefault(); if (other.trim()) void onAssign(issue, other.trim()).then(() => setOther("")); }}>
        <input className="input admin-other" placeholder="GitHub username" value={other} onChange={(event) => setOther(event.target.value)} />
        <button className="btn btn-sm" type="submit" disabled={busy !== null || !other.trim()}>Assign</button>
      </form>
    </div>
  );
}
