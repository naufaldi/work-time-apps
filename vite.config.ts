import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: {
    host: process.env.WORK_TIME_PREVIEW_HOST ?? "127.0.0.1",
    port: 1420,
    strictPort: true,
    proxy: { "/api": "http://127.0.0.1:1421" },
    allowedHosts: process.env.WORK_TIME_PREVIEW_ALLOWED_HOSTS?.split(",").filter(Boolean) ?? [],
    watch: { ignored: ["**/src-tauri/**"] },
    // The dev server only needs the UI sources; never serve the Rust side, tests or evidence.
    fs: {
      strict: true,
      deny: [
        ".env",
        ".env.*",
        "*.{crt,pem,key}",
        "**/src-tauri/**",
        "**/e2e/**",
        "**/.faldi/**",
        "**/.git/**",
      ],
    },
  },
  build: {
    target: ["es2022", "safari16"],
    assetsInlineLimit: 0,
  },
});
