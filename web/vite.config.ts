import react from '@vitejs/plugin-react';
import { defineConfig } from 'vitest/config';
import { passOn } from './proxy.ts';

export default defineConfig({
  plugins: [react()],
  build: {
    // Mantine and React make one file a little over the usual warning size.
    chunkSizeWarningLimit: 800,
  },
  server: {
    proxy: { '/api': passOn('http://127.0.0.1:8420') },
  },
  test: {
    include: ['test/**/*.test.{ts,tsx}'],
  },
});
