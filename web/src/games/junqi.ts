import { escapeHtml } from '../core/html';
import type {
  GameEvent,
  JunqiPieceKind,
  JunqiPieceView,
  JunqiView,
  RoomSnapshot,
  Seat,
} from '../core/types';
import { animateBattleFlash } from '../ui/motion';
import { JunqiTagManager } from './junqi-tags';
import type { GameRenderer, GameRendererContext } from './types';

const GRID_STEP = 38;
const PAD = 34;
const SVG_DIM = PAD * 2 + GRID_STEP * 16;

interface TeamVisual {
  name: string;
  color: string;
  soft: string;
  emblem: string;
  allyLabel: string;
}

const TEAM_STYLE: Record<number, TeamVisual> = {
  0: { name: '朱红', color: '#b5342a', soft: 'rgba(181, 52, 42, 0.14)', emblem: '●', allyLabel: '南北盟' },
  1: { name: '靛青', color: '#2f5178', soft: 'rgba(47, 81, 120, 0.14)', emblem: '◆', allyLabel: '东西盟' },
  2: { name: '赭黄', color: '#9a691e', soft: 'rgba(154, 105, 30, 0.15)', emblem: '▲', allyLabel: '南北盟' },
  3: { name: '松绿', color: '#2c6e58', soft: 'rgba(44, 110, 88, 0.14)', emblem: '■', allyLabel: '东西盟' },
};

const RANK_LABELS: Record<JunqiPieceKind, string> = {
  flag: '军旗',
  mine: '地雷',
  bomb: '炸弹',
  commander: '司令',
  corps: '军长',
  division: '师长',
  brigade: '旅长',
  regiment: '团长',
  battalion: '营长',
  company: '连长',
  platoon: '排长',
  engineer: '工兵',
};

const CAMP_COORDS = new Set(['1,1', '1,3', '2,2', '3,1', '3,3']);
const HQ_COORDS = new Set(['5,1', '5,3']);

function qNode(seat: number, row: number, col: number): number {
  return seat * 30 + row * 5 + col;
}

function pNode(pr: number, pc: number): number {
  return 120 + pr * 3 + pc;
}

function isCamp(nodeId: number): boolean {
  if (nodeId >= 120) return false;
  const rem = nodeId % 30;
  const row = Math.floor(rem / 5);
  const col = rem % 5;
  return CAMP_COORDS.has(`${row},${col}`);
}

function isHQ(nodeId: number): boolean {
  if (nodeId >= 120) return false;
  const rem = nodeId % 30;
  const row = Math.floor(rem / 5);
  const col = rem % 5;
  return HQ_COORDS.has(`${row},${col}`);
}

/** Canonical unrotated grid coords (0..16, 0..16), Seat 0 at bottom (South). */
function baseGridCoord(nodeId: number): [number, number] {
  if (nodeId >= 120) {
    const idx = nodeId - 120;
    const pr = Math.floor(idx / 3);
    const pc = idx % 3;
    return [6 + pc * 2, 6 + pr * 2];
  }
  const seat = Math.floor(nodeId / 30);
  const rem = nodeId % 30;
  const row = Math.floor(rem / 5);
  const col = rem % 5;

  switch (seat) {
    case 0: // South
      return [6 + col, 11 + row];
    case 1: // East
      return [11 + row, 10 - col];
    case 2: // North
      return [10 - col, 5 - row];
    default: // West (3)
      return [5 - row, 6 + col];
  }
}

/** Rotate grid coordinates clockwise `turns` times around center (8, 8) so viewerSeat is at bottom. */
function rotatedXY(nodeId: number, viewerSeat: number): [number, number] {
  let [gx, gy] = baseGridCoord(nodeId);
  const turns = ((viewerSeat % 4) + 4) % 4;
  for (let i = 0; i < turns; i++) {
    const dx = gx - 8;
    const dy = gy - 8;
    gx = 8 - dy;
    gy = 8 + dx;
  }
  return [PAD + gx * GRID_STEP, PAD + gy * GRID_STEP];
}

function normalizeLegalTargetMap(view: JunqiView): Map<number, Set<number>> {
  const map = new Map<number, Set<number>>();
  for (const item of view.legal_targets ?? []) {
    if (Array.isArray(item)) {
      const [from, to] = item;
      if (!map.has(from)) map.set(from, new Set());
      map.get(from)!.add(to);
    } else if ('targets' in item && Array.isArray(item.targets)) {
      if (!map.has(item.from)) map.set(item.from, new Set());
      const set = map.get(item.from)!;
      for (const t of item.targets) set.add(t);
    } else if ('to' in item) {
      if (!map.has(item.from)) map.set(item.from, new Set());
      map.get(item.from)!.add(item.to);
    }
  }
  return map;
}

function battleOutcomeText(outcome: string): string {
  switch (outcome) {
    case 'attacker_wins':
      return '攻方胜';
    case 'defender_wins':
      return '守方胜';
    case 'mutual_destruction':
      return '同归于尽';
    case 'flag_captured':
      return '扛旗出局';
    default:
      return outcome;
  }
}

export class JunqiRenderer implements GameRenderer {
  private readonly root: HTMLElement;
  private readonly ctx: GameRendererContext;
  private selectedNode: number | null = null;
  private lastBattlePly = -1;
  private lastSnapshot: RoomSnapshot | null = null;
  private tags: JunqiTagManager | null = null;
  private tagRoomId = '';

  constructor(container: HTMLElement, ctx: GameRendererContext) {
    this.root = container;
    this.ctx = ctx;
  }

  private ensureTags(roomId: string): JunqiTagManager {
    if (!this.tags || this.tagRoomId !== roomId) {
      this.tags?.destroy();
      this.tagRoomId = roomId;
      this.tags = new JunqiTagManager(roomId);
      this.tags.setOnChange(() => {
        if (this.lastSnapshot) this.update(this.lastSnapshot);
      });
    }
    return this.tags;
  }

  update(snapshot: RoomSnapshot, _events?: GameEvent[]): void {
    this.lastSnapshot = snapshot;
    const view = snapshot.game as JunqiView | null;
    if (!view) {
      this.selectedNode = null;
      this.lastBattlePly = -1;
      this.tags?.closePopover();
      this.root.innerHTML = '';
      return;
    }

    const tags = this.ensureTags(snapshot.id);
    if (view.stage === 'setup' && view.total_plies === 0 && this.lastBattlePly !== -1) {
      this.selectedNode = null;
      this.lastBattlePly = -1;
      tags.clearAll();
    }
    tags.syncWithPieces(view.pieces);

    const mySeat = view.my_seat;
    const viewerBottomSeat = mySeat ?? 0;
    const isSetup = view.stage === 'setup' && snapshot.status === 'playing';
    const isPlaying = view.stage === 'playing' && snapshot.status === 'playing';
    const isMyTurn = isPlaying && mySeat !== null && view.current_turn === mySeat;
    const mySetupReady = mySeat !== null ? Boolean(view.setup_ready[mySeat]) : false;

    const pieceByNode = new Map<number, JunqiPieceView>();
    for (const p of view.pieces) {
      pieceByNode.set(p.node_id, p);
    }

    const legalMap = normalizeLegalTargetMap(view);

    // Validate existing selection
    if (this.selectedNode !== null) {
      if (isSetup) {
        const sp = pieceByNode.get(this.selectedNode);
        if (!sp || sp.seat !== mySeat || mySetupReady) {
          this.selectedNode = null;
        }
      } else if (isMyTurn) {
        if (!legalMap.has(this.selectedNode)) {
          this.selectedNode = null;
        }
      } else {
        this.selectedNode = null;
      }
    }

    const activeTargets =
      isMyTurn && this.selectedNode !== null
        ? legalMap.get(this.selectedNode) ?? new Set<number>()
        : new Set<number>();

    // Build static board graph edges (roads + double-line railways + corner arcs)
    const roadLinesSvg = this.buildRoadLinesSvg(viewerBottomSeat);
    const railLinesSvg = this.buildRailLinesSvg(viewerBottomSeat);

    // Draw all 129 nodes & pieces
    const nodesSvg: string[] = [];
    const piecesSvg: string[] = [];

    for (let id = 0; id < 129; id++) {
      const [cx, cy] = rotatedXY(id, viewerBottomSeat);
      const camp = isCamp(id);
      const hq = isHQ(id);
      const palace = id >= 120;
      const piece = pieceByNode.get(id);
      const isSelected = this.selectedNode === id;
      const isTarget = activeTargets.has(id);

      if (camp) {
        nodesSvg.push(`
          <circle cx="${cx}" cy="${cy}" r="14.5" fill="#f7f1e3" stroke="#595248" stroke-width="1.4"/>
          <circle cx="${cx}" cy="${cy}" r="11" fill="none" stroke="#877e71" stroke-width="0.9" stroke-dasharray="3 2"/>
        `);
      } else if (hq) {
        nodesSvg.push(`
          <rect x="${cx - 15}" y="${cy - 11.5}" width="30" height="23" rx="6" fill="#efe2ca" stroke="#9a691e" stroke-width="1.7"/>
          <text x="${cx}" y="${cy + 3.5}" text-anchor="middle" font-size="9" font-family="var(--font-serif)" fill="#9a691e" opacity="0.6">营</text>
        `);
      } else if (palace) {
        nodesSvg.push(`
          <rect x="${cx - 14}" y="${cy - 11}" width="28" height="22" rx="4" fill="#fbf8f1" stroke="#40372d" stroke-width="1.3"/>
        `);
      } else {
        nodesSvg.push(`
          <rect x="${cx - 14}" y="${cy - 10.5}" width="28" height="21" rx="3" fill="#fbf8f1" stroke="#595248" stroke-width="1.1"/>
        `);
      }

      if (piece) {
        const team = TEAM_STYLE[piece.seat] ?? TEAM_STYLE[0];
        const isHidden = piece.kind === null;
        const isOwn = mySeat !== null && piece.seat === mySeat;
        const userTag = isHidden && !isOwn ? tags.get(piece.id) : undefined;
        const label = piece.kind ? RANK_LABELS[piece.kind] : userTag ?? '暗';
        const safeLabel = escapeHtml(label);
        const safeTag = userTag ? escapeHtml(userTag) : '';
        const isMovable = isMyTurn && legalMap.has(id);
        const isSwappable = isSetup && isOwn && !mySetupReady;
        const canTag = isHidden && !isOwn;

        const fillBg = isHidden ? team.color : '#fffdf8';
        const textFill = isHidden ? (userTag ? '#ffe8a8' : '#fffdf8') : team.color;
        const strokeColor = isSelected || isTarget ? '#b5342a' : userTag ? '#e0b354' : team.color;
        const strokeW = isSelected || isTarget ? 2.8 : userTag ? 2.1 : 1.7;

        piecesSvg.push(`
          <g class="junqi-node-hit" data-node-id="${id}" data-piece-id="${piece.id}" data-seat="${piece.seat}" data-can-tag="${canTag}" data-movable="${isMovable}" data-swappable="${isSwappable}" data-target="${isTarget}" role="button" tabindex="0" aria-label="${escapeHtml(team.name)} ${safeTag ? `备注:${safeTag}` : safeLabel}">
            <rect x="${cx - 15}" y="${cy - 10}" width="30" height="23" rx="4" fill="rgba(27,25,23,0.22)"/>
            <rect x="${cx - 16}" y="${cy - 12}" width="32" height="23" rx="4" fill="${fillBg}" stroke="${strokeColor}" stroke-width="${strokeW}"/>
            ${
              userTag
                ? `<rect x="${cx - 13.5}" y="${cy - 9.5}" width="27" height="18" rx="3" fill="none" stroke="#f5d17a" stroke-width="0.9" stroke-dasharray="2.5 1.8" opacity="0.85"/>
                   <polygon points="${cx + 10},${cy - 12} ${cx + 16},${cy - 12} ${cx + 16},${cy - 6}" fill="#e0b354"/>`
                : ''
            }
            <text x="${cx - 11.5}" y="${cy - 3.5}" font-size="7" fill="${isHidden ? 'rgba(255,253,248,0.85)' : team.color}">${team.emblem}</text>
            <text x="${cx + 1.5}" y="${cy + 3.5}" text-anchor="middle" font-family="var(--font-serif)" font-size="${
          userTag ? 9.5 : isHidden ? 10 : 10.5
        }" font-weight="700" fill="${textFill}">${safeLabel}</text>
            ${
              piece.revealed && !isOwn
                ? `<circle cx="${cx + 12}" cy="${cy - 8}" r="3.2" fill="#b5342a" stroke="#fffdf8" stroke-width="1"/>`
                : ''
            }
            ${
              isTarget
                ? `<rect x="${cx - 18}" y="${cy - 14}" width="36" height="27" rx="6" fill="none" stroke="#b5342a" stroke-width="2.2" stroke-dasharray="5 3"/>`
                : ''
            }
          </g>
        `);
      } else if (isTarget) {
        piecesSvg.push(`
          <g class="junqi-node-hit" data-node-id="${id}" data-target="true" role="button" tabindex="0" aria-label="移动到点位 ${id}">
            <circle cx="${cx}" cy="${cy}" r="16" fill="transparent"/>
            <circle cx="${cx}" cy="${cy}" r="7.5" fill="#b5342a" fill-opacity="0.78" stroke="#fffdf8" stroke-width="1.6"/>
          </g>
        `);
      }
    }

    // Last battle trail & indicator
    let lastBattleSvg = '';
    if (view.last_battle) {
      const [fx, fy] = rotatedXY(view.last_battle.from, viewerBottomSeat);
      const [tx, ty] = rotatedXY(view.last_battle.to, viewerBottomSeat);
      lastBattleSvg = `
        <line x1="${fx}" y1="${fy}" x2="${tx}" y2="${ty}" stroke="#b5342a" stroke-width="2.4" stroke-dasharray="5 4" stroke-opacity="0.65"/>
        <circle cx="${tx}" cy="${ty}" r="19" fill="none" stroke="#b5342a" stroke-width="2" stroke-opacity="0.55"/>
      `;
    }

    // Draw offer banner (hidden for eliminated players or seats that already accepted)
    const drawBanner =
      isPlaying &&
      mySeat !== null &&
      !view.eliminated[mySeat] &&
      view.draw_offer_from !== null &&
      view.draw_offer_from !== mySeat &&
      !(view.draw_accepted?.[mySeat] ?? false)
        ? `
          <div class="notice-banner" role="alert">
            <span>${escapeHtml(this.ctx.getSeatName(view.draw_offer_from))} 提议和棋</span>
            <div class="game-toolbar__actions">
              <button type="button" class="btn btn--primary btn--sm" data-act="accept-draw">同意</button>
              <button type="button" class="btn btn--secondary btn--sm" data-act="decline-draw">拒绝</button>
            </div>
          </div>
        `
        : '';

    // Team status pills (accessible color + emblem + timeouts + commander dead / flag revealed)
    const legendHtml = [0, 1, 2, 3]
      .map((s) => {
        const t = TEAM_STYLE[s];
        const elim = view.eliminated[s];
        const ready = view.setup_ready[s];
        const cmdDead = view.commander_dead[s];
        const to = view.timeouts[s] ?? 0;
        const activeTurn = isPlaying && view.current_turn === s;
        return `
          <span class="junqi-team-pill ${elim ? 'junqi-team-pill--eliminated' : ''}" style="border-color:${
          activeTurn ? t.color : 'var(--paper-border)'
        };background:${activeTurn ? t.soft : 'var(--paper-elevated)'};">
            <span style="color:${t.color};">${t.emblem}</span>
            <span>${escapeHtml(this.ctx.getSeatName(s))}</span>
            <span class="seat-row__tag">${t.allyLabel}</span>
            ${
              isSetup
                ? `<span class="badge ${ready ? 'badge--waiting' : 'badge--neutral'}">${ready ? '已锁阵' : '布阵中'}</span>`
                : `<span class="seat-row__tag">超时 ${to}/5</span>`
            }
            ${cmdDead ? `<span class="seal-stamp" title="司令已阵亡，军旗已亮">亮旗</span>` : ''}
          </span>
        `;
      })
      .join('');

    // Toolbar controls (Setup vs Playing)
    const tagCount = tags.count();
    let controlsHtml = '';
    if (isSetup && mySeat !== null) {
      controlsHtml = `
        <div class="game-toolbar__actions">
          <button type="button" class="btn btn--secondary btn--sm" data-preset="standard" ${mySetupReady ? 'disabled' : ''}>标准阵</button>
          <button type="button" class="btn btn--secondary btn--sm" data-preset="defensive" ${mySetupReady ? 'disabled' : ''}>铁桶阵</button>
          <button type="button" class="btn btn--secondary btn--sm" data-preset="aggressive" ${mySetupReady ? 'disabled' : ''}>突击阵</button>
          <button type="button" class="btn btn--primary btn--sm" data-act="confirm-setup" ${mySetupReady ? 'disabled' : ''}>${
        mySetupReady ? '已锁阵' : '锁阵'
      }</button>
        </div>
      `;
    } else if (isPlaying && mySeat !== null && !view.eliminated[mySeat]) {
      const canSurrender = view.total_plies >= 20;
      controlsHtml = `
        <div class="game-toolbar__actions">
          ${tagCount > 0 ? `<button type="button" class="btn btn--ghost btn--sm" data-act="clear-tags">清备注 (${tagCount})</button>` : ''}
          <button type="button" class="btn btn--secondary btn--sm" data-act="skip" ${isMyTurn ? '' : 'disabled'}>跳过</button>
          <button type="button" class="btn btn--secondary btn--sm" data-act="offer-draw" ${view.draw_offer_from !== null ? 'disabled' : ''}>求和</button>
          <button type="button" class="btn btn--danger btn--sm" data-act="surrender" ${
            canSurrender ? '' : 'disabled title="开局 20 步后可投降"'
          }>投降</button>
        </div>
      `;
    } else if (tagCount > 0) {
      controlsHtml = `
        <div class="game-toolbar__actions">
          <button type="button" class="btn btn--ghost btn--sm" data-act="clear-tags">清备注 (${tagCount})</button>
        </div>
      `;
    }

    const battleBadge = view.last_battle
      ? `<span class="badge badge--playing">${escapeHtml(battleOutcomeText(view.last_battle.outcome))}</span>`
      : '';

    const statusLabel = isSetup
      ? '点击两子互换'
      : isMyTurn
        ? '轮到你'
        : view.current_turn !== null
          ? `轮到 ${escapeHtml(this.ctx.getSeatName(view.current_turn))}`
          : '已终局';

    this.root.innerHTML = `
      ${drawBanner}
      <div class="game-toolbar">
        <div class="game-toolbar__status">
          <span class="seal-stamp">${isSetup ? '布阵' : isPlaying ? '对弈' : '终局'}</span>
          <span>${statusLabel}</span>
          ${isPlaying ? `<span class="badge badge--neutral">${view.total_plies} 步 · 无吃子 ${view.no_capture_plies}/70</span>` : ''}
          ${battleBadge}
        </div>
        ${controlsHtml}
      </div>

      <div class="junqi-legend">${legendHtml}</div>

      <div class="board-frame junqi-board-wrap">
        <svg class="board-svg" viewBox="0 0 ${SVG_DIM} ${SVG_DIM}" role="img" aria-label="四国军棋129点十字棋盘">
          ${roadLinesSvg}
          ${railLinesSvg}
          ${lastBattleSvg}
          ${nodesSvg.join('')}
          <g id="junqi-fx-layer"></g>
          ${piecesSvg.join('')}
        </svg>
      </div>
    `;

    // Animate fresh battle flash
    if (view.last_battle && view.last_battle.ply !== this.lastBattlePly) {
      this.lastBattlePly = view.last_battle.ply;
      const fxLayer = this.root.querySelector<SVGElement>('#junqi-fx-layer');
      if (fxLayer) {
        const [tx, ty] = rotatedXY(view.last_battle.to, viewerBottomSeat);
        const col = TEAM_STYLE[view.last_battle.attacker_seat]?.color ?? '#b5342a';
        animateBattleFlash(fxLayer, tx, ty, col);
      }
    }

    // Bind node interactions
    this.root.querySelectorAll<SVGGElement>('.junqi-node-hit').forEach((g) => {
      g.addEventListener('contextmenu', (ev) => {
        if (g.dataset.canTag !== 'true') return;
        ev.preventDefault();
        const pieceId = Number(g.dataset.pieceId);
        const seat = Number(g.dataset.seat);
        const team = TEAM_STYLE[seat]?.name ?? '暗子';
        tags.openPopover(pieceId, ev.clientX, ev.clientY, team);
      });

      const handleTap = () => {
        const nodeId = Number(g.dataset.nodeId);
        if (isSetup && mySeat !== null && !mySetupReady) {
          if (g.dataset.swappable !== 'true') return;
          if (this.selectedNode === null) {
            this.selectedNode = nodeId;
            if (this.lastSnapshot) this.update(this.lastSnapshot);
          } else if (this.selectedNode === nodeId) {
            this.selectedNode = null;
            if (this.lastSnapshot) this.update(this.lastSnapshot);
          } else {
            const nodeA = this.selectedNode;
            if (this.ctx.sendAction({ action: 'swap_setup', node_a: nodeA, node_b: nodeId })) {
              this.selectedNode = null;
            }
          }
          return;
        }

        if (!isMyTurn) return;
        const isTarget = g.dataset.target === 'true';
        const isMovable = g.dataset.movable === 'true';

        if (isTarget && this.selectedNode !== null) {
          const from = this.selectedNode;
          if (this.ctx.sendAction({ action: 'move', from, to: nodeId })) {
            this.selectedNode = null;
          }
          return;
        }

        if (isMovable) {
          this.selectedNode = this.selectedNode === nodeId ? null : nodeId;
          if (this.lastSnapshot) this.update(this.lastSnapshot);
        }
      };

      g.addEventListener('click', handleTap);
      g.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          handleTap();
        }
      });
    });

    // Bind setup presets & actions
    this.root.querySelectorAll<HTMLButtonElement>('[data-preset]').forEach((btn) => {
      btn.addEventListener('click', () => {
        this.selectedNode = null;
        this.ctx.sendAction({
          action: 'load_preset',
          preset: btn.dataset.preset,
        });
      });
    });
    this.root.querySelector('[data-act="confirm-setup"]')?.addEventListener('click', () => {
      this.selectedNode = null;
      this.ctx.sendAction({ action: 'confirm_setup' });
    });
    this.root.querySelector('[data-act="clear-tags"]')?.addEventListener('click', () => {
      tags.clearAll();
    });
    this.root.querySelector('[data-act="skip"]')?.addEventListener('click', () => {
      this.selectedNode = null;
      this.ctx.sendAction({ action: 'skip' });
    });
    this.root.querySelector('[data-act="offer-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'offer_draw' });
    });
    this.root.querySelector('[data-act="surrender"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'surrender' });
    });
    this.root.querySelector('[data-act="accept-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'respond_draw', accept: true });
    });
    this.root.querySelector('[data-act="decline-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'respond_draw', accept: false });
    });
  }

  private buildRoadLinesSvg(viewerSeat: number): string {
    const segs: string[] = [];
    const line = (a: number, b: number) => {
      const [x1, y1] = rotatedXY(a, viewerSeat);
      const [x2, y2] = rotatedXY(b, viewerSeat);
      segs.push(
        `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#6c6256" stroke-width="1.4" stroke-opacity="0.72"/>`
      );
    };

    for (let seat = 0; seat < 4; seat++) {
      // Orthogonal quadrant grid
      for (let r = 0; r < 6; r++) {
        for (let c = 0; c < 5; c++) {
          const cur = qNode(seat, r, c);
          if (c < 4) line(cur, qNode(seat, r, c + 1));
          if (r < 5) line(cur, qNode(seat, r + 1, c));
        }
      }
      // Diagonal roads radiating from the 5 Camps
      const camps: Array<[number, number]> = [
        [1, 1],
        [1, 3],
        [2, 2],
        [3, 1],
        [3, 3],
      ];
      for (const [r, c] of camps) {
        const cur = qNode(seat, r, c);
        for (const [dr, dc] of [
          [-1, -1],
          [-1, 1],
          [1, -1],
          [1, 1],
        ]) {
          line(cur, qNode(seat, r + dr, c + dc));
        }
      }
    }

    return segs.join('');
  }

  private buildRailLinesSvg(viewerSeat: number): string {
    const doubleTrack = (a: number, b: number): string => {
      const [x1, y1] = rotatedXY(a, viewerSeat);
      const [x2, y2] = rotatedXY(b, viewerSeat);
      return `
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#2e2a25" stroke-width="4.4" stroke-linecap="round"/>
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#f4efe6" stroke-width="2" stroke-dasharray="6 4"/>
      `;
    };

    const parts: string[] = [];

    // Per-quadrant horizontal rails (row 0 & row 4) and outer vertical rails (col 0 & col 4, rows 0..4)
    for (let seat = 0; seat < 4; seat++) {
      parts.push(
        doubleTrack(qNode(seat, 0, 0), qNode(seat, 0, 4)),
        doubleTrack(qNode(seat, 4, 0), qNode(seat, 4, 4)),
        doubleTrack(qNode(seat, 0, 0), qNode(seat, 4, 0)),
        doubleTrack(qNode(seat, 0, 4), qNode(seat, 4, 4))
      );
    }

    // Straight rails across Nine-Palace connecting opposing quadrants
    parts.push(
      doubleTrack(qNode(0, 0, 0), qNode(2, 0, 4)),
      doubleTrack(qNode(0, 0, 2), qNode(2, 0, 2)),
      doubleTrack(qNode(0, 0, 4), qNode(2, 0, 0)),
      doubleTrack(qNode(3, 0, 0), qNode(1, 0, 4)),
      doubleTrack(qNode(3, 0, 2), qNode(1, 0, 2)),
      doubleTrack(qNode(3, 0, 4), qNode(1, 0, 0))
    );

    // 4 curved outer-corner railway arcs connecting seat(0,4) <-> next_seat(0,0)
    const [centerX, centerY] = rotatedXY(pNode(1, 1), viewerSeat);
    for (let seat = 0; seat < 4; seat++) {
      const nextSeat = (seat + 1) % 4;
      const [x1, y1] = rotatedXY(qNode(seat, 0, 4), viewerSeat);
      const [x2, y2] = rotatedXY(qNode(nextSeat, 0, 0), viewerSeat);
      // Control point pulls gently toward the inner corner intersection
      const ctrlX = x1 + x2 - centerX + (centerX - (x1 + x2) / 2) * 0.42;
      const ctrlY = y1 + y2 - centerY + (centerY - (y1 + y2) / 2) * 0.42;
      const d = `M ${x1} ${y1} Q ${ctrlX} ${ctrlY} ${x2} ${y2}`;
      parts.push(
        `<path d="${d}" fill="none" stroke="#2e2a25" stroke-width="4.4" stroke-linecap="round"/>`,
        `<path d="${d}" fill="none" stroke="#f4efe6" stroke-width="2" stroke-dasharray="6 4"/>`
      );
    }

    return parts.join('');
  }

  destroy(): void {
    this.tags?.destroy();
    this.tags = null;
    this.root.innerHTML = '';
  }
}
