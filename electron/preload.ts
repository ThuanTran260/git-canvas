import { contextBridge, ipcRenderer } from 'electron';

export interface PickRepoFolderResult {
  path: string | null;
  error?: string;
}

contextBridge.exposeInMainWorld('desktopApi', {
  isElectron: true,
  pickRepoFolder: (): Promise<PickRepoFolderResult> =>
    ipcRenderer.invoke('dialog:pickRepoFolder'),
});
