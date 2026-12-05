import './styles/tokens.css';
import './styles/base.css';
import './styles/lobby.css';

import {
  ApiError,
  createRoom,
  fetchMe,
  formatTimerBadge,
  GAME_LABELS,
  GAME_SHORT_SEALS,
  joinRoom,
  listRooms,
  loginUser,
  logoutUser,
  registerUser,
  ROOM_STATUS_LABELS,
  spectateRoom,
} from './core/api';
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
  { key: 'doudizhu3', label: '三人斗地主' },
  { key: 'doudizhu4', label: '四人斗地主' },
  { key: 'junqi', label: '四国军棋' },
];

const GAME_OPTIONS: Array<{ value: GameType; label: string; meta: string }> = [
  { value: 'gomoku', label: '五子棋', meta: '2人' },
  { value: 'xiangqi', label: '中国象棋', meta: '2人 · WXF 2018' },
  { value: 'doudizhu3', label: '三人斗地主', meta: '3人 · 2016标准' },
  { value: 'doudizhu4', label: '四人斗地主', meta: '4人 · 两副牌' },
  { value: 'junqi', label: '四国军棋', meta: '4人 · 2v2暗棋' },
];

const TIMER_PRESETS: Array<{ value: TimerPreset; label: string; meta: string }> = [
  { value: 'unlimited', label: '不限时', meta: '自由节奏' },
  { value: 'per30', label: '30秒每步', meta: '四国军棋默认' },
  { value: 'per60', label: '60秒每步', meta: '从容步时' },
  { value: 'bank15', label: '15分钟包干', meta: '快棋包干' },
  { value: 'fischer10_10', label: '10分+10秒', meta: '每步加秒' },
  { value: 'custom', label: '自定义计时', meta: '手动配置' },
];

const STORAGE_3D_KEY = 'moyun_3d_enabled';

const state: {
  user: UserPublic | null;
  rooms: RoomSummary[];
  filter: FilterType;
  loadingRooms: boolean;
  is3DEnabled: boolean;
  lobby3d: Lobby3DController | null;
  authMode: 'login' | 'register';
  navigating: boolean;
} = {
  user: null,
  rooms: [],
  filter: 'all',
  loadingRooms: true,
  is3DEnabled: loadInitial3DPreference(),
  lobby3d: null,
  authMode: 'login',
  navigating: false,
};

let refreshTimer: number | null = null;
let hasAnimatedInitialRooms = false;
let gameDropdown: InkDropdown<GameType> | null = null;
let timerDropdown: InkDropdown<TimerPreset> | null = null;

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

function escapeHtml(str: string): string {
  return str
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;');
}

function buildTimerConfig(preset: TimerPreset, gameType: GameType, form: HTMLFormElement): TimerConfig {
  const setupSecs = gameType === 'junqi' ? 120 : null;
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
        <span class="seal-stamp seal-stamp--square" aria-hidden="true">墨</span>
        <span class="brand-lockup__title">墨韵棋社</span>
      </a>
      <div class="header-actions" id="header-actions"></div>
    </header>

    <div class="lobby-main">
      <section class="lobby-hero" aria-label="对弈入口">
        <h1 class="lobby-hero__heading">铺纸研墨，择席对弈</h1>
        <div class="lobby-hero__cta">
          <button type="button" class="btn btn--primary" id="btn-open-create">
            ${ICONS.plus}
            <span>创建房间</span>
          </button>
          <button type="button" class="btn btn--secondary" id="btn-refresh-rooms">
            ${ICONS.refresh}
            <span>刷新</span>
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
          <span class="badge badge--neutral" id="room-count-badge">0 间雅室</span>
        </div>
      </section>

      <section id="rooms-container" aria-live="polite"></section>
    </div>

    <!-- Auth Modal -->
    <div class="modal-backdrop" id="auth-modal-backdrop" hidden>
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="auth-modal-title" id="auth-modal">
        <div class="modal__header">
          <h2 class="modal__title" id="auth-modal-title">入席凭据</h2>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-close-auth" aria-label="关闭">
            ${ICONS.close}
          </button>
        </div>
        <div class="modal__body">
          <div class="auth-tabs" role="tablist">
            <button type="button" class="auth-tab" role="tab" data-auth-mode="login" aria-selected="true">登录</button>
            <button type="button" class="auth-tab" role="tab" data-auth-mode="register" aria-selected="false">注册</button>
          </div>
          <form id="auth-form" class="modal__body" novalidate>
            <div class="field">
              <label class="field__label" for="auth-username">名号</label>
              <input id="auth-username" name="username" class="input" type="text" autocomplete="username" minlength="2" maxlength="20" required placeholder="2–20 位字符" />
            </div>
            <div class="field">
              <label class="field__label" for="auth-password">口令</label>
              <input id="auth-password" name="password" class="input" type="password" autocomplete="current-password" minlength="4" maxlength="64" required placeholder="至少 4 位" />
            </div>
            <div class="field__error" id="auth-error" role="alert"></div>
            <div class="modal__actions">
              <button type="button" class="btn btn--ghost" id="btn-cancel-auth">取消</button>
              <button type="submit" class="btn btn--primary" id="btn-submit-auth">登录入席</button>
            </div>
          </form>
        </div>
      </div>
    </div>

    <!-- Create Room Modal -->
    <div class="modal-backdrop" id="create-modal-backdrop" hidden>
      <div class="modal" role="dialog" aria-modal="true" aria-labelledby="create-modal-title" id="create-modal">
        <div class="modal__header">
          <h2 class="modal__title" id="create-modal-title">设席建房</h2>
          <button type="button" class="btn btn--ghost btn--icon" id="btn-close-create" aria-label="关闭">
            ${ICONS.close}
          </button>
        </div>
        <form id="create-room-form" class="modal__body" novalidate>
          <div class="field">
            <label class="field__label" for="create-game-dropdown">棋牌品类</label>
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
            <label class="field__label" for="create-room-name">雅室名称（可选）</label>
            <input id="create-room-name" name="roomName" class="input" type="text" maxlength="28" placeholder="留空自动命名" />
          </div>
          <div class="field__error" id="create-error" role="alert"></div>
          <div class="modal__actions">
            <button type="button" class="btn btn--ghost" id="btn-cancel-create">取消</button>
            <button type="submit" class="btn btn--primary" id="btn-submit-create">落座开房</button>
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
  const customFields = document.getElementById('custom-timer-fields');

  gameDropdown?.dispose();
  timerDropdown?.dispose();

  gameDropdown = new InkDropdown<GameType>({
    id: 'create-game-dropdown',
    ariaLabel: '选择棋牌品类',
    options: GAME_OPTIONS,
    value: 'gomoku',
    onChange: (game) => {
      state.lobby3d?.focusCard(game);
      if (game === 'junqi') {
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

  gameMount?.replaceChildren(gameDropdown.element);
  timerMount?.replaceChildren(timerDropdown.element);
}

function bindEvents(): void {
  document.getElementById('btn-open-create')?.addEventListener('click', () => {
    if (!state.user) {
      openAuthModal('login');
      return;
    }
    openCreateModal();
  });

  document.getElementById('btn-refresh-rooms')?.addEventListener('click', () => {
    void refreshRooms(true);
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
  document.getElementById('btn-close-auth')?.addEventListener('click', closeAuthModal);
  document.getElementById('btn-cancel-auth')?.addEventListener('click', closeAuthModal);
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
      if (errEl) errEl.textContent = '名号至少需要 2 个字符';
      return;
    }
    if (password.length < 4) {
      if (errEl) errEl.textContent = '口令至少需要 4 个字符';
      return;
    }

    if (errEl) errEl.textContent = '';
    if (submitBtn) submitBtn.disabled = true;

    try {
      state.user =
        state.authMode === 'register'
          ? await registerUser(username, password)
          : await loginUser(username, password);
      closeAuthModal();
      renderHeaderAuthAndControls();
      renderRooms();
      showToast(state.authMode === 'register' ? '注册成功，已入席' : `欢迎归来，${state.user.username}`, 'success');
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

    if (errEl) errEl.textContent = '';
    if (submitBtn) submitBtn.disabled = true;

    try {
      const timer = buildTimerConfig(preset, gameType, form);
      const room = await createRoom({
        game_type: gameType,
        name: roomName || null,
        timer,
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
    submitBtn.textContent = mode === 'register' ? '注册并入席' : '登录入席';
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

function closeAuthModal(): void {
  const backdrop = document.getElementById('auth-modal-backdrop');
  if (backdrop) backdrop.hidden = true;
}

function openCreateModal(): void {
  const backdrop = document.getElementById('create-modal-backdrop');
  const modal = document.getElementById('create-modal');
  if (!backdrop || !modal) return;
  if (state.filter !== 'all') {
    gameDropdown?.setValue(state.filter, true);
  }
  backdrop.hidden = false;
  animateModalOpen(modal);
}

function closeCreateModal(): void {
  const backdrop = document.getElementById('create-modal-backdrop');
  if (backdrop) backdrop.hidden = true;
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
        <span>离席</span>
      </button>
    `;
    document.getElementById('btn-logout')?.addEventListener('click', async () => {
      try {
        await logoutUser();
        state.user = null;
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
    countBadge.textContent = `${filtered.length} 间雅室`;
  }

  if (state.loadingRooms) {
    container.innerHTML = `
      <div class="empty-panel">
        <p class="empty-panel__title">正在展卷寻室…</p>
      </div>
    `;
    return;
  }

  if (filtered.length === 0) {
    container.innerHTML = `
      <div class="empty-panel">
        <span class="seal-stamp seal-stamp--outline">虚席以待</span>
        <h2 class="empty-panel__title">暂无开放房间</h2>
        <button type="button" class="btn btn--primary" id="btn-empty-create">
          ${ICONS.plus}
          <span>立即设席建房</span>
        </button>
      </div>
    `;
    document.getElementById('btn-empty-create')?.addEventListener('click', () => {
      if (!state.user) {
        openAuthModal('login');
      } else {
        openCreateModal();
      }
    });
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
        <span class="room-card__meta-item">${ICONS.eye} ${room.spectator_count} 观战</span>
        <span class="room-card__meta-item">${ICONS.clock} ${formatTimerBadge(room.timer)}</span>
      </div>

      <div class="room-card__footer">
        <span class="room-card__host">房主 · ${escapeHtml(room.host_username)}</span>
        <div class="room-card__actions">
          <button type="button" class="btn btn--ghost btn--sm" data-action="spectate">观战</button>
          ${
            canJoin || isHost
              ? `<button type="button" class="btn btn--primary btn--sm" data-action="join">${
                  isHost ? '进入' : '加入'
                }</button>`
              : `<button type="button" class="btn btn--secondary btn--sm" data-action="enter">进入</button>`
          }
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

async function handleJoinRoom(room: RoomSummary): Promise<void> {
  if (!state.user) {
    openAuthModal('login');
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
  if (!state.user) {
    openAuthModal('login');
    return;
  }
  await navigateToRoom(room.id, false);
}

async function handleSpectateRoom(room: RoomSummary): Promise<void> {
  if (!state.user) {
    openAuthModal('login');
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
  try {
    state.rooms = await listRooms();
    state.loadingRooms = false;
    renderRooms();
    if (showFeedback) {
      showToast('房间列表已更新', 'info', 1600);
    }
  } catch {
    state.loadingRooms = false;
    renderRooms();
  }
}

async function bootstrap(): Promise<void> {
  renderShell();

  // Restore auth session and load room list in parallel
  const [meResult] = await Promise.allSettled([fetchMe(), refreshRooms(false)]);
  if (meResult.status === 'fulfilled') {
    state.user = meResult.value;
    renderHeaderAuthAndControls();
    renderRooms();
  }

  // Lazy-load 3D scene after first paint so initial bundle stays fast
  window.setTimeout(() => {
    void initLobby3D();
  }, 60);

  refreshTimer = window.setInterval(() => {
    if (document.visibilityState === 'visible') {
      void refreshRooms(false);
    }
  }, 5000);

  window.addEventListener('beforeunload', () => {
    if (refreshTimer !== null) window.clearInterval(refreshTimer);
    state.lobby3d?.dispose();
    gameDropdown?.dispose();
    timerDropdown?.dispose();
  });
}

void bootstrap();
