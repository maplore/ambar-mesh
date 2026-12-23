import { defineConfig } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

export default defineConfig({
  plugins: [svelte()],
  base: "./",
  build: {
    outDir: "/mnt/block/ambar/preview-totem",
    emptyOutDir: false,
    sourcemap: false,
    target: "es2022",
  },
});
