/// <reference types="vitest/config" />
import { defineConfig } from 'vite';

// The engine's rules data (crates/civ-draft/data/*.json) is bundled at build
// time, so the dev server must be allowed to read one level up.
export default defineConfig({
  server: {
    fs: { allow: ['..'] },
    // `npm run dev` talks to a local `cargo run -p server` on port 8080.
    proxy: { '/api': { target: 'http://localhost:8080', ws: true } },
  },
  build: {
    outDir: 'dist',
    target: 'es2022',
  },
  test: {
    include: ['src/**/*.test.ts'],
    environment: 'node',
  },
});
