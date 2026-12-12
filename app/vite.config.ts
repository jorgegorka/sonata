/// <reference types="vitest" />
import { configDefaults, defineConfig } from "vitest/config";
import { resolve } from "node:path";

export default defineConfig({
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: {
    rolldownOptions: {
      input: { main: resolve(import.meta.dirname, "index.html"), pickbox: resolve(import.meta.dirname, "pickbox.html") },
    },
  },
  test: { exclude: [...configDefaults.exclude, "src/solid/**"], environment: "node", css: { include: [/styles\.css/] } },
});
