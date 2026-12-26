import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

export default defineConfig({
  plugins: [react()],
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    rolldownOptions: {
      output: {
        codeSplitting: {
          groups: [
            {
              name: 'vendor-react',
              priority: 30,
              test: /[\\/]node_modules[\\/](?:.*[\\/])?(react-dom|react|scheduler)[\\/]/,
            },
            {
              name: 'vendor-icons',
              priority: 20,
              test: /[\\/]node_modules[\\/](?:.*[\\/])?lucide-react[\\/]/,
            },
            {
              name: 'vendor-radix',
              priority: 10,
              test: /[\\/]node_modules[\\/](?:.*[\\/])?(@radix-ui[\\/]react-dialog|@radix-ui[\\/]react-tooltip|@floating-ui)[\\/]/,
            },
          ],
        },
      },
    },
  },
  server: {
    port: 5173,
    proxy: {
      '/api': 'http://127.0.0.1:8686',
      '/gd-webhook': 'http://127.0.0.1:8686',
    },
  },
});
