import { escapeHtml } from '../core/html';
import type { JunqiPieceView } from '../core/types';

export interface JunqiTagPreset {
  short: string;
  label: string;
  group: 'high' | 'low' | 'hint';
}

export const JUNQI_TAG_PRESETS: JunqiTagPreset[] = [
  { short: '司令', label: '司令', group: 'high' },
  { short: '军长', label: '军长', group: 'high' },
  { short: '师长', label: '师长', group: 'high' },
  { short: '旅长', label: '旅长', group: 'high' },
  { short: '团长', label: '团长', group: 'high' },
  { short: '营长', label: '营长', group: 'high' },
  { short: '连长', label: '连长', group: 'low' },
  { short: '排长', label: '排长', group: 'low' },
  { short: '工兵', label: '工兵', group: 'low' },
  { short: '炸弹', label: '炸弹', group: 'low' },
  { short: '地雷', label: '地雷', group: 'low' },
  { short: '军旗', label: '军旗', group: 'low' },
  { short: '大子', label: '大子', group: 'hint' },
  { short: '小子', label: '小子', group: 'hint' },
  { short: '已动', label: '已动', group: 'hint' },
  { short: '待定', label: '？', group: 'hint' },
];

const VALID_TAG_SHORTS = new Set(JUNQI_TAG_PRESETS.map((p) => p.short));

/**
 * Per-room client-side visual annotation store for hidden opponent/ally Junqi pieces.
 * Keyed by each piece's opaque server `id`, so tags follow the piece across moves and
 * automatically clear when the piece dies or becomes revealed.
 */
export class JunqiTagManager {
  private readonly storageKey: string;
  private tags = new Map<number, string>();
  private popoverEl: HTMLDivElement | null = null;
  private openPieceId: number | null = null;
  private docsListening = false;
  private onChange: (() => void) | null = null;
  private readonly handleDocPointerDown: (ev: PointerEvent) => void;
  private readonly handleDocKeyDown: (ev: KeyboardEvent) => void;

  constructor(roomId: string) {
    this.storageKey = `moyun_junqi_tags_${roomId}`;
    this.load();

    this.handleDocPointerDown = (ev: PointerEvent) => {
      if (this.popoverEl && !this.popoverEl.contains(ev.target as Node)) {
        this.closePopover();
      }
    };
    this.handleDocKeyDown = (ev: KeyboardEvent) => {
      if (ev.key === 'Escape') {
        this.closePopover();
      }
    };
  }

  setOnChange(cb: () => void): void {
    this.onChange = cb;
  }

  get(pieceId: number): string | undefined {
    return this.tags.get(pieceId);
  }

  count(): number {
    return this.tags.size;
  }

  set(pieceId: number, label: string | null): void {
    if (!label) {
      this.tags.delete(pieceId);
    } else {
      this.tags.set(pieceId, label);
    }
    this.save();
    this.onChange?.();
  }

  clearAll(): void {
    if (this.tags.size === 0) return;
    this.tags.clear();
    this.save();
    this.closePopover();
    this.onChange?.();
  }

  /** Remove tags for dead or server-revealed pieces so annotations stay clean. */
  syncWithPieces(pieces: JunqiPieceView[]): void {
    const liveHidden = new Set<number>();
    for (const p of pieces) {
      if (p.kind === null && !p.revealed) {
        liveHidden.add(p.id);
      }
    }
    if (this.openPieceId !== null && !liveHidden.has(this.openPieceId)) {
      this.closePopover();
    }
    if (this.tags.size === 0) return;
    let changed = false;
    for (const id of [...this.tags.keys()]) {
      if (!liveHidden.has(id)) {
        this.tags.delete(id);
        changed = true;
      }
    }
    if (changed) {
      this.save();
    }
  }

  openPopover(pieceId: number, clientX: number, clientY: number, teamLabel: string): void {
    this.closePopover();
    this.openPieceId = pieceId;

    const current = this.tags.get(pieceId) ?? null;
    const pop = document.createElement('div');
    pop.className = 'junqi-tag-popover';
    pop.setAttribute('role', 'dialog');
    pop.setAttribute('aria-label', `备注 ${teamLabel} 暗子`);

    const renderGroup = (group: JunqiTagPreset['group']) =>
      JUNQI_TAG_PRESETS.filter((p) => p.group === group)
        .map(
          (p) => `
            <button
              type="button"
              class="junqi-tag-chip ${current === p.short ? 'is-selected' : ''}"
              data-tag-val="${p.short}"
            >${p.label}</button>
          `
        )
        .join('');

    pop.innerHTML = `
      <div class="junqi-tag-popover__head">
        <span>${escapeHtml(teamLabel)} · 备注</span>
        ${
          current
            ? `<button type="button" class="junqi-tag-clear" data-tag-clear="1">清除</button>`
            : ''
        }
      </div>
      <div class="junqi-tag-grid">${renderGroup('high')}</div>
      <div class="junqi-tag-grid">${renderGroup('low')}</div>
      <div class="junqi-tag-grid junqi-tag-grid--hints">${renderGroup('hint')}</div>
    `;

    pop.addEventListener('contextmenu', (e) => e.preventDefault());
    pop.querySelectorAll<HTMLButtonElement>('[data-tag-val]').forEach((btn) => {
      btn.addEventListener('click', () => {
        const val = btn.dataset.tagVal ?? null;
        this.set(pieceId, val === current ? null : val);
        this.closePopover();
      });
    });
    pop.querySelector<HTMLButtonElement>('[data-tag-clear]')?.addEventListener('click', () => {
      this.set(pieceId, null);
      this.closePopover();
    });

    document.body.appendChild(pop);
    this.popoverEl = pop;
    if (!this.docsListening) {
      document.addEventListener('pointerdown', this.handleDocPointerDown);
      document.addEventListener('keydown', this.handleDocKeyDown);
      this.docsListening = true;
    }

    // Position beside cursor and clamp inside viewport
    const rect = pop.getBoundingClientRect();
    const pad = 10;
    const left = Math.min(Math.max(pad, clientX + 8), window.innerWidth - rect.width - pad);
    const top = Math.min(Math.max(pad, clientY + 8), window.innerHeight - rect.height - pad);
    pop.style.left = `${left}px`;
    pop.style.top = `${top}px`;
  }

  closePopover(): void {
    this.popoverEl?.remove();
    this.popoverEl = null;
    this.openPieceId = null;
    if (this.docsListening) {
      document.removeEventListener('pointerdown', this.handleDocPointerDown);
      document.removeEventListener('keydown', this.handleDocKeyDown);
      this.docsListening = false;
    }
  }

  destroy(): void {
    this.closePopover();
  }

  private load(): void {
    try {
      const raw = window.sessionStorage.getItem(this.storageKey);
      if (!raw) return;
      const parsed = JSON.parse(raw) as Record<string, string>;
      for (const [k, v] of Object.entries(parsed)) {
        const num = Number(k);
        if (Number.isFinite(num) && typeof v === 'string' && VALID_TAG_SHORTS.has(v)) {
          this.tags.set(num, v);
        }
      }
    } catch {
      // ignore storage errors
    }
  }

  private save(): void {
    try {
      const obj: Record<string, string> = {};
      for (const [k, v] of this.tags.entries()) {
        obj[String(k)] = v;
      }
      window.sessionStorage.setItem(this.storageKey, JSON.stringify(obj));
    } catch {
      // ignore storage errors
    }
  }
}
