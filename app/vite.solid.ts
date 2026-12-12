import { defineConfig } from "vitest/config";
import solid from "@solidjs/vite-plugin";
import { resolve } from "node:path";

// A separate entry keeps the production app unchanged until desktop acceptance.
export default defineConfig({
  plugins: [solid(), {
    name: "sonata-candidate",
    transformIndexHtml: {
      order: "pre",
      handler: html => html.replace("/src/main.tsx", "/src/solid/main.tsx"),
    },
  }],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    outDir: "dist-solid",
    rolldownOptions: {
      input: { main: resolve(import.meta.dirname, "index.html"), pickbox: resolve(import.meta.dirname, "pickbox.html") },
    },
  },
  test: {
    include: ["src/solid/**/*.test.{ts,tsx}", "src/*.test.ts", "src/pickbox/*.test.ts"],
    environment: "happy-dom",
    setupFiles: ["./src/solid/testSetup.ts"],
    css: { include: [/styles\.css/] },
  },
});
