import { escapeHtml } from '../core/html';
import type { GameType } from '../core/types';
import { ICONS } from './icons';

interface RuleSpec {
  standard: string;
  sections: Array<{ title: string; items: string[] }>;
}

const RULES_BY_GAME: Record<GameType, RuleSpec> = {
  gomoku: {
    standard: '中国五子棋竞赛规则 · 2025 自由规则',
    sections: [
      {
        title: '行棋与胜负',
        items: [
          '15×15 棋盘，黑先白后，每次在空交叉点落一子。',
          '无禁手，横竖斜任意方向连成 5 子或以上即胜。',
        ],
      },
      {
        title: '和棋与计时',
        items: [
          '双方同意和棋、连续停一手或 225 点落满判和。',
          '超时判负；断线按房间设置暂停，默认 3 分钟，超时未归判负。',
        ],
      },
    ],
  },
  xiangqi: {
    standard: '世界象棋规则 · WXF 2018',
    sections: [
      {
        title: '行棋与胜负',
        items: [
          '9×10 棋盘，红先黑后，禁止照面与送将。',
          '将死、困毙、认输或超时均判负。',
        ],
      },
      {
        title: '限着与循环',
        items: [
          '连续 50 回合无吃子判和。',
          '单方长将或长捉一子判负，双方无犯例或同犯禁例第 4 次循环判和。',
        ],
      },
    ],
  },
  chess: {
    standard: '国际象棋 · FIDE 标准规则',
    sections: [
      {
        title: '行棋与特殊走法',
        items: [
          '8×8 棋盘，白先黑后，含王车易位、吃过路兵与底线兵升变。',
          '王车易位时王不可在被将、经过或落入受攻格。',
        ],
      },
      {
        title: '胜负与和棋',
        items: [
          '将死对方判胜；无子可走且未被将军判逼和。',
          '50 回合无动兵无吃子、三次重复局面或子力不足自动判和。',
        ],
      },
    ],
  },
  doudizhu3: {
    standard: '竞技二打一扑克规则 · 2016',
    sections: [
      {
        title: '发牌与叫分',
        items: [
          '54 张牌，每人 17 张，留 3 张底牌。依次叫 0/1/2/3 分，叫 3 分直接定庄。',
          '定庄后农民可选加倍，有加倍时地主可选再加倍，随后亮明 3 张底牌归地主。',
        ],
      },
      {
        title: '牌型与倍数',
        items: [
          '火箭大于炸弹，炸弹大于同型普通牌，含单、对、三张、三带、顺子、连对、飞机与四带二。',
          '火箭、炸弹、春天、反春与加倍均翻倍；断线超时作废不计分。',
        ],
      },
    ],
  },
  doudizhu4: {
    standard: '四人斗地主两副牌 · rule90',
    sections: [
      {
        title: '发牌与阵营',
        items: [
          '108 张牌，每人 25 张，留 8 张底牌归地主。',
          '1 地主对抗 3 农民，逆时针出牌，先出完牌的一方全队胜。',
        ],
      },
      {
        title: '牌型与倍数',
        items: [
          '支持单张、对子、顺子、连对、三张、三顺、三带二、飞机带对、4–8 张炸弹与四王天王炸。',
          '禁出三带一、四带二、飞机带单与双王组合。6/7 炸 ×2，8 炸与天王炸 ×3，春天/反春 ×2。',
        ],
      },
    ],
  },
  junqi: {
    standard: '四国军棋 · 4 人 2v2 暗棋',
    sections: [
      {
        title: '棋盘与布阵',
        items: [
          '129 点十字棋盘，对家结盟，逆时针行棋。右键他人暗子可打可视化备注，随棋子移动自动跟随。',
          '120 秒布阵，军旗在大本营，地雷限最后两行，炸弹不进第一行，行营开局空置。',
        ],
      },
      {
        title: '行棋与胜负',
        items: [
          '行营安全不可攻击，进大本营后不可移动。工兵铁路可拐弯，其余子仅直行或走同条弧线。',
          '司令阵亡自动亮军旗；军旗被扛、无子可走或超时/跳过 5 次出局。20 步后可投降，70 步无吃子判和。',
        ],
      },
    ],
  },
  junqi2: {
    standard: '双人军棋 · 1v1 暗棋',
    sections: [
      {
        title: '棋盘与布阵',
        items: [
          '60 点对阵棋盘，山界隔开第 2、4 列，仅左中右 3 条铁路桥连通前线。右键敌方暗子可打可视化备注。',
          '120 秒布阵，军旗在大本营，地雷限最后两行，炸弹不进第一行，行营开局空置。',
        ],
      },
      {
        title: '行棋与胜负',
        items: [
          '行营安全不可攻击，进大本营后不可移动。工兵铁路可拐弯，其余子沿铁路直行。',
          '司令阵亡自动亮军旗；扛旗、无子可走、投降或超时/跳过 5 次判负，70 步无吃子判和。',
        ],
      },
    ],
  },
};

export class RulesDrawer {
  private readonly backdrop: HTMLDivElement;
  private readonly drawerEl: HTMLElement;
  private readonly standardEl: HTMLElement;
  private readonly bodyEl: HTMLDivElement;
  private readonly closeBtn: HTMLButtonElement;
  private readonly onKeydown: (e: KeyboardEvent) => void;
  private previouslyFocused: HTMLElement | null = null;
  private pointerStartedOnBackdrop = false;

  constructor() {
    this.backdrop = document.createElement('div');
    this.backdrop.className = 'drawer-backdrop';
    this.backdrop.hidden = true;

    this.backdrop.innerHTML = `
      <aside class="drawer" role="dialog" aria-modal="true" aria-labelledby="rules-drawer-title">
        <div class="drawer__header">
          <div>
            <h3 id="rules-drawer-title" class="modal__title">规则参考</h3>
            <div class="seat-row__tag" data-role="standard"></div>
          </div>
          <button type="button" class="btn btn--ghost btn--icon" data-role="close" aria-label="关闭规则">
            ${ICONS.close}
          </button>
        </div>
        <div class="drawer__content" data-role="body"></div>
      </aside>
    `;

    this.drawerEl = this.backdrop.querySelector('.drawer') as HTMLElement;
    this.standardEl = this.backdrop.querySelector('[data-role="standard"]') as HTMLElement;
    this.bodyEl = this.backdrop.querySelector('[data-role="body"]') as HTMLDivElement;
    this.closeBtn = this.backdrop.querySelector('[data-role="close"]') as HTMLButtonElement;

    this.closeBtn.addEventListener('click', () => this.close());
    this.backdrop.addEventListener('pointerdown', (e) => {
      this.pointerStartedOnBackdrop = e.target === this.backdrop;
    });
    this.backdrop.addEventListener('click', (e) => {
      if (this.pointerStartedOnBackdrop && e.target === this.backdrop) {
        this.close();
      }
      this.pointerStartedOnBackdrop = false;
    });

    this.onKeydown = (e: KeyboardEvent) => {
      if (this.backdrop.hidden) return;
      if (e.key === 'Escape') {
        e.preventDefault();
        this.close();
        return;
      }
      if (e.key === 'Tab') {
        const focusables = this.drawerEl.querySelectorAll<HTMLElement>(
          'button:not([disabled]), a[href], [tabindex]:not([tabindex="-1"])'
        );
        if (focusables.length === 0) return;
        const first = focusables[0];
        const last = focusables[focusables.length - 1];
        if (e.shiftKey && document.activeElement === first) {
          e.preventDefault();
          last.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first.focus();
        }
      }
    };
    document.addEventListener('keydown', this.onKeydown);
    document.body.appendChild(this.backdrop);
  }

  open(gameType: GameType): void {
    const spec = RULES_BY_GAME[gameType];
    if (!spec) {
      this.standardEl.textContent = '规则暂无记录';
      this.bodyEl.innerHTML = `<p class="seat-row__tag">暂未收录该棋牌规则。</p>`;
    } else {
      this.standardEl.textContent = spec.standard;
      this.bodyEl.innerHTML = spec.sections
        .map(
          (sec) => `
            <section class="rules-section">
              <h4>${escapeHtml(sec.title)}</h4>
              <ul>${sec.items.map((item) => `<li>${escapeHtml(item)}</li>`).join('')}</ul>
            </section>
          `
        )
        .join('');
    }
    this.previouslyFocused =
      document.activeElement instanceof HTMLElement ? document.activeElement : null;
    this.backdrop.hidden = false;
    this.closeBtn.focus();
  }

  close(): void {
    if (this.backdrop.hidden) return;
    this.backdrop.hidden = true;
    if (this.previouslyFocused && document.contains(this.previouslyFocused)) {
      this.previouslyFocused.focus();
    }
    this.previouslyFocused = null;
  }

  dispose(): void {
    document.removeEventListener('keydown', this.onKeydown);
    this.backdrop.remove();
  }
}
