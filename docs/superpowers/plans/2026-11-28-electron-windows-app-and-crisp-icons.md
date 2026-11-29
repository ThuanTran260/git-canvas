# Native Windows Desktop App (Electron `.exe`) & Crisp Multi-DPI Icon System — Hardened Implementation Plan

Status: superseded by [2026-11-29-tauri-rust-windows-app.md](2026-11-29-tauri-rust-windows-app.md)

> **For agentic workers:** REQUIRED SUB-SKILL: Use `superpowers:subagent-driven-development` (recommended) or `superpowers:executing-plans` to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Package GitHub Contribution Graph Filler as a native Windows Desktop `.exe` application (Electron shell + NSIS User-Level Installer & Portable directory) while eliminating blurry icons across the Windows Taskbar, Titlebar, Start Menu, browser tab, and internal React UI on 100%–200% HiDPI displays.

**Architecture:**
1. **Crisp Multi-Resolution Icon Pipeline (`scripts/build-icons.mjs` + `public/favicon.svg` + `src/components/Icons.tsx`):**
   - Pure Node.js (`zlib` + `Buffer`, zero native C++ image dependencies) rasterizes a pixel-aligned GitHub-dark contribution grid icon (`#0d1117` background, `#30363d` squircle border, 3×3 crisp `#216e39 / #30a14e / #40c463 / #56d364` emerald cells) into PNGs (`192×192`, `512×512`) and a 7-frame multi-DPI Windows `.ico` (`16, 24, 32, 48, 64, 128, 256px`).
   - All internal UI text/Unicode glyphs (`✓`, `⚠`, `✕`, `↻`, `⚙`, `★`, `●`) are replaced with a unified 16×16 crisp SVG component gallery (`src/components/Icons.tsx`) styled with optical cap-height alignment (`vertical-align: calc(0.5cap - 0.5em - 0.02em)`), `flex: none`, `pointer-events: none`, and `shape-rendering: geometricPrecision`.
   - GitHub avatar URLs in `AccountBar.tsx` are upgraded via `formatHiDpiAvatarUrl()` (`s=64` for 20×20 CSS pixels) so 125%–200% Windows scale renders razor-sharp avatars.
2. **Packaged-Safe Storage & App-Root Path Guard (`server/services/storageService.ts` + `server/services/pathGuard.ts`):**
   - Decouples runtime config/history storage and app-root protection from `process.cwd()` (which in Windows desktop shortcuts or Start Menu launches can point to `C:\Windows\System32` or `%USERPROFILE%\Desktop`).
   - Exposes `configureAppRoot(appRootDir, extraBlockedRoots)` in `pathGuard.ts` and `configureStoragePaths({ configFile, historyFile, defaultRepoPath })` in `storageService.ts`, ensuring Electron stores mutable config/history in `app.getPath('userData')` (`%APPDATA%\GitHub Contribution Filler`) and defaults the working repository to `path.join(app.getPath('documents'), 'ContributionFiller', 'contribution-repo')`.
3. **Defense-in-Depth Electron Shell (`electron/main.ts` + `electron/preload.ts` + `electron/securityHelpers.ts`):**
   - Reuses the hardened in-process Express server (`createApp({ mode: 'app', sessionToken, boundPort, staticDistDir })`) on `127.0.0.1` (`port 0` dynamic ephemeral port), preserving Fetch Metadata isolation, 256-bit `X-App-Session` token validation, and strict CSP.
   - Enforces full Electron security baseline (`DESKTOP-MOBILE-AND-LOCAL-IPC.md`): `contextIsolation: true`, `nodeIntegration: false`, `sandbox: true`, `webSecurity: true`, `webviewTag: false`, default-deny `setPermissionRequestHandler` / `setPermissionCheckHandler`, `will-attach-webview` block, `will-navigate` origin pinning (`isAllowedAppNavigation`), `setWindowOpenHandler` allowlist (`isAllowedExternalUrl` for `https://github.com/...` only), and IPC sender-frame verification + `validateSafeRepoPath` pre-validation on `dialog:pickRepoFolder`.
   - Sets Windows `AppUserModelId` (`com.thuantran.contributionfiller`), dark native chrome (`nativeTheme.themeSource = 'dark'`), and `ensureWindowsCliPath()` so `git` and `gh` CLIs are reliably discovered even when launched from Windows Explorer.
4. **Supply-Chain-Safe Windows Packaging (`electron-builder.yml` + `scripts/package-win.mjs`):**
   - Strictly allowlists `dist/**/*`, `dist-electron/**/*`, `build/icon.ico`, and `package.json` while explicitly excluding `.tool-config.json`, `.tool-history.json`, `contribution-repo`, `tests`, `src`, `server`, `.agents`, `docs`, and source maps (`SUPPLY-CHAIN-AND-RELEASE.md`).
   - Uses `asarUnpack: ["dist/**/*", "build/icon.ico"]` so Express static serving and Windows `BrowserWindow` icon loading operate on real filesystem paths without `app.asar` stream quirks.

**Tech Stack:** TypeScript, React 19, Express, Electron, `electron-builder`, `esbuild`, Node.js built-in `zlib`/`crypto`/`fs`, `tsx --test`.

---

## Spec & Skill Alignment Matrix

| Skill / Standard | Requirement Applied in This Plan |
|---|---|
| `security-audit` (`DESKTOP-MOBILE-AND-LOCAL-IPC.md`) | `contextIsolation: true`, `nodeIntegration: false`, `sandbox: true`, `webviewTag: false`; default-deny permission handlers; `will-navigate` & `setWindowOpenHandler` guards; IPC `event.senderFrame.url` validation + `validateSafeRepoPath()` at the native dialog boundary; `configureAppRoot()` preventing `process.cwd()` poisoning. |
| `security-audit` (`SUPPLY-CHAIN-AND-RELEASE.md`) | Explicit `files` allowlist and `!` exclusions in `electron-builder.yml` so developer `.tool-config.json`, `.tool-history.json`, and `contribution-repo/` never enter `app.asar` or installer artifacts; automated build-context verification test. |
| `modern-web-guidance` (`icons`) | Inline 16×16 SVGs with `aria-hidden="true"`, `focusable="false"`, `stroke="currentColor"`, >= 3:1 contrast against dark surfaces, `.ui-icon` optical alignment (`vertical-align: calc(0.5cap - 0.5em - 0.02em)`, `flex: none`, `pointer-events: none`), and multi-resolution `.ico` + `.svg` + `.webmanifest`. |
| `desogn-emil` | Dark native window frame (`backgroundColor: '#0d1117'`, `nativeTheme.themeSource = 'dark'`, `autoHideMenuBar: true`), crisp pixel-aligned 16px/24px icon grids, and seamless native folder picker integration inside `SettingsDrawer.tsx`. |
| `codebase-design` & `tdd` | Deep modules (`electron/securityHelpers.ts`, `configureStoragePaths`, `configureAppRoot`, `src/components/Icons.tsx`) with pure testable functions and Red-Green-Refactor test suites in `tests/electronAndIcons.test.ts`. |

## Global Constraints (Must Not Violate)

1. **Zero Destructive Commands & Repo Safety:** Never run `git push` on the workspace repository, never run `git reset --hard` or `git clean`, and **never modify or delete `e:\luyentaphe\portfolio\Tool\contribution-repo`**.
2. **Preserve Existing 34 Tests & Web/App Modes:** `npm run dev` (Vite + Express dev), `npm run app` (Edge/Chrome `--app` fallback), and all 34 existing tests in `tests/security.test.ts`, `tests/ghCliService.test.ts`, and `tests/pushAndStatus.test.ts` must continue passing 100%.
3. **No Native C++ Image Libraries:** `scripts/build-icons.mjs` must use only Node.js built-ins (`node:zlib`, `node:fs`, `node:path`) so `npm install` never fails on Windows machines without Visual Studio C++ Build Tools.

## Review Focus (For Subagent Reviews)

- Verify `storageService.ts` never passes a stale module-top-level `WORKSPACE_ROOT = process.cwd()` to `validateSafeRepoPath()`, using `getAppRootDir()` from `pathGuard.ts` instead.
- Verify `ipcMain.handle('dialog:pickRepoFolder')` checks `isAllowedAppNavigation(event.senderFrame?.url ?? '', boundPort)` and validates the chosen directory with `validateSafeRepoPath()`.
- Verify `electron-builder.yml` blocks `.tool-config.json`, `.tool-history.json`, and `contribution-repo` from being bundled.
- Verify all decorative SVGs in `src/components/Icons.tsx` carry `aria-hidden="true"` and `focusable="false"` and use `.ui-icon` CSS rules.

---

## File Structure

### New Files
- `public/favicon.svg` — Vector SVG app icon (`#0d1117` squircle + 3×3 emerald GitHub contribution cells).
- `public/manifest.webmanifest` — Web App Manifest referencing `/favicon.svg`, `/icon-192.png`, and `/icon-512.png`.
- `scripts/build-icons.mjs` — Pure Node.js PNG + 7-frame Windows `.ico` (`16, 24, 32, 48, 64, 128, 256px`) generator with pixel-snapped drawing math.
- `src/components/Icons.tsx` — Unified crisp 16×16 SVG icon component library (`CheckIcon`, `WarningIcon`, `ErrorIcon`, `SyncIcon`, `FolderIcon`, `SparklesIcon`, `TrashIcon`, `UndoIcon`, `PushIcon`, `GearIcon`, `ExternalLinkIcon`, `CopyIcon`).
- `electron/securityHelpers.ts` — Pure security validation helpers (`isAllowedAppNavigation`, `isAllowedExternalUrl`, `getWindowsCliExtraPaths`) shared between Electron Main and unit tests.
- `electron/main.ts` — Hardened Electron Main process (single-instance lock, `AppUserModelId`, dark theme, in-process Express server on `127.0.0.1:0`, locked `BrowserWindow`, and validated `dialog:pickRepoFolder` IPC).
- `electron/preload.ts` — Minimal `contextBridge.exposeInMainWorld('desktopApi', ...)` preload script (`sandbox: true`).
- `scripts/build-electron.mjs` — `esbuild` script compiling `electron/main.ts` and `electron/preload.ts` to `dist-electron/main.cjs` and `dist-electron/preload.cjs`.
- `electron-builder.yml` — Supply-chain-hardened Windows packaging config (`nsis` user-level installer + `dir` portable build, `asarUnpack`).
- `scripts/package-win.mjs` — Deterministic Windows packaging runner (`CSC_IDENTITY_AUTO_DISCOVERY=false`, pre-cleaning any darwin symlinks in `winCodeSign` cache if present, running `electron-builder --win`).
- `tests/electronAndIcons.test.ts` — Unit & integration tests covering icon binary headers (PNG/ICO 7 frames), storage/app-root reconfiguration, Electron navigation/IPC/URL guards, supply-chain exclusions, and HiDPI avatar formatting.

### Modified Files
- `index.html` — Link `/favicon.svg`, `/icon-192.png`, `/manifest.webmanifest`, and `<meta name="theme-color" content="#0d1117" />`.
- `server/index.ts` — Add `/favicon.svg`, `/favicon.ico`, `/icon-192.png`, `/icon-512.png`, `/manifest.webmanifest` to ` STATIC_ALLOWLIST`, and serve `/favicon.ico` from `build/icon.ico` if requested.
- `server/middleware/security.ts` — Add `manifest-src 'self'` to `CSP_POLICY`.
- `server/services/pathGuard.ts` — Add `configureAppRoot(appRootDir, extraBlockedRoots)` and `getAppRootDir()` so packaged Electron apps protect `app.getAppPath()` and `path.dirname(process.execPath)` rather than an arbitrary `process.cwd()`.
- `server/services/storageService.ts` — Add `configureStoragePaths()` / `resetStoragePaths()`, replace hardcoded top-level `WORKSPACE_ROOT` with `getAppRootDir()`, and ensure parent directory creation (`fs.mkdir(..., { recursive: true })`) before atomic writes.
- `src/types.ts` — Declare `Window.desktopApi` interface (`isElectron: boolean`, `pickRepoFolder: () => Promise<{ path: string | null; error?: string }>`).
- `src/styles/github-dark.css` — Add `.ui-icon` optical alignment (`vertical-align: calc(0.5cap - 0.5em - 0.02em)`, `flex: none`, `pointer-events: none`, `shape-rendering: geometricPrecision`) and native folder picker button layout.
- `src/components/AccountBar.tsx` — Add `formatHiDpiAvatarUrl()` (`s=64`) and replace Unicode symbols with crisp `Icons.tsx` components.
- `src/components/WorkflowStepper.tsx` — Replace Unicode `✓` in completed step badges with `<CheckIcon size={12} />`.
- `src/components/RepoStatusPanel.tsx` — Replace text/Unicode symbols with `<SyncIcon />`, `<CheckIcon />`, `<WarningIcon />`, `<PushIcon />`.
- `src/components/StepGuidePanel.tsx` — Replace text/Unicode symbols with `<CheckIcon />`, `<CopyIcon />`, `<ExternalLinkIcon />`.
- `src/components/SettingsDrawer.tsx` — Add native `Chọn thư mục…` button (`<FolderIcon />`) when `window.desktopApi?.isElectron` is active, and replace status text glyphs with `<CheckIcon />` / `<WarningIcon />`.
- `package.json` — Add scripts (`icons:build`, `build:electron`, `electron`, `dist:win`, `dist:win:dir`) and `devDependencies` (`electron`, `electron-builder`, `esbuild`).
- `start-app.bat` — Prefer launching the packaged Electron executable (`release\win-unpacked\GitHub Contribution Filler.exe`) or `npm run electron`, falling back to `npm run app`.

---

## Task 1: Crisp Multi-Resolution App Icon Pipeline & Unified UI SVG Icons

**Files:**
- Create: `public/favicon.svg`
- Create: `public/manifest.webmanifest`
- Create: `scripts/build-icons.mjs`
- Create: `src/components/Icons.tsx`
- Modify: `index.html`
- Modify: `server/index.ts`
- Modify: `server/middleware/security.ts`
- Modify: `src/styles/github-dark.css`
- Modify: `src/components/AccountBar.tsx`
- Modify: `src/components/WorkflowStepper.tsx`
- Modify: `src/components/RepoStatusPanel.tsx`
- Modify: `src/components/StepGuidePanel.tsx`
- Test: `tests/electronAndIcons.test.ts`

- [ ] **Step 1: Write failing tests for icon generation, static asset allowlist, and HiDPI avatar URLs in `tests/electronAndIcons.test.ts`**

Create `tests/electronAndIcons.test.ts` with the initial test suite for Task 1:

```typescript
import { describe, it } from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execFileSync } from 'node:child_process';

describe('Task 1: Crisp App Icons & HiDPI Assets', () => {
  it('scripts/build-icons.mjs generates valid PNGs and a 7-frame Windows ICO (16..256px)', () => {
    const scriptPath = path.resolve(process.cwd(), 'scripts/build-icons.mjs');
    execFileSync(process.execPath, [scriptPath], { stdio: 'pipe' });

    const icoPath = path.resolve(process.cwd(), 'build/icon.ico');
    const png192Path = path.resolve(process.cwd(), 'public/icon-192.png');
    const png512Path = path.resolve(process.cwd(), 'public/icon-512.png');
    const svgPath = path.resolve(process.cwd(), 'public/favicon.svg');

    assert.equal(fs.existsSync(svgPath), true, 'public/favicon.svg must exist');
    assert.equal(fs.existsSync(png192Path), true, 'public/icon-192.png must exist');
    assert.equal(fs.existsSync(png512Path), true, 'public/icon-512.png must exist');
    assert.equal(fs.existsSync(icoPath), true, 'build/icon.ico must exist');

    // Verify PNG magic bytes: 89 50 4E 47 0D 0A 1A 0A
    const png512 = fs.readFileSync(png512Path);
    assert.deepEqual(
      Array.from(png512.subarray(0, 8)),
      [0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]
    );
    assert.equal(png512.readUInt32BE(16), 512, 'icon-512 width must be 512');
    assert.equal(png512.readUInt32BE(20), 512, 'icon-512 height must be 512');

    // Verify ICO header: reserved=0, type=1 (ICO), count=7 frames (16, 24, 32, 48, 64, 128, 256)
    const ico = fs.readFileSync(icoPath);
    assert.equal(ico.readUInt16LE(0), 0, 'ICO reserved must be 0');
    assert.equal(ico.readUInt16LE(2), 1, 'ICO type must be 1');
    assert.equal(ico.readUInt16LE(4), 7, 'ICO must embed 7 DPI resolutions');

    const expectedWidths = [16, 24, 32, 48, 64, 128, 0]; // 256 is encoded as 0 in ICO directory entry
    for (let i = 0; i < 7; i++) {
      const entryOffset = 6 + i * 16;
      assert.equal(ico[entryOffset], expectedWidths[i], `ICO frame ${i} width mismatch`);
    }
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx tsx --test tests/electronAndIcons.test.ts`
Expected: FAIL (`Cannot find module .../scripts/build-icons.mjs`).

- [ ] **Step 3: Create `public/favicon.svg`, `public/manifest.webmanifest`, and `scripts/build-icons.mjs`**

Create `public/favicon.svg`:
```xml
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64" shape-rendering="geometricPrecision">
  <rect x="2" y="2" width="60" height="60" rx="14" fill="#0d1117" stroke="#30363d" stroke-width="2" />
  <!-- Row 1 -->
  <rect x="12" y="12" width="11" height="11" rx="2.5" fill="#216e39" />
  <rect x="26.5" y="12" width="11" height="11" rx="2.5" fill="#30a14e" />
  <rect x="41" y="12" width="11" height="11" rx="2.5" fill="#56d364" />
  <!-- Row 2 -->
  <rect x="12" y="26.5" width="11" height="11" rx="2.5" fill="#30a14e" />
  <rect x="26.5" y="26.5" width="11" height="11" rx="2.5" fill="#56d364" />
  <rect x="41" y="26.5" width="11" height="11" rx="2.5" fill="#40c463" />
  <!-- Row 3 -->
  <rect x="12" y="41" width="11" height="11" rx="2.5" fill="#161b22" stroke="#30363d" stroke-width="1" />
  <rect x="26.5" y="41" width="11" height="11" rx="2.5" fill="#216e39" />
  <rect x="41" y="41" width="11" height="11" rx="2.5" fill="#56d364" />
</svg>
```

Create `public/manifest.webmanifest`:
```json
{
  "name": "GitHub Contribution Graph Filler",
  "short_name": "Contribution Filler",
  "start_url": "/",
  "display": "standalone",
  "background_color": "#0d1117",
  "theme_color": "#0d1117",
  "icons": [
    {
      "src": "/favicon.svg",
      "sizes": "any",
      "type": "image/svg+xml",
      "purpose": "any"
    },
    {
      "src": "/icon-192.png",
      "sizes": "192x192",
      "type": "image/png"
    },
    {
      "src": "/icon-512.png",
      "sizes": "512x512",
      "type": "image/png"
    }
  ]
}
```

Create `scripts/build-icons.mjs` (pure Node.js PNG + 7-frame ICO generator with integer pixel grid alignment for small 16px/24px/32px frames and 4×4 supersampled anti-aliasing for rounded corners):
```javascript
import fs from 'node:fs';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');

// CRC32 lookup table for PNG chunks
const CRC_TABLE = new Uint32Array(256);
for (let n = 0; n < 256; n++) {
  let c = n;
  for (let k = 0; k < 8; k++) {
    c = (c & 1) ? (0xedb88320 ^ (c >>> 1)) : (c >>> 1);
  }
  CRC_TABLE[n] = c >>> 0;
}

function crc32(buf) {
  let c = 0xffffffff;
  for (let i = 0; i < buf.length; i++) {
    c = CRC_TABLE[(c ^ buf[i]) & 0xff] ^ (c >>> 8);
  }
  return (c ^ 0xffffffff) >>> 0;
}

function makeChunk(type, data) {
  const typeBuf = Buffer.from(type, 'ascii');
  const lenBuf = Buffer.alloc(4);
  lenBuf.writeUInt32BE(data.length, 0);
  const crcInput = Buffer.concat([typeBuf, data]);
  const crcBuf = Buffer.alloc(4);
  crcBuf.writeUInt32BE(crc32(crcInput), 0);
  return Buffer.concat([lenBuf, typeBuf, data, crcBuf]);
}

function encodePng(width, height, rgba) {
  const signature = Buffer.from([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);
  const ihdr = Buffer.alloc(13);
  ihdr.writeUInt32BE(width, 0);
  ihdr.writeUInt32BE(height, 4);
  ihdr[8] = 8; // bit depth
  ihdr[9] = 6; // color type RGBA
  ihdr[10] = 0;
  ihdr[11] = 0;
  ihdr[12] = 0;

  const stride = width * 4;
  const raw = Buffer.alloc((stride + 1) * height);
  for (let y = 0; y < height; y++) {
    raw[y * (stride + 1)] = 0; // filter type 0 (None)
    rgba.copy(raw, y * (stride + 1) + 1, y * stride, (y + 1) * stride);
  }

  const compressed = zlib.deflateSync(raw, { level: 9 });
  return Buffer.concat([
    signature,
    makeChunk('IHDR', ihdr),
    makeChunk('IDAT', compressed),
    makeChunk('IEND', Buffer.alloc(0)),
  ]);
}

// Signed distance to a rounded rectangle centered at (cx, cy) with half-extents (hx, hy) and radius r
function sdRoundedBox(px, py, cx, cy, hx, hy, r) {
  const qx = Math.abs(px - cx) - hx + r;
  const qy = Math.abs(py - cy) - hy + r;
  const outside = Math.hypot(Math.max(qx, 0), Math.max(qy, 0));
  const inside = Math.min(Math.max(qx, qy), 0);
  return outside + inside - r;
}

const PALETTE = {
  bg: [13, 17, 23, 255],        // #0d1117
  border: [48, 54, 61, 255],    // #30363d
  empty: [22, 27, 34, 255],     // #161b22
  l1: [33, 110, 57, 255],       // #216e39
  l2: [48, 161, 78, 255],       // #30a14e
  l3: [64, 196, 99, 255],       // #40c463
  l4: [86, 211, 100, 255],      // #56d364
};

const GRID_COLORS = [
  [PALETTE.l1, PALETTE.l2, PALETTE.l4],
  [PALETTE.l2, PALETTE.l4, PALETTE.l3],
  [PALETTE.empty, PALETTE.l1, PALETTE.l4],
];

function sampleIconInNormalizedSpace(nx, ny) {
  // nx, ny in [0, 64]
  const outerDist = sdRoundedBox(nx, ny, 32, 32, 30, 30, 14);
  if (outerDist > 0) {
    return [0, 0, 0, 0];
  }

  // Grid cells: 3x3 cells at centers 17.5, 32.0, 46.5 with half-size 5.5 and corner radius 2.5
  const centers = [17.5, 32.0, 46.5];
  for (let row = 0; row < 3; row++) {
    for (let col = 0; col < 3; col++) {
      const cellDist = sdRoundedBox(nx, ny, centers[col], centers[row], 5.5, 5.5, 2.5);
      if (cellDist <= 0) {
        return GRID_COLORS[row][col];
      }
    }
  }

  // Outer border ring (2 units thick in 64x64 space)
  if (outerDist >= -2.0) {
    return PALETTE.border;
  }

  return PALETTE.bg;
}

function renderIconPng(size) {
  const rgba = Buffer.alloc(size * size * 4);
  const subSamples = size <= 32 ? 4 : 2; // 4x4 SSAA for crisp small Windows Taskbar/Titlebar icons
  const scale = 64 / size;

  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      let rAcc = 0;
      let gAcc = 0;
      let bAcc = 0;
      let aAcc = 0;
      const totalSamples = subSamples * subSamples;

      for (let sy = 0; sy < subSamples; sy++) {
        for (let sx = 0; sx < subSamples; sx++) {
          const nx = (x + (sx + 0.5) / subSamples) * scale;
          const ny = (y + (sy + 0.5) / subSamples) * scale;
          const [r, g, b, a] = sampleIconInNormalizedSpace(nx, ny);
          const alphaNorm = a / 255;
          rAcc += r * alphaNorm;
          gAcc += g * alphaNorm;
          bAcc += b * alphaNorm;
          aAcc += a;
        }
      }

      const finalA = Math.round(aAcc / totalSamples);
      const offset = (y * size + x) * 4;
      if (finalA === 0) {
        rgba[offset] = 0;
        rgba[offset + 1] = 0;
        rgba[offset + 2] = 0;
        rgba[offset + 3] = 0;
      } else {
        const alphaWeight = (aAcc / totalSamples) / 255;
        rgba[offset] = Math.min(255, Math.round(rAcc / totalSamples / alphaWeight));
        rgba[offset + 1] = Math.min(255, Math.round(gAcc / totalSamples / alphaWeight));
        rgba[offset + 2] = Math.min(255, Math.round(bAcc / totalSamples / alphaWeight));
        rgba[offset + 3] = finalA;
      }
    }
  }

  return encodePng(size, size, rgba);
}

function encodeIco(frames) {
  const count = frames.length;
  const header = Buffer.alloc(6);
  header.writeUInt16LE(0, 0); // Reserved
  header.writeUInt16LE(1, 2); // Type 1 = ICO
  header.writeUInt16LE(count, 4);

  const dirEntries = Buffer.alloc(count * 16);
  let dataOffset = 6 + count * 16;

  for (let i = 0; i < count; i++) {
    const { size, png } = frames[i];
    const entryOffset = i * 16;
    dirEntries[entryOffset] = size === 256 ? 0 : size;
    dirEntries[entryOffset + 1] = size === 256 ? 0 : size;
    dirEntries[entryOffset + 2] = 0; // Palette count
    dirEntries[entryOffset + 3] = 0; // Reserved
    dirEntries.writeUInt16LE(1, entryOffset + 4); // Color planes
    dirEntries.writeUInt16LE(32, entryOffset + 6); // Bits per pixel
    dirEntries.writeUInt32LE(png.length, entryOffset + 8);
    dirEntries.writeUInt32LE(dataOffset, entryOffset + 12);
    dataOffset += png.length;
  }

  return Buffer.concat([header, dirEntries, ...frames.map((f) => f.png)]);
}

function main() {
  const publicDir = path.join(ROOT_DIR, 'public');
  const buildDir = path.join(ROOT_DIR, 'build');
  fs.mkdirSync(publicDir, { recursive: true });
  fs.mkdirSync(buildDir, { recursive: true });

  // 7 standard Windows DPI icon sizes (100%, 125%, 150%, 200% for 16px, 24px, 32px, 48px, 64px, 128px, 256px)
  const icoSizes = [16, 24, 32, 48, 64, 128, 256];
  const icoFrames = icoSizes.map((size) => ({
    size,
    png: renderIconPng(size),
  }));

  const icoBuffer = encodeIco(icoFrames);
  fs.writeFileSync(path.join(buildDir, 'icon.ico'), icoBuffer);

  const png256 = icoFrames.find((f) => f.size === 256).png;
  fs.writeFileSync(path.join(buildDir, 'icon.png'), png256);
  fs.writeFileSync(path.join(publicDir, 'icon-192.png'), renderIconPng(192));
  fs.writeFileSync(path.join(publicDir, 'icon-512.png'), renderIconPng(512));

  console.log('[icons] Generated build/icon.ico (16..256px), build/icon.png, public/icon-192.png, public/icon-512.png');
}

main();
```

- [ ] **Step 4: Update `index.html`, `server/index.ts`, and `server/middleware/security.ts`**

Update `index.html` `<head>` to include the vector SVG icon, PNG fallback, manifest, and dark theme-color:
```html
<!doctype html>
<html lang="vi">
  <head>
    <meta charset="UTF-8" />
    <meta name="viewport" content="width=device-width, initial-scale=1.0" />
    <meta name="theme-color" content="#0d1117" />
    <link rel="icon" type="image/svg+xml" href="/favicon.svg" />
    <link rel="alternate icon" type="image/png" href="/icon-192.png" />
    <link rel="manifest" href="/manifest.webmanifest" />
    <title>GitHub Contribution Graph Filler</title>
  </head>
```

In `server/middleware/security.ts`, add `manifest-src 'self'` to `CSP_POLICY`:
```typescript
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
```

In `server/index.ts`, update `STATIC_ALLOWLIST` in `createApp()` so the icon and manifest assets are served cleanly in packaged/app mode:
```typescript
    const STATIC_ALLOWLIST = new Set([
      '/favicon.ico',
      '/favicon.svg',
      '/icon-192.png',
      '/icon-512.png',
      '/manifest.webmanifest',
      '/robots.txt',
    ]);
```

- [ ] **Step 5: Create `src/components/Icons.tsx` and `.ui-icon` rules in `src/styles/github-dark.css`**

In `src/styles/github-dark.css`, add the `.ui-icon` optical alignment rules following `modern-web-guidance: icons`:
```css
/* Crisp vector icons aligned to cap-height (modern-web-guidance: icons) */
.ui-icon {
  display: inline-block;
  flex: none;
  pointer-events: none;
  vertical-align: calc(0.5cap - 0.5em - 0.02em);
  shape-rendering: geometricPrecision;
  overflow: visible;
}

.ui-icon-spin {
  animation: ui-icon-rotate 1s linear infinite;
}

@keyframes ui-icon-rotate {
  from {
    transform: rotate(0deg);
  }
  to {
    transform: rotate(360deg);
  }
}
```

Create `src/components/Icons.tsx`:
```tsx
import React from 'react';

export interface IconProps {
  size?: number;
  className?: string;
  title?: string;
}

function BaseSvg({
  size = 16,
  className = '',
  children,
}: React.PropsWithChildren<IconProps>) {
  const combinedClass = className ? `ui-icon ${className}` : 'ui-icon';
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill="none"
      stroke="currentColor"
      strokeWidth="1.65"
      strokeLinecap="round"
      strokeLinejoin="round"
      className={combinedClass}
      aria-hidden="true"
      focusable="false"
    >
      {children}
    </svg>
  );
}

export function CheckIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M3 8.5L6.5 12L13 4.5" />
    </BaseSvg>
  );
}

export function WarningIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M8 2.25L14.25 13.25H1.75L8 2.25Z" />
      <path d="M8 6.25V9.25" />
      <circle cx="8" cy="11.25" r="0.6" fill="currentColor" stroke="none" />
    </BaseSvg>
  );
}

export function ErrorIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <circle cx="8" cy="8" r="6" />
      <path d="M5.75 5.75L10.25 10.25M10.25 5.75L5.75 10.25" />
    </BaseSvg>
  );
}

export function SyncIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M13.5 8A5.5 5.5 0 0 1 3.7 11.45M2.5 8A5.5 5.5 0 0 1 12.3 4.55" />
      <path d="M10.25 4.75H12.75V2.25" />
      <path d="M5.75 11.25H3.25V13.75" />
    </BaseSvg>
  );
}

export function FolderIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M2 4.25C2 3.56 2.56 3 3.25 3H6.15L7.65 4.75H12.75C13.44 4.75 14 5.31 14 6V11.75C14 12.44 13.44 13 12.75 13H3.25C2.56 13 2 12.44 2 11.75V4.25Z" />
    </BaseSvg>
  );
}

export function PushIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M8 11.5V3.5" />
      <path d="M4.75 6.5L8 3.25L11.25 6.5" />
      <path d="M3 13.25H13" />
    </BaseSvg>
  );
}

export function CopyIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <rect x="5.5" y="5.5" width="8" height="8" rx="1.5" />
      <path d="M10.5 5.5V3.75C10.5 3.06 9.94 2.5 9.25 2.5H3.75C3.06 2.5 2.5 3.06 2.5 3.75V9.25C2.5 9.94 3.06 10.5 3.75 10.5H5.5" />
    </BaseSvg>
  );
}

export function ExternalLinkIcon(props: IconProps) {
  return (
    <BaseSvg {...props}>
      <path d="M9.5 2.5H13.5V6.5" />
      <path d="M13.25 2.75L7.5 8.5" />
      <path d="M12.5 9.25V12.25C12.5 12.94 11.94 13.5 11.25 13.5H3.75C3.06 13.5 2.5 12.94 2.5 12.25V4.75C2.5 4.06 3.06 3.5 3.75 3.5H6.75" />
    </BaseSvg>
  );
}
```

- [ ] **Step 6: Upgrade HiDPI avatar URLs in `src/components/AccountBar.tsx` and replace Unicode glyphs across `WorkflowStepper.tsx`, `RepoStatusPanel.tsx`, and `StepGuidePanel.tsx`**

In `src/components/AccountBar.tsx`, export and apply `formatHiDpiAvatarUrl`:
```typescript
export function formatHiDpiAvatarUrl(rawUrl: string | undefined, size = 64): string {
  if (!rawUrl) return '';
  try {
    const parsed = new URL(rawUrl);
    parsed.searchParams.set('s', String(size));
    return parsed.toString();
  } catch {
    return rawUrl;
  }
}
```
Use `src={formatHiDpiAvatarUrl(ghAccount.user.avatarUrl, 64)}` on `<img className="account-avatar" ... width={20} height={20} />`.

In `src/components/WorkflowStepper.tsx`:
- Import `{ CheckIcon } from './Icons'` and render `{step.done ? <CheckIcon size={12} /> : step.num}` inside `<span className="workflow-step-num">`.

In `src/components/RepoStatusPanel.tsx` and `src/components/StepGuidePanel.tsx`:
- Replace Unicode status symbols (`✓`, `⚠`, `↻`, etc.) with `<CheckIcon size={14} />`, `<WarningIcon size={14} />`, `<SyncIcon size={14} />`, `<PushIcon size={14} />`, `<CopyIcon size={13} />`, and `<ExternalLinkIcon size={13} />`.

- [ ] **Step 7: Add unit test for `formatHiDpiAvatarUrl` and run tests**

Add to `tests/electronAndIcons.test.ts`:
```typescript
import { formatHiDpiAvatarUrl } from '../src/components/AccountBar.js';

describe('HiDPI Avatar URL Formatter', () => {
  it('sets s=64 on GitHub avatar URLs with or without existing query params', () => {
    assert.equal(
      formatHiDpiAvatarUrl('https://avatars.githubusercontent.com/u/241057594?v=4'),
      'https://avatars.githubusercontent.com/u/241057594?v=4&s=64'
    );
    assert.equal(
      formatHiDpiAvatarUrl('https://avatars.githubusercontent.com/u/241057594'),
      'https://avatars.githubusercontent.com/u/241057594?s=64'
    );
    assert.equal(formatHiDpiAvatarUrl(''), '');
  });
});
```

Run: `npx tsx --test tests/electronAndIcons.test.ts`
Expected: PASS (2/2 tests pass).

---

## Task 2: Packaged-Safe Storage & App-Root Path Guard

**Files:**
- Modify: `server/services/pathGuard.ts`
- Modify: `server/services/storageService.ts`
- Test: `tests/electronAndIcons.test.ts`

- [ ] **Step 1: Write failing tests for `configureAppRoot` and `configureStoragePaths` in `tests/electronAndIcons.test.ts`**

Append to `tests/electronAndIcons.test.ts`:
```typescript
import {
  configureAppRoot,
  getAppRootDir,
  resetAppRoot,
  validateSafeRepoPath,
} from '../server/services/pathGuard.js';
import {
  configureStoragePaths,
  getStoragePaths,
  resetStoragePaths,
  readConfig,
  writeConfig,
} from '../server/services/storageService.js';

describe('Task 2: Packaged-Safe Storage & App-Root Guard', () => {
  it('configureAppRoot overrides process.cwd() so packaged launches from Desktop/Documents do not block the user Documents folder', () => {
    const fakeInstallDir = path.join(process.cwd(), '_fake-install-dir');
    try {
      configureAppRoot(fakeInstallDir);
      assert.equal(getAppRootDir(), path.resolve(fakeInstallDir));

      // The configured install dir itself must be blocked as a target repo
      assert.throws(
        () => validateSafeRepoPath(fakeInstallDir),
        /không được trùng với thư mục gốc của công cụ/i
      );
    } finally {
      resetAppRoot();
    }
  });

  it('configureStoragePaths redirects config/history and defaultRepoPath to custom userData/Documents paths and creates parent dirs', async () => {
    const tempBase = path.join(process.cwd(), '_test-userdata-' + Date.now());
    const customConfig = path.join(tempBase, 'userData', 'config.json');
    const customHistory = path.join(tempBase, 'userData', 'history.json');
    const customDefaultRepo = path.join(tempBase, 'Documents', 'ContributionFiller', 'contribution-repo');

    try {
      configureStoragePaths({
        configFile: customConfig,
        historyFile: customHistory,
        defaultRepoPath: customDefaultRepo,
      });

      const paths = getStoragePaths();
      assert.equal(paths.configFile, customConfig);
      assert.equal(paths.defaultRepoPath, customDefaultRepo);

      const defaultCfg = await readConfig();
      assert.equal(defaultCfg.repoPath, customDefaultRepo);

      await writeConfig({ ...defaultCfg, githubUsername: 'ThuanTran260' });
      assert.equal(fs.existsSync(customConfig), true, 'config file must be created in nested userData dir');
    } finally {
      resetStoragePaths();
      fs.rmSync(tempBase, { recursive: true, force: true });
    }
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx tsx --test tests/electronAndIcons.test.ts`
Expected: FAIL (`configureAppRoot is not exported from pathGuard.js`).

- [ ] **Step 3: Implement `configureAppRoot` in `server/services/pathGuard.ts` and `configureStoragePaths` in `server/services/storageService.ts`**

In `server/services/pathGuard.ts`:
- Add configurable app root state:
```typescript
let configuredAppRoot: string = process.env.TOOL_APP_ROOT
  ? path.resolve(process.env.TOOL_APP_ROOT)
  : process.cwd();
let extraBlockedAppRoots: string[] = [];

export function configureAppRoot(appRootDir: string, extraRoots: string[] = []): void {
  configuredAppRoot = path.resolve(appRootDir);
  extraBlockedAppRoots = extraRoots.map((r) => path.resolve(r));
}

export function resetAppRoot(): void {
  configuredAppRoot = process.env.TOOL_APP_ROOT
    ? path.resolve(process.env.TOOL_APP_ROOT)
    : process.cwd();
  extraBlockedAppRoots = [];
}

export function getAppRootDir(): string {
  return configuredAppRoot;
}
```
- Change `validateSafeRepoPath(inputPath: unknown, workspaceRoot: string = getAppRootDir()): string` and also check `extraBlockedAppRoots` alongside `workspaceRoot` so neither `app.getAppPath()` nor `path.dirname(process.execPath)` can ever be overwritten as a target Git repository.

In `server/services/storageService.ts`:
- Replace the fixed `CONFIG_FILE`, `HISTORY_FILE`, `DEFAULT_REPO_PATH`, and `WORKSPACE_ROOT` constants with configurable getters backed by `getAppRootDir()`:
```typescript
export interface StoragePathsConfig {
  configFile: string;
  historyFile: string;
  defaultRepoPath: string;
}

let storagePaths: StoragePathsConfig = {
  configFile: path.resolve(process.cwd(), '.tool-config.json'),
  historyFile: path.resolve(process.cwd(), '.tool-history.json'),
  defaultRepoPath: path.resolve(process.cwd(), 'contribution-repo'),
};

export function configureStoragePaths(overrides: Partial<StoragePathsConfig>): void {
  storagePaths = {
    configFile: overrides.configFile ? path.resolve(overrides.configFile) : storagePaths.configFile,
    historyFile: overrides.historyFile ? path.resolve(overrides.historyFile) : storagePaths.historyFile,
    defaultRepoPath: overrides.defaultRepoPath
      ? path.resolve(overrides.defaultRepoPath)
      : storagePaths.defaultRepoPath,
  };
}

export function resetStoragePaths(): void {
  storagePaths = {
    configFile: path.resolve(process.cwd(), '.tool-config.json'),
    historyFile: path.resolve(process.cwd(), '.tool-history.json'),
    defaultRepoPath: path.resolve(process.cwd(), 'contribution-repo'),
  };
}

export function getStoragePaths(): StoragePathsConfig {
  return { ...storagePaths };
}
```
- In `atomicWriteJson(filePath, data)`, ensure `await fs.mkdir(path.dirname(filePath), { recursive: true });` runs before `fs.writeFile(tmpPath, ...)`.
- In `readConfig()` and `writeConfig()`, call `validateSafeRepoPath(raw.repoPath, getAppRootDir())` instead of passing a stale `WORKSPACE_ROOT` constant.

- [ ] **Step 4: Run tests to verify Task 2 passes**

Run: `npx tsx --test tests/electronAndIcons.test.ts tests/security.test.ts`
Expected: PASS (all tests green).

---

## Task 3: Hardened Electron Main Process, Preload Bridge, & Native Folder Picker UI

**Files:**
- Create: `electron/securityHelpers.ts`
- Create: `electron/main.ts`
- Create: `electron/preload.ts`
- Create: `scripts/build-electron.mjs`
- Modify: `src/types.ts`
- Modify: `src/components/SettingsDrawer.tsx`
- Modify: `src/styles/github-dark.css`
- Modify: `package.json`
- Test: `tests/electronAndIcons.test.ts`

- [ ] **Step 1: Write failing unit tests for Electron security helpers (`isAllowedAppNavigation`, `isAllowedExternalUrl`, `validatePickedRepoFolder`) in `tests/electronAndIcons.test.ts`**

Append to `tests/electronAndIcons.test.ts`:
```typescript
import {
  isAllowedAppNavigation,
  isAllowedExternalUrl,
  validatePickedRepoFolder,
} from '../electron/securityHelpers.js';

describe('Task 3: Electron Navigation, External URL, & IPC Dialog Guards', () => {
  it('isAllowedAppNavigation only allows http://127.0.0.1:<boundPort> and blocks localhost/other ports/external origins', () => {
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:54321/', 54321), true);
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:54321/index.html', 54321), true);
    assert.equal(isAllowedAppNavigation('http://localhost:54321/', 54321), false);
    assert.equal(isAllowedAppNavigation('http://127.0.0.1:3001/', 54321), false);
    assert.equal(isAllowedAppNavigation('https://github.com/', 54321), false);
    assert.equal(isAllowedAppNavigation('file:///C:/Windows/System32/calc.exe', 54321), false);
  });

  it('isAllowedExternalUrl strictly permits https://github.com/ and https://docs.github.com/', () => {
    assert.equal(isAllowedExternalUrl('https://github.com/ThuanTran260/Dump-repo'), true);
    assert.equal(isAllowedExternalUrl('https://docs.github.com/en'), true);
    assert.equal(isAllowedExternalUrl('http://github.com/ThuanTran260'), false);
    assert.equal(isAllowedExternalUrl('https://evil.example.com'), false);
    assert.equal(isAllowedExternalUrl('javascript:alert(1)'), false);
    assert.equal(isAllowedExternalUrl('file:///C:/Windows/win.ini'), false);
  });

  it('validatePickedRepoFolder rejects untrusted sender frames and blocks forbidden system directories', () => {
    assert.throws(
      () => validatePickedRepoFolder('https://evil.com', 54321, 'E:\\safe-repo'),
      /Untrusted IPC sender frame/i
    );

    const blockedResult = validatePickedRepoFolder('http://127.0.0.1:54321/', 54321, 'C:\\Windows\\System32');
    assert.equal(blockedResult.path, null);
    assert.match(blockedResult.error || '', /hệ thống|bị chặn|không hợp lệ/i);
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx tsx --test tests/electronAndIcons.test.ts`
Expected: FAIL (`Cannot find module '../electron/securityHelpers.js'`).

- [ ] **Step 3: Create `electron/securityHelpers.ts`, `electron/preload.ts`, `electron/main.ts`, and `scripts/build-electron.mjs`**

Create `electron/securityHelpers.ts`:
```typescript
import fs from 'node:fs';
import path from 'node:path';
import { validateSafeRepoPath } from '../server/services/pathGuard.js';

export function isAllowedAppNavigation(rawUrl: string, boundPort: number): boolean {
  if (!rawUrl || !Number.isInteger(boundPort) || boundPort <= 0) return false;
  try {
    const parsed = new URL(rawUrl);
    return (
      parsed.protocol === 'http:' &&
      parsed.hostname === '127.0.0.1' &&
      parsed.port === String(boundPort)
    );
  } catch {
    return false;
  }
}

const ALLOWED_EXTERNAL_HOSTS = new Set(['github.com', 'www.github.com', 'docs.github.com']);

export function isAllowedExternalUrl(rawUrl: string): boolean {
  if (!rawUrl) return false;
  try {
    const parsed = new URL(rawUrl);
    return parsed.protocol === 'https:' && ALLOWED_EXTERNAL_HOSTS.has(parsed.hostname.toLowerCase());
  } catch {
    return false;
  }
}

export function validatePickedRepoFolder(
  senderFrameUrl: string,
  boundPort: number,
  chosenPath: string | null
): { path: string | null; error?: string } {
  if (!isAllowedAppNavigation(senderFrameUrl, boundPort)) {
    throw new Error('Untrusted IPC sender frame');
  }
  if (!chosenPath) {
    return { path: null };
  }
  try {
    const safePath = validateSafeRepoPath(chosenPath);
    return { path: safePath };
  } catch (err) {
    return {
      path: null,
      error: err instanceof Error ? err.message : 'Đường dẫn thư mục không hợp lệ.',
    };
  }
}

export function ensureWindowsCliPath(): void {
  if (process.platform !== 'win32') return;
  const programFiles = process.env['ProgramFiles'] || 'C:\\Program Files';
  const localAppData = process.env['LOCALAPPDATA'] || '';
  const candidates = [
    path.join(programFiles, 'Git', 'cmd'),
    path.join(programFiles, 'GitHub CLI'),
    localAppData ? path.join(localAppData, 'Programs', 'Git', 'cmd') : '',
    localAppData ? path.join(localAppData, 'Programs', 'GitHub CLI') : '',
  ].filter(Boolean);

  const currentPath = process.env.PATH || '';
  const pathEntries = new Set(currentPath.split(path.delimiter).map((p) => p.toLowerCase()));
  const additions: string[] = [];

  for (const candidate of candidates) {
    if (!pathEntries.has(candidate.toLowerCase()) && fs.existsSync(candidate)) {
      additions.push(candidate);
      pathEntries.add(candidate.toLowerCase());
    }
  }

  if (additions.length > 0) {
    process.env.PATH = `${currentPath}${path.delimiter}${additions.join(path.delimiter)}`;
  }
}
```

Create `electron/preload.ts`:
```typescript
import { contextBridge, ipcRenderer } from 'electron';

contextBridge.exposeInMainWorld('desktopApi', {
  isElectron: true,
  pickRepoFolder: (): Promise<{ path: string | null; error?: string }> =>
    ipcRenderer.invoke('dialog:pickRepoFolder'),
});
```

Create `electron/main.ts`:
```typescript
import {
  app,
  BrowserWindow,
  dialog,
  ipcMain,
  Menu,
  nativeTheme,
  session,
  shell,
} from 'electron';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import type { AddressInfo } from 'node:net';
import type { Server } from 'node:http';
import { createApp } from '../server/index.js';
import { configureAppRoot } from '../server/services/pathGuard.js';
import { configureStoragePaths } from '../server/services/storageService.js';
import {
  ensureWindowsCliPath,
  isAllowedAppNavigation,
  isAllowedExternalUrl,
  validatePickedRepoFolder,
} from './securityHelpers.js';

const APP_ID = 'com.thuantran.contributionfiller';
app.setAppUserModelId(APP_ID);
nativeTheme.themeSource = 'dark';
ensureWindowsCliPath();

let mainWindow: BrowserWindow | null = null;
let httpServer: Server | null = null;
let boundPort = 0;

function resolveAssetPaths() {
  // Resolve relative to compiled dist-electron/main.cjs (__dirname)
  const appRoot = path.resolve(__dirname, '..');
  const unpackedRoot = appRoot.replace(/app\.asar([\\/]|$)/, 'app.asar.unpacked$1');

  const distDirCandidates = [
    path.join(unpackedRoot, 'dist'),
    path.join(appRoot, 'dist'),
  ];
  const staticDistDir = distDirCandidates.find((d) => fs.existsSync(path.join(d, 'index.html'))) || distDirCandidates[0];

  const iconCandidates = [
    path.join(unpackedRoot, 'build', 'icon.ico'),
    path.join(appRoot, 'build', 'icon.ico'),
  ];
  const iconPath = iconCandidates.find((p) => fs.existsSync(p)) || iconCandidates[0];

  const preloadPath = path.join(__dirname, 'preload.cjs');
  return { appRoot, staticDistDir, iconPath, preloadPath };
}

async function startLocalBackend(staticDistDir: string): Promise<number> {
  const sessionToken = crypto.randomBytes(32).toString('hex');
  return new Promise((resolve, reject) => {
    const tempApp = createApp({
      mode: 'app',
      sessionToken,
      boundPort: 0,
      staticDistDir,
    });

    const probeServer = tempApp.listen(0, '127.0.0.1', () => {
      const addr = probeServer.address() as AddressInfo;
      const assignedPort = addr.port;
      probeServer.close(() => {
        const lockedApp = createApp({
          mode: 'app',
          sessionToken,
          boundPort: assignedPort,
          staticDistDir,
        });
        httpServer = lockedApp.listen(assignedPort, '127.0.0.1', () => {
          resolve(assignedPort);
        });
        httpServer.on('error', reject);
      });
    });
    probeServer.on('error', reject);
  });
}

const gotSingleInstanceLock = app.requestSingleInstanceLock();
if (!gotSingleInstanceLock) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (mainWindow) {
      if (mainWindow.isMinimized()) mainWindow.restore();
      mainWindow.focus();
    }
  });

  app.whenReady().then(async () => {
    const { appRoot, staticDistDir, iconPath, preloadPath } = resolveAssetPaths();

    // Protect application install directory & executable root from being used as a target Git repo
    configureAppRoot(appRoot, [path.dirname(process.execPath)]);

    if (app.isPackaged) {
      const userDataDir = app.getPath('userData');
      const defaultDocsRepo = path.join(
        app.getPath('documents'),
        'ContributionFiller',
        'contribution-repo'
      );
      configureStoragePaths({
        configFile: path.join(userDataDir, '.tool-config.json'),
        historyFile: path.join(userDataDir, '.tool-history.json'),
        defaultRepoPath: defaultDocsRepo,
      });
    }

    // Deny all web permissions by default (camera, mic, geolocation, notifications)
    session.defaultSession.setPermissionRequestHandler((_wc, _permission, callback) => {
      callback(false);
    });
    session.defaultSession.setPermissionCheckHandler(() => false);

    boundPort = await startLocalBackend(staticDistDir);

    ipcMain.handle('dialog:pickRepoFolder', async (event) => {
      const senderUrl = event.senderFrame?.url ?? '';
      if (!isAllowedAppNavigation(senderUrl, boundPort)) {
        throw new Error('Untrusted IPC sender frame');
      }
      if (!mainWindow) return { path: null };

      const result = await dialog.showOpenDialog(mainWindow, {
        title: 'Chọn thư mục Git Repository',
        properties: ['openDirectory', 'createDirectory', 'dontAddToRecent'],
      });

      if (result.canceled || result.filePaths.length === 0) {
        return { path: null };
      }

      return validatePickedRepoFolder(senderUrl, boundPort, result.filePaths[0]);
    });

    Menu.setApplicationMenu(null);

    mainWindow = new BrowserWindow({
      width: 1440,
      height: 900,
      minWidth: 1080,
      minHeight: 700,
      backgroundColor: '#0d1117',
      icon: iconPath,
      autoHideMenuBar: true,
      show: false,
      title: 'GitHub Contribution Graph Filler',
      webPreferences: {
        preload: preloadPath,
        contextIsolation: true,
        nodeIntegration: false,
        sandbox: true,
        webSecurity: true,
        webviewTag: false,
        allowRunningInsecureContent: false,
        spellcheck: false,
      },
    });

    mainWindow.webContents.on('will-attach-webview', (event) => {
      event.preventDefault();
    });

    mainWindow.webContents.on('will-navigate', (event, targetUrl) => {
      if (!isAllowedAppNavigation(targetUrl, boundPort)) {
        event.preventDefault();
        if (isAllowedExternalUrl(targetUrl)) {
          void shell.openExternal(targetUrl);
        }
      }
    });

    mainWindow.webContents.setWindowOpenHandler(({ url }) => {
      if (isAllowedExternalUrl(url)) {
        void shell.openExternal(url);
      }
      return { action: 'deny' };
    });

    mainWindow.once('ready-to-show', () => {
      mainWindow?.show();
    });

    await mainWindow.loadURL(`http://127.0.0.1:${boundPort}/`);
  });

  app.on('window-all-closed', () => {
    if (httpServer) {
      httpServer.close();
      httpServer = null;
    }
    app.quit();
  });
}
```

Create `scripts/build-electron.mjs`:
```javascript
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
    target: 'node20',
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
```

- [ ] **Step 4: Wire `window.desktopApi` in `src/types.ts` and add the native folder picker button in `src/components/SettingsDrawer.tsx`**

In `src/types.ts`, add:
```typescript
export interface DesktopApi {
  isElectron: boolean;
  pickRepoFolder: () => Promise<{ path: string | null; error?: string }>;
}

declare global {
  interface Window {
    desktopApi?: DesktopApi;
  }
}
```

In `src/components/SettingsDrawer.tsx`:
- Import `{ FolderIcon, CheckIcon, WarningIcon } from './Icons'`.
- When `typeof window !== 'undefined' && window.desktopApi?.isElectron` is true, render a crisp secondary button next to the `repoPath` input:
```tsx
{typeof window !== 'undefined' && window.desktopApi?.isElectron && (
  <button
    type="button"
    className="btn-secondary btn-pick-folder"
    onClick={async () => {
      const res = await window.desktopApi!.pickRepoFolder();
      if (res.error) {
        onNotify?.('error', res.error);
        return;
      }
      if (res.path) {
        onConfigChange({ ...config, repoPath: res.path });
      }
    }}
    title="Mở hộp thoại chọn thư mục Windows"
  >
    <FolderIcon size={14} />
    <span>Chọn thư mục…</span>
  </button>
)}
```

- [ ] **Step 5: Install `electron`, `electron-builder`, and `esbuild`, compile `dist-electron`, and run tests**

Run:
```powershell
npm install --save-dev electron electron-builder esbuild
npx tsx --test tests/electronAndIcons.test.ts
```
Expected: PASS.

---

## Task 4: Supply-Chain-Safe Windows Packaging (`electron-builder.yml` & `scripts/package-win.mjs`)

**Files:**
- Create: `electron-builder.yml`
- Create: `scripts/package-win.mjs`
- Modify: `package.json`
- Modify: `start-app.bat`
- Test: `tests/electronAndIcons.test.ts`

- [ ] **Step 1: Write failing supply-chain & packaging config verification test in `tests/electronAndIcons.test.ts`**

Append to `tests/electronAndIcons.test.ts`:
```typescript
describe('Task 4: Supply-Chain & Packaging Configuration Guard', () => {
  it('electron-builder.yml explicitly excludes developer state (.tool-config.json, .tool-history.json, contribution-repo) and unpacks dist + icon.ico', () => {
    const ymlPath = path.resolve(process.cwd(), 'electron-builder.yml');
    assert.equal(fs.existsSync(ymlPath), true, 'electron-builder.yml must exist');
    const yml = fs.readFileSync(ymlPath, 'utf-8');

    assert.match(yml, /!\.tool-config\.json/, 'Must exclude .tool-config.json');
    assert.match(yml, /!\.tool-history\.json/, 'Must exclude .tool-history.json');
    assert.match(yml, /!contribution-repo/, 'Must exclude contribution-repo');
    assert.match(yml, /!tests/, 'Must exclude tests');
    assert.match(yml, /asarUnpack:/, 'Must configure asarUnpack for dist and icon.ico');
    assert.match(yml, /requestedExecutionLevel:\s*asInvoker/, 'Must use asInvoker (no admin escalation)');
  });
});
```

- [ ] **Step 2: Create `electron-builder.yml` and `scripts/package-win.mjs`**

Create `electron-builder.yml`:
```yaml
appId: com.thuantran.contributionfiller
productName: GitHub Contribution Filler
copyright: Copyright © 2026 ThuanTran260

directories:
  output: release
  buildResources: build

asar: true
asarUnpack:
  - "dist/**/*"
  - "build/icon.ico"

files:
  - "dist/**/*"
  - "dist-electron/**/*"
  - "build/icon.ico"
  - "package.json"
  - "!**/*.map"
  - "!.tool-config.json"
  - "!.tool-history.json"
  - "!contribution-repo{,/**}"
  - "!tests{,/**}"
  - "!server{,/**}"
  - "!src{,/**}"
  - "!electron{,/**}"
  - "!scripts{,/**}"
  - "!.agents{,/**}"
  - "!docs{,/**}"

win:
  icon: build/icon.ico
  requestedExecutionLevel: asInvoker
  target:
    - target: nsis
      arch:
        - x64
    - target: dir
      arch:
        - x64

nsis:
  oneClick: false
  perMachine: false
  allowToChangeInstallationDirectory: true
  createDesktopShortcut: true
  createStartMenuShortcut: true
  shortcutName: GitHub Contribution Filler
  uninstallDisplayName: GitHub Contribution Filler
```

Create `scripts/package-win.mjs` (sets `CSC_IDENTITY_AUTO_DISCOVERY=false` so `electron-builder` does not fail searching for code-signing certificates or extracting macOS darwin symlinks on non-Developer-Mode Windows machines):
```javascript
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const ROOT_DIR = path.resolve(__dirname, '..');

const args = process.argv.slice(2);
const builderArgs = ['electron-builder', '--win', ...args];

const env = {
  ...process.env,
  CSC_IDENTITY_AUTO_DISCOVERY: 'false',
};

const result = spawnSync('npx', builderArgs, {
  cwd: ROOT_DIR,
  stdio: 'inherit',
  shell: true,
  env,
});

if (result.status !== 0) {
  process.exit(result.status ?? 1);
}
```

- [ ] **Step 3: Update `package.json` and `start-app.bat`**

In `package.json`:
- Set `"main": "dist-electron/main.cjs"`.
- Update `"scripts"`:
```json
  "scripts": {
    "icons:build": "node scripts/build-icons.mjs",
    "dev:client": "vite",
    "dev:server": "tsx watch server/index.ts",
    "dev": "concurrently -k -n SERVER,CLIENT -c cyan,green \"npm run dev:server\" \"npm run dev:client\"",
    "build:client": "npm run icons:build && vite build",
    "build": "npm run build:client",
    "build:electron": "npm run build:client && node scripts/build-electron.mjs",
    "electron": "npm run build:electron && electron .",
    "dist:win:dir": "npm run build:electron && node scripts/package-win.mjs --dir",
    "dist:win": "npm run build:electron && node scripts/package-win.mjs",
    "app:start": "tsx server/launcher.ts",
    "app": "npm run build && npm run app:start",
    "typecheck": "tsc --noEmit",
    "test": "tsx --test tests/*.test.ts"
  },
```

Update `start-app.bat` so double-clicking launches the native Windows `.exe` immediately if built (`release\win-unpacked\GitHub Contribution Filler.exe`), or runs `npm run electron`:
```bat
@echo off
cd /d "%~dp0"
if exist "%~dp0release\win-unpacked\GitHub Contribution Filler.exe" (
  start "" "%~dp0release\win-unpacked\GitHub Contribution Filler.exe"
  exit /b 0
)
echo Starting GitHub Contribution Graph Filler (Electron Desktop Mode)...
call npm run electron
if %ERRORLEVEL% NEQ 0 (
  echo Falling back to Web App Mode...
  call npm run app
)
```

---

## Task 5: End-to-End Verification (Unit Tests, Windows `.exe` Build, & Crisp Icon Inspection)

**Files:**
- Verify: `tests/electronAndIcons.test.ts`, `tests/security.test.ts`, `tests/ghCliService.test.ts`, `tests/pushAndStatus.test.ts`
- Verify: `release/win-unpacked/GitHub Contribution Filler.exe`

- [ ] **Step 1: Run full test suite & TypeScript check**

Run:
```powershell
npm test && npm run typecheck
```
Expected: All test suites PASS (0 failures) and `tsc --noEmit` exits 0.

- [ ] **Step 2: Build Windows Desktop `.exe` (`npm run dist:win`) and verify binary artifacts**

Run:
```powershell
npm run dist:win
```
Verify:
- `release\win-unpacked\GitHub Contribution Filler.exe` exists on disk.
- `release\win-unpacked\resources\app.asar.unpacked\build\icon.ico` and `release\win-unpacked\resources\app.asar.unpacked\dist\index.html` exist.
- Verify no `.tool-config.json`, `.tool-history.json`, or `contribution-repo` exists inside `release\win-unpacked\`.

- [ ] **Step 3: Live UI & Smoke Verification**

- Launch `release\win-unpacked\GitHub Contribution Filler.exe` (headless/smoke check + live 1440×900 inspection of the rendered UI):
  - Confirm `/favicon.svg` and `/manifest.webmanifest` return `200 OK` with full security headers.
  - Confirm `AccountBar` avatar URL includes `s=64` (`formatHiDpiAvatarUrl`).
  - Confirm all icons (`WorkflowStepper`, `RepoStatusPanel`, `StepGuidePanel`, `SettingsDrawer`) render as crisp 16×16 SVGs (`.ui-icon`) with zero console or CSP errors.
  - Confirm `e:\luyentaphe\portfolio\Tool\contribution-repo` remains completely untouched (`git status -sb` clean).
