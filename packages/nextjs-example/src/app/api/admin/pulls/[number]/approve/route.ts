import { REPO, errorResponse, github, guard } from "../../../../../admin/server";

type Context = { params: Promise<{ number: string }> };

export async function POST(request: Request, context: Context) {
  const refused = await guard(request, { write: true });
  if (refused) return refused;
  const { number } = await context.params;
  if (!/^\d+$/.test(number)) return Response.json({ error: "Invalid pull request" }, { status: 400 });
  try {
    await github(`/repos/${REPO}/pulls/${number}/reviews`, { method: "POST", body: { event: "APPROVE" } });
    return Response.json({ ok: true });
  } catch (error) {
    return errorResponse(error);
  }
}
