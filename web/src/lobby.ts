import './styles/tokens.css';
import './styles/base.css';
import './styles/lobby.css';

import {
  ApiError,
  createRoom,
  DEFAULT_RECONNECT_GRACE_SECS,
  fetchHealth,
  fetchMe,
  formatTimerBadge,
  GAME_LABELS,
  GAME_SHORT_SEALS,
  joinRoom,
  listMatches,
  listRooms,
  loginUser,
  logoutUser,
  registerUser,
  ROOM_STATUS_LABELS,
  spectateRoom,
} from './core/api';
import { escapeHtml } from './core/html';
import type { GameType, RoomSummary, TimerConfig, UserPublic } from './core/types';
import type { Lobby3DController } from './lobby3d/index';
import { InkDropdown } from './ui/dropdown';
import { ICONS } from './ui/icons';
import { animateListReveal, animateModalOpen, prefersReducedMotion } from './ui/motion';
import { showToast } from './ui/toast';

type FilterType = 'all' | GameType;
type TimerPreset = 'unlimited' | 'per30' | 'per60' | 'bank15' | 'fischer10_10' | 'custom';

const FILTER_OPTIONS: Array<{ key: FilterType; label: string }> = [
  { key: 'all', label: '全部' },
  { key: 'gomoku', label: '五子棋' },
  { key: 'xiangqi', label: '中国象棋' },
  { key: 'chess', label: '国际象棋' },
  { key: 'doudizhu3', label: '三人斗地主' },
  { key: 'doudizhu4', label: '四人斗地主' },
  { key: 'junqi2', label: '双人军棋' },
  { key: 'junqi', label: '四国军棋' },
];

const GAME_OPTIONS: Array<{ value: GameType; label: string; meta: string }> = [
  { value: 'gomoku', label: '五子棋', meta: '2人' },
  { value: 'xiangqi', label: '中国象棋', meta: '2人 · WXF' },
  { value: 'chess', label: '国际象棋', meta: '2人 · FIDE' },
  { value: 'doudizhu3', label: '三人斗地主', meta: '3人' },
  { value: 'doudizhu4', label: '四人斗地主', meta: '4人 · 两副牌' },
  { value: 'junqi2', label: '双人军棋', meta: '2人 · 暗棋' },
  { value: 'junqi', label: '四国军棋', meta: '4人 · 2v2' },
];

const TIMER_PRESETS: Array<{ value: TimerPreset; label: string; meta?: string }> = [
  { value: 'unlimited', label: '不限时' },
  { value: 'per30', label: '30秒/步', meta: '军棋默认' },
  { value: 'per60', label: '60秒/步' },
  { value: 'bank15', label: '15分钟包干' },
  { value: 'fischer10_10', label: '10分+10秒' },
  { value: 'custom', label: '自定义' },
];

type GracePreset = '60' | '180' | '300' | '600' | '900';

const RECONNECT_GRACE_OPTIONS: Array<{ value: GracePreset; label: string; meta?: string }> = [
  { value: '60', label: '1 分钟' },
  { value: '180', label: '3 分钟', meta: '默认' },
  { value: '300', label: '5 分钟' },
  { value: '600', label: '10 分钟' },
  { value: '900', label: '15 分钟' },
];

const GAME_PROOF_SPECS: Array<{
  type: GameType;
  title: string;
  meta: string;
}> = [
  { type: 'gomoku', title: '五子棋', meta: '2人 · 无禁手' },
  { type: 'xiangqi', title: '中国象棋', meta: '2人 · WXF 2018' },
  { type: 'chess', title: '国际象棋', meta: '2人 · FIDE' },
  { type: 'doudizhu3', title: '三人斗地主', meta: '3人 · 2016 国标' },
  { type: 'doudizhu4', title: '四人斗地主', meta: '4人 · 两副牌' },
  { type: 'junqi2', title: '双人军棋', meta: '2人 · 暗棋' },
  { type: 'junqi', title: '四国军棋', meta: '4人 · 2v2 暗棋' },
];

const STORAGE_3D_KEY = 'moyun_3d_enabled';

type PendingAction =
  | { kind: 'create'; gameType?: GameType }
  | { kind: 'join'; room: RoomSummary }
  | { kind: 'spectate'; room: RoomSummary }
  | { kind: 'join_code'; code: string }
  | { kind: 'history' };

const state: {
  user: UserPublic | null;
  rooms: RoomSummary[];
  filter: FilterType;
  loadingRooms: boolean;
  is3DEnabled: boolean;
  lobby3d: Lobby3DController | null;
  authMode: 'login' | 'register';
  navigating: boolean;
  dbBackend: string | null;
  pendingAction: PendingAction | null;
} = {
  user: null,
  rooms: [],
  filter: 'all',
  loadingRooms: true,
  is3DEnabled: loadInitial3DPreference(),
  lobby3d: null,
  authMode: 'register',
  navigating: false,
  dbBackend: null,
  pendingAction: null,
};

let refreshTimer: number | null = null;
let refreshRoomsSeq = 0;
let hasAnimatedInitialRooms = false;
let gameDropdown: InkDropdown<GameType> | null = null;
let timerDropdown: InkDropdown<TimerPreset> | null = null;
let graceDropdown: InkDropdown<GracePreset> | null = null;

function loadInitial3DPreference(): boolean {
  try {
    const saved = window.localStorage.getItem(STORAGE_3D_KEY);
    if (saved === '0') return false;
    if (saved === '1') return true;
  } catch {
    // ignore storage failures
  }
  return !prefersReducedMotion();
}

function save3DPreference(enabled: boolean): void {
  try {
    window.localStorage.setItem(STORAGE_3D_KEY, enabled ? '1' : '0');
  } catch {
    // ignore
  }
}

function buildTimerConfig(preset: TimerPreset, gameType: GameType, form: HTMLFormElement): TimerConfig {
  const setupSecs = gameType === 'junqi' || gameType === 'junqi2' ? 120 : null;
  switch (preset) {
    case 'unlimited':
      return { per_move_secs: null, total_secs: null, increment_secs: null, setup_secs: setupSecs };
    case 'per30':
      return { per_move_secs: 30, total_secs: null, increment_secs: null, setup_secs: setupSecs };
    case 'per60':
      return { per_move_secs: 60, total_secs: null, increment_secs: null, setup_secs: setupSecs };
    case 'bank15':
      return { per_move_secs: null, total_secs: 900, increment_secs: null, setup_secs: setupSecs };
    case 'fischer10_10':
      return { per_move_secs: null, total_secs: 600, increment_secs: 10, setup_secs: setupSecs };
    case 'custom': {
      const perMoveVal = Number((form.elements.namedItem('customPerMove') as HTMLInputElement)?.value || 0);
      const totalMinVal = Number((form.elements.namedItem('customTotalMins') as HTMLInputElement)?.value || 0);
      const incVal = Number((form.elements.namedItem('customIncrement') as HTMLInputElement)?.value || 0);
      return {
        per_move_secs: perMoveVal > 0 ? Math.min(600, Math.round(perMoveVal)) : null,
        total_secs: totalMinVal > 0 ? Math.min(7200, Math.round(totalMinVal * 60)) : null,
        increment_secs: totalMinVal > 0 && incVal > 0 ? Math.min(120, Math.round(incVal)) : null,
        setup_secs: setupSecs,
      };
    }
  }
}

async function initLobby3D(): Promise<void> {
  const container = document.getElementById('lobby-3d-root');
  if (!container) return;
  container.classList.toggle('is-hidden', !state.is3DEnabled);
  if (!state.is3DEnabled) return;

  try {
    const mod = await import('./lobby3d/index');
    if (state.lobby3d) {
      state.lobby3d.setEnabled(state.is3DEnabled);
      return;
    }
    state.lobby3d = await mod.mountLobby3D(container);
    state.lobby3d.setEnabled(state.is3DEnabled);
  } catch {
    // Static Xuan-paper background fallback remains clean
  }
}

async function toggle3D(): Promise<void> {
  state.is3DEnabled = !state.is3DEnabled;
  save3DPreference(state.is3DEnabled);
  const container = document.getElementById('lobby-3d-root');
  container?.classList.toggle('is-hidden', !state.is3DEnabled);

  if (state.is3DEnabled && !state.lobby3d) {
    await initLobby3D();
  } else {
    state.lobby3d?.setEnabled(state.is3DEnabled);
  }
  renderHeaderAuthAndControls();
}

async function navigateToRoom(roomId: string, spectate = false): Promise<void> {
  if (state.navigating) return;
  state.navigating = true;

  const appEl = document.getElementById('app');
  appEl?.classList.add('is-transitioning');

  try {
    if (state.lobby3d && state.is3DEnabled && !prefersReducedMotion()) {
      await Promise.race([
        state.lobby3d.transitionEnterRoom(),
        new Promise<void>((resolve) => window.setTimeout(resolve, 680)),
      ]);
    }
  } catch {
    // Proceed even if 3D transition fails
  }

  const target = spectate
    ? `/room.html?id=${encodeURIComponent(roomId)}&mode=spectate`
    : `/room.html?id=${encodeURIComponent(roomId)}`;
  window.location.href = target;
}

function renderShell(): void {
  const app = document.getElementById('app');
  if (!app) return;

  app.innerHTML = `
    <header class="lobby-header">
      <a class="brand-lockup" href="/">
        <span class="brand-lockup__mark" aria-hidden="true">${ICONS.logoMark}</span>
        <span class="brand-lockup__title">墨韵棋社</span>
      </a>
      <div class="header-actions" id="header-actions"></div>
    </header>

    <div class="lobby-main">
      <section class="lobby-hero" aria-label="对弈入口">
        <h1 class="lobby-hero__heading">局域网棋牌室</h1>
        <div class="lobby-hero__cta">
          <form class="quick-join-form" id="quick-join-form" novalidate>
            <input
              id="quick-join-code"
              name="roomCode"
              class="quick-join-input"
              type="text"
              maxlength="8"
              autocomplete="off"
              aria-label="输入 4 位房间号"
              placeholder="输入房号"
            />
            <button type="submit" class="btn btn--secondary btn--sm">进房</button>
          </form>
          <button type="button" class="btn btn--primary" id="btn-open-create">
            ${ICONS.plus}
            <span>创建房间</span>
          </button>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-refresh-rooms" aria-label="刷新房间列表" title="刷新房间列表">
            ${ICONS.refresh}
          </button>
        </div>
      </section>

      <section class="filter-bar" aria-label="游戏筛选">
        <div class="filter-tabs" role="tablist" aria-label="棋牌品类" id="filter-tabs">
          ${FILTER_OPTIONS.map(
            (opt) => `
              <button
                type="button"
                class="filter-tab"
                role="tab"
                data-filter="${opt.key}"
                aria-selected="${opt.key === state.filter}"
              >${opt.label}</button>
            `
          ).join('')}
        </div>
        <div class="filter-meta">
          <button type="button" class="btn btn--secondary btn--sm" id="btn-open-history">历史复盘</button>
          <span class="badge badge--neutral" id="server-status-badge" hidden></span>
          <span class="badge badge--neutral" id="room-count-badge">0 个房间</span>
        </div>
      </section>

      <section id="rooms-container" aria-live="polite"></section>

      <section class="proof-section" aria-label="快速开局">
        <div class="proof-games-grid" id="proof-games-grid">
          ${GAME_PROOF_SPECS.map(
            (g) => `
              <article class="proof-game-card" data-proof-game="${g.type}">
                <div class="proof-game-card__head">
                  <h2 class="proof-game-card__title">${g.title}</h2>
                  <span class="seal-stamp">${GAME_SHORT_SEALS[g.type]}</span>
                </div>
                <div class="proof-game-card__foot">
                  <span class="proof-game-card__players">${g.meta}</span>
                  <button type="button" class="btn btn--ghost btn--sm" data-quick-create="${g.type}">开一局</button>
                </div>
              </article>
            `
          ).join('')}
        </div>
      </section>
    </div>

    <!-- Auth Modal -->
    <div class="modal-backdrop" id="auth-modal-backdrop" hidden>
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="auth-modal-title" id="auth-modal">
        <div class="modal__header">
          <h2 class="modal__title" id="auth-modal-title">登录 / 注册</h2>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-close-auth" aria-label="关闭">
            ${ICONS.close}
          </button>
        </div>
        <div class="modal__body">
          <div class="auth-tabs" role="tablist">
            <button type="button" class="auth-tab" role="tab" data-auth-mode="login" aria-selected="false">登录</button>
            <button type="button" class="auth-tab" role="tab" data-auth-mode="register" aria-selected="true">注册</button>
          </div>
          <form id="auth-form" class="modal__body" novalidate>
            <div class="field">
              <label class="field__label" for="auth-username">用户名</label>
              <input id="auth-username" name="username" class="input" type="text" autocomplete="username" minlength="2" maxlength="20" required placeholder="2–20 位" />
            </div>
            <div class="field">
              <label class="field__label" for="auth-password">密码</label>
              <input id="auth-password" name="password" class="input" type="password" autocomplete="new-password" minlength="4" maxlength="64" required placeholder="至少 4 位" />
            </div>
            <p class="auth-trust-note">仅存本机，无需邮箱手机</p>
            <div class="field__error" id="auth-error" role="alert"></div>
            <div class="modal__actions">
              <button type="button" class="btn btn--ghost" id="btn-cancel-auth">取消</button>
              <button type="submit" class="btn btn--primary" id="btn-submit-auth">注册</button>
            </div>
          </form>
        </div>
      </div>
    </div>

    <!-- Match History & Replay Modal -->
    <div class="modal-backdrop" id="history-modal-backdrop" hidden>
      <div class="modal history-modal" role="dialog" aria-modal="true" aria-labelledby="history-modal-title" id="history-modal">
        <div class="modal__header">
          <h2 class="modal__title" id="history-modal-title">历史复盘</h2>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-close-history" aria-label="关闭">
            ${ICONS.close}
          </button>
        </div>
        <div class="modal__body" id="history-list-body">
          <p class="auth-trust-note">加载中…</p>
        </div>
      </div>
    </div>

    <!-- Create Room Modal -->
    <div class="modal-backdrop" id="create-modal-backdrop" hidden>
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="create-modal-title" id="create-modal">
        <div class="modal__header">
          <h2 class="modal__title" id="create-modal-title">创建房间</h2>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-close-create" aria-label="关闭">
            ${ICONS.close}
          </button>
        </div>
        <form id="create-room-form" class="modal__body" novalidate>
          <div class="field">
            <label class="field__label" for="create-game-dropdown">游戏类型</label>
            <div id="create-game-mount"></div>
          </div>
          <div class="field">
            <label class="field__label" for="create-timer-dropdown">计时方式</label>
            <div id="create-timer-mount"></div>
          </div>
          <div class="custom-timer-grid" id="custom-timer-fields" hidden>
            <div class="field">
              <label class="field__label" for="custom-per-move">每步秒数</label>
              <input id="custom-per-move" name="customPerMove" class="input" type="number" min="0" max="600" placeholder="如 45" />
            </div>
            <div class="field">
              <label class="field__label" for="custom-total-mins">包干分钟</label>
              <input id="custom-total-mins" name="customTotalMins" class="input" type="number" min="0" max="120" placeholder="如 10" />
            </div>
            <div class="field">
              <label class="field__label" for="custom-increment">每步加秒</label>
              <input id="custom-increment" name="customIncrement" class="input" type="number" min="0" max="120" placeholder="如 5" />
            </div>
          </div>
          <div class="field">
            <label class="field__label" for="create-grace-dropdown">断线回座</label>
            <div id="create-grace-mount"></div>
          </div>
          <div class="field">
            <label class="field__label" for="create-room-name">房间名</label>
            <input id="create-room-name" name="roomName" class="input" type="text" maxlength="28" placeholder="留空自动命名" />
          </div>
          <label class="switch-row" for="create-allow-spectators">
            <span class="switch-row__label">允许观战</span>
            <input id="create-allow-spectators" name="allowSpectators" class="switch-row__input" type="checkbox" checked />
          </label>
          <div class="field__error" id="create-error" role="alert"></div>
          <div class="modal__actions">
            <button type="button" class="btn btn--ghost" id="btn-cancel-create">取消</button>
            <button type="submit" class="btn btn--primary" id="btn-submit-create">创建房间</button>
          </div>
        </form>
      </div>
    </div>
  `;

  mountCreateRoomDropdowns();
  bindEvents();
  renderHeaderAuthAndControls();
  renderRooms();
}

function mountCreateRoomDropdowns(): void {
  const gameMount = document.getElementById('create-game-mount');
  const timerMount = document.getElementById('create-timer-mount');
  const graceMount = document.getElementById('create-grace-mount');
  const customFields = document.getElementById('custom-timer-fields');

  gameDropdown?.dispose();
  timerDropdown?.dispose();
  graceDropdown?.dispose();

  gameDropdown = new InkDropdown<GameType>({
    id: 'create-game-dropdown',
    ariaLabel: '选择棋牌品类',
    options: GAME_OPTIONS,
    value: 'gomoku',
    onChange: (game) => {
      state.lobby3d?.focusCard(game);
      if (game === 'junqi' || game === 'junqi2') {
        timerDropdown?.setValue('per30', true);
      }
    },
  });

  timerDropdown = new InkDropdown<TimerPreset>({
    id: 'create-timer-dropdown',
    ariaLabel: '选择计时方式',
    options: TIMER_PRESETS,
    value: 'unlimited',
    onChange: (preset) => {
      if (customFields) {
        customFields.hidden = preset !== 'custom';
      }
    },
  });

  graceDropdown = new InkDropdown<GracePreset>({
    id: 'create-grace-dropdown',
    ariaLabel: '选择断线回座时间',
    options: RECONNECT_GRACE_OPTIONS,
    value: String(DEFAULT_RECONNECT_GRACE_SECS) as GracePreset,
    onChange: () => {
      // value read on submit
    },
  });

  gameMount?.replaceChildren(gameDropdown.element);
  timerMount?.replaceChildren(timerDropdown.element);
  graceMount?.replaceChildren(graceDropdown.element);
}

function bindEvents(): void {
  document.getElementById('btn-open-create')?.addEventListener('click', () => {
    if (!state.user) {
      state.pendingAction = {
        kind: 'create',
        gameType: state.filter === 'all' ? undefined : state.filter,
      };
      openAuthModal('register');
      return;
    }
    openCreateModal();
  });

  document.getElementById('quick-join-form')?.addEventListener('submit', (ev) => {
    ev.preventDefault();
    const input = document.getElementById('quick-join-code') as HTMLInputElement | null;
    const raw = (input?.value || '').trim().replace(/^#/, '').toUpperCase();
    if (!raw) {
      showToast('请输入 4 位房间号', 'info');
      input?.focus();
      return;
    }
    if (!state.user) {
      state.pendingAction = { kind: 'join_code', code: raw };
      openAuthModal('register');
      return;
    }
    void handleJoinByCode(raw);
  });

  const proofGrid = document.getElementById('proof-games-grid');
  proofGrid?.addEventListener('pointerover', (ev) => {
    const card = (ev.target as HTMLElement).closest<HTMLElement>('[data-proof-game]');
    if (!card) return;
    state.lobby3d?.focusCard(card.dataset.proofGame as GameType);
  });
  proofGrid?.addEventListener('pointerleave', () => {
    state.lobby3d?.focusCard(state.filter === 'all' ? null : state.filter);
  });
  proofGrid?.addEventListener('click', (ev) => {
    const quickBtn = (ev.target as HTMLElement).closest<HTMLButtonElement>('[data-quick-create]');
    if (!quickBtn) return;
    const g = quickBtn.dataset.quickCreate as GameType;
    if (!state.user) {
      state.pendingAction = { kind: 'create', gameType: g };
      openAuthModal('register');
      return;
    }
    openCreateModal(g);
  });

  document.getElementById('btn-refresh-rooms')?.addEventListener('click', () => {
    void refreshRooms(true);
  });

  const historyBackdrop = document.getElementById('history-modal-backdrop');
  document.getElementById('btn-open-history')?.addEventListener('click', () => {
    if (!state.user) {
      state.pendingAction = { kind: 'history' };
      openAuthModal('login');
      return;
    }
    void openHistoryModal();
  });
  document.getElementById('btn-close-history')?.addEventListener('click', () => {
    if (historyBackdrop) historyBackdrop.hidden = true;
  });
  historyBackdrop?.addEventListener('click', (e) => {
    if (e.target === historyBackdrop) historyBackdrop.hidden = true;
  });

  const filterTabs = document.getElementById('filter-tabs');
  filterTabs?.addEventListener('click', (ev) => {
    const btn = (ev.target as HTMLElement).closest<HTMLButtonElement>('.filter-tab');
    if (!btn) return;
    const key = btn.dataset.filter as FilterType;
    state.filter = key;
    filterTabs.querySelectorAll<HTMLButtonElement>('.filter-tab').forEach((t) => {
      t.setAttribute('aria-selected', String(t.dataset.filter === key));
    });
    state.lobby3d?.focusCard(key === 'all' ? null : key);
    renderRooms();
  });

  filterTabs?.addEventListener('pointerover', (ev) => {
    const btn = (ev.target as HTMLElement).closest<HTMLButtonElement>('.filter-tab');
    if (!btn) return;
    const key = btn.dataset.filter as FilterType;
    state.lobby3d?.focusCard(key === 'all' ? null : key);
  });

  filterTabs?.addEventListener('pointerleave', () => {
    state.lobby3d?.focusCard(state.filter === 'all' ? null : state.filter);
  });

  // Auth modal bindings
  const authBackdrop = document.getElementById('auth-modal-backdrop');
  document.getElementById('btn-close-auth')?.addEventListener('click', () => closeAuthModal());
  document.getElementById('btn-cancel-auth')?.addEventListener('click', () => closeAuthModal());
  authBackdrop?.addEventListener('click', (e) => {
    if (e.target === authBackdrop) closeAuthModal();
  });

  document.querySelectorAll<HTMLButtonElement>('[data-auth-mode]').forEach((tab) => {
    tab.addEventListener('click', () => {
      const mode = tab.dataset.authMode as 'login' | 'register';
      setAuthMode(mode);
    });
  });

  document.getElementById('auth-form')?.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const form = ev.currentTarget as HTMLFormElement;
    const username = ((form.elements.namedItem('username') as HTMLInputElement)?.value || '').trim();
    const password = (form.elements.namedItem('password') as HTMLInputElement)?.value || '';
    const errEl = document.getElementById('auth-error');
    const submitBtn = document.getElementById('btn-submit-auth') as HTMLButtonElement | null;

    if (username.length < 2) {
      if (errEl) errEl.textContent = '用户名至少需要 2 个字符';
      return;
    }
    if (password.length < 4) {
      if (errEl) errEl.textContent = '密码至少需要 4 个字符';
      return;
    }

    if (errEl) errEl.textContent = '';
    if (submitBtn) submitBtn.disabled = true;

    try {
      state.user =
        state.authMode === 'register'
          ? await registerUser(username, password)
          : await loginUser(username, password);
      const next = state.pendingAction;
      state.pendingAction = null;
      closeAuthModal(false);
      renderHeaderAuthAndControls();
      void refreshRooms(false);
      showToast(state.authMode === 'register' ? `注册成功，欢迎 ${state.user.username}` : `欢迎回来，${state.user.username}`, 'success');
      if (next) {
        await runPendingAction(next);
      }
    } catch (err) {
      const msg = err instanceof ApiError ? err.message : '认证失败，请重试';
      if (errEl) errEl.textContent = msg;
    } finally {
      if (submitBtn) submitBtn.disabled = false;
    }
  });

  // Create room modal bindings
  const createBackdrop = document.getElementById('create-modal-backdrop');
  document.getElementById('btn-close-create')?.addEventListener('click', closeCreateModal);
  document.getElementById('btn-cancel-create')?.addEventListener('click', closeCreateModal);
  createBackdrop?.addEventListener('click', (e) => {
    if (e.target === createBackdrop) closeCreateModal();
  });

  document.getElementById('create-room-form')?.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    if (!gameDropdown || !timerDropdown) return;
    const form = ev.currentTarget as HTMLFormElement;
    const gameType = gameDropdown.getValue();
    const preset = timerDropdown.getValue();
    const roomName = ((form.elements.namedItem('roomName') as HTMLInputElement)?.value || '').trim();
    const errEl = document.getElementById('create-error');
    const submitBtn = document.getElementById('btn-submit-create') as HTMLButtonElement | null;

    if (preset === 'custom') {
      const perMoveRaw = Number((form.elements.namedItem('customPerMove') as HTMLInputElement)?.value || 0);
      const totalMinRaw = Number((form.elements.namedItem('customTotalMins') as HTMLInputElement)?.value || 0);
      const incRaw = Number((form.elements.namedItem('customIncrement') as HTMLInputElement)?.value || 0);
      if ([perMoveRaw, totalMinRaw, incRaw].some((v) => !Number.isFinite(v) || v < 0)) {
        if (errEl) errEl.textContent = '计时参数不能为负数';
        return;
      }
      if (Math.round(perMoveRaw) <= 0 && Math.round(totalMinRaw) <= 0) {
        if (errEl) errEl.textContent = '请至少填写每步秒数或包干分钟数';
        return;
      }
      if (Math.round(incRaw) > 0 && Math.round(totalMinRaw) <= 0) {
        if (errEl) errEl.textContent = '设置每步加秒时请同时填写包干分钟数';
        return;
      }
    }

    if (errEl) errEl.textContent = '';
    if (submitBtn) submitBtn.disabled = true;

    try {
      const timer = buildTimerConfig(preset, gameType, form);
      const allowSpectators =
        (form.elements.namedItem('allowSpectators') as HTMLInputElement | null)?.checked ?? true;
      const reconnectGraceSecs = Number(
        graceDropdown?.getValue() ?? String(DEFAULT_RECONNECT_GRACE_SECS)
      );
      const room = await createRoom({
        game_type: gameType,
        name: roomName || null,
        timer,
        allow_spectators: allowSpectators,
        reconnect_grace_secs: reconnectGraceSecs,
      });
      closeCreateModal();
      await navigateToRoom(room.id, false);
    } catch (err) {
      const msg = err instanceof ApiError ? err.message : '建房失败';
      if (errEl) errEl.textContent = msg;
      if (submitBtn) submitBtn.disabled = false;
    }
  });

  // Global Esc handler for modals
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      closeAuthModal();
      closeCreateModal();
    }
  });
}

function setAuthMode(mode: 'login' | 'register'): void {
  state.authMode = mode;
  document.querySelectorAll<HTMLButtonElement>('[data-auth-mode]').forEach((tab) => {
    tab.setAttribute('aria-selected', String(tab.dataset.authMode === mode));
  });
  const submitBtn = document.getElementById('btn-submit-auth');
  if (submitBtn) {
    submitBtn.textContent = mode === 'register' ? '注册' : '登录';
  }
  const passInput = document.getElementById('auth-password') as HTMLInputElement | null;
  if (passInput) {
    passInput.autocomplete = mode === 'register' ? 'new-password' : 'current-password';
  }
  const errEl = document.getElementById('auth-error');
  if (errEl) errEl.textContent = '';
}

function openAuthModal(mode: 'login' | 'register'): void {
  setAuthMode(mode);
  const backdrop = document.getElementById('auth-modal-backdrop');
  const modal = document.getElementById('auth-modal');
  if (!backdrop || !modal) return;
  backdrop.hidden = false;
  animateModalOpen(modal);
  (document.getElementById('auth-username') as HTMLInputElement | null)?.focus();
}

function closeAuthModal(clearPending = true): void {
  const backdrop = document.getElementById('auth-modal-backdrop');
  if (backdrop) backdrop.hidden = true;
  if (clearPending) {
    state.pendingAction = null;
  }
  const passInput = document.getElementById('auth-password') as HTMLInputElement | null;
  if (passInput) passInput.value = '';
  const errEl = document.getElementById('auth-error');
  if (errEl) errEl.textContent = '';
}

function openCreateModal(presetGame?: GameType): void {
  const backdrop = document.getElementById('create-modal-backdrop');
  const modal = document.getElementById('create-modal');
  if (!backdrop || !modal) return;
  const targetGame = presetGame ?? (state.filter !== 'all' ? state.filter : undefined);
  if (targetGame) {
    gameDropdown?.setValue(targetGame, true);
  }
  backdrop.hidden = false;
  animateModalOpen(modal);
}

function closeCreateModal(): void {
  const backdrop = document.getElementById('create-modal-backdrop');
  if (backdrop) backdrop.hidden = true;
}

async function openHistoryModal(): Promise<void> {
  const backdrop = document.getElementById('history-modal-backdrop');
  const modal = document.getElementById('history-modal');
  const body = document.getElementById('history-list-body');
  if (!backdrop || !modal || !body) return;

  backdrop.hidden = false;
  animateModalOpen(modal);
  body.innerHTML = `<p class="auth-trust-note">加载中…</p>`;

  try {
    const matches = await listMatches();
    if (matches.length === 0) {
      body.innerHTML = `<p class="auth-trust-note">暂无已结束对局</p>`;
      return;
    }
    body.innerHTML = `<div class="history-list">${matches
      .map((m) => {
        const names = m.players.map((p) => p.username || `席位${p.seat + 1}`).join(' / ');
        let winText = '和局';
        if (m.outcome.voided) {
          winText = '已作废';
        } else if (!m.outcome.is_draw) {
          winText =
            m.outcome.winners
              .map((w) => m.players.find((p) => p.seat === w)?.username || `席位${w + 1}`)
              .join('、') + ' 胜';
        }
        const timeStr = new Date(m.finished_at).toLocaleString('zh-CN', {
          month: '2-digit',
          day: '2-digit',
          hour: '2-digit',
          minute: '2-digit',
        });
        return `
          <div class="history-row">
            <div class="history-row__main">
              <div class="room-card__title-row">
                <span class="seal-stamp">${GAME_SHORT_SEALS[m.game_type]}</span>
                <strong>${GAME_LABELS[m.game_type]} #${escapeHtml(m.room_code)}</strong>
                <span class="badge badge--neutral">${m.step_count} 步</span>
                <span class="badge badge--finished">${escapeHtml(winText)}</span>
              </div>
              <div class="history-row__meta">${escapeHtml(names)} · ${timeStr}</div>
            </div>
            <a class="btn btn--primary btn--sm" href="/room.html?replay=${encodeURIComponent(m.id)}">重放</a>
          </div>
        `;
      })
      .join('')}</div>`;
  } catch (err) {
    const msg = err instanceof ApiError ? err.message : '读取对局记录失败';
    body.innerHTML = `<p class="field__error">${escapeHtml(msg)}</p>`;
  }
}

function renderHeaderAuthAndControls(): void {
  const host = document.getElementById('header-actions');
  if (!host) return;

  const toggleHtml = `
    <button
      type="button"
      class="toggle-pill"
      id="btn-toggle-3d"
      aria-pressed="${state.is3DEnabled}"
      title="切换 3D 水墨画卷背景"
    >
      <span class="toggle-pill__dot" aria-hidden="true"></span>
      <span>3D 画卷</span>
    </button>
  `;

  if (state.user) {
    host.innerHTML = `
      ${toggleHtml}
      <span class="user-pill">
        <span class="user-pill__dot" aria-hidden="true"></span>
        <span>${escapeHtml(state.user.username)}</span>
      </span>
      <button type="button" class="btn btn--ghost btn--sm" id="btn-logout">
        ${ICONS.exit}
        <span>退出</span>
      </button>
    `;
    document.getElementById('btn-logout')?.addEventListener('click', async () => {
      try {
        await logoutUser();
        state.user = null;
        state.rooms = [];
        renderHeaderAuthAndControls();
        renderRooms();
        showToast('已退出登录', 'info');
      } catch {
        showToast('退出失败', 'error');
      }
    });
  } else {
    host.innerHTML = `
      ${toggleHtml}
      <button type="button" class="btn btn--secondary btn--sm" id="btn-open-login">登录</button>
      <button type="button" class="btn btn--primary btn--sm" id="btn-open-register">注册</button>
    `;
    document.getElementById('btn-open-login')?.addEventListener('click', () => openAuthModal('login'));
    document.getElementById('btn-open-register')?.addEventListener('click', () => openAuthModal('register'));
  }

  document.getElementById('btn-toggle-3d')?.addEventListener('click', () => {
    void toggle3D();
  });
}

let lastRenderedRoomsSignature = '';

function renderRooms(): void {
  const container = document.getElementById('rooms-container');
  const countBadge = document.getElementById('room-count-badge');
  if (!container) return;

  const filtered =
    state.filter === 'all'
      ? state.rooms
      : state.rooms.filter((r) => r.game_type === state.filter);

  const signature = JSON.stringify({
    loading: state.loadingRooms,
    filter: state.filter,
    userId: state.user?.id ?? null,
    rooms: filtered,
  });
  if (signature === lastRenderedRoomsSignature) {
    return;
  }
  lastRenderedRoomsSignature = signature;

  if (countBadge) {
    if (!state.user) {
      countBadge.textContent = '需登录';
    } else {
      const seatedCount = filtered.reduce((acc, r) => acc + r.player_count, 0);
      countBadge.textContent =
        seatedCount > 0 ? `${filtered.length} 个房间 · ${seatedCount} 人在座` : `${filtered.length} 个房间`;
    }
  }

  if (!state.user) {
    container.innerHTML = `
      <div class="empty-panel">
        <p class="empty-panel__title">登录后即可浏览并加入房间</p>
        <div style="display:flex;gap:10px;justify-content:center;margin-top:12px;">
          <button type="button" class="btn btn--secondary btn--sm" id="btn-empty-login">登录</button>
          <button type="button" class="btn btn--primary btn--sm" id="btn-empty-register">注册</button>
        </div>
      </div>
    `;
    document.getElementById('btn-empty-login')?.addEventListener('click', () => openAuthModal('login'));
    document.getElementById('btn-empty-register')?.addEventListener('click', () => openAuthModal('register'));
    return;
  }

  if (state.loadingRooms) {
    container.innerHTML = `
      <div class="empty-panel">
        <p class="empty-panel__title">加载中…</p>
      </div>
    `;
    return;
  }

  if (filtered.length === 0) {
    container.innerHTML = `
      <div class="empty-panel">
        <p class="empty-panel__title">暂无房间</p>
      </div>
    `;
    return;
  }

  const grid = document.createElement('div');
  grid.className = 'rooms-grid';

  for (const room of filtered) {
    const card = document.createElement('article');
    card.className = 'room-card';
    card.dataset.gameType = room.game_type;

    const isFull = room.player_count >= room.max_players;
    const isHost = state.user?.id === room.host_user_id;
    const canJoin = room.status === 'waiting' && !isFull;

    const primaryActionBtn =
      canJoin || isHost
        ? `<button type="button" class="btn btn--primary btn--sm" data-action="join">${isHost ? '进入' : '加入'}</button>`
        : `<button type="button" class="btn btn--secondary btn--sm" data-action="enter">进入</button>`;

    card.innerHTML = `
      <div class="room-card__top">
        <div class="room-card__identity">
          <div class="room-card__title-row">
            <span class="seal-stamp">${GAME_SHORT_SEALS[room.game_type]}</span>
            <h3 class="room-card__name" title="${escapeHtml(room.name)}">${escapeHtml(room.name)}</h3>
          </div>
          <div class="room-card__title-row">
            <span class="room-card__code">#${escapeHtml(room.code)}</span>
            <span class="badge badge--neutral">${GAME_LABELS[room.game_type]}</span>
          </div>
        </div>
        <span class="badge badge--${room.status}">${ROOM_STATUS_LABELS[room.status]}</span>
      </div>

      <div class="room-card__meta">
        <span class="room-card__meta-item">${ICONS.users} ${room.player_count}/${room.max_players} 席</span>
        <span class="room-card__meta-item">${ICONS.eye} ${room.allow_spectators ? `${room.spectator_count} 观战` : '禁观战'}</span>
        <span class="room-card__meta-item">${ICONS.clock} ${formatTimerBadge(room.timer)}</span>
        ${room.progress ? `<span class="room-card__progress">${escapeHtml(room.progress)}</span>` : ''}
      </div>

      <div class="room-card__footer">
        <span class="room-card__host">房主 · ${escapeHtml(room.host_username)}</span>
        <div class="room-card__actions">
          ${room.allow_spectators ? `<button type="button" class="btn btn--ghost btn--sm" data-action="spectate">观战</button>` : ''}
          ${primaryActionBtn}
        </div>
      </div>
    `;

    card.addEventListener('pointerenter', () => {
      state.lobby3d?.focusCard(room.game_type);
    });
    card.addEventListener('pointerleave', () => {
      state.lobby3d?.focusCard(state.filter === 'all' ? null : state.filter);
    });

    card.querySelector('[data-action="join"]')?.addEventListener('click', () => {
      void handleJoinRoom(room);
    });
    card.querySelector('[data-action="enter"]')?.addEventListener('click', () => {
      void handleEnterOrJoinRoom(room);
    });
    card.querySelector('[data-action="spectate"]')?.addEventListener('click', () => {
      void handleSpectateRoom(room);
    });

    grid.appendChild(card);
  }

  container.replaceChildren(grid);

  if (!hasAnimatedInitialRooms) {
    hasAnimatedInitialRooms = true;
    animateListReveal(grid.querySelectorAll('.room-card'));
  }
}

async function runPendingAction(action: PendingAction): Promise<void> {
  switch (action.kind) {
    case 'create':
      openCreateModal(action.gameType);
      break;
    case 'join':
      await handleJoinRoom(action.room);
      break;
    case 'spectate':
      await handleSpectateRoom(action.room);
      break;
    case 'join_code':
      await handleJoinByCode(action.code);
      break;
    case 'history':
      await openHistoryModal();
      break;
  }
}

async function handleJoinByCode(code: string): Promise<void> {
  if (state.navigating) return;
  try {
    const res = await joinRoom(code);
    await navigateToRoom(res.room.id, false);
  } catch (err) {
    if (err instanceof ApiError && err.status === 409) {
      // Room is full or in progress -> find by code and enter as reconnect / spectator
      const found = state.rooms.find((r) => r.code.toUpperCase() === code.toUpperCase());
      if (found) {
        await navigateToRoom(found.id, false);
        return;
      }
    }
    showToast(err instanceof ApiError ? err.message : '未找到该房间号', 'error');
  }
}

async function handleJoinRoom(room: RoomSummary): Promise<void> {
  if (state.navigating) return;
  if (!state.user) {
    state.pendingAction = { kind: 'join', room };
    openAuthModal('register');
    return;
  }
  try {
    await joinRoom(room.id);
    await navigateToRoom(room.id, false);
  } catch (err) {
    if (err instanceof ApiError && err.status === 409) {
      // Already seated or room active: enter directly so reconnect / seat restoration works
      await navigateToRoom(room.id, false);
      return;
    }
    showToast(err instanceof ApiError ? err.message : '加入房间失败', 'error');
  }
}

async function handleEnterOrJoinRoom(room: RoomSummary): Promise<void> {
  if (state.navigating) return;
  if (!state.user) {
    state.pendingAction = { kind: 'join', room };
    openAuthModal('register');
    return;
  }
  await navigateToRoom(room.id, false);
}

async function handleSpectateRoom(room: RoomSummary): Promise<void> {
  if (state.navigating) return;
  if (!state.user) {
    state.pendingAction = { kind: 'spectate', room };
    openAuthModal('register');
    return;
  }
  try {
    await spectateRoom(room.id);
    await navigateToRoom(room.id, true);
  } catch (err) {
    showToast(err instanceof ApiError ? err.message : '进入观战失败', 'error');
  }
}

async function refreshRooms(showFeedback = false): Promise<void> {
  const seq = ++refreshRoomsSeq;
  if (!state.user) {
    state.rooms = [];
    state.loadingRooms = false;
    renderRooms();
    if (showFeedback) {
      showToast('请先登录后查看房间列表', 'info');
    }
    return;
  }
  try {
    const rooms = await listRooms();
    if (seq !== refreshRoomsSeq || !state.user) return;
    state.rooms = rooms;
    state.loadingRooms = false;
    renderRooms();
    if (showFeedback) {
      showToast('房间列表已更新', 'info', 1600);
    }
  } catch (err) {
    if (seq !== refreshRoomsSeq) return;
    state.loadingRooms = false;
    if (err instanceof ApiError && err.status === 401) {
      state.user = null;
      state.rooms = [];
      renderHeaderAuthAndControls();
    } else if (showFeedback) {
      showToast(err instanceof ApiError ? err.message : '刷新房间列表失败', 'error');
    }
    renderRooms();
  }
}

async function bootstrap(): Promise<void> {
  renderShell();

  // Restore auth session and live server health in parallel before loading gated room list
  const [meResult, healthResult] = await Promise.allSettled([
    fetchMe(),
    fetchHealth(),
  ]);
  if (meResult.status === 'fulfilled' && meResult.value !== null) {
    state.user = meResult.value;
    renderHeaderAuthAndControls();
    await refreshRooms(false);
  } else {
    state.loadingRooms = false;
    renderRooms();
  }
  if (healthResult.status === 'fulfilled' && healthResult.value.ok) {
    state.dbBackend = healthResult.value.db;
    const statusBadge = document.getElementById('server-status-badge');
    if (statusBadge) {
      statusBadge.textContent = `在线 · ${healthResult.value.db.toUpperCase()}`;
      statusBadge.hidden = false;
    }
  }

  // Lazy-load 3D scene after first paint so initial bundle stays fast
  window.setTimeout(() => {
    void initLobby3D();
  }, 60);

  refreshTimer = window.setInterval(() => {
    if (document.visibilityState === 'visible' && state.user) {
      void refreshRooms(false);
    }
  }, 5000);

  window.addEventListener('pageshow', (ev) => {
    if (ev.persisted) {
      state.navigating = false;
      document.getElementById('app')?.classList.remove('is-transitioning');
    }
  });

  window.addEventListener('beforeunload', () => {
    if (refreshTimer !== null) window.clearInterval(refreshTimer);
    state.lobby3d?.dispose();
    gameDropdown?.dispose();
    timerDropdown?.dispose();
    graceDropdown?.dispose();
  });
}

void bootstrap();
