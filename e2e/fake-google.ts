/** A local stand-in for Google's OAuth and Calendar API endpoints, for the real-flow check only. */
import { createHash, randomBytes } from "node:crypto";

const b64url = (b: Buffer | string) => Buffer.from(b).toString("base64url");
const READ_SCOPE = "https://www.googleapis.com/auth/calendar.events.owned.readonly";

export function startFakeGoogle(port = 4556) {
  const base = `http://127.0.0.1:${port}`;
  const codes = new Map<string, { challenge: string; nonce: string; redirect: string }>();
  let release: (() => void) | null = null;
  const fake = {
    base,
    email: "ana.work@example.com",
    sub: "g_1001",
    deny: false,
    holdAuth: false,
    scope: `openid email ${READ_SCOPE}`,
    revokedGrant: false,
    revokeFails: false,
    offline: false,
    holdEvents: false,
    heldRequests: 0,
    events: [] as unknown[],
    access: "",
    refreshTokens: [] as string[],
    authorizeScopes: [] as string[],
    log: [] as string[],
    revoked: [] as string[],
    releaseEvents: () => {
      fake.holdEvents = false;
      release?.();
      release = null;
    },
    stop: () => server.stop(true),
  };
  const json = (body: unknown, status = 200) => Response.json(body, { status });
  const server = Bun.serve({
    port,
    hostname: "127.0.0.1",
    async fetch(req) {
      const url = new URL(req.url);
      fake.log.push(`${req.method} ${url.pathname}`);
      if (url.pathname === "/o/oauth2/v2/auth") {
        const q = url.searchParams;
        fake.authorizeScopes.push(q.get("scope") ?? "");
        if (fake.holdAuth)
          return new Response("<h1>Google consent (held)</h1>", {
            headers: { "content-type": "text/html" },
          });
        const redirect = q.get("redirect_uri") ?? "";
        const state = encodeURIComponent(q.get("state") ?? "");
        if (fake.deny)
          return Response.redirect(`${redirect}?error=access_denied&state=${state}`, 302);
        const code = randomBytes(12).toString("hex");
        codes.set(code, {
          challenge: q.get("code_challenge") ?? "",
          nonce: q.get("nonce") ?? "",
          redirect,
        });
        return Response.redirect(`${redirect}?code=${code}&state=${state}`, 302);
      }
      if (url.pathname === "/token" && req.method === "POST") {
        const f = new URLSearchParams(await req.text());
        if (f.get("grant_type") === "refresh_token") {
          if (fake.offline) return new Response("unavailable", { status: 503 });
          if (fake.revokedGrant) return json({ error: "invalid_grant" }, 400);
          fake.access = `ya29.${randomBytes(6).toString("hex")}`;
          return json({ access_token: fake.access, expires_in: 3599, scope: fake.scope });
        }
        const c = codes.get(f.get("code") ?? "");
        codes.delete(f.get("code") ?? "");
        const verifier = f.get("code_verifier") ?? "";
        if (
          !c ||
          b64url(createHash("sha256").update(verifier).digest()) !== c.challenge ||
          f.get("redirect_uri") !== c.redirect
        )
          return json({ error: "invalid_grant" }, 400);
        fake.revokedGrant = false;
        fake.access = `ya29.${randomBytes(6).toString("hex")}`;
        const refresh = `1//${randomBytes(6).toString("hex")}`;
        fake.refreshTokens.push(refresh);
        const claims = {
          iss: base,
          sub: fake.sub,
          aud: f.get("client_id"),
          exp: Math.floor(Date.now() / 1000) + 86_400 * 3650,
          nonce: c.nonce,
          email: fake.email,
        };
        return json({
          access_token: fake.access,
          refresh_token: refresh,
          expires_in: 3599 * 1000,
          scope: fake.scope,
          id_token: `e30.${b64url(JSON.stringify(claims))}.sig`,
        });
      }
      if (url.pathname === "/revoke" && req.method === "POST") {
        if (fake.revokeFails) return new Response("unavailable", { status: 503 });
        fake.revoked.push(new URLSearchParams(await req.text()).get("token") ?? "");
        return new Response(null, { status: 200 });
      }
      if (url.pathname === "/calendar/v3/calendars/primary/events") {
        if (fake.holdEvents) {
          fake.heldRequests += 1;
          await new Promise<void>((r) => {
            release = r;
          });
        }
        if (fake.offline) return new Response("unavailable", { status: 503 });
        const bearer = (req.headers.get("authorization") ?? "").replace("Bearer ", "");
        if (fake.revokedGrant || bearer !== fake.access) return json({ error: { code: 401 } }, 401);
        return json({ items: fake.events });
      }
      return new Response("not found", { status: 404 });
    },
  });
  return fake;
}
