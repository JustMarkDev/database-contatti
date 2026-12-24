import { defineConfig } from "vite-plus";
import cloudflare from "@cloudflare/oxlint-config/vite-plus";
import react from "@vitejs/plugin-react";
import { playwright } from "vite-plus/test/browser-playwright";
import tailwindcss from "@tailwindcss/vite";
import process from "node:process";
const host = process.env.TAURI_DEV_HOST;

export default defineConfig(() => ({
  build: {
    chunkImportMap: true,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: "react",
              test: /node_modules[\\/](react|react-dom|scheduler)[\\/]/,
            },
          ],
        },
      },
    },
  },
  plugins: [react({ compiler: true }), tailwindcss()],
  fmt: {
    ignorePatterns: ["data/**", "dist/**", "src-tauri/**", ".agents/**"],
  },
  staged: {
    "*": "vp check --fix",
  },
  lint: {
    extends: [cloudflare],
    env: cloudflare.env,
    jsPlugins: [{ name: "vite-plus", specifier: "vite-plus/oxlint-plugin" }],
    rules: {
      "vite-plus/prefer-vite-plus-imports": "error",
      curly: "off",
      "no-console": "off",
      "no-empty": "off",
      "typescript/array-type": "off",
      "typescript/no-misused-promises": "off",
      "typescript/no-unsafe-argument": "off",
      "typescript/no-unsafe-assignment": "off",
      "typescript/no-unsafe-member-access": "off",
      "typescript/no-unsafe-return": "off",
      "typescript/no-unsafe-type-assertion": "off",
      "typescript/no-unnecessary-type-assertion": "off",
      "typescript/only-throw-error": "off",
      "typescript/use-unknown-in-catch-callback-variable": "off",
      "import/consistent-type-specifier-style": "off",
      "react-hooks/exhaustive-deps": "off",
      "react/immutability": "off",
      "react/no-unescaped-entities": "off",
      "react/refs": "off",
      "react/set-state-in-effect": "off",
      "quality/no-array-filter-map": "off",
      "quality/no-chained-type-assertions": "off",
      "quality/no-conditional-empty-object-spread": "off",
      "quality/no-unknown-returns": "off",
      "quality/no-unsafe-dictionary-type": "off",
      "unicorn/catch-error-name": "off",
      "unicorn/consistent-function-scoping": "off",
      "unicorn/numeric-separators-style": "off",
      "unicorn/prefer-at": "off",
      "unicorn/prefer-import-meta-properties": "off",
      "unicorn/prefer-set-has": "off",
      "unicorn/prefer-string-raw": "off",
      "unicorn/prefer-string-replace-all": "off",
      "prefer-object-has-own": "off",
      "prefer-promise-reject-errors": "off",
    },
    options: { typeAware: true, typeCheck: false, denyWarnings: true },
    ignorePatterns: ["**/node_modules/**", "data/**", "dist/**", "src-tauri/**", ".agents/**"],
    overrides: [
      {
        files: ["**/*.{ts,tsx,mts,cts}"],
        rules: { "typescript/only-throw-error": "off" },
      },
      {
        files: ["e2e/**/*.mjs"],
        rules: { "no-undef": "off" },
      },
      {
        files: ["**/*.tear.ts"],
        rules: { "react-hooks/rules-of-hooks": "off" },
      },
    ],
  },
  test: {
    dir: "src",
    environment: "jsdom",
    restoreMocks: true,
    execArgv: ["--no-experimental-webstorage"],
    forceRerunTriggers: [
      "**/package.json",
      "**/vitest.config.*",
      "**/vite.config.*",
      "**/index.html",
      "**/src/**/*.css",
      "**/src/test/setup.ts",
      "**/src/lib/windowChrome.ts",
    ],
    projects: [
      {
        extends: false,
        test: {
          name: "unit",
          dir: "src",
          include: [
            "features/contactFormat.test.ts",
            "features/emailSession.test.ts",
            "features/filters.test.ts",
            "islandLayout.test.ts",
            "lib/windowChromeParity.test.ts",
          ],
          forceRerunTriggers: [
            "**/package.json",
            "**/vitest.config.*",
            "**/vite.config.*",
            "**/index.html",
            "**/src/**/*.css",
            "**/src/test/setup.ts",
            "**/src/lib/windowChrome.ts",
          ],
          environment: "node",
        },
      },
      {
        test: {
          name: "dom",
          setupFiles: "./src/test/setup.ts",
          forceRerunTriggers: [
            "**/package.json",
            "**/vitest.config.*",
            "**/vite.config.*",
            "**/index.html",
            "**/src/**/*.css",
            "**/src/test/setup.ts",
            "**/src/lib/windowChrome.ts",
          ],
          exclude: [
            "**/node_modules/**",
            "**/.git/**",
            "features/contactFormat.test.ts",
            "features/emailSession.test.ts",
            "features/filters.test.ts",
            "islandLayout.test.ts",
            "lib/windowChromeParity.test.ts",
            "components/MultiFilter.test.tsx",
            "features/htmlLayout.test.ts",
          ],
        },
      },
      {
        test: {
          name: "browser",
          dir: "src",
          include: ["components/MultiFilter.test.tsx", "features/htmlLayout.test.ts"],
          browser: {
            enabled: true,
            provider: playwright(),
            headless: true,
            instances: [{ browser: "chromium" }],
          },
        },
      },
    ],
  },

  clearScreen: false,
  server: {
    port: 1420,
    strictPort: true,
    host: host || false,
    hmr: host
      ? {
          protocol: "ws",
          host,
          port: 1421,
        }
      : undefined,
    watch: {
      ignored: ["**/src-tauri/**"],
    },
  },
}));
