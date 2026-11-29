import crypto from 'node:crypto';
import type express from 'express';

export interface SecurityOptions {
  sessionToken: string;
  allowedHosts: Set<string>;
  allowedOrigins: Set<string>;
}

const PUBLIC_API_GET_PATHS = new Set(['/api/health', '/api/session']);

const CSP_POLICY = [
  "default-src 'self'",
  "script-src 'self'",
  "style-src 'self' 'unsafe-inline'",
  "img-src 'self' https://avatars.githubusercontent.com data:",
  "connect-src 'self'",
  "manifest-src 'self'",
  "object-src 'none'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
  "form-action 'self'",
].join('; ');

function setSecurityHeaders(res: express.Response): void {
  res.setHeader('Vary', 'Sec-Fetch-Dest, Sec-Fetch-Mode, Sec-Fetch-Site');
  res.setHeader('X-Content-Type-Options', 'nosniff');
  res.setHeader('X-Frame-Options', 'DENY');
  res.setHeader('Cross-Origin-Resource-Policy', 'same-origin');
  res.setHeader('Cross-Origin-Opener-Policy', 'same-origin');
  res.setHeader('Referrer-Policy', 'no-referrer');
  res.setHeader('Permissions-Policy', 'camera=(), geolocation=(), microphone=(), payment=(), usb=()');
  res.setHeader('Content-Security-Policy', CSP_POLICY);
}

/**
 * Creates Express middleware enforcing localhost Host/Origin/Fetch-Metadata policies,
 * security response headers, and constant-time `X-App-Session` verification on mutations.
 */
export function createSecurityMiddleware(options: SecurityOptions): express.RequestHandler {
  return (req, res, next) => {
    setSecurityHeaders(res);

    const hostHeader = typeof req.headers.host === 'string' ? req.headers.host.trim().toLowerCase() : '';
    if (!hostHeader || !options.allowedHosts.has(hostHeader)) {
      res.status(403).json({ error: 'Host không được phép truy cập.' });
      return;
    }

    // Express matches route mounts case-insensitively, so the guard must do the same.
    const p = req.path.toLowerCase();
    const isApiRequest = p === '/api' || p.startsWith('/api/');
    const secFetchSite = req.get('Sec-Fetch-Site')?.trim().toLowerCase();

    if (secFetchSite) {
      if (isApiRequest && (secFetchSite === 'same-site' || secFetchSite === 'cross-site')) {
        res.status(403).json({ error: 'Yêu cầu API bị chặn bởi chính sách Sec-Fetch-Site.' });
        return;
      }

      const secFetchMode = req.get('Sec-Fetch-Mode')?.trim().toLowerCase();
      const allowedFetchSite =
        secFetchSite === 'same-origin' ||
        secFetchSite === 'none' ||
        (secFetchSite === 'cross-site' &&
          req.method.toUpperCase() === 'GET' &&
          secFetchMode === 'navigate' &&
          req.path === '/');

      if (!allowedFetchSite) {
        res.status(403).json({ error: 'Yêu cầu bị chặn bởi chính sách Sec-Fetch-Site.' });
        return;
      }
    }

    const originHeader = req.get('Origin')?.trim().toLowerCase();
    if (originHeader && !options.allowedOrigins.has(originHeader)) {
      res.status(403).json({ error: 'Origin không được phép truy cập.' });
      return;
    }

    const isPublicApiGet = req.method.toUpperCase() === 'GET' && PUBLIC_API_GET_PATHS.has(p);

    if (isApiRequest && !isPublicApiGet) {
      const provided = req.header('x-app-session') ?? '';
      const providedBuf = Buffer.from(provided, 'utf8');
      const expectedBuf = Buffer.from(options.sessionToken, 'utf8');

      if (
        providedBuf.length === 0 ||
        providedBuf.length !== expectedBuf.length ||
        !crypto.timingSafeEqual(providedBuf, expectedBuf)
      ) {
        res.status(403).json({ error: 'Thiếu hoặc sai mã phiên làm việc X-App-Session.' });
        return;
      }
    }

    next();
  };
}
