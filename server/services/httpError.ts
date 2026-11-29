import { redactSecrets } from './pathGuard.js';

export class HttpError extends Error {
  constructor(
    public status: number,
    message: string
  ) {
    super(message);
    this.name = 'HttpError';
  }
}

/**
 * Sends `{ error }` with the status carried by an `HttpError`. Plain `Error`s are user-facing
 * validation failures and get `fallbackStatus`; programming and system errors are 500.
 */
export function sendError(
  res: { status(code: number): { json(body: unknown): unknown } },
  err: unknown,
  fallbackMessage: string,
  fallbackStatus = 400
): void {
  let status = 500;
  if (err instanceof HttpError) {
    status = err.status;
  } else if (err instanceof Error && err.name === 'Error' && !('errno' in err)) {
    status = fallbackStatus;
  }
  const message = err instanceof Error ? err.message : fallbackMessage;
  res.status(status).json({ error: redactSecrets(message) });
}
