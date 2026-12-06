import { ICONS } from './icons';

export interface DropdownOption<T extends string = string> {
  value: T;
  label: string;
  meta?: string;
}

export interface InkDropdownConfig<T extends string = string> {
  id: string;
  ariaLabel: string;
  options: DropdownOption<T>[];
  value: T;
  onChange: (value: T) => void;
}

export class InkDropdown<T extends string = string> {
  readonly element: HTMLDivElement;
  private readonly trigger: HTMLButtonElement;
  private readonly valueSpan: HTMLSpanElement;
  private readonly menu: HTMLUListElement;
  private options: DropdownOption<T>[];
  private currentValue: T;
  private activeIndex = 0;
  private open = false;
  private readonly onChange: (value: T) => void;
  private readonly onDocPointerDown: (ev: PointerEvent) => void;

  constructor(config: InkDropdownConfig<T>) {
    this.options = config.options;
    this.currentValue = config.value;
    this.onChange = config.onChange;

    this.element = document.createElement('div');
    this.element.className = 'ink-dropdown';

    this.trigger = document.createElement('button');
    this.trigger.type = 'button';
    this.trigger.id = config.id;
    this.trigger.className = 'ink-dropdown__trigger';
    this.trigger.setAttribute('role', 'combobox');
    this.trigger.setAttribute('aria-haspopup', 'listbox');
    this.trigger.setAttribute('aria-expanded', 'false');
    this.trigger.setAttribute('aria-controls', `${config.id}-listbox`);
    this.trigger.setAttribute('aria-label', config.ariaLabel);

    this.valueSpan = document.createElement('span');
    this.valueSpan.className = 'ink-dropdown__value';

    const chevron = document.createElement('span');
    chevron.className = 'ink-dropdown__chevron';
    chevron.innerHTML = ICONS.chevronDown;

    this.trigger.append(this.valueSpan, chevron);

    this.menu = document.createElement('ul');
    this.menu.id = `${config.id}-listbox`;
    this.menu.className = 'ink-dropdown__menu';
    this.menu.setAttribute('role', 'listbox');
    this.menu.setAttribute('aria-label', config.ariaLabel);
    this.menu.hidden = true;

    this.element.append(this.trigger, this.menu);

    this.trigger.addEventListener('click', () => this.toggle());
    this.trigger.addEventListener('keydown', (e) => this.handleKeydown(e));

    this.onDocPointerDown = (ev: PointerEvent) => {
      if (this.open && !this.element.contains(ev.target as Node)) {
        this.close(false);
      }
    };
    document.addEventListener('pointerdown', this.onDocPointerDown);

    this.renderOptions();
    this.syncTriggerLabel();
  }

  getValue(): T {
    return this.currentValue;
  }

  setValue(value: T, emit = false): void {
    const idx = this.options.findIndex((o) => o.value === value);
    if (idx === -1) return;
    const changed = this.currentValue !== value;
    this.currentValue = value;
    this.activeIndex = idx;
    this.syncTriggerLabel();
    this.syncOptionStates();
    if (emit && changed) {
      this.onChange(value);
    }
  }

  setOptions(options: DropdownOption<T>[], value?: T): void {
    this.options = options;
    if (value !== undefined && this.options.some((o) => o.value === value)) {
      this.currentValue = value;
    } else if (!this.options.some((o) => o.value === this.currentValue) && this.options[0]) {
      this.currentValue = this.options[0].value;
    }
    const foundIdx = this.options.findIndex((o) => o.value === this.currentValue);
    this.activeIndex = this.options.length === 0 ? -1 : Math.max(0, foundIdx);
    this.renderOptions();
    this.syncTriggerLabel();
  }

  dispose(): void {
    document.removeEventListener('pointerdown', this.onDocPointerDown);
  }

  private toggle(): void {
    if (this.open) {
      this.close(true);
    } else {
      this.openMenu();
    }
  }

  private openMenu(): void {
    if (this.open || this.options.length === 0) return;
    this.open = true;
    const selectedIdx = this.options.findIndex((o) => o.value === this.currentValue);
    this.activeIndex = Math.max(0, Math.min(this.options.length - 1, selectedIdx));
    this.element.classList.add('ink-dropdown--open');
    this.trigger.setAttribute('aria-expanded', 'true');
    this.menu.hidden = false;
    this.syncOptionStates();
    this.scrollActiveIntoView();
  }

  private close(refocus: boolean): void {
    if (!this.open) return;
    this.open = false;
    this.element.classList.remove('ink-dropdown--open');
    this.trigger.setAttribute('aria-expanded', 'false');
    this.trigger.removeAttribute('aria-activedescendant');
    this.menu.hidden = true;
    if (refocus) {
      this.trigger.focus();
    }
  }

  private handleKeydown(e: KeyboardEvent): void {
    if (e.key === 'Escape') {
      if (this.open) {
        e.preventDefault();
        this.close(true);
      }
      return;
    }
    if (e.key === 'Tab') {
      if (this.open) {
        this.close(false);
      }
      return;
    }
    if (this.options.length === 0) return;

    switch (e.key) {
      case 'ArrowDown': {
        e.preventDefault();
        if (!this.open) {
          this.openMenu();
        } else {
          this.activeIndex = (this.activeIndex + 1) % this.options.length;
          this.syncOptionStates();
          this.scrollActiveIntoView();
        }
        break;
      }
      case 'ArrowUp': {
        e.preventDefault();
        if (!this.open) {
          this.openMenu();
        } else {
          this.activeIndex = (this.activeIndex - 1 + this.options.length) % this.options.length;
          this.syncOptionStates();
          this.scrollActiveIntoView();
        }
        break;
      }
      case 'Home': {
        if (this.open) {
          e.preventDefault();
          this.activeIndex = 0;
          this.syncOptionStates();
          this.scrollActiveIntoView();
        }
        break;
      }
      case 'End': {
        if (this.open) {
          e.preventDefault();
          this.activeIndex = this.options.length - 1;
          this.syncOptionStates();
          this.scrollActiveIntoView();
        }
        break;
      }
      case 'Enter':
      case ' ': {
        e.preventDefault();
        if (!this.open) {
          this.openMenu();
        } else {
          const picked = this.options[this.activeIndex];
          if (picked) {
            this.selectOption(picked.value);
          }
        }
        break;
      }
    }
  }

  private selectOption(value: T): void {
    const changed = this.currentValue !== value;
    const idx = this.options.findIndex((o) => o.value === value);
    if (idx !== -1) {
      this.activeIndex = idx;
    }
    this.currentValue = value;
    this.syncTriggerLabel();
    this.syncOptionStates();
    this.close(true);
    if (changed) {
      this.onChange(value);
    }
  }

  private renderOptions(): void {
    this.menu.innerHTML = '';
    this.options.forEach((opt, idx) => {
      const li = document.createElement('li');
      li.id = `${this.trigger.id}-opt-${idx}`;
      li.className = 'ink-dropdown__option';
      li.setAttribute('role', 'option');
      li.dataset.index = String(idx);

      const labelSpan = document.createElement('span');
      labelSpan.textContent = opt.label;
      li.appendChild(labelSpan);

      if (opt.meta) {
        const metaSpan = document.createElement('span');
        metaSpan.className = 'ink-dropdown__meta';
        metaSpan.textContent = opt.meta;
        li.appendChild(metaSpan);
      }

      li.addEventListener('pointerenter', () => {
        this.activeIndex = idx;
        this.syncOptionStates();
      });

      li.addEventListener('click', (ev) => {
        ev.stopPropagation();
        this.selectOption(opt.value);
      });

      this.menu.appendChild(li);
    });
    this.syncOptionStates();
  }

  private syncTriggerLabel(): void {
    const selected = this.options.find((o) => o.value === this.currentValue) ?? this.options[0];
    this.valueSpan.textContent = selected ? selected.label : '';
  }

  private syncOptionStates(): void {
    const items = this.menu.querySelectorAll<HTMLLIElement>('.ink-dropdown__option');
    items.forEach((li, idx) => {
      const opt = this.options[idx];
      const isSelected = opt?.value === this.currentValue;
      const isActive = idx === this.activeIndex;
      li.setAttribute('aria-selected', String(isSelected));
      li.classList.toggle('is-active', isActive);
      if (this.open && isActive) {
        this.trigger.setAttribute('aria-activedescendant', li.id);
      }
    });
  }

  private scrollActiveIntoView(): void {
    const active = this.menu.querySelector<HTMLLIElement>(
      `.ink-dropdown__option[data-index="${this.activeIndex}"]`
    );
    active?.scrollIntoView({ block: 'nearest' });
  }
}
