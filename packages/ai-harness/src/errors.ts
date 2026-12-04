import type { HarnessError } from "./types";

function headerValue(headers: unknown, name: string): string | undefined {
  if (!headers || typeof headers !== "object") return undefined;
  for (const [k, v] of Object.entries(headers as Record<string, unknown>)) {
    if (k.toLowerCase() === name && typeof v === "string") return v;
  }
  return undefined;
}

/** Milliseconds from `retry-after-ms` or `retry-after` (seconds). HTTP dates are ignored. */
export function retryAfterMs(headers: unknown): number | null {
  const ms = Number(headerValue(headers, "retry-after-ms"));
  if (Number.isFinite(ms) && ms >= 0 && headerValue(headers, "retry-after-ms") !== undefined) return Math.round(ms);
  const s = Number(headerValue(headers, "retry-after"));
  if (Number.isFinite(s) && s >= 0 && headerValue(headers, "retry-after") !== undefined) return Math.round(s * 1000);
  return null;
}

const QUOTA = /subscription_sharing|insufficient_quota|usage[_ ]limit|quota|credit balance|billing/i;

/** Redacts anything that looks like a credential before it can reach a message. */
export function scrub(text: string): string {
  return text
    .replace(/(sk-[A-Za-z0-9_-]{6})[A-Za-z0-9_-]*/g, "$1...")
    .replace(/(Bearer\s+)[A-Za-z0-9._~+/=-]+/gi, "$1...")
    .slice(0, 500);
}

export function fail(
  kind: HarnessError["kind"],
  message: string,
  status: number | null = null,
  retry_after_ms: number | null = null,
): { ok: false; error: HarnessError } {
  return { ok: false, error: { kind, message: scrub(message), status, retry_after_ms } };
}

/** Maps anything thrown by the AI SDK or fetch to a harness error. */
export function mapThrown(e: unknown): { ok: false; error: HarnessError } {
  const err = e as {
    name?: string;
    message?: string;
    statusCode?: number;
    responseHeaders?: unknown;
    responseBody?: string;
    cause?: unknown;
  };
  const message = String(err?.message ?? e);
  const status = typeof err?.statusCode === "number" ? err.statusCode : null;
  if (status !== null) {
    const body = String(err.responseBody ?? "") + " " + message;
    if (QUOTA.test(body) && status !== 401) return fail("quota_exceeded", message, status);
    if (status === 401 || status === 403) return fail("auth", message, status);
    if (status === 429) return fail("rate_limited", message, status, retryAfterMs(err.responseHeaders));
    if (status === 408 || status >= 500) return fail("unavailable", message, status, retryAfterMs(err.responseHeaders));
    return fail("invalid_response", message, status);
  }
  if (err?.name === "AbortError" || err?.name === "TimeoutError") return fail("network", "request timed out");
  if (err?.name === "RetryError" && err.cause) return mapThrown(err.cause);
  return fail("network", message);
}
