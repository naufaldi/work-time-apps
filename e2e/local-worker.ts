import { convertV4MiniflareOptions, Miniflare } from "miniflare";

export async function localWorker(clerk: { secret: string; apiUrl: string }) {
  const build = await Bun.build({ entrypoints: ["sync-service/worker.ts"], target: "browser" });
  if (!build.success || !build.outputs[0]) throw new AggregateError(build.logs);
  const mf = new Miniflare(
    convertV4MiniflareOptions({
      host: "127.0.0.1",
      compatibilityDate: "2026-12-01",
      modules: true,
      script: await build.outputs[0].text(),
      d1Databases: ["DB"],
      bindings: { CLERK_SECRET_KEY: clerk.secret, WORK_TIME_CLERK_CLIENT_ID: "desktop" },
      outboundService: async (request) => {
        if (request.url !== "https://api.clerk.com/v1/oauth_applications/access_tokens/verify")
          throw new Error("unexpected outbound request");
        const result = await fetch(`${clerk.apiUrl}/oauth_applications/access_tokens/verify`, {
          method: request.method,
          headers: {
            authorization: request.headers.get("authorization") ?? "",
            "content-type": "application/json",
          },
          body: await request.text(),
        });
        return new Response(await result.text(), { status: result.status });
      },
    }),
  );
  try {
    const db = await mf.getD1Database("DB");
    const sql = await Bun.file("sync-service/migrations/0001_sync.sql").text();
    await db.batch(
      sql
        .trim()
        .split(/\n\s*\n/)
        .map((statement) => db.prepare(statement)),
    );
    return { url: (await mf.ready).href, close: () => mf.dispose() };
  } catch (error) {
    await mf.dispose();
    throw error;
  }
}
