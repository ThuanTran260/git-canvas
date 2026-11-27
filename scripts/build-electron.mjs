import { build } from 'esbuild';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');

async function buildElectron() {
  await build({
    entryPoints: [
      path.join(ROOT_DIR, 'electron/main.ts'),
      path.join(ROOT_DIR, 'electron/preload.ts'),
    ],
    outdir: path.join(ROOT_DIR, 'dist-electron'),
    outExtension: { '.js': '.cjs' },
    bundle: true,
    platform: 'node',
    target: 'node22',
    format: 'cjs',
    external: ['electron'],
    sourcemap: false,
    minify: false,
    logLevel: 'info',
  });
}

buildElectron().catch((err) => {
  console.error('[build-electron] Failed:', err);
  process.exit(1);
});
