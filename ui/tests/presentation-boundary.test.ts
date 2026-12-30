import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import { join, sep } from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';
import ts from 'typescript';

function violations(file:string, text:string) {
  const found:string[] = [];
  const source = ts.createSourceFile(file, text, ts.ScriptTarget.Latest);
  function visit(node:ts.Node) {
    const module = ts.isImportDeclaration(node) || ts.isExportDeclaration(node) ? node.moduleSpecifier
      : ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword ? node.arguments[0] : undefined;
    if (module && ts.isStringLiteralLike(module) && module.text.startsWith('@tauri-apps/') && file !== 'client/tauri.ts') {
      found.push(`${file} imports ${module.text} outside the desktop transport`);
    }
    if (file.startsWith('components/') && ts.isPropertyAccessExpression(node) &&
      ts.isIdentifier(node.expression) && node.expression.text === 'navigator' &&
      ['platform', 'userAgent', 'userAgentData'].includes(node.name.text)) {
      found.push(`${file} reads navigator.${node.name.text} instead of the owner capability`);
    }
    ts.forEachChild(node, visit);
  }
  visit(source);
  return found;
}

await test('presentation uses the typed client and leaves native APIs in the Tauri transport', () => {
  const root = fileURLToPath(new URL('../src/', import.meta.url));
  const files = readdirSync(root, {recursive:true, encoding:'utf8'}).filter(file => /\.tsx?$/.test(file));
  assert.ok(files.includes(join('client', 'tauri.ts')));
  assert.deepEqual(files.flatMap(file => violations(file.split(sep).join('/'), readFileSync(join(root, file), 'utf8'))), []);
});

await test('the boundary detects direct imports and OS guesses in shared controls', () => {
  const sample = 'import {invoke} from "@tauri-apps/api/core"; import("@tauri-apps/api/window"); navigator.platform;';
  assert.equal(violations('components/menu.tsx', sample).length, 3);
  assert.deepEqual(violations('client/tauri.ts', sample), []);
});
