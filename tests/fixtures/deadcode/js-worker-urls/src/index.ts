export const start = () => [
  new Worker(new URL('./worker.ts', import.meta.url)),
  new Worker(new URL('./packed.ts?esm', import.meta.url)),
  new URL('./missing.js', import.meta.url),
  new URL('./idle.ts', 'https://example.com'),
];
