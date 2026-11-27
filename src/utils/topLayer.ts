let supportsDisplayTransition: boolean | undefined;

/**
 * Probe whether discrete `display` transitions actually keep an element rendered
 * during exit (guards against Firefox 129+ parsing `allow-discrete` without transitioning `display`).
 */
export function canTransitionDisplay(): boolean {
  if (supportsDisplayTransition !== undefined) {
    return supportsDisplayTransition;
  }

  if (
    typeof window === 'undefined' ||
    typeof document === 'undefined' ||
    !window.CSS?.supports?.('transition-behavior', 'allow-discrete') ||
    !document.body
  ) {
    return false;
  }

  const probe = document.createElement('div');
  probe.style.cssText = 'transition: display 1s allow-discrete !important; display: block;';
  document.body.appendChild(probe);
  getComputedStyle(probe).display;
  probe.style.display = 'none';
  supportsDisplayTransition = getComputedStyle(probe).display === 'block';
  probe.remove();

  return supportsDisplayTransition;
}

/**
 * Evaluate lazily whether native top-layer exit transitions (`overlay` + discrete `display`) work.
 */
export function supportsTopLayerExit(): boolean {
  if (typeof window === 'undefined') {
    return false;
  }
  return Boolean(window.CSS?.supports?.('overlay', 'auto') && canTransitionDisplay());
}

function isOpenPopover(element: HTMLElement): boolean {
  if (!element.hasAttribute('popover')) {
    return false;
  }
  try {
    if (element.matches(':popover-open')) {
      return true;
    }
  } catch {
    // Selector unsupported in older browsers; check polyfill class below.
  }
  return element.classList.contains(':popover-open');
}

/**
 * Close a `<dialog>` or `[popover]` element while preserving exit animations
 * on browsers that lack `overlay` or discrete `display` transition support.
 */
export async function closeTopLayer(element: HTMLDialogElement | HTMLElement): Promise<void> {
  if (!supportsTopLayerExit()) {
    element.setAttribute('data-closing', '');
    const animations =
      typeof element.getAnimations === 'function' ? element.getAnimations({ subtree: true }) : [];

    if (animations.length > 0) {
      let timeoutId: ReturnType<typeof setTimeout> | undefined;
      try {
        await Promise.race([
          Promise.allSettled(animations.map((a) => a.finished)),
          new Promise<void>((resolve) => {
            timeoutId = setTimeout(resolve, 600);
          }),
        ]);
      } finally {
        if (timeoutId !== undefined) {
          clearTimeout(timeoutId);
        }
      }
    }

    if (!element.hasAttribute('data-closing')) {
      return;
    }
    element.removeAttribute('data-closing');
  }

  if (element instanceof HTMLDialogElement) {
    if (element.open) {
      element.close();
    }
    return;
  }

  if (isOpenPopover(element) && typeof element.hidePopover === 'function') {
    element.hidePopover();
  }
}
