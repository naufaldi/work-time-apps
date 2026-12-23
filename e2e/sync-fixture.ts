/**
 * Test fixture: a fake Clerk plus the real sync service on free local ports. Prints one JSON
 * line with their URLs, then serves test controls until stdin closes. Used by the Rust sync
 * tests; never part of the app.
 */
import { startFromEnv } from "../sync-service/server";
import { startFakeClerk } from "./fake-clerk";

// Port 0 on both servers: each fixture gets a port the system picks, so fixtures started at
// the same moment can never be handed the same one.
const clerk = startFakeClerk(0);
const worker =
  process.env.WORK_TIME_TEST_D1 === "1"
    ? await (await import("./local-worker")).localWorker(clerk)
    : null;
const sync =
  worker?.url ??
  startFromEnv({
    CLERK_SECRET_KEY: clerk.secret,
    WORK_TIME_CLERK_CLIENT_ID: "desktop",
    CLERK_API_URL: clerk.apiUrl,
    SYNC_PORT: "0",
    SYNC_HOST: "127.0.0.1",
  }).server.url.toString();
const control = Bun.serve({
  port: 0,
  hostname: "127.0.0.1",
  async fetch(req) {
    const url = new URL(req.url);
    const body = (await req.json().catch(() => ({}))) as Record<string, string>;
    if (url.pathname === "/mint")
      return Response.json(clerk.mint({ sub: body.sub ?? "user_ana", email: body.email ?? "" }));
    if (url.pathname === "/expire") {
      clerk.expire(body.token ?? "");
      return Response.json({});
    }
    if (url.pathname === "/revoke") {
      clerk.revoke(body.token ?? "");
      return Response.json({});
    }
    if (url.pathname === "/person") {
      clerk.user = { sub: body.sub ?? "user_ana", email: body.email ?? "" };
      return Response.json({});
    }
    if (url.pathname === "/stats") return Response.json({ refreshes: clerk.refreshes });
    return new Response("not found", { status: 404 });
  },
});
console.log(
  JSON.stringify({
    issuer: clerk.issuer,
    sync,
    control: control.url.toString(),
  }),
);
for await (const _ of Bun.stdin.stream()) {
}
await worker?.close();
process.exit(0);
