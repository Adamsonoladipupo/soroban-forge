import { REPO, errorResponse, github, guard } from "../../../../../admin/server";

type Context = { params: Promise<{ number: string }> };

const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})$/;

async function change(request: Request, context: Context, method: "POST" | "DELETE") {
  const refused = await guard(request, { write: true });
  if (refused) return refused;
  const { number } = await context.params;
  const body = (await request.json().catch(() => ({}))) as { login?: unknown };
  const login = typeof body.login === "string" ? body.login.trim() : "";
  if (!/^\d+$/.test(number) || !LOGIN.test(login)) return Response.json({ error: "Invalid issue or GitHub username" }, { status: 400 });

  try {
    const issue = await github<{ state: string; pull_request?: unknown }>(`/repos/${REPO}/issues/${number}`);
    if (issue.pull_request) return Response.json({ error: "That number is a pull request, not an issue" }, { status: 400 });
    if (method === "POST" && issue.state !== "open") {
      return Response.json({ error: "This issue is already closed. Assigning now would not count on Drips." }, { status: 409 });
    }
    const updated = await github<{ assignees: Array<{ login: string }> }>(`/repos/${REPO}/issues/${number}/assignees`, {
      method,
      body: { assignees: [login] },
    });
    const assignees = updated.assignees.map((assignee) => assignee.login);
    const present = assignees.some((name) => name.toLowerCase() === login.toLowerCase());
    if (method === "POST" && !present) {
      return Response.json({ error: `GitHub did not accept ${login}. They must comment on the issue first.` }, { status: 422 });
    }
    return Response.json({ assignees });
  } catch (error) {
    return errorResponse(error);
  }
}

export async function POST(request: Request, context: Context) {
  return change(request, context, "POST");
}

export async function DELETE(request: Request, context: Context) {
  return change(request, context, "DELETE");
}
