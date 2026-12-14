import { cookies } from "next/headers";
import { adminConfig, clientKey, limiter, nowSeconds } from "../../../admin/server";
import { SESSION_COOKIE, SESSION_SECONDS, createSession, isSameOrigin, verifyPassword } from "../../../admin/session";

export async function POST(request: Request) {
  const config = adminConfig();
  if (!config) return Response.json({ error: "The admin area is not set up on this server" }, { status: 503 });
  if (!isSameOrigin(request.headers.get("origin"), request.headers.get("host"))) {
    return Response.json({ error: "Request refused" }, { status: 403 });
  }

  const key = clientKey(request);
  const locked = limiter.secondsLocked(key, nowSeconds());
  if (locked > 0) {
    return Response.json({ error: `Too many wrong passwords. Try again in ${Math.ceil(locked / 60)} minutes.` }, { status: 429 });
  }

  const body = (await request.json().catch(() => ({}))) as { password?: unknown };
  const password = typeof body.password === "string" ? body.password : "";
  if (!password || password.length > 256 || !verifyPassword(password, config.passwordHash)) {
    limiter.failed(key, nowSeconds());
    return Response.json({ error: "Wrong password" }, { status: 401 });
  }

  limiter.succeeded(key);
  (await cookies()).set(SESSION_COOKIE, createSession(config.sessionSecret, nowSeconds()), {
    httpOnly: true,
    secure: process.env.NODE_ENV === "production",
    sameSite: "strict",
    path: "/",
    maxAge: SESSION_SECONDS,
  });
  return Response.json({ ok: true });
}
