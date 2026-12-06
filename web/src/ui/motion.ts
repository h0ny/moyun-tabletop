import gsap from 'gsap';

export function prefersReducedMotion(): boolean {
  return window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false;
}

export function animateModalOpen(modalEl: HTMLElement): void {
  if (prefersReducedMotion()) {
    gsap.set(modalEl, { opacity: 1, y: 0, scale: 1 });
    return;
  }
  gsap.fromTo(
    modalEl,
    { opacity: 0, y: 14, scale: 0.97 },
    { opacity: 1, y: 0, scale: 1, duration: 0.24, ease: 'power3.out', clearProps: 'transform' }
  );
}

export function animateScrollUnfurl(panelEl: HTMLElement): void {
  if (prefersReducedMotion()) {
    gsap.set(panelEl, { opacity: 1, scaleY: 1, y: 0 });
    return;
  }
  gsap.fromTo(
    panelEl,
    { opacity: 0, scaleY: 0.86, y: 18, transformOrigin: 'center center' },
    { opacity: 1, scaleY: 1, y: 0, duration: 0.44, ease: 'power3.out', clearProps: 'transform' }
  );
}

function emitSvgRipple(
  layer: SVGElement,
  opts: {
    cx: number;
    cy: number;
    startR: number;
    endR: number;
    duration: number;
    fill: string;
    fillOpacity?: string;
    stroke: string;
    strokeWidth: string;
  }
): void {
  const ns = 'http://www.w3.org/2000/svg';
  const ring = document.createElementNS(ns, 'circle');
  ring.setAttribute('cx', String(opts.cx));
  ring.setAttribute('cy', String(opts.cy));
  ring.setAttribute('r', String(opts.startR));
  ring.setAttribute('fill', opts.fill);
  if (opts.fillOpacity) {
    ring.setAttribute('fill-opacity', opts.fillOpacity);
  }
  ring.setAttribute('stroke', opts.stroke);
  ring.setAttribute('stroke-width', opts.strokeWidth);
  layer.appendChild(ring);

  gsap.to(ring, {
    attr: { r: opts.endR },
    opacity: 0,
    duration: opts.duration,
    ease: 'power2.out',
    onComplete: () => ring.remove(),
  });
}

export function animateStoneDrop(
  stoneEl: Element,
  rippleLayer: SVGElement | null,
  cx: number,
  cy: number
): void {
  if (prefersReducedMotion()) return;

  gsap.fromTo(
    stoneEl,
    { opacity: 0.4, scale: 1.28, svgOrigin: `${cx} ${cy}` },
    { opacity: 1, scale: 1, duration: 0.22, ease: 'back.out(1.6)' }
  );

  if (!rippleLayer) return;
  emitSvgRipple(rippleLayer, {
    cx,
    cy,
    startR: 8,
    endR: 28,
    duration: 0.48,
    fill: 'none',
    stroke: 'rgba(27, 25, 23, 0.42)',
    strokeWidth: '2.2',
  });
}

export function animateCardFanDeal(cards: NodeListOf<Element> | Element[]): void {
  if (prefersReducedMotion() || cards.length === 0) return;
  gsap.fromTo(
    cards,
    { opacity: 0, y: 20 },
    {
      opacity: 1,
      y: 0,
      duration: 0.26,
      stagger: Math.min(0.024, 0.36 / Math.max(cards.length, 1)),
      ease: 'power2.out',
      clearProps: 'opacity,transform',
    }
  );
}

export function animateSealPulse(el: HTMLElement | SVGElement): void {
  if (prefersReducedMotion()) return;
  gsap.fromTo(
    el,
    { scale: 1.32, opacity: 0.4 },
    { scale: 1, opacity: 1, duration: 0.34, ease: 'back.out(1.8)' }
  );
}

export function animateBattleFlash(
  layer: SVGElement,
  cx: number,
  cy: number,
  color = '#b5342a'
): void {
  if (prefersReducedMotion()) return;
  emitSvgRipple(layer, {
    cx,
    cy,
    startR: 10,
    endR: 34,
    duration: 0.56,
    fill: color,
    fillOpacity: '0.26',
    stroke: color,
    strokeWidth: '2.5',
  });
}

export function animateListReveal(items: NodeListOf<Element> | Element[]): void {
  if (prefersReducedMotion() || items.length === 0) return;
  gsap.fromTo(
    items,
    { opacity: 0, y: 10 },
    {
      opacity: 1,
      y: 0,
      duration: 0.24,
      stagger: 0.035,
      ease: 'power2.out',
      clearProps: 'opacity,transform',
    }
  );
}
