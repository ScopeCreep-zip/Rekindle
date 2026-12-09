import path from "node:path";
import { defineConfig } from "vite";
import solid from "vite-plugin-solid";
import tailwindcss from "@tailwindcss/vite";

const host = process.env.TAURI_DEV_HOST;

export default defineConfig({
  plugins: [solid(), tailwindcss()],
  resolve: {
    alias: {
      "@": path.resolve(__dirname, "src"),
    },
  },

  // Expose Tauri env vars to frontend
  envPrefix: ["VITE_", "TAURI_ENV_*"],

  // Pre-bundle all known deps to eliminate on-demand discovery
  optimizeDeps: {
    include: [
      "@tauri-apps/api",
      "@tauri-apps/api/core",
      "@tauri-apps/api/event",
      "@tauri-apps/api/window",
      "solid-js",
      "solid-js/web",
      "solid-js/store",
    ],
  },

  clearScreen: false,
  server: {
    // 1430 (not the Tauri scaffold default 1420) so Rekindle's dev server
    // coexists with other Tauri/Vite projects on this machine instead of
    // colliding on 1420 — a collision silently loaded the wrong app into
    // the Rekindle shell. Keep in sync with tauri.conf.json devUrl,
    // package.json `dev` and the mac/linux dev scripts.
    port: 1430,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1431,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**", "**/target/**"],
    },
    // Pre-transform entry point and hot paths on server start
    warmup: {
      clientFiles: [
        "./src/main.tsx",
        "./src/windows/LoginWindow.tsx",
        "./src/windows/BuddyListWindow.tsx",
        "./src/stores/*.ts",
        "./src/ipc/*.ts",
        "./src/actions/auth.actions.ts",
        "./src/styles/global.css",
      ],
    },
  },

  build: {
    // The floor is Safari 16.4 on macOS (system WKWebView) and WebKitGTK
    // 2.40 on Linux, Chromium 111 on Windows: Tailwind 4 needs Safari 16.4
    // and Chrome 111 (`color-mix()` is Chromium 111), and neither esbuild nor
    // Lightning CSS lowers `@layer` or `@property`. Keep in sync with
    // tauri.conf.json `minimumSystemVersion` and the `.deb`/`.rpm` WebKitGTK depends
    // (docs/contributor/release-process.md, "Platform floor").
    target:
      process.env.TAURI_ENV_PLATFORM === "windows"
        ? "chrome111"
        : "safari16.4",
    minify: !process.env.TAURI_ENV_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_ENV_DEBUG,
    chunkSizeWarningLimit: 1024,
    reportCompressedSize: false,
    // Game icons (plan E7.2, ~3800 small PNGs) are emitted as files, never
    // inlined into the bundle as data URLs.
    assetsInlineLimit: (file: string) => (file.includes("/assets/game-icons/") ? false : undefined),
  },
});
