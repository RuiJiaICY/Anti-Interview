import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";
import { readFileSync } from "fs";

const host = process.env.TAURI_DEV_HOST;
const tauriConf = JSON.parse(readFileSync("../src-tauri/tauri.conf.json", "utf-8"));

export default defineConfig({
  plugins: [react()],
  define: {
    __APP_VERSION__: JSON.stringify(tauriConf.version),
  },
  clearScreen: false,
  server: {
    port: 5174,
    strictPort: true,
    // Bind to IPv4 explicitly. tauri.conf.json's `devUrl` is
    // `http://127.0.0.1:5174`; macOS resolves `localhost` to IPv6 `::1` first,
    // so a default Vite bind would leave Tauri stuck on "Waiting for your
    // frontend dev server to start". Windows handled it incidentally because
    // it resolves localhost to IPv4 by default.
    host: host || "127.0.0.1",
    hmr: host ? { protocol: "ws", host, port: 5175 } : undefined,
    watch: { ignored: ["**/src-tauri/**"] },
  },
  build: {
    target: "esnext",
    minify: !process.env.TAURI_DEBUG ? "esbuild" : false,
    sourcemap: !!process.env.TAURI_DEBUG,
  },
});
