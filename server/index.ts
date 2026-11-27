import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import express from 'express';
import { createSecurityMiddleware } from './middleware/security.js';
import { commitsRouter } from './routes/commits.js';
import { githubRouter } from './routes/github.js';
import { repoRouter } from './routes/repo.js';

const PORT = 3001;
const HOST = '127.0.0.1';

const STATIC_ALLOWLIST = new Map<string, string>([
  ['/favicon.ico', 'image/x-icon'],
  ['/favicon.svg', 'image/svg+xml'],
  ['/icon-192.png', 'image/png'],
  ['/icon-512.png', 'image/png'],
  ['/manifest.webmanifest', 'application/manifest+json'],
  ['/robots.txt', 'text/plain; charset=utf-8'],
]);

export interface CreateAppOptions {
  sessionToken?: string;
  staticDistDir?: string;
  allowedPorts?: number[];
}

export interface CreateAppResult {
  app: express.Express;
  sessionToken: string;
  registerPort: (port: number) => void;
}

export function createApp(options?: CreateAppOptions): CreateAppResult {
  const app = express();
  app.disable('x-powered-by');

  const rawToken = options?.sessionToken ?? crypto.randomBytes(32).toString('hex');
  if (!/^[A-Za-z0-9_-]{16,128}$/.test(rawToken)) {
    throw new Error('Invalid sessionToken format.');
  }
  const sessionToken = rawToken;
  const allowedPorts = options?.allowedPorts ?? [PORT];
  const allowedHosts = new Set<string>();
  const allowedOrigins = new Set<string>();

  const registerPort = (port: number) => {
    allowedHosts.add(`127.0.0.1:${port}`);
    allowedHosts.add(`localhost:${port}`);
    allowedOrigins.add(`http://127.0.0.1:${port}`);
    allowedOrigins.add(`http://localhost:${port}`);
  };

  for (const port of allowedPorts) {
    registerPort(port);
  }

  if (!options?.staticDistDir) {
    allowedOrigins.add('http://127.0.0.1:5173');
    allowedOrigins.add('http://localhost:5173');
  }

  app.use(
    createSecurityMiddleware({
      sessionToken,
      allowedHosts,
      allowedOrigins,
      allowEphemeralPortSync: registerPort,
    })
  );

  app.use(express.json({ limit: '1mb' }));

  app.get('/api/health', (_req, res) => {
    res.json({ ok: true, host: HOST, port: PORT });
  });

  if (!options?.staticDistDir) {
    app.get('/api/session', (_req, res) => {
      res.setHeader('Cache-Control', 'no-store');
      res.json({ sessionToken });
    });
  }

  app.use('/api/github', githubRouter);
  app.use('/api/repo', repoRouter);
  app.use('/api/commits', commitsRouter);

  if (options?.staticDistDir) {
    const distDir = path.resolve(options.staticDistDir);
    const indexHtmlPath = path.join(distDir, 'index.html');
    let cachedIndexHtml: string | null = null;

    const getIndexHtml = (): string => {
      if (cachedIndexHtml === null) {
        const rawHtml = fs.readFileSync(indexHtmlPath, 'utf8');
        const metaTag = `<meta name="x-app-session" content="${sessionToken}" />`;
        if (rawHtml.includes('</head>')) {
          cachedIndexHtml = rawHtml.replace('</head>', `  ${metaTag}\n</head>`);
        } else {
          cachedIndexHtml = `${metaTag}\n${rawHtml}`;
        }
      }
      return cachedIndexHtml;
    };

    app.use(
      '/assets',
      express.static(path.join(distDir, 'assets'), {
        immutable: true,
        maxAge: '365d',
      })
    );

    for (const [reqPath, contentType] of STATIC_ALLOWLIST) {
      app.get(reqPath, async (_req, res) => {
        let filePath = path.join(distDir, reqPath.slice(1));
        if (reqPath === '/favicon.ico' && !fs.existsSync(filePath)) {
          filePath = path.resolve(distDir, '..', 'build', 'icon.ico');
        }
        if (!fs.existsSync(filePath)) {
          res.status(404).end();
          return;
        }
        try {
          const content = await fs.promises.readFile(filePath);
          res.setHeader('Content-Type', contentType);
          res.setHeader('Cache-Control', 'public, max-age=86400');
          res.send(content);
        } catch {
          res.status(404).end();
        }
      });
    }

    app.get('/', (_req, res) => {
      res.setHeader('Cache-Control', 'no-cache, private');
      res.setHeader('Content-Type', 'text/html; charset=utf-8');
      res.send(getIndexHtml());
    });
  }

  return { app, sessionToken, registerPort };
}

const isDirectRun =
  process.argv[1] &&
  (process.argv[1].endsWith('server/index.ts') || process.argv[1].endsWith('server\\index.ts'));

if (isDirectRun) {
  const { app } = createApp();
  app.listen(PORT, HOST, () => {
    console.log(`[API] GitHub Contribution Filler backend listening at http://${HOST}:${PORT}`);
  });
}
