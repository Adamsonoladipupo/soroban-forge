import { REPO, errorResponse, github, guard } from "../../../../../admin/server";

type Context = { params: Promise<{ id: string }> };

export async function POST(request: Request, context: Context) {
  const refused = await guard(request, { write: true });
  if (refused) return refused;
  const { id } = await context.params;
  if (!/^\d+$/.test(id)) return Response.json({ error: "Invalid workflow run" }, { status: 400 });
  try {
    await github(`/repos/${REPO}/actions/runs/${id}/approve`, { method: "POST" });
    return Response.json({ ok: true });
  } catch (error) {
    return errorResponse(error);
  }
}
