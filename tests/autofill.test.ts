import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, it } from 'node:test';

import { ContributionGraph } from '../src/components/ContributionGraph.js';
import { runAssistiveClickConfirmation } from '../src/components/HoldConfirmButton.js';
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

describe('HoldConfirmButton — assistive-tech click confirmation (M11)', () => {
  it('runs the action only after the user confirms an assistive click', () => {
    const messages: string[] = [];
    let confirmed = 0;

    const ran = runAssistiveClickConfirmation({
      detail: 0,
      label: 'Giữ để Push',
      confirm: (message) => {
        messages.push(message);
        return true;
      },
      onConfirm: () => {
        confirmed += 1;
      },
    });

    assert.equal(ran, true);
    assert.equal(confirmed, 1);
    assert.equal(messages.length, 1);
    assert.ok(messages[0].includes('Giữ để Push'));
  });

  it('does not run the action when the user declines the confirmation', () => {
    let confirmed = 0;

    const ran = runAssistiveClickConfirmation({
      detail: 0,
      label: 'Giữ để Push',
      confirm: () => false,
      onConfirm: () => {
        confirmed += 1;
      },
    });

    assert.equal(ran, false);
    assert.equal(confirmed, 0);
  });

  it('leaves pointer clicks to the press-and-hold path', () => {
    let prompts = 0;
    let confirmed = 0;

    const ran = runAssistiveClickConfirmation({
      detail: 1,
      label: 'Giữ để Push',
      confirm: () => {
        prompts += 1;
        return true;
      },
      onConfirm: () => {
        confirmed += 1;
      },
    });

    assert.equal(ran, false);
    assert.equal(prompts, 0);
    assert.equal(confirmed, 0);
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
