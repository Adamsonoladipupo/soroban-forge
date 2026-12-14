import { createHmac, randomBytes, scryptSync, timingSafeEqual } from "node:crypto";

export const SESSION_COOKIE = "sf_admin";
export const SESSION_SECONDS = 12 * 60 * 60;
export const MAX_FAILURES = 5;
export const LOCK_SECONDS = 15 * 60;

const KEY_LENGTH = 32;

// Stored as "scrypt:<salt>:<hash>", both base64url. Made by scripts/hash-admin-password.mjs.
export function hashPassword(password: string, salt = randomBytes(16)): string {
  const hash = scryptSync(password, salt, KEY_LENGTH);
  return `scrypt:${salt.toString("base64url")}:${hash.toString("base64url")}`;
}

export function verifyPassword(password: string, stored: string): boolean {
  const [scheme, salt, hash] = stored.trim().split(":");
  if (scheme !== "scrypt" || !salt || !hash) return false;
  const expected = Buffer.from(hash, "base64url");
  if (expected.length !== KEY_LENGTH) return false;
  const actual = scryptSync(password, Buffer.from(salt, "base64url"), KEY_LENGTH);
  return timingSafeEqual(actual, expected);
}

function sign(payload: string, secret: string): string {
  return createHmac("sha256", secret).update(payload).digest("base64url");
}

export function createSession(secret: string, nowSeconds: number): string {
  const expires = String(nowSeconds + SESSION_SECONDS);
  return `${expires}.${sign(expires, secret)}`;
}

export function isValidSession(value: string | undefined, secret: string, nowSeconds: number): boolean {
  if (!value) return false;
  const [expires, signature] = value.split(".");
  if (!expires || !signature || !/^\d+$/.test(expires)) return false;
  const expected = Buffer.from(sign(expires, secret));
  const given = Buffer.from(signature);
  if (given.length !== expected.length || !timingSafeEqual(given, expected)) return false;
  return Number(expires) > nowSeconds;
}

// Only requests from the site's own pages may change anything.
export function isSameOrigin(origin: string | null, host: string | null): boolean {
  if (!origin || !host) return false;
  try {
    return new URL(origin).host === host;
  } catch {
    return false;
  }
}

type Attempts = { failures: number; lockedUntil: number };

// Kept in memory, so each server instance counts on its own. Together with the
// slow password hash this is enough to make guessing impractical.
export class LoginLimiter {
  private readonly attempts = new Map<string, Attempts>();

  secondsLocked(key: string, nowSeconds: number): number {
    const entry = this.attempts.get(key);
    if (!entry || entry.lockedUntil <= nowSeconds) return 0;
    return entry.lockedUntil - nowSeconds;
  }

  failed(key: string, nowSeconds: number): void {
    const entry = this.attempts.get(key) ?? { failures: 0, lockedUntil: 0 };
    if (entry.lockedUntil && entry.lockedUntil <= nowSeconds) entry.failures = 0;
    entry.failures += 1;
    entry.lockedUntil = entry.failures >= MAX_FAILURES ? nowSeconds + LOCK_SECONDS : 0;
    this.attempts.set(key, entry);
  }

  succeeded(key: string): void {
    this.attempts.delete(key);
  }
}
