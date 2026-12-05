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

export function animateStoneDrop(
  stoneEl: Element,
  rippleLayer: SVGElement | null,
  cx: number,
  cy: number
): void {
  if (prefersReducedMotion()) return;

  gsap.fromTo(
    stoneEl,
    { opacity: 0.4, scale: 1.28, transformOrigin: `${cx}px ${cy}px` },
    { opacity: 1, scale: 1, duration: 0.22, ease: 'back.out(1.6)' }
  );

  if (!rippleLayer) return;
  const ns = 'http://www.w3.org/2000/svg';
  const ring = document.createElementNS(ns, 'circle');
  ring.setAttribute('cx', String(cx));
  ring.setAttribute('cy', String(cy));
  ring.setAttribute('r', '8');
  ring.setAttribute('fill', 'none');
  ring.setAttribute('stroke', 'rgba(27, 25, 23, 0.42)');
  ring.setAttribute('stroke-width', '2.2');
  rippleLayer.appendChild(ring);

  gsap.to(ring, {
    attr: { r: 28 },
    opacity: 0,
    duration: 0.48,
    ease: 'power2.out',
    onComplete: () => ring.remove(),
  });
}

export function animateCaptureFade(el: Element): void {
  if (prefersReducedMotion()) return;
  gsap.fromTo(
    el,
    { opacity: 0.85, scale: 1 },
    { opacity: 0, scale: 1.24, duration: 0.32, ease: 'power2.out' }
  );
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
  const ns = 'http://www.w3.org/2000/svg';
  const ring = document.createElementNS(ns, 'circle');
  ring.setAttribute('cx', String(cx));
  ring.setAttribute('cy', String(cy));
  ring.setAttribute('r', '10');
  ring.setAttribute('fill', color);
  ring.setAttribute('fill-opacity', '0.26');
  ring.setAttribute('stroke', color);
  ring.setAttribute('stroke-width', '2.5');
  layer.appendChild(ring);

  gsap.to(ring, {
    attr: { r: 34 },
    opacity: 0,
    duration: 0.56,
    ease: 'power2.out',
    onComplete: () => ring.remove(),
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
