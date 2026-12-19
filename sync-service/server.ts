import { createHandler } from "./handler";
import { SyncStore } from "./store";
import { clerkVerifier } from "./verify";

export { createHandler };

function loopback(u: URL) {
  return u.hostname === "127.0.0.1" || u.hostname === "localhost" || u.hostname === "[::1]";
}

/** Starts the service from environment variables. CLERK_SECRET_KEY is required. */
export function startFromEnv(env = process.env) {
  const secretKey = env.CLERK_SECRET_KEY;
  if (!secretKey) throw new Error("CLERK_SECRET_KEY is required");
  const apiUrl = new URL(env.CLERK_API_URL ?? "https://api.clerk.com/v1");
  if (apiUrl.protocol !== "https:" && !(apiUrl.protocol === "http:" && loopback(apiUrl))) {
    throw new Error("CLERK_API_URL must use https");
  }
  const store = new SyncStore(env.SYNC_DB ?? ":memory:");
  const clientId = env.WORK_TIME_CLERK_CLIENT_ID;
  if (!clientId) throw new Error("WORK_TIME_CLERK_CLIENT_ID is required");
  const handler = createHandler(
    store,
    clerkVerifier({ apiUrl: apiUrl.toString(), secretKey, clientId }),
  );
  const server = Bun.serve({
    hostname: env.SYNC_HOST ?? "127.0.0.1",
    port: Number(env.SYNC_PORT ?? "8787"),
    fetch: handler,
  });
  return { server, store };
}

if (import.meta.main) {
  const { server } = startFromEnv();
  console.log(`work-time sync service on ${server.url}`);
}
