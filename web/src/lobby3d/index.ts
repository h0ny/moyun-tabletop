export interface Lobby3DController {
  focusCard(gameType: string | null): void;
  transitionEnterRoom(): Promise<void>;
  setEnabled(enabled: boolean): void;
  dispose(): void;
}

export async function mountLobby3D(_container: HTMLElement): Promise<Lobby3DController> {
  return {
    focusCard() {},
    async transitionEnterRoom() {},
    setEnabled() {},
    dispose() {},
  };
}

export interface Victory3DController {
  dispose(): void;
}

export async function mountVictoryScroll(
  _container: HTMLElement,
  _opts: { title: string; isWin: boolean }
): Promise<Victory3DController> {
  return { dispose() {} };
}
