import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// The SPA is served under /app by file0-server; assets resolve from /app/assets.
// In dev, API calls proxy to a locally-running server (BIND_ADDR default :8100).
export default defineConfig({
  base: "/app/",
  plugins: [react()],
  build: { outDir: "dist" },
  server: {
    proxy: {
      "/v1": { target: "http://127.0.0.1:8100", changeOrigin: true },
    },
  },
});
