const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { portableExecutablePath } = require('./portable-runtime');

const root = fs.mkdtempSync(path.join(os.tmpdir(), 'lifeafter-portable-paths-'));
try {
  const outer = path.join(root, 'standalone.exe');
  const inner = path.join(root, 'portable.exe');
  fs.writeFileSync(outer, 'fixture');
  fs.writeFileSync(inner, 'fixture');
  assert.equal(portableExecutablePath({ LIFEAFTER_OUTER_PORTABLE_FILE: outer, PORTABLE_EXECUTABLE_FILE: inner }), outer);
  assert.equal(portableExecutablePath({ LIFEAFTER_OUTER_PORTABLE_FILE: path.join(root, 'missing.exe'), PORTABLE_EXECUTABLE_FILE: inner }), '');
  assert.equal(portableExecutablePath({ LIFEAFTER_OUTER_PORTABLE_FILE: 'relative.exe', PORTABLE_EXECUTABLE_FILE: inner }), '');
  assert.equal(portableExecutablePath({ PORTABLE_EXECUTABLE_FILE: inner }), inner);
  assert.equal(portableExecutablePath({}), '');
  console.log('portable runtime path tests passed');
} finally {
  if (path.dirname(path.resolve(root)) !== path.resolve(os.tmpdir()) || !path.basename(root).startsWith('lifeafter-portable-paths-')) {
    throw new Error(`Refusing to remove unexpected test path: ${root}`);
  }
  fs.rmSync(root, { recursive: true, force: true });
}
