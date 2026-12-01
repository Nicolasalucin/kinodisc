import { defineConfig, loadEnv } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import tailwindcss from "@tailwindcss/vite";

export default defineConfig(({ mode }) => {
  // The QA build (VITE_WALKTHROUGH=1, never set by a release) sends every
  // call to the backend through src/walkthrough/core.ts, which notes it,
  // refuses the commands that reach outside the app and answers the native
  // dialogs.
  const walkthrough = loadEnv(mode, ".", "VITE_").VITE_WALKTHROUGH === "1";
  return {
    plugins: [svelte(), tailwindcss()],
    clearScreen: false,
    server: {
      host: "127.0.0.1",
      port: 1420,
      strictPort: true,
    },
    envPrefix: ["VITE_", "TAURI_"],
    resolve: {
      alias: walkthrough ? [{ find: /^@tauri-apps\/api\/core$/, replacement: "/src/walkthrough/core.ts" }] : [],
    },
  };
});
