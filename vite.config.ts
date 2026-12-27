import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

// Tauri loads http://127.0.0.1:1420 in dev and ui/dist in release builds.
export default defineConfig(({ command }) => ({
  root: "ui",
  // Not in node_modules, which worktrees share: a server started in one would blank the pages of another's.
  cacheDir: "../data/dev/vite",
  plugins: [svelte()],
  // Where the mock finds its dev clips. A build gets "", so no path of this computer is in the app.
  define: { __REPO__: JSON.stringify(command === "serve" ? fileURLToPath(new URL(".", import.meta.url)).replace(/\\/g, "/").replace(/\/$/, "") : "") },
  clearScreen: false,
  server: { port: 1420, strictPort: true },
  build: { outDir: "dist", emptyOutDir: true, target: "es2022" },
}));
