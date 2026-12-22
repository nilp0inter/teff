import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

export default defineConfig(({ mode }) => {
  const hosted = mode === "hosted";
  return {
    base: hosted ? "/" : "./",
    plugins: [svelte()],
    clearScreen: false,
    ...(hosted ? { publicDir: "public-hosted" } : {}),
    server: hosted
      ? {
          host: "127.0.0.1",
          port: 1420,
          strictPort: true,
          proxy: {
            "/api": "http://127.0.0.1:8080",
            "/auth": "http://127.0.0.1:8080",
          },
        }
      : {
          host: "127.0.0.1",
          port: 1420,
          strictPort: true,
        },
    build: {
      target: "es2022",
      outDir: hosted ? "dist-hosted" : "dist",
      emptyOutDir: true,
    },
  };
});
