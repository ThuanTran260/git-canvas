/**
 * Rewrites a GitHub (or generic) avatar URL to request a crisp HiDPI raster size
 * via the `s` query parameter while preserving existing parameters.
 */
export function formatHiDpiAvatarUrl(rawUrl: string | null | undefined, size = 64): string {
  if (!rawUrl) {
    return '';
  }

  try {
    const parsed = new URL(rawUrl);
    parsed.searchParams.set('s', String(size));
    return parsed.toString();
  } catch {
    return rawUrl;
  }
}
