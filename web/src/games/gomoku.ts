import { escapeHtml } from '../core/html';
import type { GameEvent, GomokuView, RoomSnapshot, Seat } from '../core/types';
import { animateStoneDrop } from '../ui/motion';
import type { GameRenderer, GameRendererContext } from './types';

const BOARD_SIZE = 15;
const PAD = 34;
const CELL = 36;
const SVG_DIM = PAD * 2 + CELL * (BOARD_SIZE - 1);
const STAR_POINTS: Array<[number, number]> = [
  [3, 3],
  [3, 11],
  [7, 7],
  [11, 3],
  [11, 11],
];

export class GomokuRenderer implements GameRenderer {
  private readonly root: HTMLElement;
  private readonly ctx: GameRendererContext;
  private lastAnimatedKey = '';

  constructor(container: HTMLElement, ctx: GameRendererContext) {
    this.root = container;
    this.ctx = ctx;
  }

  update(snapshot: RoomSnapshot, _events?: GameEvent[]): void {
    const view = snapshot.game as GomokuView | null;
    if (!view) return;

    const mySeat = snapshot.viewer.kind === 'player' ? snapshot.viewer.seat : null;
    const isPlaying = snapshot.status === 'playing' && view.phase === 'playing';
    const isMyTurn = isPlaying && mySeat !== null && view.current_turn === mySeat;
    const turnName = escapeHtml(
      view.current_turn !== null ? this.ctx.getSeatName(view.current_turn) : '已终局'
    );
    const turnColor = view.current_turn === 0 ? '黑棋' : view.current_turn === 1 ? '白棋' : '';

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

    const gridLines: string[] = [];
    for (let i = 0; i < BOARD_SIZE; i++) {
      const p = PAD + i * CELL;
      gridLines.push(
        `<line x1="${PAD}" y1="${p}" x2="${SVG_DIM - PAD}" y2="${p}" stroke="#40372d" stroke-width="${
          i === 0 || i === BOARD_SIZE - 1 ? 1.6 : 1
        }" stroke-opacity="0.72"/>`,
        `<line x1="${p}" y1="${PAD}" x2="${p}" y2="${SVG_DIM - PAD}" stroke="#40372d" stroke-width="${
          i === 0 || i === BOARD_SIZE - 1 ? 1.6 : 1
        }" stroke-opacity="0.72"/>`
      );
    }

    const starSvg = STAR_POINTS.map(([r, c]) => {
      const cx = PAD + c * CELL;
      const cy = PAD + r * CELL;
      return `<circle cx="${cx}" cy="${cy}" r="3.4" fill="#2e2a25" />`;
    }).join('');

    const colLabels = Array.from({ length: BOARD_SIZE }, (_, i) => {
      const ch = String.fromCharCode(65 + i);
      const x = PAD + i * CELL;
      return `<text x="${x}" y="${SVG_DIM - 10}" text-anchor="middle" font-size="10" fill="#766d61" font-family="var(--font-mono)">${ch}</text>`;
    }).join('');

    const rowLabels = Array.from({ length: BOARD_SIZE }, (_, i) => {
      const y = PAD + i * CELL + 3.5;
      return `<text x="13" y="${y}" text-anchor="middle" font-size="10" fill="#766d61" font-family="var(--font-mono)">${
        BOARD_SIZE - i
      }</text>`;
    }).join('');

    const stonesSvg: string[] = [];
    const hitTargetsSvg: string[] = [];

    for (let r = 0; r < BOARD_SIZE; r++) {
      const row = view.board[r];
      if (!row) continue;
      for (let c = 0; c < BOARD_SIZE; c++) {
        const seat = row[c];
        const cx = PAD + c * CELL;
        const cy = PAD + r * CELL;

        if (seat !== null && seat !== undefined) {
          const isLast =
            view.last_move !== null && view.last_move.row === r && view.last_move.col === c;
          const fillUrl = seat === 0 ? 'url(#stone-black)' : 'url(#stone-white)';
          const stroke = seat === 0 ? '#11100e' : '#bfb5a4';

          stonesSvg.push(`
            <g class="gomoku-stone" data-pos="${r}-${c}">
              <circle cx="${cx + 1.5}" cy="${cy + 2.4}" r="14.6" fill="rgba(27,25,23,0.24)"/>
              <circle cx="${cx}" cy="${cy}" r="14.5" fill="${fillUrl}" stroke="${stroke}" stroke-width="0.9"/>
              ${
                isLast
                  ? `<circle cx="${cx}" cy="${cy}" r="4.2" fill="#b5342a" stroke="#fffdf8" stroke-width="1.3"/>`
                  : ''
              }
            </g>
          `);
        } else if (isMyTurn) {
          const ghostFill = mySeat === 0 ? '#1b1917' : '#faf6ee';
          hitTargetsSvg.push(`
            <g class="gomoku-hit" data-row="${r}" data-col="${c}" role="button" tabindex="0" aria-label="落子 ${String.fromCharCode(65 + c)}${BOARD_SIZE - r}">
              <circle cx="${cx}" cy="${cy}" r="${CELL / 2}" fill="transparent"/>
              <circle class="gomoku-ghost" cx="${cx}" cy="${cy}" r="13.5" fill="${ghostFill}" stroke="#b5342a" stroke-width="1.2"/>
            </g>
          `);
        }
      }
    }

    let winLineSvg = '';
    if (view.winning_line && view.winning_line.length >= 2) {
      const first = view.winning_line[0];
      const last = view.winning_line[view.winning_line.length - 1];
      const x1 = PAD + first[1] * CELL;
      const y1 = PAD + first[0] * CELL;
      const x2 = PAD + last[1] * CELL;
      const y2 = PAD + last[0] * CELL;
      winLineSvg = `
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#b5342a" stroke-width="7" stroke-linecap="round" stroke-opacity="0.28"/>
        <line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="#b5342a" stroke-width="3" stroke-linecap="round"/>
      `;
    }

    this.root.innerHTML = `
      ${drawBanner}
      <div class="game-toolbar">
        <div class="game-toolbar__status">
          <span class="seal-stamp">${turnColor || '终局'}</span>
          <span>${isMyTurn ? '轮到你' : view.current_turn !== null ? `轮到 ${turnName}` : '已终局'}</span>
          <span class="badge badge--neutral">第 ${view.move_count} 手</span>
        </div>
        ${
          mySeat !== null && isPlaying
            ? `
            <div class="game-toolbar__actions">
              <button type="button" class="btn btn--secondary btn--sm" data-act="pass" ${isMyTurn ? '' : 'disabled'}>停一手</button>
              <button type="button" class="btn btn--secondary btn--sm" data-act="offer-draw" ${view.draw_offer_from !== null ? 'disabled' : ''}>求和</button>
              <button type="button" class="btn btn--danger btn--sm" data-act="resign">认输</button>
            </div>
          `
            : ''
        }
      </div>

      <div class="board-frame gomoku-board-wrap">
        <svg class="board-svg" viewBox="0 0 ${SVG_DIM} ${SVG_DIM}" role="img" aria-label="十五路五子棋盘">
          <defs>
            <radialGradient id="stone-black" cx="34%" cy="30%" r="68%">
              <stop offset="0%" stop-color="#58534d"/>
              <stop offset="42%" stop-color="#221f1c"/>
              <stop offset="100%" stop-color="#0f0e0d"/>
            </radialGradient>
            <radialGradient id="stone-white" cx="32%" cy="28%" r="70%">
              <stop offset="0%" stop-color="#ffffff"/>
              <stop offset="55%" stop-color="#f5efe3"/>
              <stop offset="100%" stop-color="#d5cab7"/>
            </radialGradient>
          </defs>
          <rect x="0" y="0" width="${SVG_DIM}" height="${SVG_DIM}" rx="6" fill="#ebdcb9" fill-opacity="0.35"/>
          ${gridLines.join('')}
          ${starSvg}
          ${colLabels}
          ${rowLabels}
          <g id="gomoku-ripple-layer"></g>
          ${stonesSvg.join('')}
          ${winLineSvg}
          ${hitTargetsSvg.join('')}
        </svg>
      </div>
    `;

    // Animate newly placed stone with ink ripple
    if (view.last_move) {
      const key = `${view.move_count}:${view.last_move.row}:${view.last_move.col}`;
      if (key !== this.lastAnimatedKey) {
        this.lastAnimatedKey = key;
        const stoneEl = this.root.querySelector(
          `.gomoku-stone[data-pos="${view.last_move.row}-${view.last_move.col}"]`
        );
        const rippleLayer = this.root.querySelector<SVGElement>('#gomoku-ripple-layer');
        if (stoneEl) {
          const cx = PAD + view.last_move.col * CELL;
          const cy = PAD + view.last_move.row * CELL;
          animateStoneDrop(stoneEl, rippleLayer, cx, cy);
        }
      }
    }

    // Bind board clicks
    this.root.querySelectorAll<SVGGElement>('.gomoku-hit').forEach((hit) => {
      const place = () => {
        const row = Number(hit.dataset.row);
        const col = Number(hit.dataset.col);
        this.ctx.sendAction({ action: 'place', row, col });
      };
      hit.addEventListener('click', place);
      hit.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          place();
        }
      });
    });

    // Bind toolbar actions
    this.root.querySelector('[data-act="pass"]')?.addEventListener('click', () => {
      this.ctx.sendAction({ action: 'pass' });
    });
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
