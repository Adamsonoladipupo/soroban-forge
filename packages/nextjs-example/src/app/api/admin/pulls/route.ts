import { errorResponse, guard, loadPulls } from "../../../admin/server";

export async function GET(request: Request) {
  const refused = await guard(request, { write: false });
  if (refused) return refused;
  try {
    return Response.json(await loadPulls());
  } catch (error) {
    return errorResponse(error);
  }
}
