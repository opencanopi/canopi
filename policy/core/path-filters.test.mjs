import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import test from 'node:test';
import { pathFilterRefusals } from './path-filters.mjs';

test('pathFilterRefusals catches dead explicit paths in ast-grep rules and policy/gate/table.ts', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'canopi-path-filters-'));
  try {
    const ruleFile = 'policy/ast-grep/rules/sample.yml';
    const tableFile = 'policy/gate/table.ts';
    fs.mkdirSync(path.join(dir, 'policy/ast-grep/rules'), { recursive: true });
    fs.mkdirSync(path.join(dir, 'policy/gate'), { recursive: true });
    fs.writeFileSync(
      path.join(dir, ruleFile),
      [
        'id: sample',
        'language: rs',
        'files:',
        '  - "desktop/src/**/*.rs"',
        'ignores:',
        '  - "desktop/src/live.rs"',
        '  - "desktop/src/deleted.rs"',
      ].join('\n'),
    );
    fs.writeFileSync(
      path.join(dir, tableFile),
      "const patterns = [String.raw`^desktop/src/(live|gone)\\.rs$`];\n",
    );
    const files = [ruleFile, tableFile, 'desktop/src/live.rs'];
    const refusals = pathFilterRefusals(dir, new Map(), files);
    assert.equal(refusals.length, 2);
    assert.equal(refusals[0].code, 'path-filter-matches-a-file');
    assert.match(refusals[0].message, /ignores desktop\/src\/deleted\.rs matches no file/);
    assert.equal(refusals[1].code, 'path-filter-matches-a-file');
    assert.match(refusals[1].message, /\(gone\)\\\.rs\$ matches no file/);

    const clean = pathFilterRefusals(dir, new Map(), [...files, 'desktop/src/deleted.rs', 'desktop/src/gone.rs']);
    assert.deepEqual(clean, []);
  } finally {
    fs.rmSync(dir, { recursive: true, force: true });
  }
});
