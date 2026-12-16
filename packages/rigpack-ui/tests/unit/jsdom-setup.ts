// jsdom has no ResizeObserver, which the SVAR grid and the kit's row measure use, and it lays nothing out. The stub reports one
// fixed size once for each observed element, so the grid renders its rows in the unit tier. The layout, the scrolling and the
// keyboard of the rendered grid are tested in Chromium (tests/e2e).
if (typeof globalThis.ResizeObserver === 'undefined') {
  globalThis.ResizeObserver = class {
    constructor(private readonly callback: ResizeObserverCallback) {}
    observe(target: Element): void {
      const rect = { width: 800, height: 600, x: 0, y: 0, top: 0, left: 0, right: 800, bottom: 600, toJSON: () => ({}) };
      queueMicrotask(() => this.callback([{ target, contentRect: rect } as unknown as ResizeObserverEntry], this));
    }
    unobserve(): void {}
    disconnect(): void {}
  };
}

// jsdom has no Web Animations: the fade of the SVAR dialog finishes at once, so a closed dialog leaves the page.
if (typeof Element !== 'undefined' && typeof Element.prototype.animate !== 'function') {
  Element.prototype.animate = function animate(): Animation {
    const done = { onfinish: null as null | (() => void), cancel() {}, finished: Promise.resolve() };
    queueMicrotask(() => done.onfinish?.());
    return done as unknown as Animation;
  };
}
