import './styles/tokens.css';
import './styles/base.css';
import './styles/room.css';

import {
  fetchMe,
  formatMsClock,
  formatOutcomeReason,
  formatReconnectGrace,
  formatTimerBadge,
  GAME_LABELS,
  GAME_SHORT_SEALS,
  ROOM_STATUS_LABELS,
} from './core/api';
import { escapeHtml } from './core/html';
import type {
  GameEvent,
  GameOutcome,
  GameType,
  RoomSnapshot,
  Seat,
  UserPublic,
} from './core/types';
import { RoomSocket, type SocketStatus } from './core/ws';
import { ChessRenderer } from './games/chess';
import { DoudizhuRenderer } from './games/doudizhu';
import { GomokuRenderer } from './games/gomoku';
import { JunqiRenderer } from './games/junqi';
import { Junqi2Renderer } from './games/junqi2';
import type { GameRenderer } from './games/types';
import { XiangqiRenderer } from './games/xiangqi';
import type { Victory3DController } from './lobby3d/index';
import { ReplayController } from './replay';
import { ICONS } from './ui/icons';
import { animateModalOpen, animateScrollUnfurl, prefersReducedMotion } from './ui/motion';
import { RulesDrawer } from './ui/rules-drawer';
import { showToast } from './ui/toast';

const SEAT_MARKERS_BY_GAME: Record<GameType, Array<{ label: string; color: string; bg: string }>> = {
  gomoku: [
    { label: '黑', color: '#fffdf8', bg: '#1b1917' },
    { label: '白', color: '#1b1917', bg: '#eae2d3' },
  ],
  xiangqi: [
    { label: '红', color: '#fffdf8', bg: '#b5342a' },
    { label: '黑', color: '#fffdf8', bg: '#1b1917' },
  ],
  chess: [
    { label: '白', color: '#1b1917', bg: '#eae2d3' },
    { label: '黑', color: '#fffdf8', bg: '#1b1917' },
  ],
  doudizhu3: [
    { label: '壹', color: '#fffdf8', bg: '#2e2a25' },
    { label: '贰', color: '#fffdf8', bg: '#2f5178' },
    { label: '叁', color: '#fffdf8', bg: '#2c6e58' },
  ],
  doudizhu4: [
    { label: '壹', color: '#fffdf8', bg: '#b5342a' },
    { label: '贰', color: '#fffdf8', bg: '#2f5178' },
    { label: '叁', color: '#fffdf8', bg: '#9a691e' },
    { label: '肆', color: '#fffdf8', bg: '#2c6e58' },
  ],
  junqi: [
    { label: '●', color: '#fffdf8', bg: '#b5342a' },
    { label: '◆', color: '#fffdf8', bg: '#2f5178' },
    { label: '▲', color: '#fffdf8', bg: '#9a691e' },
    { label: '■', color: '#fffdf8', bg: '#2c6e58' },
  ],
  junqi2: [
    { label: '●', color: '#fffdf8', bg: '#b5342a' },
    { label: '◆', color: '#fffdf8', bg: '#2f5178' },
  ],
};

class RoomController {
  private readonly roomId: string;
  private readonly spectateMode: boolean;
  private user: UserPublic | null = null;
  private snapshot: RoomSnapshot | null = null;
  private snapshotReceivedAt = 0;
  private socketStatus: SocketStatus = 'connecting';
  private socket: RoomSocket | null = null;
  private renderer: GameRenderer | null = null;
  private rendererType: GameType | null = null;
  private readonly rulesDrawer = new RulesDrawer();
  private victory3d: Victory3DController | null = null;
  private clockTickTimer: number | null = null;
  private settlementDismissedKey = '';
  private lastSettlementOutcomeKey = '';
  private victoryMountToken = 0;
  private currentViewMode: 'loading' | 'waiting' | 'table' = 'loading';

  constructor(roomId: string, spectateMode: boolean) {
    this.roomId = roomId;
    this.spectateMode = spectateMode;
  }

  async start(): Promise<void> {
    this.renderBaseSkeleton();

    try {
      this.user = await fetchMe();
    } catch {
      this.user = null;
    }

    if (!this.user) {
      showToast('请先登录', 'error');
      window.setTimeout(() => {
        window.location.href = '/';
      }, 900);
      return;
    }

    this.socket = new RoomSocket({
      roomId: this.roomId,
      spectate: this.spectateMode,
      onSnapshot: (snap) => this.handleSnapshot(snap),
      onEvents: (events, snap) => this.handleEvents(events, snap),
      onError: (err) => {
        showToast(err.message || err.code, 'error');
        if (err.code === 'kicked' || err.code === 'unauthorized') {
          this.socket?.dispose();
          window.setTimeout(() => {
            window.location.href = '/';
          }, 900);
        }
      },
      onStatusChange: (st) => {
        this.socketStatus = st;
        this.syncConnectionDot();
      },
    });
    this.socket.connect();

    this.clockTickTimer = window.setInterval(() => {
      this.tickClocksAndPause();
    }, 250);

    window.addEventListener('beforeunload', () => this.dispose());
  }

  private renderBaseSkeleton(): void {
    const app = document.getElementById('room-app');
    if (!app) return;

    app.innerHTML = `
      <header class="room-header">
        <div class="room-header__left">
          <a href="/" class="btn btn--ghost btn--sm" id="btn-back-lobby">
            ${ICONS.arrowLeft}
            <span>大厅</span>
          </a>
          <div class="room-header__title">
            <span class="seal-stamp" id="hdr-game-seal">棋社</span>
            <h1 class="room-header__name" id="hdr-room-name">正在进入…</h1>
            <button type="button" class="room-code-chip" id="hdr-room-code" title="点击复制房间号与邀请链接">
              <span id="hdr-room-code-text">#----</span>
              ${ICONS.copy}
            </button>
          </div>
        </div>
        <div class="room-header__right">
          <span class="spectator-pill" id="hdr-conn-pill" title="实时连接状态">
            <span class="conn-dot" id="hdr-conn-dot"></span>
            <span id="hdr-conn-label">连线中</span>
          </span>
          <span class="spectator-pill" id="hdr-spectators" title="观战人数">
            ${ICONS.eye}
            <span id="hdr-spectator-count">0</span>
          </span>
          <button type="button" class="btn btn--secondary btn--sm" id="btn-rules">
            ${ICONS.book}
            <span>规则</span>
          </button>
          <button type="button" class="btn btn--danger btn--sm" id="btn-leave">离开</button>
        </div>
      </header>

      <section id="room-body" style="flex:1;display:flex;flex-direction:column;"></section>

      <!-- Pause Overlay -->
      <div class="pause-overlay" id="pause-overlay" hidden>
        <div class="pause-card" role="alertdialog" aria-modal="true" aria-labelledby="pause-title">
          <span class="seal-stamp">对局暂停</span>
          <h2 id="pause-title" class="modal__title">等待重连</h2>
          <div id="pause-player" class="seat-row__tag"></div>
          <div id="pause-clock" class="pause-card__clock">--:--</div>
        </div>
      </div>

      <!-- Leave Confirmation Modal -->
      <div class="modal-backdrop" id="leave-modal-backdrop" hidden>
        <div class="modal" role="dialog" aria-modal="true" aria-labelledby="leave-modal-title" id="leave-modal">
          <div class="modal__header">
            <h2 class="modal__title" id="leave-modal-title">确认离开</h2>
            <button type="button" class="btn btn--ghost btn--icon" id="btn-close-leave" aria-label="关闭">
              ${ICONS.close}
            </button>
          </div>
          <div class="modal__body">
            <p style="margin:0;color:var(--ink-600);font-size:var(--text-sm);">
              离开后立即按超时结算。
            </p>
            <div class="modal__actions">
              <button type="button" class="btn btn--secondary" id="btn-cancel-leave">取消</button>
              <button type="button" class="btn btn--primary" id="btn-confirm-leave">离开</button>
            </div>
          </div>
        </div>
      </div>

      <!-- Settlement Modal -->
      <div class="modal-backdrop" id="settlement-backdrop" hidden>
        <div id="victory-3d-root" aria-hidden="true"></div>
        <div class="modal settlement-modal" role="dialog" aria-modal="true" aria-labelledby="settlement-title" id="settlement-modal">
          <span class="seal-stamp" id="settlement-seal">终局</span>
          <h2 class="settlement-title" id="settlement-title">本局已定</h2>
          <p class="settlement-reason" id="settlement-reason"></p>
          <div class="settlement-scores" id="settlement-scores"></div>
          <div class="modal__actions" style="justify-content:center;flex-wrap:wrap;">
            <button type="button" class="btn btn--ghost" id="btn-inspect-board">查看终局</button>
            <button type="button" class="btn btn--secondary" id="btn-open-replay" hidden>复盘重放</button>
            <button type="button" class="btn btn--secondary" id="btn-settlement-lobby">返回大厅</button>
            <button type="button" class="btn btn--primary" id="btn-rematch">再来一局</button>
          </div>
        </div>
      </div>
    `;

    document.getElementById('hdr-room-code')?.addEventListener('click', async () => {
      if (!this.snapshot) return;
      const inviteText = `墨韵棋社 房间 #${this.snapshot.code}（${GAME_LABELS[this.snapshot.game_type]}）：${window.location.href}`;
      try {
        await navigator.clipboard.writeText(inviteText);
        showToast(`已复制房号 #${this.snapshot.code} 与链接`, 'success', 2200);
      } catch {
        showToast(`房间号：#${this.snapshot.code}`, 'info', 2500);
      }
    });

    document.getElementById('btn-rules')?.addEventListener('click', () => {
      if (this.snapshot) {
        this.rulesDrawer.open(this.snapshot.game_type);
      }
    });

    document.getElementById('btn-back-lobby')?.addEventListener('click', (e) => {
      e.preventDefault();
      this.handleLeaveClick();
    });

    document.getElementById('btn-leave')?.addEventListener('click', () => {
      this.handleLeaveClick();
    });

    document.getElementById('btn-close-leave')?.addEventListener('click', () => this.closeLeaveModal());
    document.getElementById('btn-cancel-leave')?.addEventListener('click', () => this.closeLeaveModal());
    document.getElementById('btn-confirm-leave')?.addEventListener('click', () => {
      this.executeLeave();
    });

    document.getElementById('btn-inspect-board')?.addEventListener('click', () => {
      if (this.snapshot?.outcome) {
        this.settlementDismissedKey = this.buildOutcomeKey(this.snapshot, this.snapshot.outcome);
      }
      this.closeSettlement();
    });

    document.getElementById('btn-open-replay')?.addEventListener('click', () => {
      const matchId = this.snapshot?.last_match_id;
      if (matchId) {
        window.location.href = `/room.html?replay=${encodeURIComponent(matchId)}`;
      }
    });

    document.getElementById('btn-settlement-lobby')?.addEventListener('click', () => {
      this.executeLeave();
    });

    document.getElementById('btn-rematch')?.addEventListener('click', () => {
      const sent = this.socket?.send({ type: 'rematch' }) ?? false;
      if (!sent) {
        showToast('连接尚未就绪，请稍候再试', 'info', 2000);
        return;
      }
      this.closeSettlement();
    });

    document.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') {
        this.closeLeaveModal();
      }
    });
  }

  private handleEvents(events: GameEvent[], _snapshot: RoomSnapshot): void {
    for (const ev of events) {
      if (ev.kind === 'draw_declined') {
        showToast('对方拒绝和棋', 'info');
      } else if (ev.kind === 'timeout' || ev.kind === 'turn_timeout') {
        showToast('已超时', 'info');
      } else if (ev.kind === 'redeal' || ev.kind === 'bidding_redeal') {
        showToast('无人叫分，重新发牌', 'info');
      } else if (ev.kind === 'match_voided') {
        showToast('本局作废，已回到等待中', 'info', 3200);
      }
    }
  }

  private handleSnapshot(snap: RoomSnapshot): void {
    this.snapshot = snap;
    this.snapshotReceivedAt = performance.now();

    document.title = `${snap.name} · ${GAME_LABELS[snap.game_type]} · 墨韵棋社`;
    this.syncHeader(snap);

    if (snap.status === 'waiting') {
      this.teardownRenderer();
      this.closeSettlement();
      this.renderWaitingRoom(snap);
    } else {
      this.renderActiveTable(snap);
    }

    this.syncPauseOverlay(snap);
    this.syncSettlement(snap);
    this.tickClocksAndPause();
  }

  private syncHeader(snap: RoomSnapshot): void {
    const seal = document.getElementById('hdr-game-seal');
    const nameEl = document.getElementById('hdr-room-name');
    const codeEl = document.getElementById('hdr-room-code-text');
    const specCountEl = document.getElementById('hdr-spectator-count');

    if (seal) seal.textContent = GAME_SHORT_SEALS[snap.game_type];
    if (nameEl) nameEl.textContent = snap.name;
    if (codeEl) codeEl.textContent = `#${snap.code}`;
    if (specCountEl) specCountEl.textContent = String(snap.spectators.length);
  }

  private syncConnectionDot(): void {
    const dot = document.getElementById('hdr-conn-dot');
    const label = document.getElementById('hdr-conn-label');
    if (!dot) return;
    dot.className = 'conn-dot';
    if (this.socketStatus === 'reconnecting' || this.socketStatus === 'connecting') {
      dot.classList.add('conn-dot--reconnecting');
      if (label) label.textContent = this.socketStatus === 'reconnecting' ? '重连中' : '连线中';
    } else if (this.socketStatus === 'closed') {
      dot.classList.add('conn-dot--offline');
      if (label) label.textContent = '已断开';
    } else {
      if (label) label.textContent = '已连线';
    }
  }

  private getSeatName(seat: Seat): string {
    const info = this.snapshot?.seats.find((s) => s.seat === seat);
    return info?.username || `席位 ${seat + 1}`;
  }

  private renderWaitingRoom(snap: RoomSnapshot): void {
    this.currentViewMode = 'waiting';
    const body = document.getElementById('room-body');
    if (!body) return;

    const mySeat = snap.viewer.kind === 'player' ? snap.viewer.seat : null;
    const isHost = this.user?.id === snap.host_user_id;
    const mySeatInfo = mySeat !== null ? snap.seats.find((s) => s.seat === mySeat) : null;
    const markers = SEAT_MARKERS_BY_GAME[snap.game_type];
    const allSeated = snap.seats.every((s) => s.user_id !== null);
    const allReady = snap.seats.every((s) => s.user_id !== null && (s.ready || s.user_id === snap.host_user_id));

    const seatCardsHtml = snap.seats
      .map((s) => {
        const marker = markers[s.seat] ?? { label: String(s.seat + 1), color: '#fffdf8', bg: '#2e2a25' };
        const isMine = mySeat === s.seat;
        const isSeatHost = s.user_id !== null && s.user_id === snap.host_user_id;

        if (!s.user_id) {
          return `
            <button
              type="button"
              class="seat-card seat-card--empty"
              data-switch-seat="${s.seat}"
              ${mySeat === null ? 'disabled' : ''}
              aria-label="换到席位 ${s.seat + 1}"
            >
              <span class="seat-marker" style="background:${marker.bg};color:${marker.color};">${marker.label}</span>
              <span class="seat-row__tag">${mySeat !== null ? '换到此座' : '空席'}</span>
            </button>
          `;
        }

        return `
          <div class="seat-card ${isMine ? 'seat-card--mine' : ''}">
            <div class="seat-card__top">
              <div style="display:flex;align-items:center;gap:8px;">
                <span class="seat-marker" style="background:${marker.bg};color:${marker.color};">${marker.label}</span>
                <span class="seat-card__label">席位 ${s.seat + 1}</span>
              </div>
              ${isSeatHost ? `<span class="seal-stamp">房主</span>` : ''}
            </div>
            <div class="seat-card__player">${escapeHtml(s.username || '玩家')}</div>
            <div class="seat-card__top">
              <span class="badge ${s.ready || isSeatHost ? 'badge--waiting' : 'badge--neutral'}">
                ${isSeatHost ? '房主就绪' : s.ready ? '已准备' : '未准备'}
              </span>
              <div style="display:flex;align-items:center;gap:6px;">
                <span class="seat-row__tag">${s.connected ? '在线' : '离线'}</span>
                ${
                  isHost && !isSeatHost
                    ? `<button type="button" class="btn btn--ghost btn--sm" data-kick-seat="${s.seat}">请离</button>`
                    : ''
                }
              </div>
            </div>
          </div>
        `;
      })
      .join('');

    const spectatorsHtml =
      snap.spectators.length > 0
        ? snap.spectators.map((sp) => `<span class="spectator-chip">${escapeHtml(sp.username)}</span>`).join('')
        : `<span class="seat-row__tag">无</span>`;

    body.innerHTML = `
      <div class="waiting-wrap">
        <div style="display:flex;align-items:center;justify-content:space-between;flex-wrap:wrap;gap:12px;">
          <div style="display:flex;align-items:center;gap:10px;">
            <span class="badge badge--waiting">${ROOM_STATUS_LABELS[snap.status]}</span>
            <span class="badge badge--neutral">${GAME_LABELS[snap.game_type]}</span>
            <span class="badge badge--neutral">${ICONS.clock} ${formatTimerBadge(snap.clock.config)}</span>
            <span class="badge badge--neutral">断线 ${formatReconnectGrace(snap.reconnect_grace_secs)}</span>
          </div>
          ${mySeat === null ? `<span class="seal-stamp seal-stamp--outline">观战中</span>` : ''}
        </div>

        <div class="waiting-seats">${seatCardsHtml}</div>

        <div class="waiting-bar">
          <div class="waiting-spectators">
            <span>观战</span>
            ${spectatorsHtml}
          </div>
          <div class="game-toolbar__actions">
            ${
              mySeatInfo && !isHost
                ? `<button type="button" class="btn ${mySeatInfo.ready ? 'btn--secondary' : 'btn--primary'}" id="btn-toggle-ready">
                    ${mySeatInfo.ready ? '取消准备' : '准备'}
                  </button>`
                : ''
            }
            ${
              isHost
                ? `<button type="button" class="btn btn--primary" id="btn-start-game" ${allSeated && allReady ? '' : 'disabled'}>
                    开始对局
                  </button>`
                : ''
            }
          </div>
        </div>
      </div>
    `;

    body.querySelectorAll<HTMLButtonElement>('[data-switch-seat]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const seat = Number(btn.dataset.switchSeat);
        this.socket?.send({ type: 'switch_seat', payload: { seat } });
      });
    });

    body.querySelectorAll<HTMLButtonElement>('[data-kick-seat]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const seat = Number(btn.dataset.kickSeat);
        this.socket?.send({ type: 'kick', payload: { seat } });
      });
    });

    document.getElementById('btn-toggle-ready')?.addEventListener('click', () => {
      if (!mySeatInfo) return;
      this.socket?.send({ type: 'ready', payload: { ready: !mySeatInfo.ready } });
    });

    document.getElementById('btn-start-game')?.addEventListener('click', () => {
      this.socket?.send({ type: 'start' });
    });
  }

  private renderActiveTable(snap: RoomSnapshot): void {
    const body = document.getElementById('room-body');
    if (!body) return;

    if (this.currentViewMode !== 'table') {
      this.currentViewMode = 'table';
      body.innerHTML = `
        <div class="table-shell">
          <div class="table-stage" id="game-stage"></div>
          <aside class="table-sidebar" aria-label="对局信息与观战栏">
            <div class="side-panel">
              <h2 class="side-panel__title">
                <span>席位</span>
                <span class="badge badge--neutral" id="side-timer-label"></span>
              </h2>
              <div class="seat-list" id="side-seat-list"></div>
            </div>
            <div class="side-panel">
              <h2 class="side-panel__title">
                <span>观战</span>
                <span class="seat-row__tag" id="side-spec-count">0 人</span>
              </h2>
              <div class="spectator-chips" id="side-spectators"></div>
            </div>
          </aside>
        </div>
      `;
    }

    const stage = document.getElementById('game-stage');
    if (stage) {
      this.ensureRenderer(snap.game_type, stage);
      this.renderer?.update(snap);
    }

    this.renderSidebar(snap);
  }

  private ensureRenderer(gameType: GameType, stage: HTMLElement): void {
    if (this.renderer && this.rendererType === gameType) return;
    this.teardownRenderer();
    this.rendererType = gameType;

    const ctx = {
      sendAction: (action: unknown): boolean => {
        const ok = this.socket?.sendAction(action) ?? false;
        if (!ok) {
          showToast('连接尚未就绪，请稍候再试', 'info', 2000);
        }
        return ok;
      },
      getSeatName: (seat: Seat) => this.getSeatName(seat),
    };

    switch (gameType) {
      case 'gomoku':
        this.renderer = new GomokuRenderer(stage, ctx);
        break;
      case 'xiangqi':
        this.renderer = new XiangqiRenderer(stage, ctx);
        break;
      case 'chess':
        this.renderer = new ChessRenderer(stage, ctx);
        break;
      case 'doudizhu3':
      case 'doudizhu4':
        this.renderer = new DoudizhuRenderer(stage, ctx);
        break;
      case 'junqi':
        this.renderer = new JunqiRenderer(stage, ctx);
        break;
      case 'junqi2':
        this.renderer = new Junqi2Renderer(stage, ctx);
        break;
    }
  }

  private teardownRenderer(): void {
    this.renderer?.destroy();
    this.renderer = null;
    this.rendererType = null;
  }

  private renderSidebar(snap: RoomSnapshot): void {
    const timerLabel = document.getElementById('side-timer-label');
    if (timerLabel) {
      timerLabel.textContent = formatTimerBadge(snap.clock.config);
    }

    const seatList = document.getElementById('side-seat-list');
    const markers = SEAT_MARKERS_BY_GAME[snap.game_type];
    const activeTurn = this.extractCurrentTurn(snap);
    const mySeat = snap.viewer.kind === 'player' ? snap.viewer.seat : null;

    if (seatList) {
      seatList.innerHTML = snap.seats
        .map((s) => {
          const marker = markers[s.seat] ?? { label: String(s.seat + 1), color: '#fffdf8', bg: '#2e2a25' };
          const isTurn = activeTurn === s.seat && snap.status === 'playing';
          const isMine = mySeat === s.seat;
          return `
            <div class="seat-row ${isTurn ? 'seat-row--active' : ''} ${s.connected ? '' : 'seat-row--offline'}">
              <div class="seat-row__info">
                <span class="seat-marker" style="background:${marker.bg};color:${marker.color};">${marker.label}</span>
                <div style="min-width:0;">
                  <div class="seat-row__name">${escapeHtml(s.username || `席位 ${s.seat + 1}`)}${isMine ? ' · 我' : ''}</div>
                  <div class="seat-row__tag">${s.connected ? (isTurn ? '思考中' : '在线') : '已断线'}</div>
                </div>
              </div>
              <span class="clock-readout" data-seat-clock="${s.seat}">--:--</span>
            </div>
          `;
        })
        .join('');
    }

    const specCount = document.getElementById('side-spec-count');
    const specList = document.getElementById('side-spectators');
    if (specCount) specCount.textContent = `${snap.spectators.length} 人`;
    if (specList) {
      specList.innerHTML =
        snap.spectators.length > 0
          ? snap.spectators.map((sp) => `<span class="spectator-chip">${escapeHtml(sp.username)}</span>`).join('')
          : `<span class="seat-row__tag">无</span>`;
    }

    // Add or bind reopen settlement button when finished
    const sidebar = document.querySelector('.table-sidebar');
    if (sidebar) {
      const existingBtn = document.getElementById('btn-reopen-settlement');
      if (snap.status === 'finished' && !existingBtn) {
        const btn = document.createElement('button');
        btn.id = 'btn-reopen-settlement';
        btn.type = 'button';
        btn.className = 'btn btn--primary';
        btn.textContent = '查看结算';
        btn.addEventListener('click', () => {
          this.settlementDismissedKey = '';
          if (this.snapshot) this.syncSettlement(this.snapshot, true);
        });
        sidebar.appendChild(btn);
      } else if (snap.status !== 'finished' && existingBtn) {
        existingBtn.remove();
      }

      const existingReplayBtn = document.getElementById('btn-sidebar-replay');
      if (snap.status === 'finished' && snap.last_match_id && !existingReplayBtn) {
        const rbtn = document.createElement('button');
        rbtn.id = 'btn-sidebar-replay';
        rbtn.type = 'button';
        rbtn.className = 'btn btn--secondary';
        rbtn.textContent = '复盘重放';
        rbtn.addEventListener('click', () => {
          const matchId = this.snapshot?.last_match_id;
          if (matchId) {
            window.location.href = `/room.html?replay=${encodeURIComponent(matchId)}`;
          }
        });
        sidebar.appendChild(rbtn);
      } else if ((snap.status !== 'finished' || !snap.last_match_id) && existingReplayBtn) {
        existingReplayBtn.remove();
      }
    }
  }

  private extractCurrentTurn(snap: RoomSnapshot): Seat | null {
    const g = snap.game as { current_turn?: Seat | null } | null;
    if (g && typeof g.current_turn === 'number') {
      return g.current_turn;
    }
    return null;
  }

  private tickClocksAndPause(): void {
    const snap = this.snapshot;
    if (!snap) return;

    const elapsed = Math.max(0, performance.now() - this.snapshotReceivedAt);

    // Pause countdown
    if (snap.status === 'paused' && snap.pause) {
      const remMs = Math.max(0, snap.pause.remaining_ms - elapsed);
      const clockEl = document.getElementById('pause-clock');
      if (clockEl) {
        clockEl.textContent = formatMsClock(remMs);
      }
    }

    // Per-seat clocks
    const clockNodes = document.querySelectorAll<HTMLElement>('[data-seat-clock]');
    clockNodes.forEach((el) => {
      const seat = Number(el.dataset.seatClock);
      const turnMs = snap.clock.turn_remaining_ms[seat];
      const bankMs = snap.clock.bank_remaining_ms[seat];

      let displayMs: number | null = null;
      const isCounting = !snap.clock.paused && snap.status === 'playing';

      if (turnMs !== null && turnMs !== undefined) {
        displayMs = isCounting ? Math.max(0, turnMs - elapsed) : turnMs;
      } else if (bankMs !== null && bankMs !== undefined) {
        const activeTurn = this.extractCurrentTurn(snap);
        displayMs = isCounting && activeTurn === seat ? Math.max(0, bankMs - elapsed) : bankMs;
      }

      el.textContent = displayMs !== null ? formatMsClock(displayMs) : '不限';
      el.classList.toggle('clock-readout--urgent', displayMs !== null && displayMs <= 10000);
    });
  }

  private syncPauseOverlay(snap: RoomSnapshot): void {
    const overlay = document.getElementById('pause-overlay');
    const playerEl = document.getElementById('pause-player');
    if (!overlay) return;

    if (snap.status === 'paused' && snap.pause) {
      overlay.hidden = false;
      if (playerEl) {
        playerEl.textContent = `${snap.pause.username} 暂时离线`;
      }
    } else {
      overlay.hidden = true;
    }
  }

  private buildOutcomeKey(snap: RoomSnapshot, outcome: GameOutcome): string {
    return `${snap.last_match_id ?? ''}:${outcome.reason}:${outcome.is_draw}:${outcome.voided}:${outcome.winners.join(',')}`;
  }

  private syncSettlement(snap: RoomSnapshot, forceOpen = false): void {
    const outcome = snap.outcome;
    if (snap.status !== 'finished' || !outcome) {
      this.settlementDismissedKey = '';
      this.lastSettlementOutcomeKey = '';
      this.closeSettlement();
      return;
    }

    const outcomeKey = this.buildOutcomeKey(snap, outcome);
    if (!forceOpen && this.settlementDismissedKey === outcomeKey) {
      return;
    }

    const backdrop = document.getElementById('settlement-backdrop');
    const modal = document.getElementById('settlement-modal');
    const sealEl = document.getElementById('settlement-seal');
    const titleEl = document.getElementById('settlement-title');
    const reasonEl = document.getElementById('settlement-reason');
    const scoresEl = document.getElementById('settlement-scores');
    const rematchBtn = document.getElementById('btn-rematch') as HTMLButtonElement | null;

    if (!backdrop || !modal) return;

    const mySeat = snap.viewer.kind === 'player' ? snap.viewer.seat : null;
    const isWin = mySeat !== null && outcome.winners.includes(mySeat);
    const title = this.resolveOutcomeTitle(outcome, mySeat);

    if (sealEl) {
      sealEl.textContent = outcome.voided ? '作废' : outcome.is_draw ? '和棋' : isWin ? '胜出' : '终局';
    }
    if (titleEl) titleEl.textContent = title;
    if (reasonEl) reasonEl.textContent = formatOutcomeReason(outcome.reason);

    if (scoresEl) {
      scoresEl.innerHTML = snap.seats
        .map((s) => {
          const won = outcome.winners.includes(s.seat);
          const score = outcome.scores?.[s.seat];
          const scoreText =
            score !== undefined
              ? `${score > 0 ? '+' : ''}${score} 分`
              : outcome.voided
                ? '不计分'
                : outcome.is_draw
                  ? '和局'
                  : won
                    ? '胜'
                    : '负';
          return `
            <div class="settlement-score-row ${won ? 'settlement-score-row--winner' : ''}">
              <span><strong>${escapeHtml(s.username || `席位 ${s.seat + 1}`)}</strong></span>
              <span class="font-mono">${scoreText}</span>
            </div>
          `;
        })
        .join('');
    }

    if (rematchBtn) {
      const isHost = mySeat !== null && snap.host_user_id === this.user?.id;
      rematchBtn.hidden = !isHost;
    }

    const replayBtn = document.getElementById('btn-open-replay') as HTMLButtonElement | null;
    if (replayBtn) {
      replayBtn.hidden = !snap.last_match_id;
    }

    const isNewlyShown = backdrop.hidden || outcomeKey !== this.lastSettlementOutcomeKey;
    this.lastSettlementOutcomeKey = outcomeKey;

    backdrop.hidden = false;
    if (isNewlyShown) {
      animateScrollUnfurl(modal);
      void this.mountVictory3D(title, isWin || outcome.is_draw);
    }
  }

  private resolveOutcomeTitle(outcome: GameOutcome, mySeat: Seat | null): string {
    if (outcome.voided) return '本局作废';
    if (outcome.is_draw) return '本局和棋';
    if (mySeat !== null) {
      return outcome.winners.includes(mySeat) ? '本局胜出' : '本局落败';
    }
    const names = outcome.winners.map((s) => this.getSeatName(s)).join('、');
    return names ? `${names} 胜出` : '对局结束';
  }

  private async mountVictory3D(title: string, isWin: boolean): Promise<void> {
    if (prefersReducedMotion()) return;
    const root = document.getElementById('victory-3d-root');
    if (!root) return;
    const token = ++this.victoryMountToken;
    this.disposeVictory3D(false);

    try {
      const mod = await import('./lobby3d/index');
      const ctrl = await mod.mountVictoryScroll(root, { title, isWin });
      if (token !== this.victoryMountToken) {
        ctrl.dispose();
        return;
      }
      this.victory3d = ctrl;
    } catch {
      // Optional 3D victory scroll fallback
    }
  }

  private disposeVictory3D(invalidateToken = true): void {
    if (invalidateToken) {
      this.victoryMountToken += 1;
    }
    this.victory3d?.dispose();
    this.victory3d = null;
  }

  private closeSettlement(): void {
    const backdrop = document.getElementById('settlement-backdrop');
    if (backdrop) backdrop.hidden = true;
    this.disposeVictory3D();
  }

  private handleLeaveClick(): void {
    const isActivePlayer =
      this.snapshot !== null &&
      this.snapshot.viewer.kind === 'player' &&
      (this.snapshot.status === 'playing' || this.snapshot.status === 'paused');

    if (isActivePlayer) {
      const backdrop = document.getElementById('leave-modal-backdrop');
      const modal = document.getElementById('leave-modal');
      if (backdrop && modal) {
        backdrop.hidden = false;
        animateModalOpen(modal);
      }
      return;
    }

    this.executeLeave();
  }

  private closeLeaveModal(): void {
    const backdrop = document.getElementById('leave-modal-backdrop');
    if (backdrop) backdrop.hidden = true;
  }

  private executeLeave(): void {
    this.closeLeaveModal();
    const sent = this.socket?.send({ type: 'leave' }) ?? false;
    if (sent) {
      window.setTimeout(() => {
        this.dispose();
        window.location.href = '/';
      }, 40);
      return;
    }
    this.dispose();
    window.location.href = '/';
  }

  private dispose(): void {
    if (this.clockTickTimer !== null) {
      window.clearInterval(this.clockTickTimer);
      this.clockTickTimer = null;
    }
    this.socket?.dispose();
    this.teardownRenderer();
    this.disposeVictory3D();
    this.rulesDrawer.dispose();
  }
}

const params = new URLSearchParams(window.location.search);
const replayId = params.get('replay');
const roomId = params.get('id');
const spectate = params.get('mode') === 'spectate';

if (replayId) {
  const replay = new ReplayController(replayId);
  void replay.start();
} else if (!roomId) {
  window.location.href = '/';
} else {
  const controller = new RoomController(roomId, spectate);
  void controller.start();
}
