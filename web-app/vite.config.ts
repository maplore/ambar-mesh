import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig({
  plugins: [svelte()],
  base: "./",
  build: {
    outDir: process.env.AMBAR_OUT_DIR || "dist",
    emptyOutDir: false,
    sourcemap: false,
    target: "es2022",
  },
});
