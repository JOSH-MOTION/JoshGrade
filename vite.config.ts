import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri expects a fixed port and no screen clearing.
export default defineConfig({
  plugins: [react()],
  clearScreen: false,
  server: { port: 1420, strictPort: true, watch: { ignored: ["**/src-tauri/**", "**/target/**"] } },
  // older Macs: spell out the newer CSS shorthands
  build: { target: "safari15", cssTarget: "safari13", outDir: "dist", emptyOutDir: true },
});
