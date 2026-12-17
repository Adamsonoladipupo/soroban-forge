// Contributor pull requests merged during each Stellar Wave, and the points of
// the issues they closed. Pure functions: /api/waves fetches the pull requests
// and passes them in, so this can be tested without GitHub.

export type ClosedIssue = { number: number; title: string; url: string; points: number };

export type PullInput = {
  number: number;
  title: string;
  url: string;
  mergedAt: string;
  author: string | null;
  authorIsBot: boolean;
  issues: ClosedIssue[];
};

export type MergedPull = PullInput & { author: string; points: number };

export type MergedContributor = { login: string; pulls: number; points: number };

export type MergedWave = {
  number: number;
  pulls: MergedPull[];
  points: number;
  contributors: MergedContributor[];
  // Merged pull requests that closed no issue worth points, so earn none.
  unlinked: number;
};

export type MergedCampaign = { pulls: number; points: number; contributors: number };

type WaveDates = { number: number; start: string | null; end: string | null };

// Bots and the maintainers' own pull requests are not contributor work.
export function isContributorPull(pull: PullInput, maintainers: string[]): pull is PullInput & { author: string } {
  if (!pull.author || pull.authorIsBot) return false;
  const login = pull.author.toLowerCase();
  return !login.endsWith("[bot]") && !maintainers.some((name) => name.toLowerCase() === login);
}

export function mergedByWave(pulls: PullInput[], waves: WaveDates[], maintainers: string[]): MergedWave[] {
  const contributorPulls = pulls.filter((pull) => isContributorPull(pull, maintainers));
  return waves.map((wave) => {
    if (!wave.start || !wave.end) return { number: wave.number, pulls: [], points: 0, contributors: [], unlinked: 0 };
    const start = Date.parse(wave.start);
    const end = Date.parse(wave.end);
    const inWave: MergedPull[] = contributorPulls
      .filter((pull) => {
        const merged = Date.parse(pull.mergedAt);
        return merged >= start && merged < end;
      })
      .map((pull) => ({ ...pull, author: pull.author as string, points: pull.issues.reduce((sum, issue) => sum + issue.points, 0) }))
      .sort((a, b) => Date.parse(b.mergedAt) - Date.parse(a.mergedAt));

    const people = new Map<string, MergedContributor>();
    for (const pull of inWave) {
      const key = pull.author.toLowerCase();
      const entry = people.get(key) ?? { login: pull.author, pulls: 0, points: 0 };
      entry.pulls += 1;
      entry.points += pull.points;
      people.set(key, entry);
    }
    return {
      number: wave.number,
      pulls: inWave,
      points: inWave.reduce((sum, pull) => sum + pull.points, 0),
      contributors: [...people.values()].sort((a, b) => b.points - a.points || b.pulls - a.pulls || a.login.localeCompare(b.login)),
      unlinked: inWave.filter((pull) => pull.points === 0).length,
    };
  });
}

// Totals across every announced Wave; a person is counted once however many Waves they merged in.
export function campaignTotals(waves: MergedWave[]): MergedCampaign {
  const people = new Set<string>();
  let pulls = 0;
  let points = 0;
  for (const wave of waves) {
    pulls += wave.pulls.length;
    points += wave.points;
    for (const person of wave.contributors) people.add(person.login.toLowerCase());
  }
  return { pulls, points, contributors: people.size };
}
