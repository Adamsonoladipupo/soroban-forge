import { MERGE_BASE } from "../../../../../admin/logic";
import { REPO, errorResponse, github, guard } from "../../../../../admin/server";

type Context = { params: Promise<{ number: string }> };

export async function POST(request: Request, context: Context) {
  const refused = await guard(request, { write: true });
  if (refused) return refused;
  const { number } = await context.params;
  if (!/^\d+$/.test(number)) return Response.json({ error: "Invalid pull request" }, { status: 400 });
  const body = (await request.json().catch(() => ({}))) as { sha?: unknown };
  try {
    const pull = await github<{ title: string; state: string; base: { ref: string }; head: { sha: string } }>(`/repos/${REPO}/pulls/${number}`);
    if (pull.state !== "open") return Response.json({ error: "This pull request is no longer open" }, { status: 409 });
    if (pull.base.ref !== MERGE_BASE) return Response.json({ error: `Only pull requests into ${MERGE_BASE} can be merged here` }, { status: 403 });
    if (body.sha !== pull.head.sha) return Response.json({ error: "New commits were pushed since you loaded the page. Refresh and check again." }, { status: 409 });
    const result = await github<{ sha: string }>(`/repos/${REPO}/pulls/${number}/merge`, {
      method: "PUT",
      body: { merge_method: "squash", sha: pull.head.sha, commit_title: `${pull.title} (#${number})` },
    });
    return Response.json({ ok: true, sha: result.sha });
  } catch (error) {
    return errorResponse(error);
  }
}
