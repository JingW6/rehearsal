import { defineConfig } from "vitest/config";
import react from "@vitejs/plugin-react";

// Built to static files. Node is needed to build, never to run (design section 09).
export default defineConfig({
  plugins: [react()],
  base: "/",
  build: {
    outDir: "dist",
    assetsInlineLimit: 0,
    sourcemap: false,
  },
  test: {
    include: ["test/**/*.test.{ts,tsx}"],
    environment: "node",
  },
});
