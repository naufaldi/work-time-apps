/** Who an access token belongs to, as Clerk says. */
export type Verdict =
  { ok: true; accountId: string } | { ok: false; status: 401 | 503; reason: string };

export type Verifier = (accessToken: string) => Promise<Verdict>;

/**
 * Verifies a Clerk OAuth access token through Clerk's Backend API
 * (POST /oauth_applications/access_tokens/verify), so a revoked token fails on the next
 * request. The secret key lives only in this service's environment.
 */
export function clerkVerifier(options: {
  apiUrl: string;
  secretKey: string;
  clientId?: string;
  fetch?: typeof fetch;
}): Verifier {
  const doFetch = options.fetch ?? fetch;
  const endpoint = `${options.apiUrl.replace(/\/+$/, "")}/oauth_applications/access_tokens/verify`;
  return async (accessToken) => {
    let res: Response;
    try {
      res = await doFetch(endpoint, {
        method: "POST",
        redirect: "manual",
        headers: {
          authorization: `Bearer ${options.secretKey}`,
          "content-type": "application/json",
        },
        body: JSON.stringify({ access_token: accessToken }),
        signal: AbortSignal.timeout(10_000),
      });
    } catch {
      return { ok: false, status: 503, reason: "Clerk unreachable" };
    }
    if (res.status >= 500 || res.status === 429) {
      return { ok: false, status: 503, reason: `Clerk answered ${res.status}` };
    }
    if (!res.ok) return { ok: false, status: 401, reason: "token not accepted" };
    const body = (await res.json().catch(() => null)) as {
      subject?: unknown;
      client_id?: unknown;
      revoked?: unknown;
      expired?: unknown;
    } | null;
    if (!body || typeof body.subject !== "string" || !/^user_[\w-]+$/.test(body.subject)) {
      return { ok: false, status: 401, reason: "no subject" };
    }
    if (options.clientId !== undefined && body.client_id !== options.clientId) {
      return { ok: false, status: 401, reason: "wrong OAuth application" };
    }
    if (body.revoked !== false || body.expired !== false) {
      return { ok: false, status: 401, reason: "token revoked or expired" };
    }
    return { ok: true, accountId: body.subject };
  };
}
