import {
  ApiError,
  fetchMe,
  GAME_LABELS,
  GAME_SHORT_SEALS,
  getMatchReplay,
} from './core/api';
import { escapeHtml } from './core/html';
import type {
  GameType,
  MatchReplayDetail,
  ReplayStep,
  RoomSnapshot,
  Seat,
} from './core/types';
import { ChessRenderer } from './games/chess';
import { DoudizhuRenderer } from './games/doudizhu';
import { GomokuRenderer } from './games/gomoku';
import { JunqiRenderer } from './games/junqi';
import { Junqi2Renderer } from './games/junqi2';
import type { GameRenderer, GameRendererContext } from './games/types';
import { XiangqiRenderer } from './games/xiangqi';
import { ICONS } from './ui/icons';
import { RulesDrawer } from './ui/rules-drawer';
import { showToast } from './ui/toast';

function formatElapsed(ms: number): string {
  const totalSec = Math.floor(ms / 1000);
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${String(mins).padStart(2, '0')}:${String(secs).padStart(2, '0')}`;
}

function createRenderer(
  stage: HTMLElement,
  gameType: GameType,
  ctx: GameRendererContext
): GameRenderer {
  switch (gameType) {
    case 'gomoku':
      return new GomokuRenderer(stage, ctx);
    case 'xiangqi':
      return new XiangqiRenderer(stage, ctx);
    case 'chess':
      return new ChessRenderer(stage, ctx);
    case 'doudizhu3':
    case 'doudizhu4':
      return new DoudizhuRenderer(stage, ctx);
    case 'junqi':
      return new JunqiRenderer(stage, ctx);
    case 'junqi2':
      return new Junqi2Renderer(stage, ctx);
    default: {
      const exhaustive: never = gameType;
      throw new Error(`Unsupported replay game type: ${String(exhaustive)}`);
    }
  }
}

function formatReplayPlayerTag(detail: MatchReplayDetail, seat: Seat): string {
  const score = detail.outcome.scores?.[seat];
  if (score !== undefined) {
    return `${score > 0 ? '+' : ''}${score} 分`;
  }
  if (detail.outcome.voided) return '作废';
  if (detail.outcome.is_draw) return '和';
  return detail.outcome.winners.includes(seat) ? '胜' : '负';
}

export class ReplayController {
  private readonly matchId: string;
  private detail: MatchReplayDetail | null = null;
  private renderer: GameRenderer | null = null;
  private readonly rulesDrawer = new RulesDrawer();
  private stepIdx = 0;
  private playing = false;
  private speed = 1;
  private playTimer: number | null = null;
  private disposed = false;

  constructor(matchId: string) {
    this.matchId = matchId;
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.stopPlay();
    this.renderer?.destroy();
    this.renderer = null;
    this.rulesDrawer.dispose();
    document.removeEventListener('keydown', this.handleKeyDown);
    window.removeEventListener('pagehide', this.handlePageHide);
  }

  private readonly handlePageHide = (): void => {
    this.dispose();
  };

  async start(): Promise<void> {
    const app = document.getElementById('room-app');
    if (!app) return;

    app.innerHTML = `
      <header class="room-header">
        <div class="room-header__left">
          <a href="/" class="btn btn--ghost btn--sm">
            ${ICONS.arrowLeft}
            <span>大厅</span>
          </a>
          <div class="room-header__title">
            <span class="seal-stamp" id="replay-seal">复盘</span>
            <h1 class="room-header__name" id="replay-title">载入中…</h1>
            <span class="room-code-chip" id="replay-code">#----</span>
          </div>
        </div>
        <div class="room-header__right">
          <span class="badge badge--finished">全视角复盘</span>
          <button type="button" class="btn btn--secondary btn--sm" id="btn-replay-rules">
            ${ICONS.book}
            <span>规则</span>
          </button>
        </div>
      </header>
      <section id="replay-body" class="table-shell"></section>
    `;

    let loggedIn = false;
    try {
      loggedIn = (await fetchMe()) !== null;
    } catch {
      loggedIn = false;
    }

    if (!loggedIn) {
      const msg = '请先登录后查看对局重放';
      showToast(msg, 'error');
      const body = document.getElementById('replay-body');
      if (body) {
        body.innerHTML = `<div class="sidebar-card"><p>${escapeHtml(msg)}</p><a class="btn btn--primary btn--sm" href="/">前往大厅登录</a></div>`;
      }
      return;
    }

    try {
      this.detail = await getMatchReplay(this.matchId);
    } catch (err) {
      const msg = err instanceof ApiError ? err.message : '加载对局重放失败';
      showToast(msg, 'error');
      const body = document.getElementById('replay-body');
      if (body) {
        body.innerHTML = `<div class="sidebar-card"><p>${escapeHtml(msg)}</p><a class="btn btn--primary btn--sm" href="/">返回大厅</a></div>`;
      }
      return;
    }

    const detail = this.detail;
    document.title = `复盘 #${detail.room_code} · ${GAME_LABELS[detail.game_type]} · 墨韵棋社`;

    const seal = document.getElementById('replay-seal');
    const title = document.getElementById('replay-title');
    const code = document.getElementById('replay-code');
    if (seal) seal.textContent = GAME_SHORT_SEALS[detail.game_type];
    if (title) title.textContent = `${GAME_LABELS[detail.game_type]} 复盘`;
    if (code) code.textContent = `#${detail.room_code}`;

    document.getElementById('btn-replay-rules')?.addEventListener('click', () => {
      this.rulesDrawer.open(detail.game_type);
    });

    this.mountLayout(detail);
    this.renderStep(0);

    document.addEventListener('keydown', this.handleKeyDown);
    window.addEventListener('pagehide', this.handlePageHide);
  }

  private mountLayout(detail: MatchReplayDetail): void {
    const body = document.getElementById('replay-body');
    if (!body) return;

    const total = Math.max(0, detail.steps.length - 1);
    let winnersText = '和局';
    if (detail.outcome.voided) {
      winnersText = '本局作废';
    } else if (!detail.outcome.is_draw) {
      const names = detail.outcome.winners.map((s) => this.getSeatName(s));
      winnersText = names.length > 0 ? `${names.join('、')} 胜出` : '对局结束';
    }

    body.innerHTML = `
      <div class="board-stage replay-board-stage">
        <div id="replay-stage-root" class="replay-stage-root"></div>
        <div class="replay-bar" role="region" aria-label="重放控制">
          <div class="replay-bar__controls">
            <button type="button" class="btn btn--secondary btn--sm" id="rp-first" title="首步 (Home)">|&lt;</button>
            <button type="button" class="btn btn--secondary btn--sm" id="rp-prev" title="上一步 (←)">上一步</button>
            <button type="button" class="btn btn--primary btn--sm" id="rp-play" title="播放/暂停 (Space)">播放</button>
            <button type="button" class="btn btn--secondary btn--sm" id="rp-next" title="下一步 (→)">下一步</button>
            <button type="button" class="btn btn--secondary btn--sm" id="rp-last" title="终局 (End)">&gt;|</button>
          </div>
          <div class="replay-bar__scrubber">
            <input type="range" id="rp-range" min="0" max="${total}" value="0" aria-label="步骤进度条" />
            <span class="font-mono replay-bar__counter" id="rp-counter">0 / ${total}</span>
          </div>
          <div class="replay-bar__speeds" role="group" aria-label="倍速">
            ${[0.5, 1, 2]
              .map(
                (spd) =>
                  `<button type="button" class="btn btn--ghost btn--sm rp-speed" data-speed="${spd}" aria-pressed="${spd === 1}">${spd}×</button>`
              )
              .join('')}
          </div>
        </div>
      </div>

      <aside class="room-sidebar" aria-label="棋谱步骤记录">
        <div class="sidebar-card">
          <div class="sidebar-card__header">
            <h2 class="sidebar-card__title">结果</h2>
            <span class="badge badge--finished">${escapeHtml(winnersText)}</span>
          </div>
          <div class="replay-players">
            ${detail.players
              .map((p) => {
                const won = !detail.outcome.voided && detail.outcome.winners.includes(p.seat);
                const tag = formatReplayPlayerTag(detail, p.seat);
                return `
                  <div class="seat-row ${won ? 'seat-row--active' : ''}">
                    <span class="seat-row__name">${p.seat + 1} · ${escapeHtml(p.username || `席位 ${p.seat + 1}`)}</span>
                    <span class="font-mono replay-player-tag">${escapeHtml(tag)}</span>
                  </div>
                `;
              })
              .join('')}
          </div>
        </div>

        <div class="sidebar-card replay-timeline-card">
          <div class="sidebar-card__header">
            <h2 class="sidebar-card__title">步骤</h2>
            <span class="seat-row__tag">${detail.steps.length} 步</span>
          </div>
          <ol class="replay-timeline" id="rp-timeline">
            ${detail.steps
              .map(
                (st, idx) => `
                  <li>
                    <button type="button" class="replay-step-btn" data-step="${idx}">
                      <span class="replay-step-btn__num font-mono">#${st.step}</span>
                      <span class="replay-step-btn__text">${escapeHtml(st.summary)}</span>
                      <span class="replay-step-btn__time font-mono">${formatElapsed(st.elapsed_ms)}</span>
                    </button>
                  </li>
                `
              )
              .join('')}
          </ol>
        </div>
      </aside>
    `;

    const stageRoot = document.getElementById('replay-stage-root');
    if (stageRoot) {
      if (detail.steps.length === 0) {
        stageRoot.innerHTML = `<div class="sidebar-card"><p class="replay-empty-msg">无步骤记录</p></div>`;
      } else {
        const ctx: GameRendererContext = {
          sendAction: (): boolean => false,
          getSeatName: (seat) => this.getSeatName(seat),
        };
        this.renderer = createRenderer(stageRoot, detail.game_type, ctx);
      }
    }

    document.getElementById('rp-first')?.addEventListener('click', () => {
      this.stopPlay();
      this.renderStep(0);
    });
    document.getElementById('rp-prev')?.addEventListener('click', () => {
      this.stopPlay();
      this.renderStep(this.stepIdx - 1);
    });
    document.getElementById('rp-next')?.addEventListener('click', () => {
      this.stopPlay();
      this.renderStep(this.stepIdx + 1);
    });
    document.getElementById('rp-last')?.addEventListener('click', () => {
      this.stopPlay();
      if (this.detail) this.renderStep(this.detail.steps.length - 1);
    });
    document.getElementById('rp-play')?.addEventListener('click', () => {
      this.togglePlay();
    });
    document.getElementById('rp-range')?.addEventListener('input', (ev) => {
      this.stopPlay();
      const val = Number((ev.target as HTMLInputElement).value);
      this.renderStep(val);
    });
    document.querySelectorAll<HTMLButtonElement>('.rp-speed').forEach((btn) => {
      btn.addEventListener('click', () => {
        this.speed = Number(btn.dataset.speed || 1);
        document.querySelectorAll<HTMLButtonElement>('.rp-speed').forEach((b) => {
          b.setAttribute('aria-pressed', String(b === btn));
        });
        if (this.playing) {
          this.stopPlay();
          this.startPlay();
        }
      });
    });
    document.getElementById('rp-timeline')?.addEventListener('click', (ev) => {
      const btn = (ev.target as HTMLElement).closest<HTMLButtonElement>('[data-step]');
      if (!btn) return;
      this.stopPlay();
      this.renderStep(Number(btn.dataset.step));
    });
  }

  private getSeatName(seat: Seat): string {
    const p = this.detail?.players.find((x) => x.seat === seat);
    return p?.username || `席位 ${seat + 1}`;
  }

  private buildSyntheticSnapshot(detail: MatchReplayDetail, step: ReplayStep): RoomSnapshot {
    const isLast = this.stepIdx >= detail.steps.length - 1;
    return {
      id: detail.id,
      code: detail.room_code,
      name: `${GAME_LABELS[detail.game_type]} 复盘`,
      game_type: detail.game_type,
      status: isLast ? 'finished' : 'playing',
      host_user_id: detail.players[0]?.user_id || '',
      allow_spectators: true,
      reconnect_grace_secs: 180,
      viewer: { kind: 'spectator' },
      seats: detail.players.map((p) => ({
        seat: p.seat,
        user_id: p.user_id,
        username: p.username,
        ready: true,
        connected: true,
      })),
      spectators: [],
      pause: null,
      clock: {
        config: { per_move_secs: null, total_secs: null, increment_secs: null, setup_secs: null },
        bank_remaining_ms: detail.players.map(() => null),
        turn_remaining_ms: detail.players.map(() => null),
        paused: true,
      },
      game: step.view,
      outcome: isLast ? detail.outcome : null,
      last_match_id: detail.id,
      seq: step.step + 1,
    };
  }

  private renderStep(index: number): void {
    const detail = this.detail;
    if (!detail || detail.steps.length === 0) return;

    const clamped = Math.max(0, Math.min(detail.steps.length - 1, index));
    this.stepIdx = clamped;
    const step = detail.steps[clamped];
    const snap = this.buildSyntheticSnapshot(detail, step);

    this.renderer?.update(snap, step.events);

    const range = document.getElementById('rp-range') as HTMLInputElement | null;
    const counter = document.getElementById('rp-counter');
    if (range) range.value = String(clamped);
    if (counter) counter.textContent = `${clamped} / ${detail.steps.length - 1}`;

    document.querySelectorAll<HTMLButtonElement>('.replay-step-btn').forEach((btn) => {
      const active = Number(btn.dataset.step) === clamped;
      btn.classList.toggle('replay-step-btn--active', active);
      if (active) {
        btn.scrollIntoView({ block: 'nearest' });
      }
    });
  }

  private togglePlay(): void {
    if (this.playing) {
      this.stopPlay();
    } else {
      if (this.detail && this.stepIdx >= this.detail.steps.length - 1) {
        this.renderStep(0);
      }
      this.startPlay();
    }
  }

  private startPlay(): void {
    if (!this.detail) return;
    this.playing = true;
    this.syncPlayButton();
    const intervalMs = Math.round(950 / this.speed);
    this.playTimer = window.setInterval(() => {
      if (!this.detail || this.stepIdx >= this.detail.steps.length - 1) {
        this.stopPlay();
        return;
      }
      this.renderStep(this.stepIdx + 1);
    }, intervalMs);
  }

  private stopPlay(): void {
    this.playing = false;
    if (this.playTimer !== null) {
      window.clearInterval(this.playTimer);
      this.playTimer = null;
    }
    this.syncPlayButton();
  }

  private syncPlayButton(): void {
    const btn = document.getElementById('rp-play');
    if (btn) btn.textContent = this.playing ? '暂停' : '播放';
  }

  private readonly handleKeyDown = (ev: KeyboardEvent): void => {
    if (this.disposed || !this.detail) return;
    if (ev.metaKey || ev.ctrlKey || ev.altKey) return;
    const target = ev.target as HTMLElement | null;
    if (
      target &&
      (target.isContentEditable ||
        ['INPUT', 'TEXTAREA', 'SELECT', 'BUTTON', 'A'].includes(target.tagName) ||
        Boolean(target.closest('[role="dialog"], .rules-drawer--open')))
    ) {
      return;
    }
    if (ev.key === 'ArrowLeft') {
      ev.preventDefault();
      this.stopPlay();
      this.renderStep(this.stepIdx - 1);
    } else if (ev.key === 'ArrowRight') {
      ev.preventDefault();
      this.stopPlay();
      this.renderStep(this.stepIdx + 1);
    } else if (ev.key === ' ' && !ev.repeat) {
      ev.preventDefault();
      this.togglePlay();
    } else if (ev.key === 'Home') {
      ev.preventDefault();
      this.stopPlay();
      this.renderStep(0);
    } else if (ev.key === 'End') {
      ev.preventDefault();
      this.stopPlay();
      this.renderStep(this.detail.steps.length - 1);
    }
  };
}
