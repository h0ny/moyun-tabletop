import { resolve } from 'node:path';
import { defineConfig } from 'vite';

const backendHttp = process.env.VITE_BACKEND_URL || 'http://127.0.0.1:3000';
const backendWs = backendHttp.replace(/^http(s?):/, 'ws$1:');

export default defineConfig({
  base: '/',
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rollupOptions: {
      input: {
        main: resolve(__dirname, 'index.html'),
        room: resolve(__dirname, 'room.html'),
      },
      output: {
        manualChunks(id) {
          if (id.includes('node_modules/three')) {
            return 'vendor-three';
          }
          if (id.includes('node_modules/gsap')) {
            return 'vendor-gsap';
          }
          return undefined;
        },
      },
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/api': backendHttp,
      '/ws': {
        target: backendWs,
        ws: true,
      },
      '/healthz': backendHttp,
    },
  },
});
