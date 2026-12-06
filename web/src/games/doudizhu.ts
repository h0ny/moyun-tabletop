import { escapeHtml } from '../core/html';
import type {
  CardSuit,
  DoudizhuCard,
  DoudizhuTablePlayItem,
  DoudizhuView,
  GameEvent,
  RoomSnapshot,
  Seat,
} from '../core/types';
import { animateCardFanDeal } from '../ui/motion';
import type { GameRenderer, GameRendererContext } from './types';

function rankLabel(rank: number, suit: CardSuit): string {
  if (suit === 'joker_big' || rank === 17) return '大王';
  if (suit === 'joker_small' || rank === 16) return '小王';
  switch (rank) {
    case 11:
      return 'J';
    case 12:
      return 'Q';
    case 13:
      return 'K';
    case 14:
      return 'A';
    case 15:
      return '2';
    default:
      return String(rank);
  }
}

function suitSymbol(suit: CardSuit): string {
  switch (suit) {
    case 'spade':
      return '♠';
    case 'heart':
      return '♥';
    case 'club':
      return '♣';
    case 'diamond':
      return '♦';
    case 'joker_big':
      return '★';
    case 'joker_small':
      return '☆';
  }
}

function cardColorClass(card: DoudizhuCard): string {
  if (card.suit === 'joker_big') return 'ddz-card--joker-big';
  if (card.suit === 'joker_small') return 'ddz-card--joker-small';
  if (card.suit === 'heart' || card.suit === 'diamond') return 'ddz-card--red';
  return 'ddz-card--black';
}

function sortCardsDesc(cards: DoudizhuCard[]): DoudizhuCard[] {
  return [...cards].sort((a, b) => {
    if (b.rank !== a.rank) return b.rank - a.rank;
    return b.id - a.id;
  });
}

function renderCardMarkup(
  card: DoudizhuCard,
  opts: { mini?: boolean; selected?: boolean; interactive?: boolean } = {}
): string {
  const rank = rankLabel(card.rank, card.suit);
  const sym = suitSymbol(card.suit);
  const cls = [
    'ddz-card',
    cardColorClass(card),
    opts.mini ? 'ddz-card--mini' : '',
    opts.selected ? 'ddz-card--selected' : '',
  ]
    .filter(Boolean)
    .join(' ');

  if (opts.interactive) {
    return `
      <button
        type="button"
        class="${cls}"
        data-card-id="${card.id}"
        aria-pressed="${Boolean(opts.selected)}"
        aria-label="${rank}${sym}"
      >
        <span class="ddz-card__rank">${rank}</span>
        <span class="ddz-card__suit">${sym}</span>
        <span class="ddz-card__center" aria-hidden="true">${sym}</span>
      </button>
    `;
  }

  return `
    <div class="${cls}" aria-label="${rank}${sym}">
      <span class="ddz-card__rank">${rank}</span>
      <span class="ddz-card__center" aria-hidden="true">${sym}</span>
    </div>
  `;
}

function renderPlayCell(play: DoudizhuTablePlayItem | null | undefined, bid: number | null | undefined, stage: string, doubled: boolean | null | undefined): string {
  if (stage === 'bidding') {
    if (bid === null || bid === undefined) {
      return `<span class="seat-row__tag">待叫分</span>`;
    }
    return bid === 0
      ? `<span class="badge badge--neutral">不叫</span>`
      : `<span class="seal-stamp">${bid} 分</span>`;
  }
  if (stage === 'doubling' || stage === 'redoubling') {
    if (doubled === true) return `<span class="seal-stamp">加倍</span>`;
    if (doubled === false) return `<span class="badge badge--neutral">不加倍</span>`;
    return `<span class="seat-row__tag">待选择</span>`;
  }
  if (!play) {
    return `<span class="seat-row__tag">待出牌</span>`;
  }
  if (play.passed) {
    return `<span class="badge badge--neutral">不出</span>`;
  }
  if (!play.cards || play.cards.length === 0) {
    return `<span class="seat-row__tag">待出牌</span>`;
  }
  return sortCardsDesc(play.cards)
    .map((c) => renderCardMarkup(c, { mini: true }))
    .join('');
}

export class DoudizhuRenderer implements GameRenderer {
  private readonly root: HTMLElement;
  private readonly ctx: GameRendererContext;
  private selectedIds = new Set<number>();
  private lastHandSignature = '';
  private lastSnapshot: RoomSnapshot | null = null;
  private dragActive = false;
  private dragTargetState = true;
  private dragTouched = new Set<number>();
  private readonly onDocPointerUp: () => void;

  constructor(container: HTMLElement, ctx: GameRendererContext) {
    this.root = container;
    this.ctx = ctx;
    this.onDocPointerUp = () => {
      this.dragActive = false;
      this.dragTouched.clear();
    };
    document.addEventListener('pointerup', this.onDocPointerUp);
  }

  update(snapshot: RoomSnapshot, _events?: GameEvent[]): void {
    this.lastSnapshot = snapshot;
    const view = snapshot.game as DoudizhuView | null;
    if (!view) return;

    const mySeat = view.my_seat;
    const seatCount = view.hand_counts.length || (view.variant === 'doudizhu4' ? 4 : 3);
    const isActive = snapshot.status === 'playing' && view.phase !== 'finished';
    const isMyTurn = isActive && mySeat !== null && view.current_turn === mySeat;
    const myHand = view.my_hand ? sortCardsDesc(view.my_hand) : null;

    // Prune selected IDs that are no longer in hand
    if (myHand) {
      const validIds = new Set(myHand.map((c) => c.id));
      for (const id of [...this.selectedIds]) {
        if (!validIds.has(id)) this.selectedIds.delete(id);
      }
    } else {
      this.selectedIds.clear();
    }

    // Order seats for display around table:
    // If seated: opponents are seats other than mySeat in counter-clockwise order.
    // If spectator: show all seats cleanly in order 0..seatCount-1.
    const opponentSeats: Seat[] = [];
    if (mySeat !== null) {
      for (let i = 1; i < seatCount; i++) {
        opponentSeats.push((mySeat + i) % seatCount);
      }
    } else {
      for (let i = 0; i < seatCount; i++) {
        opponentSeats.push(i);
      }
    }

    const kittyCount = view.variant === 'doudizhu4' ? 8 : 3;
    const kittyHtml =
      view.kitty && view.kitty.length > 0
        ? sortCardsDesc(view.kitty)
            .map((c) => renderCardMarkup(c, { mini: true }))
            .join('')
        : Array.from(
            { length: kittyCount },
            () => `<div class="ddz-card ddz-card--mini ddz-card--back" aria-label="暗底牌"></div>`
          ).join('');

    const stageLabel =
      view.stage === 'bidding'
        ? '叫分'
        : view.stage === 'doubling'
          ? '加倍'
          : view.stage === 'redoubling'
            ? '再加倍'
            : view.stage === 'playing'
              ? '出牌'
              : '已终局';

    const opponentBoxes = opponentSeats
      .map((seat) => {
        const isTurn = view.current_turn === seat && isActive;
        const isLandlord = view.landlord === seat;
        const count = view.hand_counts[seat] ?? 0;
        const playHtml = renderPlayCell(
          view.table_plays[seat],
          view.bids[seat],
          view.stage,
          view.doubled?.[seat]
        );
        const revealedHand =
          mySeat === null && view.revealed_hands?.[seat]
            ? `<div style="display:flex;flex-wrap:wrap;gap:2px;margin-top:6px;">${sortCardsDesc(view.revealed_hands[seat])
                .map((c) => renderCardMarkup(c, { mini: true }))
                .join('')}</div>`
            : '';
        return `
          <div class="ddz-seat-box ${isTurn ? 'ddz-seat-box--active' : ''}">
            <div class="ddz-seat-box__head">
              <div style="display:flex;align-items:center;gap:6px;min-width:0;">
                ${isLandlord ? `<span class="seal-stamp">地主</span>` : ''}
                <strong class="seat-row__name">${escapeHtml(this.ctx.getSeatName(seat))}</strong>
              </div>
              <span class="badge badge--neutral">余 ${count} 张</span>
            </div>
            <div class="ddz-seat-box__play">${playHtml}</div>
            ${revealedHand}
          </div>
        `;
      })
      .join('');

    // Center table display (last active play or stage prompt)
    let centerHtml = '';
    if (view.last_play && view.last_play.cards.length > 0 && view.stage === 'playing') {
      const lp = view.last_play;
      centerHtml = `
        <div class="seat-row__tag">上家出牌 · ${escapeHtml(this.ctx.getSeatName(lp.seat))}</div>
        <div style="display:flex;align-items:center;justify-content:center;flex-wrap:wrap;gap:4px;">
          ${sortCardsDesc(lp.cards)
            .map((c) => renderCardMarkup(c, { mini: true }))
            .join('')}
        </div>
      `;
    } else if (view.current_turn !== null && isActive) {
      centerHtml = `
        <span class="seal-stamp seal-stamp--outline">${stageLabel}</span>
        <div class="seat-row__name">${
          isMyTurn ? '轮到你' : `等待 ${escapeHtml(this.ctx.getSeatName(view.current_turn))}`
        }</div>
      `;
    } else {
      centerHtml = `<span class="badge badge--finished">${stageLabel}</span>`;
    }

    // Action bar for seated player
    let actionBarHtml = '';
    if (isMyTurn) {
      if (view.stage === 'bidding') {
        const hb = view.highest_bid ?? 0;
        actionBarHtml = `
          <div class="ddz-action-bar">
            <button type="button" class="btn btn--secondary" data-bid="0">不叫</button>
            <button type="button" class="btn btn--primary" data-bid="1" ${hb >= 1 ? 'disabled' : ''}>1 分</button>
            <button type="button" class="btn btn--primary" data-bid="2" ${hb >= 2 ? 'disabled' : ''}>2 分</button>
            <button type="button" class="btn btn--primary" data-bid="3" ${hb >= 3 ? 'disabled' : ''}>3 分</button>
          </div>
        `;
      } else if (view.stage === 'doubling' || view.stage === 'redoubling') {
        const labelYes = view.stage === 'redoubling' ? '再加倍' : '加倍';
        const labelNo = view.stage === 'redoubling' ? '不再加倍' : '不加倍';
        actionBarHtml = `
          <div class="ddz-action-bar">
            <button type="button" class="btn btn--secondary" data-double="false">${labelNo}</button>
            <button type="button" class="btn btn--primary" data-double="true">${labelYes}</button>
          </div>
        `;
      } else if (view.stage === 'playing') {
        actionBarHtml = `
          <div class="ddz-action-bar">
            <button type="button" class="btn btn--secondary" data-act="pass" ${view.can_pass ? '' : 'disabled'}>不出</button>
            <button type="button" class="btn btn--ghost" data-act="clear" ${this.selectedIds.size === 0 ? 'disabled' : ''}>重选</button>
            <button type="button" class="btn btn--primary" data-act="play" ${this.selectedIds.size === 0 ? 'disabled' : ''}>${this.selectedIds.size > 0 ? `出牌 ${this.selectedIds.size}` : '出牌'}</button>
          </div>
        `;
      }
    }

    // My hand fan (or spectator / revealed hands)
    let bottomHtml = '';
    if (view.revealed_hands && view.phase === 'finished') {
      bottomHtml = `
        <div style="display:flex;flex-direction:column;gap:10px;">
          <div class="seat-row__tag">终局亮牌</div>
          <div class="ddz-opponents">
            ${view.revealed_hands
              .map(
                (cards, s) => `
                  <div class="ddz-seat-box">
                    <div class="ddz-seat-box__head">
                      <strong>${escapeHtml(this.ctx.getSeatName(s))}${view.landlord === s ? ' · 地主' : ''}</strong>
                      <span class="seat-row__tag">${cards.length} 张</span>
                    </div>
                    <div class="ddz-seat-box__play">
                      ${
                        cards.length > 0
                          ? sortCardsDesc(cards)
                              .map((c) => renderCardMarkup(c, { mini: true }))
                              .join('')
                          : '<span class="badge badge--waiting">已出完</span>'
                      }
                    </div>
                  </div>
                `
              )
              .join('')}
          </div>
        </div>
      `;
    } else if (mySeat !== null && myHand) {
      const myPlayHtml = renderPlayCell(
        view.table_plays[mySeat],
        view.bids[mySeat],
        view.stage,
        view.doubled?.[mySeat]
      );
      bottomHtml = `
        <div>
          <div style="display:flex;align-items:center;justify-content:space-between;gap:10px;margin-bottom:6px;flex-wrap:wrap;">
            <div style="display:flex;align-items:center;gap:8px;">
              ${view.landlord === mySeat ? `<span class="seal-stamp">地主</span>` : ''}
              <strong>${escapeHtml(this.ctx.getSeatName(mySeat))}</strong>
              <span class="badge badge--neutral">余 ${myHand.length} 张</span>
            </div>
            <div style="display:flex;align-items:center;gap:6px;">${myPlayHtml}</div>
          </div>
          ${actionBarHtml}
          <div class="ddz-hand-fan" id="ddz-hand-fan" role="group" aria-label="手牌">
            ${myHand
              .map((c) =>
                renderCardMarkup(c, {
                  interactive: true,
                  selected: this.selectedIds.has(c.id),
                })
              )
              .join('')}
          </div>
        </div>
      `;
    } else {
      bottomHtml = `
        <div style="text-align:center;padding:12px;">
          <span class="badge badge--neutral">观战中 · 隐藏手牌</span>
        </div>
      `;
    }

    this.root.innerHTML = `
      <div class="ddz-table">
        <div class="ddz-top-strip">
          <div class="ddz-kitty">
            <span class="ddz-kitty__label">底牌</span>
            ${kittyHtml}
          </div>
          <div style="display:flex;align-items:center;gap:8px;flex-wrap:wrap;">
            <span class="badge badge--neutral">${stageLabel}</span>
            <span class="badge badge--playing">倍数 ×${view.multiplier}</span>
            ${view.bomb_count > 0 ? `<span class="seal-stamp">炸弹 ${view.bomb_count}</span>` : ''}
          </div>
        </div>

        <div class="ddz-opponents">${opponentBoxes}</div>

        <div class="ddz-center-stage">${centerHtml}</div>

        ${bottomHtml}
      </div>
    `;

    // Animate deal when hand count jumps (initial deal or landlord receives kitty)
    if (myHand) {
      const sig = `${myHand.length}:${myHand.map((c) => c.id).join(',')}`;
      const prevLen = this.lastHandSignature ? Number(this.lastHandSignature.split(':')[0]) : 0;
      if (sig !== this.lastHandSignature && myHand.length > prevLen) {
        animateCardFanDeal(this.root.querySelectorAll('#ddz-hand-fan .ddz-card'));
      }
      this.lastHandSignature = sig;
    }

    this.bindInteractions();
  }

  private bindInteractions(): void {
    // Card click + pointer drag-sweep selection
    const fan = this.root.querySelector<HTMLElement>('#ddz-hand-fan');
    fan?.querySelectorAll<HTMLButtonElement>('.ddz-card[data-card-id]').forEach((btn) => {
      const id = Number(btn.dataset.cardId);

      btn.addEventListener('pointerdown', (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        this.dragActive = true;
        this.dragTouched.clear();
        this.dragTargetState = !this.selectedIds.has(id);
        this.applyCardSelection(id, btn, this.dragTargetState);
        this.dragTouched.add(id);
      });

      btn.addEventListener('pointerenter', () => {
        if (!this.dragActive || this.dragTouched.has(id)) return;
        this.dragTouched.add(id);
        this.applyCardSelection(id, btn, this.dragTargetState);
      });

      btn.addEventListener('keydown', (e) => {
        if (e.key === 'Enter' || e.key === ' ') {
          e.preventDefault();
          const next = !this.selectedIds.has(id);
          this.applyCardSelection(id, btn, next);
        }
      });
    });

    // Bid buttons
    this.root.querySelectorAll<HTMLButtonElement>('[data-bid]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const score = Number(btn.dataset.bid) as 0 | 1 | 2 | 3;
        this.ctx.sendAction({ action: 'bid', score });
      });
    });

    // Double buttons
    this.root.querySelectorAll<HTMLButtonElement>('[data-double]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const dbl = btn.dataset.double === 'true';
        this.ctx.sendAction({ action: 'double', double: dbl });
      });
    });

    // Play / Pass / Clear
    this.root.querySelector('[data-act="play"]')?.addEventListener('click', () => {
      if (this.selectedIds.size === 0) return;
      const cardIds = [...this.selectedIds];
      this.ctx.sendAction({ action: 'play', card_ids: cardIds });
    });

    this.root.querySelector('[data-act="pass"]')?.addEventListener('click', () => {
      this.selectedIds.clear();
      this.ctx.sendAction({ action: 'pass' });
    });

    this.root.querySelector('[data-act="clear"]')?.addEventListener('click', () => {
      this.selectedIds.clear();
      if (this.lastSnapshot) this.update(this.lastSnapshot);
    });
  }

  private applyCardSelection(id: number, btn: HTMLButtonElement, selected: boolean): void {
    if (selected) {
      this.selectedIds.add(id);
    } else {
      this.selectedIds.delete(id);
    }
    btn.classList.toggle('ddz-card--selected', selected);
    btn.setAttribute('aria-pressed', String(selected));

    const playBtn = this.root.querySelector<HTMLButtonElement>('[data-act="play"]');
    const clearBtn = this.root.querySelector<HTMLButtonElement>('[data-act="clear"]');
    if (playBtn) {
      playBtn.disabled = this.selectedIds.size === 0;
      playBtn.textContent = this.selectedIds.size > 0 ? `出牌 ${this.selectedIds.size}` : '出牌';
    }
    if (clearBtn) {
      clearBtn.disabled = this.selectedIds.size === 0;
    }
  }

  destroy(): void {
    document.removeEventListener('pointerup', this.onDocPointerUp);
    this.root.innerHTML = '';
  }
}
