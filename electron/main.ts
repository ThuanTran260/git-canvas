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
import type { Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import path from 'node:path';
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

interface ResolvedAssets {
  appRoot: string;
  staticDistDir: string;
  iconPath: string;
  preloadPath: string;
}

function resolveAssetPaths(): ResolvedAssets {
  const appRoot = path.resolve(__dirname, '..');
  const unpackedRoot = appRoot.replace(/app\.asar([\\/]|$)/, 'app.asar.unpacked$1');

  const distDirCandidates = [
    path.join(unpackedRoot, 'dist'),
    path.join(appRoot, 'dist'),
  ];
  const staticDistDir =
    distDirCandidates.find((dir) => fs.existsSync(path.join(dir, 'index.html'))) ||
    distDirCandidates[0];

  const iconCandidates = [
    path.join(unpackedRoot, 'build', 'icon.ico'),
    path.join(appRoot, 'build', 'icon.ico'),
  ];
  const iconPath = iconCandidates.find((candidate) => fs.existsSync(candidate)) || iconCandidates[0];

  const preloadPath = path.join(__dirname, 'preload.cjs');
  return { appRoot, staticDistDir, iconPath, preloadPath };
}

function startLocalBackend(staticDistDir: string): Promise<{ server: Server; port: number }> {
  const sessionToken = crypto.randomBytes(32).toString('hex');
  const { app: expressApp, registerPort } = createApp({
    sessionToken,
    staticDistDir,
    allowedPorts: [],
  });

  return new Promise((resolve, reject) => {
    const server = expressApp.listen(0, '127.0.0.1', () => {
      server.removeListener('error', onStartupError);
      const addr = server.address() as AddressInfo | null;
      if (!addr || typeof addr === 'string') {
        server.close();
        reject(new Error('Failed to determine bound local server port'));
        return;
      }
      registerPort(addr.port);
      resolve({ server, port: addr.port });
    });

    const onStartupError = (err: Error) => {
      reject(err);
    };

    server.once('error', onStartupError);
  });
}

function closeHttpServer(): void {
  if (!httpServer) {
    return;
  }
  const server = httpServer;
  httpServer = null;
  server.closeIdleConnections?.();
  server.close();
}

const gotSingleInstanceLock = app.requestSingleInstanceLock();
if (!gotSingleInstanceLock) {
  app.quit();
} else {
  app.on('second-instance', () => {
    if (mainWindow && !mainWindow.isDestroyed()) {
      if (mainWindow.isMinimized()) {
        mainWindow.restore();
      }
      if (!mainWindow.isVisible()) {
        mainWindow.show();
      }
      mainWindow.focus();
    }
  });

  app.whenReady()
    .then(async () => {
      const { appRoot, staticDistDir, iconPath, preloadPath } = resolveAssetPaths();
      const indexHtmlPath = path.join(staticDistDir, 'index.html');
      if (!fs.existsSync(indexHtmlPath)) {
        const msg = `Missing built frontend at ${indexHtmlPath}. Run "npm run build" first.`;
        console.error(`[Electron] ${msg}`);
        dialog.showErrorBox('GitHub Contribution Filler', msg);
        app.quit();
        return;
      }

      configureAppRoot(appRoot, [app.getAppPath(), path.dirname(process.execPath)]);

      if (app.isPackaged) {
        const userData = app.getPath('userData');
        configureStoragePaths({
          configFile: path.join(userData, '.tool-config.json'),
          historyFile: path.join(userData, '.tool-history.json'),
          defaultRepoPath: path.join(
            app.getPath('documents'),
            'ContributionFiller',
            'contribution-repo'
          ),
        });
      }

      session.defaultSession.setPermissionRequestHandler((_webContents, _permission, callback) => {
        callback(false);
      });
      session.defaultSession.setPermissionCheckHandler(() => false);

      const started = await startLocalBackend(staticDistDir);
      httpServer = started.server;
      boundPort = started.port;

      ipcMain.handle('dialog:pickRepoFolder', async (event) => {
        const senderUrl = event.senderFrame?.url ?? '';
        if (!isAllowedAppNavigation(senderUrl, boundPort)) {
          throw new Error('Untrusted IPC sender frame');
        }
        if (!mainWindow || mainWindow.isDestroyed()) {
          return { path: null };
        }

        const result = await dialog.showOpenDialog(mainWindow, {
          title: 'Chọn thư mục Git Repository',
          properties: ['openDirectory', 'createDirectory', 'dontAddToRecent'],
        });

        if (result.canceled || result.filePaths.length === 0) {
          return { path: null };
        }

        const postDialogSenderUrl = event.senderFrame?.url ?? '';
        return validatePickedRepoFolder(postDialogSenderUrl, boundPort, result.filePaths[0]);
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

      mainWindow.webContents.on('will-navigate', (details) => {
        const targetUrl = details.url;
        if (!isAllowedAppNavigation(targetUrl, boundPort)) {
          details.preventDefault();
          if (isAllowedExternalUrl(targetUrl)) {
            void shell.openExternal(targetUrl);
          }
        }
      });

      mainWindow.webContents.on('will-frame-navigate', (details) => {
        if (!isAllowedAppNavigation(details.url, boundPort)) {
          details.preventDefault();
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

      mainWindow.on('closed', () => {
        mainWindow = null;
      });

      await mainWindow.loadURL(`http://127.0.0.1:${boundPort}/`);
    })
    .catch((err) => {
      console.error('[Electron] Fatal startup error:', err);
      closeHttpServer();
      app.quit();
    });

  app.on('before-quit', () => {
    closeHttpServer();
  });

  app.on('window-all-closed', () => {
    closeHttpServer();
    app.quit();
  });
}
