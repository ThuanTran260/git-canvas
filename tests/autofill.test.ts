import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createElement, isValidElement, type ReactNode } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, it } from 'node:test';

import { AutoFillModal, type AutoFillModalProps } from '../src/components/AutoFillModal.js';
import { ContributionGraph } from '../src/components/ContributionGraph.js';
import { HoldConfirmButton } from '../src/components/HoldConfirmButton.js';
import { isAutoDismissTone, ToastContainer } from '../src/components/ToastContainer.js';
import type { AutoFillConfig } from '../src/types/contribution.js';
import { generateAutoFillDraft } from '../src/utils/autofill.js';
import { buildCalendarGrid, findAdjacentGridCell } from '../src/utils/calendar.js';

// Density 100% with a fixed commit count makes every eligible day deterministic:
// Math.random() <= 1 always holds and minCommits === maxCommits === 1.
function deterministicConfig(overrides: Partial<AutoFillConfig>): AutoFillConfig {
  return {
    fromDate: '2024-01-01',
    toDate: '2024-01-05',
    densityPercent: 100,
    reduceWeekends: false,
    minCommits: 1,
    maxCommits: 1,
    ...overrides,
  };
}

describe('autofill — grid range clamping (F-L2)', () => {
  it('autofill clamps to grid range', () => {
    // Range starts 2024-01-03 and ends 2024-01-04; the config spans 2023-12-20..2024-01-10.
    const draft = generateAutoFillDraft({
      config: deterministicConfig({ fromDate: '2023-12-20', toDate: '2024-01-10' }),
      fetchedDays: {},
      currentDraft: {},
      onlyEmptyCells: false,
      rangeStart: '2024-01-03',
      rangeEnd: '2024-01-04',
    });

    assert.deepEqual(Object.keys(draft).sort(), ['2024-01-03', '2024-01-04']);
    assert.equal(draft['2024-01-03'], 1);
    assert.equal(draft['2024-01-04'], 1);
  });

  it('out-of-range dates produce no entries', () => {
    const currentDraft = { '2024-05-05': 2 };
    const draft = generateAutoFillDraft({
      config: deterministicConfig({ fromDate: '2019-03-01', toDate: '2019-03-10' }),
      fetchedDays: {},
      currentDraft,
      onlyEmptyCells: false,
      rangeStart: '2024-01-01',
      rangeEnd: '2024-12-31',
    });

    assert.deepEqual(draft, currentDraft);
  });
});

// Year 2024 grid: week 0 starts on Sunday 2023-12-31, so 2024-01-01 is the first visible cell.
const grid2024 = buildCalendarGrid({
  year: '2024',
  fetchedDays: {},
  draftCounts: {},
  onlyEmptyCells: false,
});

describe('calendar grid — arrow key navigation (M10)', () => {
  it('ArrowDown and ArrowRight move one day and one week', () => {
    assert.equal(
      findAdjacentGridCell(grid2024.weeks, '2024-01-01', 'ArrowDown')?.date,
      '2024-01-02'
    );
    assert.equal(
      findAdjacentGridCell(grid2024.weeks, '2024-01-01', 'ArrowRight')?.date,
      '2024-01-08'
    );
  });

  it('moves across the week boundary in chronological order', () => {
    // 2024-01-06 is a Saturday; the next day is the Sunday in the following column.
    assert.equal(
      findAdjacentGridCell(grid2024.weeks, '2024-01-06', 'ArrowDown')?.date,
      '2024-01-07'
    );
  });

  it('returns null at the first visible day and at the last visible day', () => {
    assert.equal(findAdjacentGridCell(grid2024.weeks, '2024-01-01', 'ArrowUp'), null);
    assert.equal(findAdjacentGridCell(grid2024.weeks, '2024-01-01', 'ArrowLeft'), null);
    // Days after 2024-12-31 are out of range, so there is no visible target to move to.
    assert.equal(findAdjacentGridCell(grid2024.weeks, '2024-12-31', 'ArrowDown'), null);
  });

  it('ignores keys that are not arrows', () => {
    assert.equal(findAdjacentGridCell(grid2024.weeks, '2024-01-01', 'Home'), null);
  });
});

function openingTagFor(html: string, date: string): string {
  const match = html.match(new RegExp(`<button[^>]*data-date="${date}"[^>]*>`));
  assert.ok(match, `cell ${date} is not rendered`);
  return match[0];
}

describe('ContributionGraph — grid semantics and roving tabindex (M10)', () => {
  it('renders seven weekday rows, each holding one gridcell per week', () => {
    const html = renderToStaticMarkup(
      createElement(ContributionGraph, {
        grid: grid2024,
        year: '2024',
        syncedTotalContributions: null,
        brushCount: 1,
        onPaintStrokeStart: () => {},
        onPaintCell: () => {},
      })
    );

    assert.equal(html.match(/role="row"/g)?.length, 7);
    assert.equal(html.match(/role="gridcell"/g)?.length, grid2024.weeks.length * 7);
  });

  it('puts exactly one visible cell in the Tab order, the first visible day by default', () => {
    const html = renderToStaticMarkup(
      createElement(ContributionGraph, {
        grid: grid2024,
        year: '2024',
        syncedTotalContributions: null,
        brushCount: 1,
        onPaintStrokeStart: () => {},
        onPaintCell: () => {},
      })
    );

    assert.equal(html.match(/tabindex="0"/g)?.length, 1);
    assert.match(openingTagFor(html, '2024-01-01'), /tabindex="0"/);
  });

  it('marks locked visible cells with aria-disabled and leaves open cells without it', () => {
    const lockedGrid = buildCalendarGrid({
      year: '2024',
      fetchedDays: { '2024-03-05': { date: '2024-03-05', count: 4, level: 2 } },
      draftCounts: {},
      onlyEmptyCells: true,
    });
    const html = renderToStaticMarkup(
      createElement(ContributionGraph, {
        grid: lockedGrid,
        year: '2024',
        syncedTotalContributions: null,
        brushCount: 1,
        onPaintStrokeStart: () => {},
        onPaintCell: () => {},
      })
    );

    assert.match(openingTagFor(html, '2024-03-05'), /aria-disabled="true"/);
    assert.doesNotMatch(openingTagFor(html, '2024-03-06'), /aria-disabled/);
  });
});

type AnyProps = Record<string, any>;

/** Depth-first search of a React element tree (not a DOM) for the elements matching `match`. */
function findElements(
  node: ReactNode,
  match: (type: unknown, props: AnyProps) => boolean
): AnyProps[] {
  if (Array.isArray(node)) return node.flatMap((child) => findElements(child, match));
  if (!isValidElement(node)) return [];
  const props = node.props as AnyProps;
  const own = match(node.type, props) ? [props] : [];
  return [...own, ...findElements(props.children as ReactNode, match)];
}

/**
 * Runs a component's hooks through the server renderer and returns the element tree it produced,
 * so the real event handlers can be invoked without a DOM. `duringRender` may call state-setting
 * handlers once; React then re-renders and the returned tree reflects the new state.
 */
function renderTree(component: () => ReactNode, duringRender?: (tree: ReactNode) => void) {
  let tree: ReactNode = null;
  let ran = false;
  function Probe() {
    tree = component();
    if (duringRender && !ran) {
      ran = true;
      duringRender(tree);
    }
    return null;
  }
  renderToStaticMarkup(createElement(Probe));
  return tree;
}

describe('HoldConfirmButton — in-app confirmation for assistive clicks (M11)', () => {
  function setup(disabled = false) {
    const calls = { confirmed: 0 };
    const tree = renderTree(() =>
      HoldConfirmButton({
        label: 'Giữ để Push',
        disabled,
        onConfirm: () => {
          calls.confirmed += 1;
        },
      })
    );
    const [holdButton] = findElements(
      tree,
      (type, props) => type === 'button' && String(props.className).includes('hold-btn')
    );
    const dialogButton = (text: string) => {
      const [found] = findElements(
        tree,
        (type, props) => type === 'button' && props.children === text
      );
      assert.ok(found, `dialog button "${text}" is not rendered`);
      return found;
    };
    return { calls, tree, holdButton, dialogButton };
  }

  // Tauri's dialog plugin replaces window.confirm with an async function.
  function withTauriLikeConfirm(run: () => void) {
    const original = (globalThis as AnyProps).window;
    (globalThis as AnyProps).window = { confirm: () => Promise.resolve(false) };
    try {
      run();
    } finally {
      (globalThis as AnyProps).window = original;
    }
  }

  it('does not run the action before confirmation and runs it once after confirming', () => {
    withTauriLikeConfirm(() => {
      const { calls, holdButton, dialogButton } = setup();

      holdButton.onClick({ detail: 0 });
      assert.equal(calls.confirmed, 0);

      dialogButton('Xác nhận').onClick();
      assert.equal(calls.confirmed, 1);

      // A second press while the dialog is still animating out must not repeat the action.
      dialogButton('Xác nhận').onClick();
      assert.equal(calls.confirmed, 1);
    });
  });

  it('renders an app dialog that names the action', () => {
    const { tree } = setup();
    const dialogs = findElements(
      tree,
      (type, props) => type === 'dialog' && props.className === 'app-dialog'
    );

    assert.equal(dialogs.length, 1);
    assert.ok(
      findElements(tree, (type) => type === 'strong').some(
        (props) => props.children === 'Giữ để Push'
      )
    );
  });

  it('does not run the action after the user cancels', () => {
    const { calls, holdButton, dialogButton } = setup();

    holdButton.onClick({ detail: 0 });
    dialogButton('Hủy').onClick();
    dialogButton('Xác nhận').onClick();

    assert.equal(calls.confirmed, 0);
  });

  it('leaves pointer clicks to the press-and-hold path', () => {
    const { calls, holdButton, dialogButton } = setup();

    holdButton.onClick({ detail: 1 });
    dialogButton('Xác nhận').onClick();

    assert.equal(calls.confirmed, 0);
  });

  it('never runs the action while disabled', () => {
    const { calls, holdButton, dialogButton } = setup(true);

    holdButton.onClick({ detail: 0 });
    dialogButton('Xác nhận').onClick();

    assert.equal(calls.confirmed, 0);
  });
});

describe('AutoFillModal — date range limits (F-L2)', () => {
  function renderModal(
    overrides: Partial<AutoFillModalProps>,
    typed?: { from: string; to: string }
  ) {
    const applied: AutoFillConfig[] = [];
    const tree = renderTree(
      () =>
        AutoFillModal({
          open: true,
          defaultFromDate: '2024-01-01',
          defaultToDate: '2024-06-30',
          onlyEmptyCells: false,
          onClose: () => {},
          onApply: (config: AutoFillConfig) => applied.push(config),
          ...overrides,
        }),
      typed &&
        ((first) => {
          const [from, to] = findElements(first, (_type, props) => props.type === 'date');
          from.onChange({ target: { value: typed.from } });
          to.onChange({ target: { value: typed.to } });
        })
    );
    const dateInputs = findElements(tree, (_type, props) => props.type === 'date');
    const [form] = findElements(tree, (type) => type === 'form');
    form.onSubmit({ preventDefault: () => {} });
    return { dateInputs, applied };
  }

  it('bounds the date inputs by the default dates when no grid range is passed', () => {
    const { dateInputs } = renderModal({});

    assert.equal(dateInputs.length, 2);
    for (const input of dateInputs) {
      assert.equal(input.min, '2024-01-01');
      assert.equal(input.max, '2024-06-30');
    }
  });

  it('clamps typed dates to the default dates before applying', () => {
    const { applied } = renderModal({}, { from: '0002-01-01', to: '9999-12-31' });

    assert.equal(applied.length, 1);
    assert.equal(applied[0].fromDate, '2024-01-01');
    assert.equal(applied[0].toDate, '2024-06-30');
  });

  it('prefers an explicit grid range over the default dates', () => {
    const { dateInputs, applied } = renderModal({
      rangeStart: '2024-02-01',
      rangeEnd: '2024-03-31',
    });

    assert.equal(dateInputs[0].min, '2024-02-01');
    assert.equal(dateInputs[0].max, '2024-03-31');
    assert.equal(applied[0].fromDate, '2024-02-01');
    assert.equal(applied[0].toDate, '2024-03-31');
  });

  it('leaves in-range dates unchanged', () => {
    const { applied } = renderModal({}, { from: '2024-02-10', to: '2024-02-20' });

    assert.equal(applied[0].fromDate, '2024-02-10');
    assert.equal(applied[0].toDate, '2024-02-20');
  });
});

describe('ToastContainer — error toasts (L1)', () => {
  it('only auto-dismisses non-error tones', () => {
    assert.equal(isAutoDismissTone('error'), false);
    assert.equal(isAutoDismissTone('info'), true);
    assert.equal(isAutoDismissTone('success'), true);
    assert.equal(isAutoDismissTone('warning'), true);
  });

  it('announces error toasts with role="alert" and leaves other tones without it', () => {
    const html = renderToStaticMarkup(
      createElement(ToastContainer, {
        toasts: [
          { id: 'e1', tone: 'error', title: 'Push thất bại' },
          { id: 'i1', tone: 'info', title: 'Đã lưu' },
        ],
        onDismiss: () => {},
      })
    );

    const errorTag = html.match(/<div[^>]*data-tone="error"[^>]*>/)?.[0] ?? '';
    const infoTag = html.match(/<div[^>]*data-tone="info"[^>]*>/)?.[0] ?? '';
    assert.match(errorTag, /role="alert"/);
    assert.doesNotMatch(infoTag, /role="alert"/);
  });
});

describe('PWA manifest (L10)', () => {
  it('declares id, scope, lang, description and a maskable icon', () => {
    const manifest = JSON.parse(
      fs.readFileSync(new URL('../public/manifest.webmanifest', import.meta.url), 'utf8')
    ) as {
      id?: string;
      scope?: string;
      lang?: string;
      description?: string;
      icons: { src: string; purpose?: string }[];
    };

    assert.equal(typeof manifest.id, 'string');
    assert.equal(manifest.scope, '/');
    assert.equal(manifest.lang, 'vi');
    assert.ok(manifest.description && manifest.description.length > 0);
    assert.ok(
      manifest.icons.some((icon) => icon.src === '/icon-512.png' && icon.purpose === 'maskable')
    );
  });
});
