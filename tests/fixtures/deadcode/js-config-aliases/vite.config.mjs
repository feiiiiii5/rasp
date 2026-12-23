import { fileURLToPath, URL } from 'node:url';
export default {
  build: { lib: { entry: 'src/main.js' } },
  resolve: {
    alias: {
      '@': fileURLToPath(new URL('./src', import.meta.url)),
      '~kit': fileURLToPath(new URL('./src/kit/index.js', import.meta.url)),
    },
  },
};
