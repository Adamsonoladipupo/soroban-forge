"use client";

import { useEffect, useMemo, useState } from "react";
import type { WaveIssue, WaveReport } from "../api/waves/route";
import type { MergedCampaign, MergedWave } from "./merged";

type Data = {
  budget: number;
  complexityPoints: Record<string, number>;
  waves: WaveReport[];
  merged: MergedWave[] | null;
  campaign: MergedCampaign | null;
  mergedError: string | null;
  fetchedAt: string;
  error?: string;
};

const number = (value: number) => value.toLocaleString("en-US");

function dates(wave: WaveReport) {
  if (!wave.start || !wave.end) return "Not announced yet";
  const format = (iso: string) =>
    new Date(iso).toLocaleString("en-GB", { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit", timeZone: "UTC" });
  return `${format(wave.start)} – ${format(wave.end)} UTC`;
}

export default function WaveBudget() {
  const [data, setData] = useState<Data | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [selected, setSelected] = useState<number | null>(null);

  useEffect(() => {
    let active = true;
    fetch("/api/waves", { cache: "no-store" })
      .then(async (response) => {
        const body = (await response.json()) as Data;
        if (!response.ok || body.error) throw new Error(body.error ?? `Server returned ${response.status}`);
        return body;
      })
      .then((body) => {
        if (!active) return;
        setData(body);
        // ?wave=N picks a Wave; otherwise the newest one, announced or not.
        const asked = Number(new URLSearchParams(window.location.search).get("wave"));
        const known = body.waves.some((w) => w.number === asked);
        setSelected(known ? asked : body.waves.at(-1)?.number ?? null);
      })
      .catch((cause) => active && setError(cause instanceof Error ? cause.message : String(cause)));
    return () => {
      active = false;
    };
  }, []);

  const wave = data?.waves.find((w) => w.number === selected) ?? null;

  const summary = useMemo(() => {
    if (!data || !wave) return null;
    const used = wave.issues.reduce((sum, issue) => sum + issue.points, 0);
    const planned = wave.planned.reduce((sum, issue) => sum + issue.points, 0);
    const remaining = Math.max(0, data.budget - used - planned);
    const people = new Map<string, { issues: number; points: number; closed: number }>();
    for (const issue of wave.issues) {
      const entry = people.get(issue.assignee) ?? { issues: 0, points: 0, closed: 0 };
      entry.issues += 1;
      entry.points += issue.points;
      if (issue.closed) entry.closed += 1;
      people.set(issue.assignee, entry);
    }
    const contributors = [...people.entries()]
      .map(([name, entry]) => ({ name, ...entry }))
      .sort((a, b) => b.points - a.points || a.name.localeCompare(b.name));
    return { used, planned, remaining, contributors };
  }, [data, wave]);

  return (
    <section className="wave">
      <div className="wave-head">
        <div>
          <h2>Stellar Wave budget</h2>
          <p>
            Points per Wave, from GitHub, for the points of each issue&apos;s complexity label. An issue is
            assigned when someone was assigned to it during the Wave; until then, an open issue with the
            Stellar Wave label is held back from the budget as labelled, not assigned.
          </p>
        </div>
        {data && (
          <label className="wave-select">
            <span>Wave</span>
            <select value={selected ?? ""} onChange={(event) => setSelected(Number(event.target.value))}>
              {[...data.waves].reverse().map((w) => (
                <option key={w.number} value={w.number}>
                  Wave {w.number}{w.start ? "" : " (not announced)"}
                </option>
              ))}
            </select>
          </label>
        )}
      </div>

      {error && <p className="wave-note">{error}</p>}
      {!data && !error && <p className="wave-note">Loading Wave data…</p>}

      {data && wave && summary && (
        <>
          <p className="wave-dates">{dates(wave)}</p>
          <dl className="wave-figures">
            <div><dt>Budget</dt><dd>{number(data.budget)}</dd></div>
            <div><dt>Assigned</dt><dd>{number(summary.used)}<small>{wave.issues.length} issues</small></dd></div>
            <div><dt>Labelled, not assigned</dt><dd>{number(summary.planned)}<small>{wave.planned.length} issues</small></dd></div>
            <div><dt>Remaining</dt><dd>{number(summary.remaining)}</dd></div>
            <div>
              <dt>Room for</dt>
              <dd>
                {number(Math.floor(summary.remaining / 200))}
                <small>
                  high · or {number(Math.floor(summary.remaining / 150))} medium · or{" "}
                  {number(Math.floor(summary.remaining / 100))} trivial
                </small>
              </dd>
            </div>
          </dl>
          <div className="wave-bar" aria-hidden="true">
            <i style={{ width: `${Math.min(100, (summary.used / data.budget) * 100)}%` }} />
            <i className="wave-bar-planned" style={{ width: `${Math.min(100, (summary.planned / data.budget) * 100)}%` }} />
          </div>

          {wave.start ? (
            summary.contributors.length > 0 ? (
              <div className="table-wrap">
                <table className="table">
                  <thead>
                    <tr><th>Contributor</th><th>Issues</th><th>Closed</th><th>Points</th></tr>
                  </thead>
                  <tbody>
                    {summary.contributors.map((person) => (
                      <tr key={person.name}>
                        <td><a href={`https://github.com/${person.name}`}>{person.name}</a></td>
                        <td>{person.issues}</td>
                        <td>{person.closed}</td>
                        <td>{number(person.points)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p className="wave-note">No issues were assigned during this Wave.</p>
            )
          ) : (
            <p className="wave-note">
              Drips has not announced Wave {wave.number}. Add its dates in <code>src/app/issues/waves.ts</code> when it
              is, and this panel starts counting.
            </p>
          )}

          {wave.unlabelled.length > 0 && <Unlabelled issues={wave.unlabelled} />}

          {wave.start && (
            data.mergedError ? (
              <p className="wave-note">Merged pull requests could not be loaded: {data.mergedError}</p>
            ) : (
              data.merged && data.campaign && (
                <Merged wave={data.merged.find((w) => w.number === wave.number) ?? null} all={data.merged} campaign={data.campaign} onPick={setSelected} />
              )
            )
          )}

          <p className="wave-note">
            Worked out from GitHub labels and assignments, not read from Drips: it matches Drips only if the
            labels match what Drips approved. Updated {new Date(data.fetchedAt).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}.
          </p>
        </>
      )}
    </section>
  );
}

function Unlabelled({ issues }: { issues: WaveIssue[] }) {
  return (
    <details className="wave-unlabelled">
      <summary>
        {issues.length} issue{issues.length === 1 ? " was" : "s were"} assigned without a complexity label and count 0 points
      </summary>
      <ul>
        {issues.map((issue) => (
          <li key={issue.number}>
            <a href={issue.url}>#{issue.number}</a> {issue.title} <span>· {issue.assignee}</span>
          </li>
        ))}
      </ul>
    </details>
  );
}

const shortDate = (iso: string) => new Date(iso).toLocaleDateString("en-GB", { day: "numeric", month: "short", timeZone: "UTC" });

function Merged({ wave, all, campaign, onPick }: { wave: MergedWave | null; all: MergedWave[]; campaign: MergedCampaign; onPick: (wave: number) => void }) {
  const counted = all.filter((w) => w.pulls.length > 0);
  return (
    <div className="wave-merged">
      <h3>Merged this Wave</h3>
      <p className="wave-note">
        Contributor pull requests merged during the Wave, into any branch. Points are those of the issues each one
        closed, read from GitHub&apos;s &ldquo;Closes #&rdquo; links: a pull request without one counts 0 here,
        though Drips may still have credited it. Maintainer and bot pull requests are left out.
      </p>
      {!wave || wave.pulls.length === 0 ? (
        <p className="wave-note">No contributor pull requests were merged during this Wave.</p>
      ) : (
        <>
          <dl className="wave-figures">
            <div><dt>Merged</dt><dd>{number(wave.pulls.length)}<small>pull requests</small></dd></div>
            <div><dt>Points delivered</dt><dd>{number(wave.points)}</dd></div>
            <div><dt>Contributors</dt><dd>{number(wave.contributors.length)}</dd></div>
            {wave.unlinked > 0 && <div><dt>No &ldquo;Closes #&rdquo; link</dt><dd>{number(wave.unlinked)}<small>points unknown, counted as 0</small></dd></div>}
          </dl>
          <div className="table-wrap">
            <table className="table">
              <thead><tr><th>Contributor</th><th>Merged</th><th>Points</th></tr></thead>
              <tbody>
                {wave.contributors.map((person) => (
                  <tr key={person.login}>
                    <td><a href={`https://github.com/${person.login}`}>{person.login}</a></td>
                    <td>{person.pulls}</td>
                    <td>{number(person.points)}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <details className="wave-unlabelled">
            <summary>The {wave.pulls.length} merged pull request{wave.pulls.length === 1 ? "" : "s"}</summary>
            <ul>
              {wave.pulls.map((pull) => (
                <li key={pull.number}>
                  <a href={pull.url}>#{pull.number}</a> {pull.title} <span>· {pull.author} · {shortDate(pull.mergedAt)} · </span>
                  {pull.issues.length > 0 ? (
                    <span>
                      closes{" "}
                      {pull.issues.map((issue, index) => (
                        <span key={issue.number}>{index > 0 && ", "}<a href={issue.url}>#{issue.number}</a> ({issue.points})</span>
                      ))}
                    </span>
                  ) : (
                    <strong>no &ldquo;Closes #&rdquo; link</strong>
                  )}
                </li>
              ))}
            </ul>
          </details>
        </>
      )}

      <h3>All Waves</h3>
      {counted.length === 0 ? (
        <p className="wave-note">No contributor pull requests merged in any Wave yet.</p>
      ) : (
        <div className="table-wrap">
          <table className="table">
            <thead><tr><th>Wave</th><th>Merged</th><th>Points</th><th>Contributors</th></tr></thead>
            <tbody>
              {counted.map((w) => (
                <tr key={w.number}>
                  <td><button type="button" className="wave-link" onClick={() => onPick(w.number)}>Wave {w.number}</button></td>
                  <td>{number(w.pulls.length)}</td>
                  <td>{number(w.points)}</td>
                  <td>{number(w.contributors.length)}</td>
                </tr>
              ))}
              <tr className="wave-total">
                <td>Total</td>
                <td>{number(campaign.pulls)}</td>
                <td>{number(campaign.points)}</td>
                <td>{number(campaign.contributors)}</td>
              </tr>
            </tbody>
          </table>
        </div>
      )}
    </div>
  );
}
