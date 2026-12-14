/** A local stand-in for Clerk's OAuth/OIDC endpoints, for the real-flow check only. */
import { createHash, randomBytes } from "node:crypto";

const b64url = (b: Buffer | string) => Buffer.from(b).toString("base64url");

export function startFakeClerk(port = 4555) {
  const issuer = `http://127.0.0.1:${port}`;
  const codes = new Map<string, { challenge: string; nonce: string; redirect: string }>();
  const fake = {
    issuer,
    hold: false,
    exchanges: 0,
    revoked: [] as string[],
    accessToken: `at_${randomBytes(8).toString("hex")}`,
    refreshToken: `rt_${randomBytes(8).toString("hex")}`,
    stop: () => server.stop(true),
  };
  const json = (body: unknown, status = 200) => Response.json(body, { status });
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
        });
        return Response.redirect(
          `${q.get("redirect_uri")}?code=${code}&state=${encodeURIComponent(q.get("state") ?? "")}`,
          302,
        );
      }
      if (url.pathname === "/oauth/token" && req.method === "POST") {
        const f = new URLSearchParams(await req.text());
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
          sub: "user_ana",
          aud: f.get("client_id"),
          exp: Math.floor(Date.now() / 1000) + 86_400 * 3650,
          nonce: c.nonce,
          email: "ana@example.com",
        };
        return json({
          access_token: fake.accessToken,
          refresh_token: fake.refreshToken,
          expires_in: 86400,
          id_token: `e30.${b64url(JSON.stringify(claims))}.sig`,
        });
      }
      if (url.pathname === "/oauth/userinfo")
        return json({ sub: "user_ana", email: "ana@example.com", name: "Ana" });
      if (url.pathname === "/oauth/token/revoke" && req.method === "POST") {
        fake.revoked.push(new URLSearchParams(await req.text()).get("token") ?? "");
        return new Response(null, { status: 200 });
      }
      return new Response("not found", { status: 404 });
    },
  });
  return fake;
}
