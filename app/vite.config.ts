import { defineConfig } from "vitest/config";
import solid from "@solidjs/vite-plugin";
import { resolve } from "node:path";

export default defineConfig({
  plugins: [solid()],
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    rolldownOptions: {
      input: {
        main: resolve(import.meta.dirname, "index.html"),
        pickbox: resolve(import.meta.dirname, "pickbox.html"),
      },
    },
  },
  test: {
    environment: "happy-dom",
    setupFiles: ["./src/solid/testSetup.ts"],
    css: { include: [/styles\.css/] },
  },
});
