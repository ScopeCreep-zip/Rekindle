import type { KnipConfig } from "knip";

// Detect unused files, dependencies, and exports.
//
// Run with:  pnpm exec knip
//
// Knip walks the project's import graph from the configured entry points
// and reports anything that isn't reached. CI runs it as a warning gate
// — see .github/workflows/lint.yml.
//
// Notes for Rekindle:
//   * Vite + SolidJS app: entry is src/main.tsx.
//   * The real-app WebdriverIO suite (e2e/app) is a separate entry
//     surface; its specs don't show up from src/main.tsx.
//   * `@solidjs/vite-plugin` and `@tailwindcss/vite` are loaded via
//     vite.config.ts, which knip's Vite plugin reads.
//   * The stylesheets are project files, so knip follows their imports
//     (Tailwind's CSS compiler).
const config: KnipConfig = {
  entry: [
    "src/main.tsx",
    // Plan E7.14: WebdriverIO loads the real-app specs by the config's glob.
    "e2e/app/specs/**/*.e2e.ts",
    // The Node harness loads the fixture through Vite's library entry option.
    "scripts/tests/skin-apply.mjs",
    "scripts/tests/fixtures/skin-apply.tsx",
    // The window-route harness drives the walk's Settings and menu helpers in jsdom.
    "scripts/tests/window-routes.mjs",
    "scripts/tests/fixtures/window-routes.mjs",
  ],
  project: ["src/**/*.{ts,tsx,css}", "e2e/**/*.ts"],
  // Vite loads the default export when package.json runs `vite build`.
  vite: { config: "vite.config.ts" },
  // WDIO loads the named config from the test:app scripts and the per-spec
  // runs documented in the budget, damage, and idle configs.
  "webdriver-io": { config: ["e2e/app/wdio.conf.ts", "e2e/app/wdio.*.conf.ts"] },
  // Check exports on source entries. Plugins account for exports that the
  // Vite and WebdriverIO runners load from their configuration files.
  includeEntryExports: true,
};

export default config;
