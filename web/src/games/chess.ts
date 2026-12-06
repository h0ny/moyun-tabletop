import { escapeHtml } from '../core/html';
import type {
  ChessPiece,
  ChessPieceKind,
  ChessView,
  GameEvent,
  RoomSnapshot,
} from '../core/types';
import { animateSealPulse, animateStoneDrop } from '../ui/motion';
import type { GameRenderer, GameRendererContext } from './types';

const DIM = 8;
const PAD = 30;
const SQ = 62;
const SVG_DIM = PAD * 2 + SQ * DIM;

const PIECE_GLYPH: Record<ChessPieceKind, { white: string; black: string; zh: string }> = {
  king: { white: '♔', black: '♚', zh: '王' },
  queen: { white: '♕', black: '♛', zh: '后' },
  rook: { white: '♖', black: '♜', zh: '车' },
  bishop: { white: '♗', black: '♝', zh: '象' },
  knight: { white: '♘', black: '♞', zh: '马' },
  pawn: { white: '♙', black: '♟', zh: '兵' },
};

const PROMO_CHOICES: Array<{ kind: ChessPieceKind; label: string }> = [
  { kind: 'queen', label: '后' },
  { kind: 'rook', label: '车' },
  { kind: 'bishop', label: '象' },
  { kind: 'knight', label: '马' },
];

export class ChessRenderer implements GameRenderer {
  private readonly root: HTMLElement;
  private readonly ctx: GameRendererContext;
  private selected: [number, number] | null = null;
  private pendingPromo: { from: [number, number]; to: [number, number] } | null = null;
  private lastMoveKey = '';
  private lastSnapshot: RoomSnapshot | null = null;

  constructor(container: HTMLElement, ctx: GameRendererContext) {
    this.root = container;
    this.ctx = ctx;
  }

  update(snapshot: RoomSnapshot, _events?: GameEvent[]): void {
    this.lastSnapshot = snapshot;
    const view = snapshot.game as ChessView | null;
    if (!view) return;

    const mySeat = snapshot.viewer.kind === 'player' ? snapshot.viewer.seat : null;
    const isPlaying = snapshot.status === 'playing' && view.phase === 'playing';
    const isMyTurn = isPlaying && mySeat !== null && view.current_turn === mySeat;
    const flipped = mySeat === 1;

    if (!isMyTurn) {
      this.selected = null;
      this.pendingPromo = null;
    } else {
      if (this.selected) {
        const [sr, sc] = this.selected;
        const stillLegal = view.legal_moves.some((m) => m.from[0] === sr && m.from[1] === sc);
        if (!stillLegal) {
          this.selected = null;
        }
      }
      if (this.pendingPromo) {
        const p = this.pendingPromo;
        const stillValidPromo = view.legal_moves.some(
          (m) =>
            m.needs_promotion &&
            m.from[0] === p.from[0] &&
            m.from[1] === p.from[1] &&
            m.to[0] === p.to[0] &&
            m.to[1] === p.to[1]
        );
        if (!stillValidPromo) {
          this.pendingPromo = null;
        }
      }
    }

    const toXY = (row: number, col: number): [number, number] => {
      const dr = flipped ? DIM - 1 - row : row;
      const dc = flipped ? DIM - 1 - col : col;
      return [PAD + dc * SQ, PAD + dr * SQ];
    };

    const targetMap = new Map<string, boolean>();
    if (this.selected && isMyTurn) {
      const [sr, sc] = this.selected;
      for (const m of view.legal_moves) {
        if (m.from[0] === sr && m.from[1] === sc) {
          targetMap.set(`${m.to[0]},${m.to[1]}`, m.needs_promotion);
        }
      }
    }

    const turnLabel =
      view.current_turn === 0 ? '白方' : view.current_turn === 1 ? '黑方' : '终局';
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

    const squaresSvg: string[] = [];
    const piecesSvg: string[] = [];
    const hitsSvg: string[] = [];

    for (let r = 0; r < DIM; r++) {
      for (let c = 0; c < DIM; c++) {
        const [x, y] = toXY(r, c);
        const isDark = (r + c) % 2 === 1;
        const isLastFrom =
          view.last_move !== null && view.last_move.from[0] === r && view.last_move.from[1] === c;
        const isLastTo =
          view.last_move !== null && view.last_move.to[0] === r && view.last_move.to[1] === c;
        const isSelected = this.selected !== null && this.selected[0] === r && this.selected[1] === c;
        const isTarget = targetMap.has(`${r},${c}`);

        let fill = isDark ? '#cbbba0' : '#f4ece0';
        if (isSelected) {
          fill = '#e2b99b';
        } else if (isLastFrom || isLastTo) {
          fill = isDark ? '#c4aa82' : '#efe0be';
        }

        squaresSvg.push(
          `<rect x="${x}" y="${y}" width="${SQ}" height="${SQ}" fill="${fill}"/>`
        );

        const piece: ChessPiece | null = view.board[r]?.[c] ?? null;
        const cx = x + SQ / 2;
        const cy = y + SQ / 2;

        if (piece) {
          const isWhite = piece.side === 'white';
          const canSelect = isMyTurn && ((mySeat === 0 && isWhite) || (mySeat === 1 && !isWhite));
          const glyph = PIECE_GLYPH[piece.kind][piece.side];
          const isCheckedKing = piece.kind === 'king' && view.in_check === piece.side;

          piecesSvg.push(`
            <g class="chess-piece-group" data-row="${r}" data-col="${c}" data-selectable="${canSelect}" data-target="${isTarget}" role="button" tabindex="0" aria-label="${isWhite ? '白' : '黑'}${PIECE_GLYPH[piece.kind].zh}">
              ${
                isCheckedKing
                  ? `<circle cx="${cx}" cy="${cy}" r="26" fill="rgba(181,52,42,0.22)" stroke="#b5342a" stroke-width="2.2"/>`
                  : ''
              }
              <circle cx="${cx + 1.4}" cy="${cy + 3}" r="22.5" fill="rgba(27,25,23,0.24)"/>
              <circle cx="${cx}" cy="${cy}" r="22.5" fill="${
            isWhite ? 'url(#chess-white-disc)' : 'url(#chess-black-disc)'
          }" stroke="${isSelected ? '#b5342a' : isWhite ? '#766d61' : '#11100e'}" stroke-width="${
            isSelected ? 2.6 : 1.3
          }"/>
              <circle cx="${cx}" cy="${cy}" r="18.6" fill="none" stroke="${
            isWhite ? 'rgba(46,42,37,0.2)' : 'rgba(255,253,248,0.22)'
          }" stroke-width="0.9"/>
              <text x="${cx}" y="${cy + 10.5}" text-anchor="middle" font-size="30" fill="${
            isWhite ? '#1b1917' : '#fffdf8'
          }">${glyph}</text>
              ${
                isTarget
                  ? `<circle cx="${cx}" cy="${cy}" r="25.5" fill="none" stroke="#b5342a" stroke-width="3" stroke-dasharray="6 3"/>`
                  : ''
              }
            </g>
          `);
        } else if (isTarget) {
          hitsSvg.push(`
            <g class="chess-target-hit" data-row="${r}" data-col="${c}" role="button" tabindex="0" aria-label="移动到 ${String.fromCharCode(97 + c)}${8 - r}">
              <rect x="${x}" y="${y}" width="${SQ}" height="${SQ}" fill="transparent"/>
              <circle cx="${cx}" cy="${cy}" r="8.5" fill="#b5342a" fill-opacity="0.72" stroke="#fffdf8" stroke-width="1.6"/>
            </g>
          `);
        }
      }
    }

    const fileLabels = Array.from({ length: DIM }, (_, i) => {
      const col = flipped ? DIM - 1 - i : i;
      const ch = String.fromCharCode(97 + col);
      const x = PAD + i * SQ + SQ / 2;
      return `<text x="${x}" y="${SVG_DIM - 9}" text-anchor="middle" font-size="11" fill="#766d61" font-family="var(--font-mono)">${ch}</text>`;
    }).join('');

    const rankLabels = Array.from({ length: DIM }, (_, i) => {
      const row = flipped ? DIM - 1 - i : i;
      const y = PAD + i * SQ + SQ / 2 + 4;
      return `<text x="14" y="${y}" text-anchor="middle" font-size="11" fill="#766d61" font-family="var(--font-mono)">${
        8 - row
      }</text>`;
    }).join('');

    const isCheck = view.in_check !== null && view.in_check !== undefined;
    const promoSide = mySeat === 1 ? 'black' : 'white';
    const promoOverlay = this.pendingPromo
      ? `
        <div class="chess-promo-bar" role="group" aria-label="选择兵升变棋子">
          <span class="seat-row__tag">兵升变</span>
          ${PROMO_CHOICES.map(
            (p) => `
              <button type="button" class="btn btn--secondary btn--sm" data-promo="${p.kind}">
                ${PIECE_GLYPH[p.kind][promoSide]} ${p.label}
              </button>
            `
          ).join('')}
          <button type="button" class="btn btn--ghost btn--sm" data-promo="cancel">取消</button>
        </div>
      `
      : '';

    this.root.innerHTML = `
      ${drawBanner}
      <div class="game-toolbar">
        <div class="game-toolbar__status">
          <span class="seal-stamp">${turnLabel}</span>
          <span>${isMyTurn ? '轮到你' : view.current_turn !== null ? `轮到 ${turnName}` : '已终局'}</span>
          <span class="badge badge--neutral">第 ${view.move_count} 着</span>
          <span class="badge badge--neutral">半步 ${view.halfmove_clock}/100</span>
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

      ${promoOverlay}

      <div class="board-frame chess-board-wrap">
        ${isCheck ? `<span class="seal-stamp xq-check-badge" id="chess-check-seal">将军！</span>` : ''}
        <svg class="board-svg" viewBox="0 0 ${SVG_DIM} ${SVG_DIM}" role="img" aria-label="国际象棋棋盘">
          <defs>
            <radialGradient id="chess-white-disc" cx="34%" cy="28%" r="70%">
              <stop offset="0%" stop-color="#ffffff"/>
              <stop offset="65%" stop-color="#f5efe3"/>
              <stop offset="100%" stop-color="#d7cab5"/>
            </radialGradient>
            <radialGradient id="chess-black-disc" cx="34%" cy="28%" r="70%">
              <stop offset="0%" stop-color="#4e4841"/>
              <stop offset="55%" stop-color="#272420"/>
              <stop offset="100%" stop-color="#13110f"/>
            </radialGradient>
          </defs>
          <rect x="${PAD - 3}" y="${PAD - 3}" width="${SQ * DIM + 6}" height="${SQ * DIM + 6}" fill="none" stroke="#40372d" stroke-width="2.4"/>
          ${squaresSvg.join('')}
          ${fileLabels}
          ${rankLabels}
          <g id="chess-ripple-layer"></g>
          ${piecesSvg.join('')}
          ${hitsSvg.join('')}
        </svg>
      </div>
    `;

    if (view.last_move) {
      const moveKey = `${view.move_count}:${view.last_move.from.join(',')}:${view.last_move.to.join(',')}`;
      if (moveKey !== this.lastMoveKey) {
        this.lastMoveKey = moveKey;
        const [tr, tc] = view.last_move.to;
        const movedEl = this.root.querySelector(
          `.chess-piece-group[data-row="${tr}"][data-col="${tc}"]`
        );
        const rippleLayer = this.root.querySelector<SVGElement>('#chess-ripple-layer');
        if (movedEl) {
          const [x, y] = toXY(tr, tc);
          animateStoneDrop(movedEl, rippleLayer, x + SQ / 2, y + SQ / 2);
        }
      }
    }

    const checkSeal = this.root.querySelector<HTMLElement>('#chess-check-seal');
    if (checkSeal) {
      animateSealPulse(checkSeal);
    }

    const triggerMove = (toRow: number, toCol: number) => {
      if (!this.selected) return;
      const from = this.selected;
      const needsPromo = targetMap.get(`${toRow},${toCol}`) === true;
      if (needsPromo) {
        this.pendingPromo = { from, to: [toRow, toCol] };
        if (this.lastSnapshot) this.update(this.lastSnapshot);
        return;
      }
      if (this.ctx.sendAction({ action: 'move', from, to: [toRow, toCol] })) {
        this.selected = null;
        this.pendingPromo = null;
      }
    };

    this.root.querySelectorAll<SVGGElement>('.chess-piece-group').forEach((g) => {
      const handleTap = () => {
        if (!isMyTurn) return;
        const r = Number(g.dataset.row);
        const c = Number(g.dataset.col);
        if (g.dataset.target === 'true' && this.selected) {
          triggerMove(r, c);
          return;
        }
        if (g.dataset.selectable === 'true') {
          this.pendingPromo = null;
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

    this.root.querySelectorAll<SVGGElement>('.chess-target-hit').forEach((hit) => {
      const handleTap = () => triggerMove(Number(hit.dataset.row), Number(hit.dataset.col));
      hit.addEventListener('click', handleTap);
      hit.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          handleTap();
        }
      });
    });

    this.root.querySelectorAll<HTMLButtonElement>('[data-promo]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const val = btn.dataset.promo;
        if (!val || val === 'cancel' || !this.pendingPromo) {
          this.pendingPromo = null;
          if (this.lastSnapshot) this.update(this.lastSnapshot);
          return;
        }
        const { from, to } = this.pendingPromo;
        if (
          this.ctx.sendAction({
            action: 'move',
            from,
            to,
            promotion: val as ChessPieceKind,
          })
        ) {
          this.selected = null;
          this.pendingPromo = null;
        }
      });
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
