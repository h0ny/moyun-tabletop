import { escapeHtml } from '../core/html';
import type {
  GameEvent,
  JunqiPieceKind,
  JunqiPieceView,
  JunqiView,
  RoomSnapshot,
} from '../core/types';
import { animateBattleFlash } from '../ui/motion';
import { JunqiTagManager } from './junqi-tags';
import type { GameRenderer, GameRendererContext } from './types';

const CELL_X = 72;
const CELL_Y = 50;
const MOUNTAIN_GAP = 42;
const PAD_X = 48;
const PAD_Y = 36;
const SVG_W = PAD_X * 2 + CELL_X * 4;
const SVG_H = PAD_Y * 2 + CELL_Y * 10 + MOUNTAIN_GAP;

interface SideVisual {
  name: string;
  color: string;
  soft: string;
  emblem: string;
}

const SIDE_STYLE: Record<number, SideVisual> = {
  0: { name: '朱红', color: '#b5342a', soft: 'rgba(181, 52, 42, 0.14)', emblem: '●' },
  1: { name: '靛青', color: '#2f5178', soft: 'rgba(47, 81, 120, 0.14)', emblem: '◆' },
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

function hNode(seat: number, row: number, col: number): number {
  return seat * 30 + row * 5 + col;
}

function isCamp(nodeId: number): boolean {
  const rem = nodeId % 30;
  return CAMP_COORDS.has(`${Math.floor(rem / 5)},${rem % 5}`);
}

function isHQ(nodeId: number): boolean {
  const rem = nodeId % 30;
  return HQ_COORDS.has(`${Math.floor(rem / 5)},${rem % 5}`);
}

/**
 * Maps 60-node 2-player Junqi IDs to SVG coordinates.
 * Viewer's own half is always at the bottom (`row 0` frontline near center, `row 5` backline at bottom).
 */
function nodeXY(nodeId: number, viewerSeat: number): [number, number] {
  const seat = Math.floor(nodeId / 30);
  const rem = nodeId % 30;
  const row = Math.floor(rem / 5);
  const col = rem % 5;

  const isBottom = seat === viewerSeat;
  if (isBottom) {
    const x = PAD_X + col * CELL_X;
    const y = PAD_Y + 5 * CELL_Y + MOUNTAIN_GAP + row * CELL_Y;
    return [x, y];
  } else {
    // Opponent sits at top, mirrored left-to-right so frontline col c aligns with (4 - c)
    const x = PAD_X + (4 - col) * CELL_X;
    const y = PAD_Y + (5 - row) * CELL_Y;
    return [x, y];
  }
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
      return '扛旗胜出';
    default:
      return outcome;
  }
}

export class Junqi2Renderer implements GameRenderer {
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
    if (this.selectedNode !== null) {
      if (isSetup) {
        const sp = pieceByNode.get(this.selectedNode);
        if (!sp || sp.seat !== mySeat || mySetupReady) this.selectedNode = null;
      } else if (isMyTurn) {
        if (!legalMap.has(this.selectedNode)) this.selectedNode = null;
      } else {
        this.selectedNode = null;
      }
    }

    const activeTargets =
      isMyTurn && this.selectedNode !== null
        ? legalMap.get(this.selectedNode) ?? new Set<number>()
        : new Set<number>();

    const roadSvg = this.buildRoadLinesSvg(viewerBottomSeat);
    const railSvg = this.buildRailLinesSvg(viewerBottomSeat);
    const mountainSvg = this.buildMountainStripSvg();

    const nodesSvg: string[] = [];
    const piecesSvg: string[] = [];

    for (let id = 0; id < 60; id++) {
      const [cx, cy] = nodeXY(id, viewerBottomSeat);
      const camp = isCamp(id);
      const hq = isHQ(id);
      const piece = pieceByNode.get(id);
      const isSelected = this.selectedNode === id;
      const isTarget = activeTargets.has(id);

      if (camp) {
        nodesSvg.push(`
          <circle cx="${cx}" cy="${cy}" r="18" fill="#f7f1e3" stroke="#595248" stroke-width="1.5"/>
          <circle cx="${cx}" cy="${cy}" r="13.5" fill="none" stroke="#877e71" stroke-width="1" stroke-dasharray="3 2"/>
        `);
      } else if (hq) {
        nodesSvg.push(`
          <rect x="${cx - 22}" y="${cy - 15}" width="44" height="30" rx="7" fill="#efe2ca" stroke="#9a691e" stroke-width="1.8"/>
          <text x="${cx}" y="${cy + 4}" text-anchor="middle" font-size="11" font-family="var(--font-serif)" fill="#9a691e" opacity="0.6">营</text>
        `);
      } else {
        nodesSvg.push(`
          <rect x="${cx - 21}" y="${cy - 14}" width="42" height="28" rx="4" fill="#fbf8f1" stroke="#595248" stroke-width="1.2"/>
        `);
      }

      if (piece) {
        const team = SIDE_STYLE[piece.seat] ?? SIDE_STYLE[0];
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
        const strokeW = isSelected || isTarget ? 3 : userTag ? 2.2 : 1.8;

        const interactive = isMovable || isSwappable || isTarget || canTag;
        piecesSvg.push(`
          <g class="junqi-node-hit" data-node-id="${id}" data-piece-id="${piece.id}" data-seat="${piece.seat}" data-can-tag="${canTag}" data-movable="${isMovable}" data-swappable="${isSwappable}" data-target="${isTarget}" ${
          interactive ? `role="button" tabindex="0"` : ''
        } aria-label="${escapeHtml(team.name)} ${safeTag ? `备注:${safeTag}` : safeLabel}">
            <rect x="${cx - 22}" y="${cy - 13}" width="44" height="30" rx="5" fill="rgba(27,25,23,0.22)"/>
            <rect x="${cx - 23}" y="${cy - 15}" width="46" height="30" rx="5" fill="${fillBg}" stroke="${strokeColor}" stroke-width="${strokeW}"/>
            ${
              userTag
                ? `<rect x="${cx - 20}" y="${cy - 12}" width="40" height="24" rx="3.5" fill="none" stroke="#f5d17a" stroke-width="1" stroke-dasharray="3 2" opacity="0.85"/>
                   <polygon points="${cx + 15},${cy - 15} ${cx + 23},${cy - 15} ${cx + 23},${cy - 7}" fill="#e0b354"/>`
                : ''
            }
            <text x="${cx - 17}" y="${cy - 4}" font-size="8" fill="${isHidden ? 'rgba(255,253,248,0.82)' : team.color}">${team.emblem}</text>
            <text x="${cx + 2}" y="${cy + 4.5}" text-anchor="middle" font-family="var(--font-serif)" font-size="${
          userTag ? 12 : 13
        }" font-weight="700" fill="${textFill}">${safeLabel}</text>
            ${
              piece.revealed && !isOwn
                ? `<circle cx="${cx + 17}" cy="${cy - 10}" r="3.8" fill="#b5342a" stroke="#fffdf8" stroke-width="1.2"/>`
                : ''
            }
            ${
              isTarget
                ? `<rect x="${cx - 26}" y="${cy - 18}" width="52" height="36" rx="7" fill="none" stroke="#b5342a" stroke-width="2.4" stroke-dasharray="5 3"/>`
                : ''
            }
          </g>
        `);
      } else if (isTarget) {
        piecesSvg.push(`
          <g class="junqi-node-hit" data-node-id="${id}" data-target="true" role="button" tabindex="0" aria-label="移动到点位 ${id}">
            <circle cx="${cx}" cy="${cy}" r="18" fill="transparent"/>
            <circle cx="${cx}" cy="${cy}" r="8.5" fill="#b5342a" fill-opacity="0.78" stroke="#fffdf8" stroke-width="1.6"/>
          </g>
        `);
      }
    }

    let lastBattleSvg = '';
    if (view.last_battle) {
      const [fx, fy] = nodeXY(view.last_battle.from, viewerBottomSeat);
      const [tx, ty] = nodeXY(view.last_battle.to, viewerBottomSeat);
      lastBattleSvg = `
        <line x1="${fx}" y1="${fy}" x2="${tx}" y2="${ty}" stroke="#b5342a" stroke-width="2.6" stroke-dasharray="5 4" stroke-opacity="0.65"/>
        <circle cx="${tx}" cy="${ty}" r="24" fill="none" stroke="#b5342a" stroke-width="2.2" stroke-opacity="0.55"/>
      `;
    }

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

    const legendHtml = [0, 1]
      .map((s) => {
        const t = SIDE_STYLE[s];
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
      controlsHtml = `
        <div class="game-toolbar__actions">
          ${tagCount > 0 ? `<button type="button" class="btn btn--ghost btn--sm" data-act="clear-tags">清备注 (${tagCount})</button>` : ''}
          <button type="button" class="btn btn--secondary btn--sm" data-act="skip" ${isMyTurn ? '' : 'disabled'}>跳过</button>
          <button type="button" class="btn btn--secondary btn--sm" data-act="offer-draw" ${view.draw_offer_from !== null ? 'disabled' : ''}>求和</button>
          <button type="button" class="btn btn--danger btn--sm" data-act="surrender">投降</button>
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

    this.root.innerHTML = `
      ${drawBanner}
      <div class="game-toolbar">
        <div class="game-toolbar__status">
          <span class="seal-stamp">${isSetup ? '布阵' : isPlaying ? '对弈' : '终局'}</span>
          <span>${
            isSetup
              ? '点击两子互换'
              : isMyTurn
                ? '轮到你'
                : view.current_turn !== null
                  ? `轮到 ${escapeHtml(this.ctx.getSeatName(view.current_turn))}`
                  : '已终局'
          }</span>
          ${isPlaying ? `<span class="badge badge--neutral">${view.total_plies} 步 · 无吃子 ${view.no_capture_plies}/70</span>` : ''}
          ${battleBadge}
        </div>
        ${controlsHtml}
      </div>

      <div class="junqi-legend">${legendHtml}</div>

      <div class="board-frame junqi2-board-wrap">
        <svg class="board-svg" viewBox="0 0 ${SVG_W} ${SVG_H}" role="img" aria-label="双人军棋棋盘（右键敌子可备注）">
          ${mountainSvg}
          ${roadSvg}
          ${railSvg}
          ${lastBattleSvg}
          ${nodesSvg.join('')}
          <g id="junqi2-fx-layer"></g>
          ${piecesSvg.join('')}
        </svg>
      </div>
    `;

    if (view.last_battle && view.last_battle.ply !== this.lastBattlePly) {
      this.lastBattlePly = view.last_battle.ply;
      const fxLayer = this.root.querySelector<SVGElement>('#junqi2-fx-layer');
      if (fxLayer) {
        const [tx, ty] = nodeXY(view.last_battle.to, viewerBottomSeat);
        const col = SIDE_STYLE[view.last_battle.attacker_seat]?.color ?? '#b5342a';
        animateBattleFlash(fxLayer, tx, ty, col);
      }
    }

    this.root.querySelectorAll<SVGGElement>('.junqi-node-hit').forEach((g) => {
      g.addEventListener('contextmenu', (ev) => {
        if (g.dataset.canTag !== 'true') return;
        ev.preventDefault();
        const pieceId = Number(g.dataset.pieceId);
        const seat = Number(g.dataset.seat);
        const team = SIDE_STYLE[seat]?.name ?? '暗子';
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
        if (g.dataset.target === 'true' && this.selectedNode !== null) {
          const from = this.selectedNode;
          if (this.ctx.sendAction({ action: 'move', from, to: nodeId })) {
            this.selectedNode = null;
          }
          return;
        }
        if (g.dataset.movable === 'true') {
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

    this.root.querySelectorAll<HTMLButtonElement>('[data-preset]').forEach((btn) => {
      btn.addEventListener('click', () => {
        this.selectedNode = null;
        this.ctx.sendAction({ action: 'load_preset', preset: btn.dataset.preset });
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

  private buildMountainStripSvg(): string {
    const midY = PAD_Y + 5 * CELL_Y + MOUNTAIN_GAP / 2;
    const x1 = PAD_X + CELL_X;
    const x3 = PAD_X + 3 * CELL_X;
    return `
      <rect x="${PAD_X - 24}" y="${midY - 14}" width="${CELL_X * 4 + 48}" height="28" rx="6" fill="rgba(122, 108, 88, 0.12)" stroke="rgba(122, 108, 88, 0.28)" stroke-dasharray="4 3"/>
      <text x="${x1}" y="${midY + 4.5}" text-anchor="middle" font-family="var(--font-serif)" font-size="13" font-weight="700" fill="#766d61" letter-spacing="4">山界</text>
      <text x="${x3}" y="${midY + 4.5}" text-anchor="middle" font-family="var(--font-serif)" font-size="13" font-weight="700" fill="#766d61" letter-spacing="4">山界</text>
    `;
  }

  private buildRoadLinesSvg(viewerSeat: number): string {
    const segs: string[] = [];
    const line = (a: number, b: number) => {
      const [x1, y1] = nodeXY(a, viewerSeat);
      const [x2, y2] = nodeXY(b, viewerSeat);
      segs.push(
        `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#6c6256" stroke-width="1.5" stroke-opacity="0.72"/>`
      );
    };

    for (let seat = 0; seat < 2; seat++) {
      for (let r = 0; r < 6; r++) {
        for (let c = 0; c < 5; c++) {
          const cur = hNode(seat, r, c);
          if (c < 4) line(cur, hNode(seat, r, c + 1));
          if (r < 5) line(cur, hNode(seat, r + 1, c));
        }
      }
      for (const [r, c] of [
        [1, 1],
        [1, 3],
        [2, 2],
        [3, 1],
        [3, 3],
      ]) {
        const cur = hNode(seat, r, c);
        for (const [dr, dc] of [
          [-1, -1],
          [-1, 1],
          [1, -1],
          [1, 1],
        ]) {
          line(cur, hNode(seat, r + dr, c + dc));
        }
      }
    }
    return segs.join('');
  }

  private buildRailLinesSvg(viewerSeat: number): string {
    const doubleTrack = (a: number, b: number): string => {
      const [x1, y1] = nodeXY(a, viewerSeat);
      const [x2, y2] = nodeXY(b, viewerSeat);
      return `
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#2e2a25" stroke-width="4.6" stroke-linecap="round"/>
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#f4efe6" stroke-width="2" stroke-dasharray="6 4"/>
      `;
    };
    const parts: string[] = [];
    for (let seat = 0; seat < 2; seat++) {
      parts.push(
        doubleTrack(hNode(seat, 0, 0), hNode(seat, 0, 4)),
        doubleTrack(hNode(seat, 4, 0), hNode(seat, 4, 4))
      );
    }
    // Continuous outer vertical rails + center bridge rail across the mountain border
    parts.push(
      doubleTrack(hNode(0, 4, 0), hNode(1, 4, 4)),
      doubleTrack(hNode(0, 4, 4), hNode(1, 4, 0)),
      doubleTrack(hNode(0, 0, 2), hNode(1, 0, 2))
    );
    return parts.join('');
  }

  destroy(): void {
    this.tags?.destroy();
    this.tags = null;
    this.root.innerHTML = '';
  }
}
