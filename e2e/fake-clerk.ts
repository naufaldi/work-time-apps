/**
 * A local stand-in for Clerk, for tests only: the OAuth/OIDC endpoints the desktop uses, the
 * Backend API token check the sync service uses, and a few test controls.
 */
import { createHash, randomBytes } from "node:crypto";

const b64url = (b: Buffer | string) => Buffer.from(b).toString("base64url");

export interface FakeUser {
  sub: string;
  email: string;
}

interface Grant {
  user: FakeUser;
  revoked: boolean;
}

export function startFakeClerk(port = 4555) {
  // Port 0 asks the system for a free port; the issuer then names the port the server got.
  let issuer = `http://127.0.0.1:${port}`;
  const codes = new Map<
    string,
    { challenge: string; nonce: string; redirect: string; user: FakeUser }
  >();
  /** access token -> user and whether Clerk still accepts it */
  const access = new Map<string, Grant>();
  /** refresh token -> grant */
  const refresh = new Map<string, Grant>();
  const fake = {
    issuer,
    /** Backend API base for the sync service. */
    apiUrl: `${issuer}/v1`,
    secret: `sk_test_${randomBytes(12).toString("hex")}`,
    hold: false,
    exchanges: 0,
    refreshes: 0,
    revoked: [] as string[],
    /** Who the hosted page signs in next. */
    user: { sub: "user_ana", email: "ana@example.com" } as FakeUser,
    accessToken: "",
    refreshToken: "",
    stop: () => server.stop(true),
    /** Issues a token pair for a user, as a finished sign-in would. */
    mint(user: FakeUser) {
      const grant = { user, revoked: false };
      const at = `at_${randomBytes(8).toString("hex")}`;
      const rt = `rt_${randomBytes(8).toString("hex")}`;
      access.set(at, grant);
      refresh.set(rt, grant);
      fake.accessToken = at;
      fake.refreshToken = rt;
      return { access_token: at, refresh_token: rt };
    },
    /** Makes Clerk reject an access token, as when it expires. */
    expire(token: string) {
      const g = access.get(token);
      if (g) access.set(token, { ...g, revoked: true });
    },
    /** Revokes a refresh token, as at sign-out or from the dashboard. */
    revoke(token: string) {
      const g = refresh.get(token);
      if (g) g.revoked = true;
    },
  };
  const json = (body: unknown, status = 200) => Response.json(body, { status });
  const bearer = (req: Request) => (req.headers.get("authorization") ?? "").replace(/^Bearer /, "");
  const server = Bun.serve({
    port,
    hostname: "127.0.0.1",
    async fetch(req) {
      const url = new URL(req.url);
      if (url.pathname === "/.well-known/openid-configuration") {
        return json({
          issuer,
          authorization_endpoint: `${issuer}/oauth/authorize`,
          token_endpoint: `${issuer}/oauth/token`,
          userinfo_endpoint: `${issuer}/oauth/userinfo`,
          revocation_endpoint: `${issuer}/oauth/token/revoke`,
        });
      }
      if (url.pathname === "/oauth/authorize") {
        if (fake.hold)
          return new Response("<h1>Clerk sign-in (held)</h1>", {
            headers: { "content-type": "text/html" },
          });
        const q = url.searchParams;
        const code = randomBytes(12).toString("hex");
        codes.set(code, {
          challenge: q.get("code_challenge") ?? "",
          nonce: q.get("nonce") ?? "",
          redirect: q.get("redirect_uri") ?? "",
          user: fake.user,
        });
        return Response.redirect(
          `${q.get("redirect_uri")}?code=${code}&state=${encodeURIComponent(q.get("state") ?? "")}`,
          302,
        );
      }
      if (url.pathname === "/oauth/token" && req.method === "POST") {
        const f = new URLSearchParams(await req.text());
        if (f.get("grant_type") === "refresh_token") {
          const g = refresh.get(f.get("refresh_token") ?? "");
          if (!g || g.revoked) return json({ error: "invalid_grant" }, 400);
          g.revoked = true;
          fake.refreshes += 1;
          return json({ ...fake.mint(g.user), expires_in: 86400 });
        }
        const c = codes.get(f.get("code") ?? "");
        codes.delete(f.get("code") ?? "");
        const verifier = f.get("code_verifier") ?? "";
        if (
          !c ||
          b64url(createHash("sha256").update(verifier).digest()) !== c.challenge ||
          f.get("redirect_uri") !== c.redirect
        ) {
          return json({ error: "invalid_grant" }, 400);
        }
        fake.exchanges += 1;
        const claims = {
          iss: issuer,
          sub: c.user.sub,
          aud: f.get("client_id"),
          exp: Math.floor(Date.now() / 1000) + 86_400 * 3650,
          nonce: c.nonce,
          email: c.user.email,
        };
        return json({
          ...fake.mint(c.user),
          expires_in: 86400,
          id_token: `e30.${b64url(JSON.stringify(claims))}.sig`,
        });
      }
      if (url.pathname === "/oauth/userinfo") {
        const g = access.get(bearer(req));
        if (!g || g.revoked) return json({ error: "invalid_token" }, 401);
        return json({ sub: g.user.sub, email: g.user.email, name: null });
      }
      if (url.pathname === "/oauth/token/revoke" && req.method === "POST") {
        const token = new URLSearchParams(await req.text()).get("token") ?? "";
        fake.revoked.push(token);
        fake.revoke(token);
        return new Response(null, { status: 200 });
      }
      if (url.pathname === "/v1/oauth_applications/access_tokens/verify" && req.method === "POST") {
        if (bearer(req) !== fake.secret) return json({ errors: [{ code: "unauthorized" }] }, 401);
        const body = (await req.json()) as { access_token?: string };
        const g = access.get(body.access_token ?? "");
        if (!g) return json({ errors: [{ code: "resource_not_found" }] }, 404);
        return json({
          object: "clerk_idp_oauth_access_token",
          client_id: "desktop",
          subject: g.user.sub,
          revoked: g.revoked,
          expired: false,
        });
      }
      return new Response("not found", { status: 404 });
    },
  });
  issuer = `http://127.0.0.1:${server.port}`;
  fake.issuer = issuer;
  fake.apiUrl = `${issuer}/v1`;
  return fake;
}
