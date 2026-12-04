import assert from "node:assert/strict";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath, pathToFileURL } from "node:url";
import { isMainThread, parentPort, Worker, workerData } from "node:worker_threads";
import solid from "@solidjs/vite-plugin";
import { build } from "vite";
import { exerciseRoute, routes } from "./fixtures/window-routes.mjs";

if (isMainThread) {
  test("the real window routes mount without Solid 2 dev diagnostics", async (t) => {
    const outDir = await mkdtemp(join(tmpdir(), "rekindle-window-routes-"));
    t.after(() => rm(outDir, { recursive: true, force: true }));
    // Keep the real router and lazy imports. Force both the compiler and runtime
    // into dev mode, and let Node load the chunks without browser preload hints.
    const bundle = await build({
      configFile: false,
      logLevel: "silent",
      plugins: [solid({ dev: true, refresh: false })],
      resolve: { alias: { "@": fileURLToPath(new URL("../../src", import.meta.url)) } },
      build: {
        outDir,
        minify: false,
        sourcemap: true,
        cssCodeSplit: false,
        modulePreload: false,
        rolldownOptions: { input: fileURLToPath(new URL("../../src/main.tsx", import.meta.url)) },
      },
    });
    const chunks = bundle.output.filter((file) => file.type === "chunk");
    assert.ok(chunks.some((chunk) => chunk.code.includes("[CLEANUP_IN_FORBIDDEN_SCOPE]")));
    assert.ok(chunks.some((chunk) => chunk.code.includes("[STRICT_READ_UNTRACKED]")));
    await writeFile(join(outDir, "package.json"), '{"type":"module"}');
    const entry = pathToFileURL(join(outDir, chunks.find((chunk) => chunk.isEntry).fileName)).href;
    for (const route of routes) {
      await t.test(route.path, { timeout: 15_000 }, async (routeTest) => {
        const worker = new Worker(new URL(import.meta.url), {
          workerData: { entry, path: route.path },
          execArgv: ["--enable-source-maps"],
        });
        routeTest.after(() => worker.terminate());
        await new Promise((resolve, reject) => {
          worker.once("message", resolve);
          worker.once("error", reject);
          worker.once("exit", (code) =>
            reject(new Error(`Route worker exited with status ${code}`))
          );
        });
      });
    }
  });
} else {
  await exerciseRoute(workerData.entry, workerData.path);
  parentPort.postMessage("passed");
}
