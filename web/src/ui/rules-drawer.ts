import type { GameType } from '../core/types';
import { ICONS } from './icons';

interface RuleSpec {
  standard: string;
  sections: Array<{ title: string; items: string[] }>;
}

const RULES_BY_GAME: Record<GameType, RuleSpec> = {
  gomoku: {
    standard: '中国五子棋竞赛规则（2025 版 · 自由规则）',
    sections: [
      {
        title: '胜负与行棋',
        items: [
          '15×15 棋盘，黑先白后，每次在空交叉点落一子。',
          '自由规则无禁手：横、竖、斜任意方向连成 5 子或以上（含长连）即胜。',
        ],
      },
      {
        title: '和棋与计时',
        items: [
          '双方同意求和、连续停一手或 225 点落满判和。',
          '如启用计时，超时判负；掉线暂停 60 秒，超时未归判负。',
        ],
      },
    ],
  },
  xiangqi: {
    standard: '世界象棋规则（WXF 2018）',
    sections: [
      {
        title: '基本行棋与胜负',
        items: [
          '9×10 棋盘，红先黑后，按传统走法行棋；禁止照面与送将。',
          '将死、困毙（无合法着法）、认输或超时判负。',
        ],
      },
      {
        title: 'WXF 2018 棋例与限着',
        items: [
          '自然限着：连续 50 回合（100 着）无吃子判和。',
          '重复局面：单方长将或长捉一子判负；双方无犯例或同犯禁例第 4 次循环判和。',
        ],
      },
    ],
  },
  doudizhu3: {
    standard: '国家体育总局《竞技二打一扑克竞赛规则》（2016）',
    sections: [
      {
        title: '发牌、叫分与加倍',
        items: [
          '一副 54 张牌，每人 17 张，留 3 张底牌。依次叫 0/1/2/3 分，叫 3 分立即定庄。',
          '定庄后防守方可选加倍，有加倍时庄家可选再加倍；随后亮明 3 张底牌归庄家。',
        ],
      },
      {
        title: '牌型与翻倍',
        items: [
          '火箭（双王）> 炸弹（四张同点）> 一般同型牌（单、对、三张、三带单/对、顺子、连对、飞机、四带二）。',
          '火箭、炸弹、春天、反春及加倍/再加倍均触发倍数翻番。掉线超时作废不计分。',
        ],
      },
    ],
  },
  doudizhu4: {
    standard: '腾讯 QQ 游戏《四人斗地主（两副牌）》（rule90）',
    sections: [
      {
        title: '发牌与叫分',
        items: [
          '两副 108 张牌，每人 25 张，留 8 张底牌；定地主后亮明 8 张底牌归地主（33 张）。',
          '1 地主对抗 3 农民，逆时针出牌，先出完牌的一方全队胜。',
        ],
      },
      {
        title: '闭集牌型与翻倍',
        items: [
          '合法牌型：单张、对子（双小王/双大王为对子）、顺子、连对、三张、三顺、三带二、飞机带对、4–8 张炸弹、天王炸弹（四王）。',
          '禁出三带一、四带二、飞机带单及双王组合。6/7 张炸弹 ×2，8 张/天王炸弹 ×3，春天/反春 ×2。',
        ],
      },
    ],
  },
  junqi: {
    standard: '腾讯 QQ 游戏《四国军棋》（4 人 2v2 暗棋）',
    sections: [
      {
        title: '棋盘、布阵与暗棋',
        items: [
          '129 点十字棋盘（四方 6×5 + 中央九宫 3×3），对家结盟（南+北 vs 东+西），逆时针行棋。',
          '120 秒布阵：军旗在大本营、地雷仅放最后两行、炸弹不进第一行、5 个行营开局空置。暗棋仅见己方与已亮棋子。',
        ],
      },
      {
        title: '行棋、战斗与出局',
        items: [
          '行营为安全区，敌方不可攻击；进入大本营后不可移动。工兵可沿铁路拐弯，其余子铁路只能直走或走同条弧线。',
          '司令阵亡自动亮军旗；军旗被扛、无子可走或超时/跳过 5 次全军覆没。开局 20 步后可投降，连续 70 步无吃子判和。',
        ],
      },
    ],
  },
};

export class RulesDrawer {
  private readonly backdrop: HTMLDivElement;
  private readonly standardEl: HTMLElement;
  private readonly bodyEl: HTMLDivElement;
  private readonly closeBtn: HTMLButtonElement;
  private readonly onKeydown: (e: KeyboardEvent) => void;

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

    this.standardEl = this.backdrop.querySelector('[data-role="standard"]') as HTMLElement;
    this.bodyEl = this.backdrop.querySelector('[data-role="body"]') as HTMLDivElement;
    this.closeBtn = this.backdrop.querySelector('[data-role="close"]') as HTMLButtonElement;

    this.closeBtn.addEventListener('click', () => this.close());
    this.backdrop.addEventListener('click', (e) => {
      if (e.target === this.backdrop) this.close();
    });

    this.onKeydown = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !this.backdrop.hidden) {
        this.close();
      }
    };
    document.addEventListener('keydown', this.onKeydown);
    document.body.appendChild(this.backdrop);
  }

  open(gameType: GameType): void {
    const spec = RULES_BY_GAME[gameType];
    this.standardEl.textContent = spec.standard;
    this.bodyEl.innerHTML = spec.sections
      .map(
        (sec) => `
          <section class="rules-section">
            <h4>${sec.title}</h4>
            <ul>${sec.items.map((item) => `<li>${item}</li>`).join('')}</ul>
          </section>
        `
      )
      .join('');
    this.backdrop.hidden = false;
    this.closeBtn.focus();
  }

  close(): void {
    this.backdrop.hidden = true;
  }

  dispose(): void {
    document.removeEventListener('keydown', this.onKeydown);
    this.backdrop.remove();
  }
}
