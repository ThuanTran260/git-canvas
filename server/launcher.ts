import { execFile, spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { createApp } from './index.js';

const HOST = '127.0.0.1';
const DEFAULT_PORT = 3001;
const FORCE_CLOSE_DELAY_MS = 2000;

const BROWSER_CANDIDATES = [
  'C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe',
  'C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe',
  'C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe',
  'C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe',
];

export function startServer(server: http.Server, port: number): Promise<number> {
  return new Promise((resolve, reject) => {
    const onError = (err: NodeJS.ErrnoException) => {
      server.removeListener('listening', onListening);
      // EACCES: Windows reserves port ranges (Hyper-V/WinNAT), which can include the default.
      if ((err.code === 'EADDRINUSE' || err.code === 'EACCES') && port === DEFAULT_PORT) {
        resolve(startServer(server, 0));
        return;
      }
      reject(err);
    };

    const onListening = () => {
      server.removeListener('error', onError);
      const address = server.address();
      if (!address || typeof address === 'string') {
        reject(new Error('Failed to determine bound server port'));
        return;
      }
      resolve(address.port);
    };

    server.once('error', onError);
    server.once('listening', onListening);
    server.listen(port, HOST);
  });
}

function launchBrowser(appUrl: string): void {
  const browserPath = BROWSER_CANDIDATES.find((candidate) => fs.existsSync(candidate));
  if (browserPath) {
    const child = spawn(browserPath, [`--app=${appUrl}`, '--new-window'], {
      detached: true,
      stdio: 'ignore',
      windowsHide: true,
    });
    child.on('error', (err) => {
      console.warn(`[Launcher] Failed to launch browser at ${browserPath}: ${err.message}`);
      console.warn(`[Launcher] Open ${appUrl} manually in your browser.`);
    });
    child.unref();
    return;
  }

  const fallback = execFile('cmd.exe', ['/c', 'start', '', appUrl], { windowsHide: true }, (err) => {
    if (err) {
      console.warn(`[Launcher] Failed to open default browser: ${err.message}`);
      console.warn(`[Launcher] Open ${appUrl} manually in your browser.`);
    }
  });
  fallback.unref();
}

export function createShutdownHandler(
  server: http.Server,
  exit: (code: number) => void = process.exit
): (signal: string) => void {
  let isShuttingDown = false;
  return (signal) => {
    if (isShuttingDown) {
      exit(130);
      return;
    }
    isShuttingDown = true;
    console.log(`\n[Launcher] Received ${signal}. Closing server...`);
    server.close((err) => {
      if (err) {
        console.error('[Launcher] Error closing server:', err);
        exit(1);
        return;
      }
      exit(0);
    });
    server.closeIdleConnections?.();
    // Give in-flight requests a grace period, then drop them so close() can finish.
    setTimeout(() => server.closeAllConnections(), FORCE_CLOSE_DELAY_MS).unref();
  };
}

async function main(): Promise<void> {
  const distDir = path.resolve(process.cwd(), 'dist');
  const indexHtmlPath = path.join(distDir, 'index.html');

  if (!fs.existsSync(indexHtmlPath)) {
    console.error(`[Launcher] Missing build output at ${indexHtmlPath}.`);
    console.error('[Launcher] Please run "npm run build" before starting the PC app.');
    process.exit(1);
  }

  const { app, registerPort } = createApp({ staticDistDir: distDir });
  const server = http.createServer(app);
  const shutdown = createShutdownHandler(server);

  process.on('SIGINT', () => shutdown('SIGINT'));
  process.on('SIGTERM', () => shutdown('SIGTERM'));

  const boundPort = await startServer(server, DEFAULT_PORT);
  registerPort(boundPort);

  const appUrl = `http://${HOST}:${boundPort}`;
  console.log(`[Launcher] PC App running at ${appUrl}`);
  console.log('[Launcher] Press Ctrl+C to stop the server and close the app.');

  launchBrowser(appUrl);
}

const isDirectRun =
  process.argv[1] &&
  (process.argv[1].endsWith('server/launcher.ts') || process.argv[1].endsWith('server\\launcher.ts'));

if (isDirectRun) {
  main().catch((err) => {
    console.error('[Launcher] Fatal startup error:', err);
    process.exit(1);
  });
}
