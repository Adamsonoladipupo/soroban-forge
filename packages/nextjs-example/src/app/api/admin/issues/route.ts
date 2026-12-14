import { errorResponse, guard, loadIssues } from "../../../admin/server";

export async function GET(request: Request) {
  const refused = await guard(request, { write: false });
  if (refused) return refused;
  try {
    return Response.json({ issues: await loadIssues() });
  } catch (error) {
    return errorResponse(error);
  }
}
