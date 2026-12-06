import { escapeHtml } from '../core/html';
import type {
  GameEvent,
  RoomSnapshot,
  XiangqiPiece,
  XiangqiPieceKind,
  XiangqiView,
} from '../core/types';
import { animateSealPulse, animateStoneDrop } from '../ui/motion';
import type { GameRenderer, GameRendererContext } from './types';

const COLS = 9;
const ROWS = 10;
const PAD_X = 38;
const PAD_Y = 38;
const CELL = 52;
const SVG_W = PAD_X * 2 + CELL * (COLS - 1);
const SVG_H = PAD_Y * 2 + CELL * (ROWS - 1);

const RED_CHARS: Record<XiangqiPieceKind, string> = {
  general: '帅',
  advisor: '仕',
  elephant: '相',
  horse: '马',
  chariot: '车',
  cannon: '炮',
  soldier: '兵',
};

const BLACK_CHARS: Record<XiangqiPieceKind, string> = {
  general: '将',
  advisor: '士',
  elephant: '象',
  horse: '马',
  chariot: '车',
  cannon: '炮',
  soldier: '卒',
};

const MARKER_POINTS: Array<[number, number]> = [
  [2, 1], [2, 7],
  [3, 0], [3, 2], [3, 4], [3, 6], [3, 8],
  [6, 0], [6, 2], [6, 4], [6, 6], [6, 8],
  [7, 1], [7, 7],
];

function pieceChar(p: XiangqiPiece): string {
  return p.side === 'red' ? RED_CHARS[p.kind] : BLACK_CHARS[p.kind];
}

export class XiangqiRenderer implements GameRenderer {
  private readonly root: HTMLElement;
  private readonly ctx: GameRendererContext;
  private selected: [number, number] | null = null;
  private lastMoveKey = '';
  private lastSnapshot: RoomSnapshot | null = null;

  constructor(container: HTMLElement, ctx: GameRendererContext) {
    this.root = container;
    this.ctx = ctx;
  }

  update(snapshot: RoomSnapshot, _events?: GameEvent[]): void {
    this.lastSnapshot = snapshot;
    const view = snapshot.game as XiangqiView | null;
    if (!view) return;

    const mySeat = snapshot.viewer.kind === 'player' ? snapshot.viewer.seat : null;
    const isPlaying = snapshot.status === 'playing' && view.phase === 'playing';
    const isMyTurn = isPlaying && mySeat !== null && view.current_turn === mySeat;
    const flipped = mySeat === 1; // Auto-flip 180° when viewer is Black (Seat 1)

    // Clear stale selection if not our turn or selected square has no legal moves
    if (!isMyTurn) {
      this.selected = null;
    } else if (this.selected) {
      const [sr, sc] = this.selected;
      const stillLegal = view.legal_moves.some(
        (m) => m.from[0] === sr && m.from[1] === sc
      );
      if (!stillLegal) {
        this.selected = null;
      }
    }

    const toXY = (row: number, col: number): [number, number] => {
      const dr = flipped ? ROWS - 1 - row : row;
      const dc = flipped ? COLS - 1 - col : col;
      return [PAD_X + dc * CELL, PAD_Y + dr * CELL];
    };

    const selectedTargets = new Set<string>();
    if (this.selected && isMyTurn) {
      const [sr, sc] = this.selected;
      for (const m of view.legal_moves) {
        if (m.from[0] === sr && m.from[1] === sc) {
          selectedTargets.add(`${m.to[0]},${m.to[1]}`);
        }
      }
    }

    const turnLabel =
      view.current_turn === 0 ? '红方' : view.current_turn === 1 ? '黑方' : '终局';
    const turnName = escapeHtml(
      view.current_turn !== null ? this.ctx.getSeatName(view.current_turn) : '已终局'
    );

    const drawBanner =
      isPlaying &&
      mySeat !== null &&
      view.draw_offer_from !== null &&
      view.draw_offer_from !== mySeat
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

    const wxfBanner = view.wxf_notice
      ? `<div class="notice-banner notice-banner--alert" role="status">${escapeHtml(view.wxf_notice)}</div>`
      : '';

    // Board lines
    const boardLines: string[] = [];
    // Outer frame border
    boardLines.push(
      `<rect x="${PAD_X - 7}" y="${PAD_Y - 7}" width="${CELL * (COLS - 1) + 14}" height="${
        CELL * (ROWS - 1) + 14
      }" fill="none" stroke="#40372d" stroke-width="2.2"/>`
    );

    // Horizontal lines
    for (let r = 0; r < ROWS; r++) {
      const y = PAD_Y + r * CELL;
      boardLines.push(
        `<line x1="${PAD_X}" y1="${y}" x2="${SVG_W - PAD_X}" y2="${y}" stroke="#40372d" stroke-width="1.2"/>`
      );
    }

    // Vertical lines (split at river except edges)
    for (let c = 0; c < COLS; c++) {
      const x = PAD_X + c * CELL;
      if (c === 0 || c === COLS - 1) {
        boardLines.push(
          `<line x1="${x}" y1="${PAD_Y}" x2="${x}" y2="${SVG_H - PAD_Y}" stroke="#40372d" stroke-width="1.4"/>`
        );
      } else {
        boardLines.push(
          `<line x1="${x}" y1="${PAD_Y}" x2="${x}" y2="${PAD_Y + 4 * CELL}" stroke="#40372d" stroke-width="1.15"/>`,
          `<line x1="${x}" y1="${PAD_Y + 5 * CELL}" x2="${x}" y2="${SVG_H - PAD_Y}" stroke="#40372d" stroke-width="1.15"/>`
        );
      }
    }

    // Palace diagonals (top & bottom)
    const palaceLines = [
      [PAD_X + 3 * CELL, PAD_Y, PAD_X + 5 * CELL, PAD_Y + 2 * CELL],
      [PAD_X + 5 * CELL, PAD_Y, PAD_X + 3 * CELL, PAD_Y + 2 * CELL],
      [PAD_X + 3 * CELL, PAD_Y + 7 * CELL, PAD_X + 5 * CELL, PAD_Y + 9 * CELL],
      [PAD_X + 5 * CELL, PAD_Y + 7 * CELL, PAD_X + 3 * CELL, PAD_Y + 9 * CELL],
    ]
      .map(
        ([x1, y1, x2, y2]) =>
          `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#40372d" stroke-width="1.1" stroke-dasharray="4 3" stroke-opacity="0.78"/>`
      )
      .join('');

    // Cross marks for cannons & soldiers
    const crossMarks = MARKER_POINTS.map(([r, c]) => {
      const [x, y] = toXY(r, c);
      const d = 5;
      const len = 8;
      const segs: string[] = [];
      const drawLeft = (flipped ? c < COLS - 1 : c > 0);
      const drawRight = (flipped ? c > 0 : c < COLS - 1);
      if (drawLeft) {
        segs.push(
          `M${x - d - len},${y - d} H${x - d} V${y - d - len}`,
          `M${x - d - len},${y + d} H${x - d} V${y + d + len}`
        );
      }
      if (drawRight) {
        segs.push(
          `M${x + d + len},${y - d} H${x + d} V${y - d - len}`,
          `M${x + d + len},${y + d} H${x + d} V${y + d + len}`
        );
      }
      return `<path d="${segs.join(' ')}" fill="none" stroke="#40372d" stroke-width="1.1" stroke-opacity="0.72"/>`;
    }).join('');

    // River inscription
    const riverY = PAD_Y + 4.5 * CELL + 8;
    const riverSvg = `
      <text x="${PAD_X + 2 * CELL}" y="${riverY}" text-anchor="middle" font-family="var(--font-serif)" font-size="24" font-weight="700" fill="rgba(46,42,37,0.58)" letter-spacing="8">${
      flipped ? '汉界' : '楚河'
    }</text>
      <text x="${PAD_X + 6 * CELL}" y="${riverY}" text-anchor="middle" font-family="var(--font-serif)" font-size="24" font-weight="700" fill="rgba(46,42,37,0.58)" letter-spacing="8">${
      flipped ? '楚河' : '汉界'
    }</text>
    `;

    // Last move trail & highlights
    let lastMoveSvg = '';
    if (view.last_move) {
      const [fx, fy] = toXY(view.last_move.from[0], view.last_move.from[1]);
      const [tx, ty] = toXY(view.last_move.to[0], view.last_move.to[1]);
      lastMoveSvg = `
        <line x1="${fx}" y1="${fy}" x2="${tx}" y2="${ty}" stroke="#b5342a" stroke-width="2" stroke-dasharray="5 4" stroke-opacity="0.45"/>
        <circle cx="${fx}" cy="${fy}" r="6" fill="rgba(181,52,42,0.22)" stroke="#b5342a" stroke-width="1.4"/>
        <circle cx="${tx}" cy="${ty}" r="24" fill="none" stroke="#b5342a" stroke-width="2" stroke-opacity="0.72"/>
      `;
    }

    // Pieces & interactive targets
    const piecesSvg: string[] = [];
    const targetsSvg: string[] = [];

    for (let r = 0; r < ROWS; r++) {
      const row = view.board[r];
      if (!row) continue;
      for (let c = 0; c < COLS; c++) {
        const piece = row[c];
        const [cx, cy] = toXY(r, c);
        const isTarget = selectedTargets.has(`${r},${c}`);
        const isSelected = this.selected !== null && this.selected[0] === r && this.selected[1] === c;

        if (piece) {
          const isRed = piece.side === 'red';
          const textColor = isRed ? '#b5342a' : '#1b1917';
          const ringColor = isSelected ? '#b5342a' : isRed ? '#b5342a' : '#2e2a25';
          const canSelectPiece =
            isMyTurn &&
            ((mySeat === 0 && isRed) || (mySeat === 1 && !isRed));

          piecesSvg.push(`
            <g class="xq-piece-group" data-row="${r}" data-col="${c}" data-selectable="${canSelectPiece}" data-target="${isTarget}" ${
            canSelectPiece || isTarget ? `role="button" tabindex="0"` : ''
          } aria-label="${piece.side === 'red' ? '红' : '黑'}${pieceChar(piece)}">
              <circle cx="${cx + 1.5}" cy="${cy + 3.2}" r="21.5" fill="rgba(27,25,23,0.26)"/>
              <circle cx="${cx}" cy="${cy}" r="21" fill="url(#xq-piece-face)" stroke="${ringColor}" stroke-width="${
            isSelected ? 2.8 : 1.5
          }"/>
              <circle cx="${cx}" cy="${cy}" r="17.2" fill="none" stroke="${ringColor}" stroke-width="0.9" stroke-opacity="0.65"/>
              <text x="${cx}" y="${cy + 7.5}" text-anchor="middle" font-family="var(--font-serif)" font-size="21" font-weight="700" fill="${textColor}">${pieceChar(
            piece
          )}</text>
              ${
                isTarget
                  ? `<circle cx="${cx}" cy="${cy}" r="23" fill="none" stroke="#b5342a" stroke-width="3" stroke-dasharray="6 3"/>`
                  : ''
              }
            </g>
          `);
        } else if (isTarget) {
          targetsSvg.push(`
            <g class="xq-target-hit" data-row="${r}" data-col="${c}" role="button" tabindex="0" aria-label="移动到 ${r},${c}">
              <circle cx="${cx}" cy="${cy}" r="22" fill="transparent"/>
              <circle cx="${cx}" cy="${cy}" r="7.5" fill="#b5342a" fill-opacity="0.72" stroke="#fffdf8" stroke-width="1.6"/>
            </g>
          `);
        }
      }
    }

    const isCheck = view.in_check !== null && view.in_check !== undefined;

    this.root.innerHTML = `
      ${drawBanner}
      ${wxfBanner}
      <div class="game-toolbar">
        <div class="game-toolbar__status">
          <span class="seal-stamp">${turnLabel}</span>
          <span>${isMyTurn ? '轮到你' : view.current_turn !== null ? `轮到 ${turnName}` : '已终局'}</span>
          <span class="badge badge--neutral">第 ${view.move_count} 着</span>
          <span class="badge badge--neutral">无吃子 ${view.halfmove_clock}/100</span>
        </div>
        ${
          mySeat !== null && isPlaying
            ? `
            <div class="game-toolbar__actions">
              <button type="button" class="btn btn--secondary btn--sm" data-act="offer-draw" ${view.draw_offer_from !== null ? 'disabled' : ''}>求和</button>
              <button type="button" class="btn btn--danger btn--sm" data-act="resign">认输</button>
            </div>
          `
            : ''
        }
      </div>

      <div class="board-frame xiangqi-board-wrap">
        ${isCheck ? `<span class="seal-stamp xq-check-badge" id="xq-check-seal">将军！</span>` : ''}
        <svg class="board-svg" viewBox="0 0 ${SVG_W} ${SVG_H}" role="img" aria-label="中国象棋棋盘">
          <defs>
            <radialGradient id="xq-piece-face" cx="35%" cy="28%" r="72%">
              <stop offset="0%" stop-color="#fffdf8"/>
              <stop offset="65%" stop-color="#f3e9d6"/>
              <stop offset="100%" stop-color="#dac8aa"/>
            </radialGradient>
          </defs>
          ${boardLines.join('')}
          ${palaceLines}
          ${crossMarks}
          ${riverSvg}
          ${lastMoveSvg}
          <g id="xq-ripple-layer"></g>
          ${piecesSvg.join('')}
          ${targetsSvg.join('')}
        </svg>
      </div>
    `;

    // Animate last move settle & check seal
    if (view.last_move) {
      const moveKey = `${view.move_count}:${view.last_move.from.join(',')}:${view.last_move.to.join(',')}`;
      if (moveKey !== this.lastMoveKey) {
        this.lastMoveKey = moveKey;
        const [tr, tc] = view.last_move.to;
        const movedEl = this.root.querySelector(
          `.xq-piece-group[data-row="${tr}"][data-col="${tc}"]`
        );
        const rippleLayer = this.root.querySelector<SVGElement>('#xq-ripple-layer');
        if (movedEl) {
          const [cx, cy] = toXY(tr, tc);
          animateStoneDrop(movedEl, rippleLayer, cx, cy);
        }
      }
    }

    const checkSeal = this.root.querySelector<HTMLElement>('#xq-check-seal');
    if (checkSeal) {
      animateSealPulse(checkSeal);
    }

    // Bind piece clicks & keyboard activation
    this.root.querySelectorAll<SVGGElement>('.xq-piece-group').forEach((g) => {
      const handleTap = () => {
        if (!isMyTurn) return;
        const r = Number(g.dataset.row);
        const c = Number(g.dataset.col);
        const isTarget = g.dataset.target === 'true';
        const isSelectable = g.dataset.selectable === 'true';

        if (isTarget && this.selected) {
          const from = this.selected;
          if (this.ctx.sendAction({ action: 'move', from, to: [r, c] })) {
            this.selected = null;
          }
          return;
        }
        if (isSelectable) {
          if (this.selected && this.selected[0] === r && this.selected[1] === c) {
            this.selected = null;
          } else {
            this.selected = [r, c];
          }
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

    // Bind empty target clicks
    this.root.querySelectorAll<SVGGElement>('.xq-target-hit').forEach((hit) => {
      const move = () => {
        if (!this.selected) return;
        const r = Number(hit.dataset.row);
        const c = Number(hit.dataset.col);
        const from = this.selected;
        if (this.ctx.sendAction({ action: 'move', from, to: [r, c] })) {
          this.selected = null;
        }
      };
      hit.addEventListener('click', move);
      hit.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          move();
        }
      });
    });

    // Toolbar actions
    this.root.querySelector('[data-act="offer-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'offer_draw' });
    });
    this.root.querySelector('[data-act="resign"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'resign' });
    });
    this.root.querySelector('[data-act="accept-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'respond_draw', accept: true });
    });
    this.root.querySelector('[data-act="decline-draw"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'respond_draw', accept: false });
    });
  }

  destroy(): void {
    this.root.innerHTML = '';
  }
}
